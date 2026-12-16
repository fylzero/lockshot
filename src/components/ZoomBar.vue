<script setup lang="ts">
import { computed, ref } from "vue";
import { useBarWindowDrag } from "../composables/useBarWindowDrag";
import { modKey } from "../platform";
import { sliderToZoom, zoomToSlider, type ZoomAction, type ZoomState } from "../toolbar";

/*
 * The zoom bar: in the editor, or on macOS in a window of its own below it.
 * It shows `state` and reports presses; the editor zooms.
 */
const props = defineProps<{ state: ZoomState }>();
const emit = defineEmits<{ action: [action: ZoomAction] }>();

const root = ref<HTMLElement | null>(null);
defineExpose({ root });

const SLIDER_STEPS = 1000;
const UNIT_T = zoomToSlider(1);
const UNIT_STEP = Math.round(UNIT_T * SLIDER_STEPS);
/** Subtle magnetic detent around 100% (~3px on each side of the tick); hold Shift or use arrow keys to bypass. */
const SNAP_STEPS = 24;

/** Local slider position while pointer-dragging so async floating-panel updates never jitter the thumb. */
const dragStep = ref<number | null>(null);
let pointerActive = false;
let shiftHeld = false;

const sliderStep = computed(() => {
  if (dragStep.value !== null) return dragStep.value;
  return Math.round(zoomToSlider(props.state.zoom) * SLIDER_STEPS);
});

const sliderT = computed(() => sliderStep.value / SLIDER_STEPS);

const displayPercent = computed(() => {
  if (dragStep.value === null) return props.state.percent;
  if (dragStep.value === UNIT_STEP) return 100;
  return Math.round(sliderToZoom(dragStep.value / SLIDER_STEPS) * 100);
});

function onSliderPointerDown(event: PointerEvent) {
  pointerActive = true;
  shiftHeld = event.shiftKey;
}

function onSliderPointerMove(event: PointerEvent) {
  if (pointerActive) shiftHeld = event.shiftKey;
}

function endDrag() {
  pointerActive = false;
  dragStep.value = null;
}

function onSliderInput(event: Event) {
  let raw = Number((event.target as HTMLInputElement).value);
  let nextZoom: number;
  if (pointerActive && !shiftHeld && Math.abs(raw - UNIT_STEP) <= SNAP_STEPS) {
    raw = UNIT_STEP;
    nextZoom = 1;
  } else {
    nextZoom = raw === UNIT_STEP ? 1 : sliderToZoom(raw / SLIDER_STEPS);
  }
  if (pointerActive) dragStep.value = raw;
  emit("action", { type: "set", zoom: nextZoom });
}

function onWheel(event: WheelEvent) {
  event.preventDefault();
  event.stopPropagation();
  if (event.deltaY === 0) return;
  const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 120 : 1;
  const dy = Math.max(-100, Math.min(100, event.deltaY * unit));
  emit("action", { type: "wheel", dy });
}

/* ---- Dragging the editor window from anywhere on the zoom bar ---- */

const { onBarClickCapture, onBarMouseDown, onBarMouseUp } = useBarWindowDrag({
  ignoreSelector: "input, .zoom-slider-wrap",
  isImmediateTarget(target) {
    return (
      target.classList.contains("zoom-controls") ||
      target.classList.contains("zoom-percent") ||
      target.classList.contains("zoom-size")
    );
  },
  onToggleMaximize() {
    emit("action", { type: "toggleMaximize" });
  },
});
</script>

<template>
  <div
    ref="root"
    class="zoom-controls"
    @click.capture="onBarClickCapture"
    @mousedown="onBarMouseDown"
    @mouseup="onBarMouseUp"
  >
    <button title="Zoom out" @click="emit('action', { type: 'out' })">−</button>
    <div
      class="zoom-slider-wrap"
      :style="{
        '--unit-t': String(UNIT_T),
        '--fill-t': String(sliderT),
        visibility: state.opening ? 'hidden' : undefined,
      }"
      @wheel="onWheel"
    >
      <span class="zoom-slider-tick" :class="{ active: !state.opening && displayPercent === 100 }" aria-hidden="true" />
      <input
        class="zoom-slider"
        type="range"
        min="0"
        :max="SLIDER_STEPS"
        step="1"
        aria-label="Zoom"
        :title="`Zoom (${displayPercent}%) — double-click for 100%`"
        :value="sliderStep"
        @pointerdown="onSliderPointerDown"
        @pointermove="onSliderPointerMove"
        @pointerup="endDrag"
        @pointercancel="endDrag"
        @change="endDrag"
        @input="onSliderInput"
        @dblclick="emit('action', { type: 'actual' })"
      />
    </div>
    <button title="Zoom in" @click="emit('action', { type: 'in' })">+</button>
    <!-- Blank while a new capture opens, so it never shows a zoom it is about to leave. -->
    <span class="zoom-percent" :style="{ visibility: state.opening ? 'hidden' : undefined }" @wheel="onWheel">{{ displayPercent }}%</span>
    <!-- Fit follows the window, above or below 1:1; 1:1 lights up only when picked or zoomed to. -->
    <button :class="{ primary: !state.opening && state.fit }" :title="`Fit (${modKey}0)`" @click="emit('action', { type: 'fit' })">Fit</button>
    <button :class="{ primary: !state.opening && state.actual }" title="Actual pixels" @click="emit('action', { type: 'actual' })">1:1</button>
    <span class="zoom-size" title="Image size in pixels, after any crop">{{ state.width }} × {{ state.height }}</span>
  </div>
</template>
