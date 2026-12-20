<script setup lang="ts">
import { MiuixIcon, MiuixIconButton } from 'miuix-vue'
import { Close } from 'miuix-vue/icons'
import MiuixBottomSheet from './StableBottomSheet.vue'
import RkpView from './RkpView.vue'
import { i18n } from '../i18n'

defineProps<{ modelValue: boolean }>()
const emit = defineEmits<{ 'update:modelValue': [open: boolean] }>()

function tr(key: string, fallback: string): string {
  const value = i18n.t(key)
  return value === key ? fallback : value
}

function requestClose(): boolean {
  emit('update:modelValue', false)
  return true
}

defineExpose({ requestClose })
</script>

<template>
  <MiuixBottomSheet
    :model-value="modelValue"
    :title="tr('rkp_menu_title', 'RKP Matching')"
    @update:model-value="value => { if (!value) requestClose() }"
  >
    <template #start-action>
      <MiuixIconButton :aria-label="tr('functional_button_cancel', 'Cancel')" @click="requestClose()">
        <MiuixIcon :icon="Close" :size="22" />
      </MiuixIconButton>
    </template>
    <RkpView :active="modelValue" />
  </MiuixBottomSheet>
</template>
