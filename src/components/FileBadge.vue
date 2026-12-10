<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, errorMessage } from "../api";
import { showToast } from "../store";
import { FORMAT_INFO } from "../formats";
import { isMac } from "../platform";
import type { FileState } from "../toolbar";

/*
 * The draggable file icon in the corner of the editor's preview: drag it out
 * to drop the image as a real file (like Skitch's drag handle), named as its
 * tab and in the format picked in its menu. A click, a press that never
 * becomes a drag, opens that menu.
 */
const props = defineProps<{ state: FileState }>();
const emit = defineEmits<{
  click: [];
  /** Ask the editor to write the image for drag press `id`; the drag waits for it at the drop. */
  write: [id: string];
}>();

const s = computed(() => props.state);
const info = computed(() => FORMAT_INFO[s.value.format]);

const DRAG_THRESHOLD = 3;
/**
 * The press under way. The drag is armed the moment the icon is pressed;
 * waiting for the file before the drag could begin lost quick flicks.
 */
type Press = { x: number; y: number; moved: boolean; ready: boolean };
let press: Press | null = null;
let files = 0;
const dragging = ref(false);

/*
 * The file is written ahead of time, once the image has sat unchanged for a
 * moment or the pointer comes over the icon, so it is complete even when a
 * quick flick drops it a fraction of a second after the grab. A big capture
 * takes a second or two to write.
 */
let prepared: { key: string; id: string } | null = null;
const preparedKey = () => `${s.value.revision}|${s.value.format}|${s.value.name}`;

/* The editor renders and writes it (the icon may be in a window of its own); a failure shows there. */
function writeFile(): string {
  const id = `${Date.now()}-${++files}-${Math.random().toString(36).slice(2, 8)}`;
  prepared = { key: preparedKey(), id };
  emit("write", id);
  return id;
}

function prepare() {
  if (!s.value.ready || !s.value.active || s.value.typing || prepared?.key === preparedKey()) return;
  writeFile();
}

let idle: ReturnType<typeof setTimeout> | undefined;
watch(
  () => [s.value.revision, s.value.format, s.value.name, s.value.ready, s.value.active, s.value.typing],
  () => {
    clearTimeout(idle);
    idle = setTimeout(prepare, 800);
  },
  { immediate: true },
);
onBeforeUnmount(() => clearTimeout(idle));

async function onBadgeDown(event: PointerEvent) {
  if (event.button !== 0 || !s.value.ready || press || dragging.value) return;
  event.preventDefault();
  const current: Press = { x: event.clientX, y: event.clientY, moved: false, ready: false };
  press = current;
  window.addEventListener("pointermove", onBadgeMove);
  window.addEventListener("pointerup", onBadgeUp);
  window.addEventListener("blur", endPress);
  /* Use the file written ahead if it is still current, else write it now. */
  const id = prepared?.key === preparedKey() ? prepared.id : writeFile();
  try {
    const status = await api.armDrag({ id, format: s.value.format, name: s.value.name });
    /* macOS: the button came up before the mouse moved far enough to drag. */
    if (status === "released") emit("click");
    if (status !== "ready") return endPress();
    /* Windows and Linux: start once the mouse moves, or now if it already has. */
    current.ready = true;
    if (current.moved && press === current) void startDrag();
  } catch (err) {
    endPress();
    showToast(errorMessage(err), "error");
  }
}

/*
 * Windows and Linux: a press that ends where it began is a click. macOS
 * reports that through armDrag instead, as only AppKit knows whether the
 * press became a drag; a drag hands the page its missed mouse-up late.
 */
function onBadgeUp() {
  if (!isMac && press && !press.moved) emit("click");
  endPress();
}

function endPress() {
  press = null;
  window.removeEventListener("pointermove", onBadgeMove);
  window.removeEventListener("pointerup", onBadgeUp);
  window.removeEventListener("blur", endPress);
}

function onBadgeMove(event: PointerEvent) {
  if (!press) return;
  if (!(event.buttons & 1)) return endPress();
  if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < DRAG_THRESHOLD) return;
  press.moved = true;
  if (press.ready) void startDrag();
}

async function startDrag() {
  endPress();
  dragging.value = true;
  try {
    await api.startDrag();
  } catch (err) {
    showToast(errorMessage(err), "error");
  } finally {
    dragging.value = false;
  }
}

/*
 * macOS lets a press reach a background window only where Rust is told to,
 * so it knows where the icon is: as the window goes to the background, and
 * whenever the icon moves or shows while it is there.
 */
const badge = ref<HTMLElement | null>(null);
let reported = "";
/* A floating panel's window takes every first click anyway, so only the editor reports. */
const inPanel = document.documentElement.classList.contains("panel-page");
function reportHandle() {
  if (inPanel) return;
  const el = badge.value;
  let rect: [number, number, number, number] | null = null;
  if (el && s.value.ready && s.value.active && !s.value.typing) {
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) rect = [r.left, r.top, r.width, r.height];
  }
  const key = JSON.stringify(rect);
  if (key === reported) return;
  reported = key;
  api.setDragHandle(rect).catch(() => {});
}
let observer: ResizeObserver | undefined;
onMounted(() => {
  window.addEventListener("blur", reportHandle);
  window.addEventListener("resize", reportHandle);
  observer = new ResizeObserver(reportHandle);
  if (badge.value?.offsetParent) observer.observe(badge.value.offsetParent);
  reportHandle();
});
watch(() => [s.value.ready, s.value.active, s.value.typing], reportHandle, { flush: "post" });
onBeforeUnmount(() => {
  window.removeEventListener("blur", reportHandle);
  window.removeEventListener("resize", reportHandle);
  observer?.disconnect();
  if (reported !== "null") void api.setDragHandle(null).catch(() => {});
});

const badgeTitle = computed(() =>
  s.value.ready
    ? `Click to save, copy or change the format. Drag to drop ${s.value.name}.${s.value.format} anywhere: the Desktop, a folder, a browser, a chat…`
    : info.value.note,
);
</script>

<template>
  <div
    ref="badge"
    class="file-badge"
    :class="{ draggable: state.ready, dragging }"
    :title="badgeTitle"
    role="button"
    :aria-label="`${state.name}.${state.format}: click for file options, or drag out`"
    @pointerenter="prepare"
    @pointerdown="onBadgeDown"
    @dragstart.prevent
  >
    <!-- A paper page with a folded corner, a picture in the format's color and its name on a colored band. -->
    <svg viewBox="0 0 40 48" aria-hidden="true">
      <path class="page" d="M8 2h18l10 10v31a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3V5a3 3 0 0 1 3-3z" />
      <path class="fold" d="M26 2v7a3 3 0 0 0 3 3h7z" />
      <path d="M10 30l6.5-7.5 4.5 5 3-3.5 6 6z" :fill="info.color" fill-opacity="0.45" />
      <circle cx="25.5" cy="18" r="2.6" :fill="info.color" fill-opacity="0.7" />
      <path d="M5 34h31v9a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3z" :fill="info.color" />
      <text x="20.5" y="42.7" text-anchor="middle" :font-size="info.label.length > 3 ? 7.4 : 8.6">{{ info.label }}</text>
    </svg>
  </div>
</template>
