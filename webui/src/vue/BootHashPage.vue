<script setup lang="ts">
// Full-screen "Boot Hash" page. Layout follows Specter's Boot Hash sub page.
import { computed, onMounted, ref } from 'vue'
import { MiuixButton, MiuixCard, MiuixSwitchPreference, showSnackbar } from 'miuix-vue'
import type { BootHashState, Cli } from '../cli'
import { i18n } from '../i18n'
import MaterialIcon from './MaterialIcon.vue'

const props = defineProps<{ cli: Cli }>()
const emit = defineEmits<{ close: [] }>()

const state = ref<BootHashState | null>(null)
const input = ref('')
const busy = ref(false)
const normalized = computed(() => input.value.trim().toLowerCase())
const invalid = computed(() => normalized.value !== '' && !/^[0-9a-f]{64}$/.test(normalized.value))

function tr(key: string, fallback: string): string {
  const value = i18n.t(key)
  return value === key ? fallback : value
}

function fail(error: unknown): void {
  void showSnackbar({ message: error instanceof Error ? error.message : String(error), duration: 6000 })
}

async function load(keepInput = false): Promise<void> {
  const next = await props.cli.getBootHash()
  state.value = next
  if (!keepInput) input.value = next.custom
}

// One helper for every action: run it, read the state back, then report.
async function run(action: () => Promise<void>, message: string, reboot = false, keepInput = true): Promise<void> {
  if (busy.value) return
  busy.value = true
  try {
    await action()
    await load(keepInput)
    void showSnackbar({
      message,
      actionLabel: reboot ? tr('settings_strongbox_mask_reboot_action', 'Reboot device') : undefined,
      duration: 'long',
    }).then(result => {
      if (reboot && result === 'action') void props.cli.reboot().catch(fail)
    })
  } catch (error) {
    fail(error)
    await load(true).catch(() => {})
  } finally {
    busy.value = false
  }
}

const rebootMessage = () => tr('boot_hash_saved', 'Saved. Reboot so attestation uses the new boot hash.')

function toggle(enabled: boolean): void {
  if (!state.value) return
  const custom = state.value.custom
  void run(() => props.cli.saveBootHash(enabled, custom), rebootMessage(), true)
}

function save(): void {
  if (!state.value || invalid.value) return
  const enabled = state.value.enabled
  const custom = normalized.value
  void run(
    () => props.cli.saveBootHash(enabled, custom),
    enabled ? rebootMessage() : tr('boot_hash_saved_off', 'Saved. Turn on Fix Boot Hash to apply it.'),
    enabled,
  )
}

function clearCustom(): void {
  if (!state.value) return
  const enabled = state.value.enabled
  void run(async () => {
    await props.cli.saveBootHash(enabled, '')
    input.value = ''
  }, tr('boot_hash_cleared', 'Custom hash cleared'), enabled)
}

async function paste(): Promise<void> {
  try {
    input.value = (await navigator.clipboard.readText()).trim()
  } catch {
    fail(tr('boot_hash_paste_failed', 'Unable to read the clipboard'))
  }
}

onMounted(() => { void load().catch(fail) })
</script>

<template>
  <div class="boot-hash" role="dialog" aria-modal="true" aria-labelledby="boot-hash-title">
    <div class="boot-hash__body">
      <header class="boot-hash__header">
        <button type="button" class="round" :aria-label="tr('functional_button_cancel', 'Cancel')" @click="emit('close')">
          <MaterialIcon name="back" />
        </button>
        <h1 id="boot-hash-title">{{ tr('boot_hash_title', 'Boot Hash') }}</h1>
        <button type="button" class="plain" :disabled="busy || !state" :aria-label="tr('boot_hash_clear_custom', 'Clear custom hash')" @click="clearCustom">
          <MaterialIcon name="trash" :size="24" />
        </button>
      </header>
      <p class="boot-hash__lead">{{ tr('boot_hash_lead', 'Fix ro.boot.vbmeta.digest from TEE') }}</p>

      <MiuixCard class="preference-card" press-feedback="none">
        <MiuixSwitchPreference
          :model-value="state?.enabled ?? false"
          :disabled="!state || busy"
          :title="tr('tools_fix_boot_hash', 'Fix Boot Hash')"
          @update:model-value="toggle"
        />
      </MiuixCard>

      <h2>{{ tr('boot_hash_custom', 'Custom Hash') }}</h2>
      <section class="box">
        <div class="box__row">
          <span class="badge"><MaterialIcon name="tag" /></span>
          <div>
            <strong>{{ tr('boot_hash_custom', 'Custom Hash') }}</strong>
            <small>{{ tr('boot_hash_custom_desc', 'Spoof custom SHA-256 digest') }}</small>
          </div>
        </div>
        <div class="field">
          <input
            v-model="input"
            maxlength="64"
            spellcheck="false"
            autocapitalize="none"
            autocomplete="off"
            :aria-label="tr('boot_hash_custom', 'Custom Hash')"
            :placeholder="tr('boot_hash_placeholder', 'Empty for auto')"
          >
          <button type="button" class="plain" :aria-label="tr('boot_hash_paste', 'Paste')" @click="paste">
            <MaterialIcon name="paste" />
          </button>
          <button type="button" class="plain" :aria-label="tr('boot_hash_zero', 'Set to zeros')" @click="input = '0'.repeat(64)">
            <MaterialIcon name="restart" />
          </button>
        </div>
        <p v-if="invalid" class="error" role="alert">{{ tr('boot_hash_invalid', 'Must be 64 hex characters') }}</p>
      </section>

      <h2>{{ tr('boot_hash_status', 'Status') }}</h2>
      <section class="box">
        <div class="box__row">
          <span class="badge"><MaterialIcon name="verified" /></span>
          <div>
            <strong>{{ tr('boot_hash_active', 'Active (ro.boot.vbmeta.digest)') }}</strong>
            <code class="accent">{{ state?.active || tr('boot_hash_none', 'None') }}</code>
          </div>
        </div>
      </section>
      <section class="box">
        <div class="box__row">
          <span class="badge"><MaterialIcon name="storage" /></span>
          <div>
            <strong>{{ tr('boot_hash_cached', 'Cached Hash') }}</strong>
            <code>{{ state?.cached || tr('boot_hash_none', 'None') }}</code>
          </div>
        </div>
        <div class="actions">
          <MiuixButton :disabled="busy" @click="run(() => cli.refreshBootHash(), tr('boot_hash_refreshed', 'Refreshed from TEE'))">
            <MaterialIcon name="refresh" :size="18" /> {{ tr('boot_hash_refresh', 'Refresh') }}
          </MiuixButton>
          <MiuixButton :disabled="busy || !state?.cached" @click="run(() => cli.clearBootHashCache(), tr('boot_hash_cache_cleared', 'Cache cleared'))">
            <MaterialIcon name="sweep" :size="18" /> {{ tr('boot_hash_clear_cache', 'Clear Cache') }}
          </MiuixButton>
        </div>
      </section>
    </div>
    <MiuixButton class="boot-hash__save" type="primary" :disabled="busy || !state || invalid" @click="save">
      <MaterialIcon name="save" :size="20" /> {{ tr('boot_hash_save', 'Save') }}
    </MiuixButton>
  </div>
</template>

<style scoped>
.boot-hash {
  position: fixed;
  z-index: 90;
  inset: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  background: var(--m-color-surface);
  color: var(--m-color-on-surface);
}
.boot-hash__body {
  max-width: 720px;
  margin: 0 auto;
  padding: calc(var(--omk-top-inset) + 14px) calc(var(--omk-right-inset) + 12px)
    calc(var(--omk-bottom-inset) + 96px) calc(var(--omk-left-inset) + 12px);
}
.boot-hash__header { display: flex; align-items: center; gap: 14px; }
.boot-hash__header h1 { flex: 1; margin: 0; font-size: 22px; font-weight: 600; }
.boot-hash__lead { margin: 14px 6px 18px; color: var(--m-color-on-surface-variant-summary); font-size: 14px; }
h2 { margin: 18px 16px 8px; color: var(--m-color-on-surface-variant-summary); font-size: 14px; font-weight: 500; }
button.round, button.plain {
  display: inline-grid;
  flex: none;
  width: 44px;
  height: 44px;
  place-items: center;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: transparent;
  color: inherit;
  cursor: pointer;
}
button.round { background: var(--m-color-surface-container); }
button:disabled { opacity: .4; }
.box { margin-bottom: 3px; padding: 16px; border-radius: 20px; background: var(--m-color-surface-container); }
.box__row { display: flex; align-items: center; gap: 14px; }
.box__row > div { display: grid; min-width: 0; gap: 3px; }
.box__row strong { font-size: 16px; font-weight: 500; }
small { color: var(--m-color-on-surface-variant-summary); font-size: 13px; }
.badge {
  display: inline-grid;
  flex: none;
  width: 42px;
  height: 42px;
  place-items: center;
  border-radius: 50%;
  background: var(--m-color-primary-container);
  color: var(--m-color-on-primary-container);
}
code { font-family: ui-monospace, 'JetBrains Mono', monospace; font-size: 13px; overflow-wrap: anywhere; color: var(--m-color-on-surface-variant-summary); }
code.accent { color: var(--m-color-primary); }
.field {
  display: flex;
  align-items: center;
  margin-top: 12px;
  padding: 2px 4px 2px 18px;
  border: 1px solid var(--m-color-outline, var(--m-color-divider-line));
  border-radius: 9999px;
}
.field input {
  flex: 1;
  min-width: 0;
  min-height: 46px;
  border: 0;
  outline: 0;
  background: transparent;
  color: inherit;
  font-family: ui-monospace, 'JetBrains Mono', monospace;
  font-size: 14px;
}
.field:focus-within { border-color: var(--m-color-primary); }
.error { margin: 8px 6px 0; color: var(--m-color-error); font-size: 13px; }
.actions { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 8px; margin-top: 12px; }
.actions :deep(button), .boot-hash__save { display: inline-flex; align-items: center; gap: 6px; }
.boot-hash__save {
  position: fixed;
  right: calc(var(--omk-right-inset) + 16px);
  bottom: calc(var(--omk-bottom-inset) + 20px);
  box-shadow: 0 4px 16px rgb(0 0 0 / 25%);
}
</style>
