<script setup lang="ts">
import { computed, onMounted, ref, watch, nextTick } from 'vue'
import {
  MiuixArrowPreference,
  MiuixButton,
  MiuixCard,
  MiuixIcon,
  MiuixIconButton,
  MiuixProgressIndicator,
  MiuixSmallTitle,
  MiuixSwitchPreference,
  MiuixTopAppBar,
  showSnackbar,
} from 'miuix-vue'
import { BankCards, Close, Edit, Lock, Replace, Reset, Settings, Update } from 'miuix-vue/icons'
import type { Cli } from '../cli'
import MiuixBottomSheet from './StableBottomSheet.vue'
import { i18n } from '../i18n'
import { isSecurityPatchDate } from '../security_patch'
import BootHashPage from './BootHashPage.vue'
import MaterialIcon from './MaterialIcon.vue'

export type ToolEvent =
  | 'installKeybox'
  | 'syncSecurityPatch'
  | 'restoreSecurityPatch'
  | 'customSecurityPatch'
  | 'spoofPif'
  | 'clearGmsCache'
  | 'openRkpMenu'
  | 'repairRkp'
  | 'issueRkp'
  | 'openSoterLocal'

type BusyPatch = 'sync' | 'restore' | null
type SheetId = 'rkp' | 'patch' | 'rom'
type IconValue = typeof BankCards | null

interface ToolAction {
  event: ToolEvent
  icon: IconValue
  title: string
  summary: string
}

interface ToolRow {
  key: string
  icon: IconValue
  title: string
  summary: string
  event?: ToolEvent
  sheet?: SheetId
  glyph?: 'shield' | 'broom' | 'tag'
}

const props = defineProps<{
  cli: Cli
  securityPatchBusy: BusyPatch
  maintenanceBusy: 'gms' | 'rkp' | null
  rkpIssuanceBusy: boolean
  securityPatch: string | null
}>()

const emit = defineEmits<{
  installKeybox: []
  syncSecurityPatch: []
  restoreSecurityPatch: []
  applySecurityPatch: [date: string]
  spoofPif: []
  clearGmsCache: []
  openRkpMenu: []
  repairRkp: []
  issueRkp: []
  openSoterLocal: []
  'overlay-open': []
  'overlay-close': []
}>()

function runTool(event: ToolEvent): void {
  switch (event) {
    case 'installKeybox': emit('installKeybox'); break
    case 'syncSecurityPatch': emit('syncSecurityPatch'); break
    case 'restoreSecurityPatch': emit('restoreSecurityPatch'); break
    case 'spoofPif': emit('spoofPif'); break
    case 'clearGmsCache': emit('clearGmsCache'); break
    case 'openRkpMenu': emit('openRkpMenu'); break
    case 'repairRkp': emit('repairRkp'); break
    case 'issueRkp': emit('issueRkp'); break
    case 'openSoterLocal': emit('openSoterLocal'); break
  }
}

function tr(key: string, fallback: string): string {
  const value = i18n.t(key)
  return value === key ? fallback : value
}

// "Block ROM spoof": switches the ROM's own PixelProps / pihooks engines off. null while loading.
const romSpoofBlock = ref<boolean | null>(null)
const romSpoofBlockBusy = ref(false)

// "Clean Build Type": null while loading.
const cleanBuild = ref<boolean | null>(null)
const cleanBuildBusy = ref(false)

onMounted(() => {
  void loadRomSpoofBlock()
  void loadCleanBuild()
})

async function loadCleanBuild(): Promise<void> {
  try {
    cleanBuild.value = await props.cli.getCleanBuild()
  } catch (error) {
    void showSnackbar({
      message: error instanceof Error ? error.message : String(error),
      duration: 6000,
    })
  }
}

async function setCleanBuild(enabled: boolean): Promise<void> {
  if (cleanBuildBusy.value || cleanBuild.value === null) return
  cleanBuildBusy.value = true
  try {
    await props.cli.setCleanBuild(enabled)
    cleanBuild.value = enabled
    void showSnackbar({
      message: tr('tools_clean_build_saved', 'Saved. Reboot the device so every app sees the change.'),
      actionLabel: tr('settings_strongbox_mask_reboot_action', 'Reboot device'),
      duration: 'long',
    }).then(result => {
      if (result === 'action') void rebootDevice()
    })
  } catch (error) {
    void showSnackbar({
      message: error instanceof Error ? error.message : String(error),
      duration: 6000,
    })
  } finally {
    cleanBuildBusy.value = false
  }
}

// "Fix Boot Hash" is a full page opened from the ROM Tweaks sheet.
const bootHashOpen = ref(false)

async function loadRomSpoofBlock(): Promise<void> {
  try {
    romSpoofBlock.value = await props.cli.getRomSpoofBlock()
  } catch (error) {
    void showSnackbar({
      message: error instanceof Error ? error.message : String(error),
      duration: 6000,
    })
  }
}

async function rebootDevice(): Promise<void> {
  try {
    await props.cli.reboot()
  } catch (error) {
    void showSnackbar({
      message: error instanceof Error ? error.message : String(error),
      duration: 6000,
    })
  }
}

async function setRomSpoofBlock(enabled: boolean): Promise<void> {
  if (romSpoofBlockBusy.value || romSpoofBlock.value === null) return
  romSpoofBlockBusy.value = true
  try {
    await props.cli.setRomSpoofBlock(enabled)
    romSpoofBlock.value = enabled
    void showSnackbar({
      message: tr(
        'settings_rom_spoof_block_saved',
        'Applied. Reboot the device so the ROM spoof change takes full effect.',
      ),
      actionLabel: tr('settings_strongbox_mask_reboot_action', 'Reboot device'),
      duration: 'long',
    }).then(result => {
      if (result === 'action') void rebootDevice()
    })
  } catch (error) {
    void showSnackbar({
      message: error instanceof Error ? error.message : String(error),
      duration: 6000,
    })
  } finally {
    romSpoofBlockBusy.value = false
  }
}

const activeSheet = ref<SheetId | null>(null)
const sheetOpen = computed({
  get: () => activeSheet.value !== null,
  set: (open: boolean) => { if (!open) activeSheet.value = null },
})
// Keep the last sheet's content while the close animation plays.
const shownSheet = ref<SheetId>('rkp')

watch(activeSheet, sheet => {
  if (sheet !== null) shownSheet.value = sheet
})

// The sheet and the Boot Hash page share one history entry, so switching between them
// must not close and reopen it.
watch(() => activeSheet.value !== null || bootHashOpen.value, open => {
  if (open) emit('overlay-open')
  else emit('overlay-close')
})

function openBootHash(): void {
  bootHashOpen.value = true
  activeSheet.value = null
}

function closeBootHash(): void {
  bootHashOpen.value = false
  activeSheet.value = 'rom'
}

defineExpose({
  dismissOverlay: () => {
    if (!bootHashOpen.value) {
      activeSheet.value = null
      return
    }
    // System back from the page returns to the sheet, which needs a history entry again.
    closeBootHash()
    void nextTick(() => emit('overlay-open'))
  },
})

const sheets: Record<SheetId, { title: string, actions: ToolAction[] }> = {
  rkp: {
    title: tr('tools_rkp', 'RKP Menu'),
    actions: [
      {
        event: 'openRkpMenu',
        icon: Settings,
        title: tr('tools_rkp_open', 'RKP Matching'),
        summary: tr('tools_rkp_open_desc', 'Open the RKP manufacturer auto-match menu.'),
      },
      {
        event: 'repairRkp',
        icon: Reset,
        title: tr('tools_repair_rkp', 'Fix Widevine'),
        summary: tr('tools_repair_rkp_desc', 'Run the vendor provisioning tool after confirming the persistent-write risk.'),
      },
      {
        event: 'issueRkp',
        icon: BankCards,
        title: tr('tools_issue_rkp', 'Create your own RKP keybox'),
        summary: tr('tools_issue_rkp_desc', 'Use this device\'s RKP service to request a certificate for a locally generated key.'),
      },
    ],
  },
  rom: {
    title: tr('tools_rom_tweaks', 'ROM Tweaks'),
    actions: [],
  },
  patch: {
    title: tr('tools_security_patch', 'Security patch settings'),
    actions: [
      {
        event: 'syncSecurityPatch',
        icon: Update,
        title: tr('menu_sync_security_patch', 'Sync security patch'),
        summary: tr('tools_sync_patch_desc', 'Apply the latest Google security patch date. A reboot is required.'),
      },
      {
        event: 'restoreSecurityPatch',
        icon: Reset,
        title: tr('menu_restore_default_security_patch', 'Restore default security patch'),
        summary: tr('tools_restore_patch_desc', 'Restore the device default security patch date. A reboot is required.'),
      },
      {
        event: 'customSecurityPatch',
        icon: Edit,
        title: tr('tools_custom_patch', 'Custom security patch'),
        summary: tr('tools_custom_patch_desc', 'Enter a date such as 2026-05-01. A reboot is required.'),
      },
    ],
  },
}

const groups = computed<{ title: string, rows: ToolRow[] }[]>(() => [
  {
    title: tr('tools_keybox_attestation', 'Keybox & attestation'),
    rows: [
      {
        key: 'keybox',
        event: 'installKeybox',
        icon: Replace,
        title: tr('menu_replace_keybox', 'Change Keybox'),
        summary: tr('tools_keybox_desc', 'Choose a Keybox.xml file and install it for Piety Module.'),
      },
      {
        key: 'rkp',
        sheet: 'rkp',
        icon: Lock,
        title: tr('tools_rkp', 'RKP Menu'),
        summary: tr('tools_rkp_desc', 'Fix Widevine or create your own RKP keybox.'),
      },
      {
        key: 'soter',
        event: 'openSoterLocal',
        icon: BankCards,
        title: tr('soter_local_title', 'Local SOTER identities'),
        summary: tr('soter_local_tool_desc', 'Create random local identities and set app CPU-ID overrides.'),
      },
    ],
  },
  {
    title: tr('tools_play_integrity', 'Play Integrity'),
    rows: [
      {
        key: 'rom-spoof',
        sheet: 'rom',
        glyph: 'shield',
        icon: null,
        title: tr('tools_rom_tweaks', 'ROM Tweaks'),
        summary: tr('tools_rom_tweaks_desc', 'Danger Zone, Be Careful'),
      },
      {
        key: 'gms',
        event: 'clearGmsCache',
        glyph: 'broom',
        icon: null,
        title: tr('tools_clear_gms_cache', 'Clear GMS cache'),
        summary: tr('tools_clear_gms_cache_desc', 'Clear Play services and Play Store caches, keep app data, then stop the specified processes.'),
      },
      {
        key: 'pif',
        event: 'spoofPif',
        icon: null,
        title: tr('menu_spoof_pif_fingerprint', 'Spoof PIF fingerprint'),
        summary: tr('tools_pif_desc', 'Fetch and apply a Pixel fingerprint for Play Integrity.'),
      },
      {
        key: 'patch',
        sheet: 'patch',
        icon: Update,
        title: tr('tools_security_patch', 'Security patch settings'),
        summary: props.securityPatch
          ?? tr('tools_security_patch_desc', 'Sync or restore the reported security patch date.'),
      },
    ],
  },
])

function isBusy(event: ToolEvent): boolean {
  if (event === 'clearGmsCache' || event === 'repairRkp') return props.maintenanceBusy !== null
  if (event === 'issueRkp') return props.rkpIssuanceBusy
  if (event === 'syncSecurityPatch' || event === 'restoreSecurityPatch') {
    return props.securityPatchBusy !== null
  }
  return false
}

function isActiveBusy(event: ToolEvent): boolean {
  return (event === 'syncSecurityPatch' && props.securityPatchBusy === 'sync')
    || (event === 'restoreSecurityPatch' && props.securityPatchBusy === 'restore')
    || (event === 'clearGmsCache' && props.maintenanceBusy === 'gms')
    || (event === 'repairRkp' && props.maintenanceBusy === 'rkp')
    || (event === 'issueRkp' && props.rkpIssuanceBusy)
}

function rowActiveBusy(row: ToolRow): boolean {
  if (row.event) return isActiveBusy(row.event)
  return row.sheet ? sheets[row.sheet].actions.some(action => isActiveBusy(action.event)) : false
}

function rowDisabled(row: ToolRow): boolean {
  if (row.event) return isBusy(row.event)
  if (!row.sheet) return false
  const actions = sheets[row.sheet].actions
  return actions.length > 0 && actions.every(action => isBusy(action.event))
}

function onRow(row: ToolRow): void {
  if (row.sheet) activeSheet.value = row.sheet
  else if (row.event) runTool(row.event)
}

const customPatchOpen = ref(false)
const customPatchDate = ref('')
const customPatchValid = computed(() => isSecurityPatchDate(customPatchDate.value.trim()))
// Inline validation instead of an unreachable submit failure: the Apply button is
// disabled while the field is empty or malformed, so explain why as soon as the
// user has typed something.
const customPatchInvalid = computed(() => customPatchDate.value.trim() !== '' && !customPatchValid.value)

function applyCustomPatch(): void {
  if (!customPatchValid.value) return
  const date = customPatchDate.value.trim()
  customPatchOpen.value = false
  activeSheet.value = null
  emit('applySecurityPatch', date)
}

function onSheetAction(action: ToolAction): void {
  if (action.event === 'customSecurityPatch') {
    customPatchOpen.value = !customPatchOpen.value
    return
  }
  activeSheet.value = null
  runTool(action.event)
}
</script>

<template>
  <section class="app-page tools-page" aria-labelledby="tools-title">
    <MiuixTopAppBar :title="tr('tools_title', 'Tools')" />
    <h1 id="tools-title" class="page-large-title">{{ tr('tools_title', 'Tools') }}</h1>

    <section v-for="group in groups" :key="group.title" class="preference-section">
      <MiuixSmallTitle :text="group.title" />
      <MiuixCard class="preference-card" press-feedback="none">
        <MiuixArrowPreference
          v-for="row in group.rows"
          :key="row.key"
          :title="row.title"
          :summary="row.summary"
          :disabled="rowDisabled(row)"
          :hold-down="rowActiveBusy(row)"
          @click="onRow(row)"
        >
          <template #start>
            <span class="preference-icon">
              <MiuixProgressIndicator
                v-if="rowActiveBusy(row)"
                type="circular"
                :size="22"
                :stroke-width="2.5"
              />
              <MiuixIcon v-else-if="row.icon" :icon="row.icon" :size="23" />
              <MaterialIcon v-else-if="row.glyph === 'broom' || row.glyph === 'tag'" :name="row.glyph" />
              <svg v-else-if="row.glyph === 'shield'" width="23" height="23" viewBox="0 0 24 24" fill="none"
                stroke="currentColor" stroke-width="1.8" stroke-linecap="round"
                stroke-linejoin="round" aria-hidden="true">
                <path d="M12 3l7 2.8v5.7c0 4.2-2.9 7.6-7 9-4.1-1.4-7-4.8-7-9V5.8L12 3z" />
                <path d="M4 4l16 16" />
              </svg>
              <svg v-else width="23" height="23" viewBox="0 0 24 24" fill="none"
                stroke="currentColor" stroke-width="1.8" stroke-linecap="round"
                stroke-linejoin="round" aria-hidden="true">
                <path d="M3 11.5a9 9 0 0 1 18 0v2M3 15c-.1 1.5-.4 2.8-.9 4M5.5 17c.5-1.6.5-3.3.5-5.5a6 6 0 0 1 12 0c0 3.3-.5 6-1.7 8.5M6.5 20c1.7-2.5 2.5-5.4 2.5-8.5a3 3 0 0 1 6 0c0 3.8-.7 7-2.2 10M9.7 21.5c1.5-3 2.3-6.3 2.3-10M20.5 17c-.2 1-.5 2-1 3" />
              </svg>
            </span>
          </template>
        </MiuixArrowPreference>
      </MiuixCard>
    </section>

    <MiuixBottomSheet v-model="sheetOpen" :title="sheets[shownSheet].title">
      <template #start-action>
        <MiuixIconButton
          :aria-label="tr('functional_button_cancel', 'Cancel')"
          @click="activeSheet = null"
        >
          <MiuixIcon :icon="Close" :size="22" />
        </MiuixIconButton>
      </template>
      <div class="tool-sheet">
        <MiuixCard v-if="shownSheet === 'rom'" class="preference-card" press-feedback="none">
          <MiuixArrowPreference
            :title="tr('tools_fix_boot_hash', 'Fix Boot Hash')"
            :summary="tr('tools_fix_boot_hash_desc', 'Fix or spoof ro.boot.vbmeta.digest')"
            @click="openBootHash"
          >
            <template #start>
              <span class="preference-icon"><MaterialIcon name="tag" /></span>
            </template>
          </MiuixArrowPreference>
          <MiuixSwitchPreference
            :model-value="romSpoofBlock ?? false"
            :disabled="romSpoofBlock === null || romSpoofBlockBusy"
            :title="tr('settings_rom_spoof_block', 'Block ROM spoof')"
            :summary="tr('settings_rom_spoof_block_desc', 'Disable PixelProps / pihooks')"
            @update:model-value="setRomSpoofBlock"
          />
          <MiuixSwitchPreference
            :model-value="cleanBuild ?? false"
            :disabled="cleanBuild === null || cleanBuildBusy"
            :title="tr('tools_clean_build', 'Clean Build Type')"
            :summary="tr('tools_clean_build_desc', 'Strip userdebug/eng traces from build.flavor and build.fingerprint')"
            @update:model-value="setCleanBuild"
          />
        </MiuixCard>
        <MiuixCard v-else class="preference-card" press-feedback="none">
          <MiuixArrowPreference
            v-for="action in sheets[shownSheet].actions"
            :key="action.event"
            :title="action.title"
            :summary="action.summary"
            :disabled="isBusy(action.event)"
            :hold-down="isActiveBusy(action.event)"
            @click="onSheetAction(action)"
          >
            <template #start>
              <span class="preference-icon">
                <MiuixProgressIndicator
                  v-if="isActiveBusy(action.event)"
                  type="circular"
                  :size="22"
                  :stroke-width="2.5"
                />
                <MiuixIcon v-else-if="action.icon" :icon="action.icon" :size="23" />
              </span>
            </template>
          </MiuixArrowPreference>
        </MiuixCard>
        <div v-if="shownSheet === 'patch' && customPatchOpen" class="custom-patch">
          <label class="custom-patch__field">
            <span>{{ tr('tools_custom_patch_label', 'Patch date') }}</span>
            <input
              v-model="customPatchDate"
              type="text"
              inputmode="numeric"
              maxlength="10"
              spellcheck="false"
              autocomplete="off"
              :placeholder="tr('tools_custom_patch_placeholder', '2026-05-01')"
            >
          </label>
          <p v-if="customPatchInvalid" class="custom-patch__error" role="alert">{{ tr('tools_custom_patch_invalid', 'Enter a valid date (YYYY-MM-DD).') }}</p>
          <MiuixButton type="primary" :disabled="!customPatchValid || securityPatchBusy !== null" @click="applyCustomPatch">
            {{ tr('tools_custom_patch_apply', 'Apply') }}
          </MiuixButton>
        </div>
      </div>
    </MiuixBottomSheet>

    <Teleport to="body">
      <BootHashPage v-if="bootHashOpen" :cli="cli" @close="closeBootHash" />
    </Teleport>
  </section>
</template>
<style scoped>
.custom-patch { display: grid; gap: 10px; padding: 12px 16px 4px; }
.custom-patch__field { display: grid; gap: 6px; color: var(--m-color-on-surface-variant-summary); font-size: 13px; }
.custom-patch__field input {
  box-sizing: border-box;
  width: 100%;
  min-height: 48px;
  padding: 12px 14px;
  border: 1px solid var(--m-color-outline);
  border-radius: 14px;
  background: var(--m-color-surface-container);
  color: var(--m-color-on-surface);
  font: inherit;
  font-size: 16px;
  font-variant-numeric: tabular-nums;
  letter-spacing: .02em;
}
.custom-patch__field input:focus-visible { outline: 2px solid var(--m-color-primary); outline-offset: -2px; }
.custom-patch__error { margin: 0; color: var(--m-color-error); font-size: 13px; }
</style>
