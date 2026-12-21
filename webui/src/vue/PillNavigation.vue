<script setup lang="ts">
// Floating pill navigation, ported from Specter (.nav-bar / .nav-tab, GPL-3.0): only the active
// tab shows its label, and one indicator slides and stretches between tabs.
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import MaterialIcon from './MaterialIcon.vue'
import type { IconName } from './icons'

const props = defineProps<{ modelValue: number, items: { label: string, icon: IconName }[] }>()
const emit = defineEmits<{ 'update:modelValue': [index: number] }>()

const bar = ref<HTMLElement | null>(null)
const indicator = ref({ left: 0, width: 0 })
const animated = ref(false)
let observer: ResizeObserver | null = null

// offsetLeft / offsetWidth ignore transforms, so the UI scale setting does not skew them.
function measure(): void {
  const tab = bar.value?.querySelectorAll<HTMLElement>('.pill-nav__tab')[props.modelValue]
  if (tab) indicator.value = { left: tab.offsetLeft, width: tab.offsetWidth }
}

watch(() => [props.modelValue, props.items.map(item => item.label).join()], () => {
  animated.value = true
  void nextTick(measure)
})
onMounted(() => {
  void nextTick(measure)
  if (typeof ResizeObserver !== 'undefined' && bar.value) {
    observer = new ResizeObserver(measure)
    observer.observe(bar.value)
    bar.value.querySelectorAll('.pill-nav__tab').forEach(tab => observer?.observe(tab))
  }
  void document.fonts?.ready.then(measure)
})
onBeforeUnmount(() => observer?.disconnect())
</script>

<template>
  <nav ref="bar" class="pill-nav" aria-label="Main navigation">
    <span
      class="pill-nav__indicator"
      :class="{ 'pill-nav__indicator--animated': animated }"
      :style="{ left: `${indicator.left}px`, width: `${indicator.width}px` }"
      aria-hidden="true"
    />
    <button
      v-for="(item, index) in items"
      :key="item.icon"
      type="button"
      class="pill-nav__tab"
      :class="{ 'pill-nav__tab--active': index === modelValue }"
      :aria-current="index === modelValue ? 'page' : undefined"
      :aria-label="item.label"
      @click="emit('update:modelValue', index)"
    >
      <MaterialIcon :name="item.icon" :size="24" />
      <span class="pill-nav__label">{{ item.label }}</span>
    </button>
  </nav>
</template>

<style scoped>
.pill-nav {
  position: relative;
  display: flex;
  align-items: center;
  gap: 6px;
  max-width: calc(100vw - 16px);
  padding: 6px;
  border-radius: 9999px;
  background: var(--m-color-surface-container);
  box-shadow: 0 4px 20px rgb(0 0 0 / 15%);
  pointer-events: auto;
  transform: scale(var(--omk-ui-scale, 1));
  transform-origin: center bottom;
}
.pill-nav__indicator {
  position: absolute;
  top: 6px;
  bottom: 6px;
  border-radius: 9999px;
  background: var(--m-color-primary-container);
}
.pill-nav__indicator--animated {
  transition: left .35s cubic-bezier(.34, 1.56, .64, 1), width .35s cubic-bezier(.34, 1.56, .64, 1);
}
.pill-nav__tab {
  position: relative;
  display: flex;
  min-width: 0;
  align-items: center;
  padding: 12px 18px;
  border: 0;
  border-radius: 9999px;
  background: transparent;
  color: var(--m-color-on-surface-variant-summary);
  cursor: pointer;
  user-select: none;
  white-space: nowrap;
}
.pill-nav__tab--active { gap: 10px; padding-right: 24px; color: var(--m-color-on-primary-container); }
.pill-nav__tab svg { flex: none; }
.pill-nav__label {
  overflow: hidden;
  max-width: 0;
  opacity: 0;
  font-size: 15px;
  font-weight: 500;
  text-overflow: ellipsis;
  transition: opacity .2s ease .08s;
}
.pill-nav__tab--active .pill-nav__label { max-width: 140px; opacity: 1; }
@media (max-width: 340px) {
  .pill-nav__tab { padding-inline: 12px; }
}
</style>
