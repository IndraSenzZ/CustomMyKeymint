<script setup lang="ts">
import { ref, watch } from 'vue'

const props = defineProps<{ active: boolean }>()

// The RKP manufacturer auto-match page is its own self-contained page (public/rkp/index.html).
// It is loaded the first time the RKP Menu opens. Same origin as this page: the page publishes its
// KernelSU exec callbacks on this window (see ksuExec in public/rkp/index.html).
const loaded = ref(false)
watch(
  () => props.active,
  (active) => {
    if (active) loaded.value = true
  },
  { immediate: true },
)
</script>

<template>
  <section class="rkp-view">
    <iframe
      v-if="loaded"
      class="rkp-frame"
      src="./rkp/index.html"
      title="RKP Manufacturer Auto-Match"
    />
  </section>
</template>

<style scoped>
.rkp-view {
  width: 100%;
  height: calc(100vh - var(--omk-top-inset, 0px) - 120px);
  height: calc(100dvh - var(--omk-top-inset, 0px) - 120px);
}
.rkp-frame {
  display: block;
  width: 100%;
  height: 100%;
  border: 0;
  background: transparent;
}
</style>
