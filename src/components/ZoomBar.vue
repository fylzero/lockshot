<script setup lang="ts">
import { ref } from "vue";
import { modKey } from "../platform";
import type { ZoomAction, ZoomState } from "../toolbar";

/*
 * The zoom bar: in the editor, or on macOS in a window of its own below it.
 * It shows `state` and reports presses; the editor zooms.
 */
defineProps<{ state: ZoomState }>();
const emit = defineEmits<{ action: [action: ZoomAction] }>();

const root = ref<HTMLElement | null>(null);
defineExpose({ root });
</script>

<template>
  <div ref="root" class="zoom-controls">
    <button title="Zoom out" @click="emit('action', { type: 'out' })">−</button>
    <!-- Blank while a new capture opens, so it never shows a zoom it is about to leave. -->
    <span :style="{ visibility: state.opening ? 'hidden' : undefined }">{{ state.percent }}%</span>
    <button title="Zoom in" @click="emit('action', { type: 'in' })">+</button>
    <!-- Fit follows the window, above or below 1:1; 1:1 lights up only when picked or zoomed to. -->
    <button :class="{ primary: !state.opening && state.fit }" :title="`Fit (${modKey}0)`" @click="emit('action', { type: 'fit' })">Fit</button>
    <button :class="{ primary: !state.opening && state.actual }" title="Actual pixels" @click="emit('action', { type: 'actual' })">1:1</button>
    <span class="zoom-size" title="Image size in pixels, after any crop">{{ state.width }} × {{ state.height }}</span>
  </div>
</template>
