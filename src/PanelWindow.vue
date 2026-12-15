<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import ToolIsland from "./components/ToolIsland.vue";
import ZoomBar from "./components/ZoomBar.vue";
import FilePanel from "./components/FilePanel.vue";
import TopBarIsland from "./components/TopBarIsland.vue";
import { followPointer } from "./pointerHover";
import {
  PANEL_ACTION,
  PANEL_HELLO,
  PANEL_MENU_OPEN,
  PANEL_STATE,
  type FileAction,
  type FileState,
  type Panel,
  type ToolbarAction,
  type ToolbarState,
  type TopBarAction,
  type TopBarState,
  type ZoomAction,
  type ZoomState,
} from "./toolbar";

/*
 * One of the editor's panels floating in a window of its own (macOS): the
 * tools left of the editor, the zoom bar below it, or the file icon right of
 * it. It shows what the visible editor sends and sends presses back. Rust
 * places the window; this page tells it how big the panel is, and how big the
 * window must be while a menu is open, and where the panel sits in it. The
 * tools' menus open to the right, over the editor, growing the window that
 * way. The file icon's menu is drawn by the editor itself, so its window
 * never changes size.
 */
const props = defineProps<{ panel: Panel }>();

/**
 * Room around the panel inside its transparent window so its CSS box-shadow
 * (0 6px 18px) fades completely to zero alpha before the window edge instead
 * of clipping into a visible rectangle on light backgrounds.
 */
const PAD = 36;
/**
 * The top bar's drop shadow (0 6px 18px) is offset downward, so it only needs
 * 14px above the pill. Keeping its top padding tight lets it float close to
 * the macOS menu bar without macOS clamping the child window downward.
 */
const TOP_BAR_TOP_PAD = 14;
const topPad = computed(() => (props.panel === "top" ? TOP_BAR_TOP_PAD : PAD));
/**
 * Extra room past an open menu (.menu-pop, box-shadow: 0 10px 28px) so its
 * shadow never clips at the window edge. Kept tighter on top (the shadow is
 * offset +10px downward) so a menu near the top of the tool column never
 * pushes `top` negative and shifts the column.
 */
const MENU_SHADOW = { top: 36, x: 48, bottom: 56 };

const tools = shallowRef<ToolbarState | null>(null);
const zoom = shallowRef<ZoomState | null>(null);
const file = shallowRef<FileState | null>(null);
const top = shallowRef<TopBarState | null>(null);
const panelRef = ref<{ root: HTMLElement | null } | null>(null);
/**
 * Bumped when a menu opens in another window, to close this one's. Added to
 * the editor's own count, which closes menus on a press in the editor.
 */
const closeHere = ref(0);
const toolsState = computed(() => (tools.value ? { ...tools.value, closeMenus: tools.value.closeMenus + closeHere.value } : null));
const topState = computed(() => (top.value ? { ...top.value, closeMenus: top.value.closeMenus + closeHere.value } : null));
/** Whether a menu of this panel's is open, so the others hear when one opens. */
let menuWasOpen = false;
const ready = computed(() =>
  !!(props.panel === "tools" ? tools.value : props.panel === "zoom" ? zoom.value : props.panel === "file" ? file.value : top.value),
);

/**
 * The panel's own box, or for the file icon the paper it draws: its box has
 * clear room around the paper, and the gap to the editor is measured from
 * what shows, as the tools' is.
 */
function drawn(box: HTMLElement): DOMRect {
  const whole = box.getBoundingClientRect();
  if (props.panel !== "file") return whole;
  /*
   * The paper's outline spans x 4.5–36.5 and y 1.5–46.5 of FileBadge's
   * 40 × 48 viewBox, its stroke included: what shows, as the tools' border
   * does. Worked out from the box, not the drawing, which grows on hover.
   */
  const [sx, sy] = [whole.width / 40, whole.height / 48];
  return new DOMRect(whole.left + 4.5 * sx, whole.top + 1.5 * sy, 32 * sx, 45 * sy);
}

let reported = "";
function measure() {
  const box = panelRef.value?.root;
  if (!box) return;
  const menuOpen = !!box.querySelector(".menu-pop:not(.concealed)");
  if (menuOpen && !menuWasOpen) void emit(PANEL_MENU_OPEN, props.panel).catch(() => {});
  menuWasOpen = menuOpen;
  const rect = drawn(box);
  if (rect.width <= 0 || rect.height <= 0) return;
  /* The window starts at the page's top left; menus only ever reach right and down past it. */
  let left = Math.min(rect.left - PAD, 0);
  let top = Math.min(rect.top - topPad.value, 0);
  let right = rect.right + PAD;
  let bottom = rect.bottom + PAD;
  /* A menu may stick out past the window's edge for now: the window grows to it. */
  for (const menu of box.querySelectorAll<HTMLElement>(".menu-pop")) {
    const r = menu.getBoundingClientRect();
    left = Math.min(left, r.left - MENU_SHADOW.x);
    top = Math.min(top, r.top - MENU_SHADOW.top);
    right = Math.max(right, r.right + MENU_SHADOW.x);
    bottom = Math.max(bottom, r.bottom + MENU_SHADOW.bottom);
  }
  const toWindowRect = (r: DOMRect): [[number, number], [number, number]] => {
    const x = Math.floor(r.left - left);
    const y = Math.floor(r.top - top);
    return [
      [x, y],
      [Math.ceil(r.right - left) - x, Math.ceil(r.bottom - top) - y],
    ];
  };
  const hitRects: [[number, number], [number, number]][] = [toWindowRect(box.getBoundingClientRect())];
  for (const menu of box.querySelectorAll<HTMLElement>(".menu-pop:not(.concealed)")) {
    const r = menu.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) hitRects.push(toWindowRect(r));
  }
  let dragHandle: [[number, number], [number, number]] | null = null;
  if (props.panel === "top") {
    const grip = box.querySelector<HTMLElement>(".top-bar-drag");
    if (grip) {
      const gr = grip.getBoundingClientRect();
      dragHandle = [
        [Math.round(gr.left - left), Math.round(gr.top - top)],
        [Math.ceil(gr.width), Math.ceil(gr.height)],
      ];
    }
  }
  const layout = {
    panel: props.panel,
    island: [Math.ceil(rect.width), Math.ceil(rect.height)],
    content: [Math.ceil(right - left), Math.ceil(bottom - top)],
    origin: [Math.round(rect.left - left), Math.round(rect.top - top)],
    hitRects,
    dragHandle,
  };
  const key = JSON.stringify(layout);
  if (key === reported) return;
  reported = key;
  void invoke("toolbar_layout", layout).catch(() => {});
}

/* The webview's own menu (Reload, Inspect) has no place on a panel. */
function blockContextMenu(event: MouseEvent) {
  event.preventDefault();
}

function onAction(action: ToolbarAction | ZoomAction | FileAction | TopBarAction) {
  void emit(PANEL_ACTION, { panel: props.panel, action }).catch(() => {});
}

let unlisten: UnlistenFn | undefined;
let unlistenPointer: UnlistenFn | undefined;
let unlistenMenus: UnlistenFn | undefined;
let resize: ResizeObserver | undefined;
let mutations: MutationObserver | undefined;

onMounted(async () => {
  window.addEventListener("contextmenu", blockContextMenu);
  unlisten = await listen<{ panel: Panel; state: ToolbarState | ZoomState | FileState | TopBarState }>(PANEL_STATE, async ({ payload }) => {
    if (payload.panel !== props.panel) return;
    if (payload.panel === "tools") tools.value = payload.state as ToolbarState;
    else if (payload.panel === "zoom") zoom.value = payload.state as ZoomState;
    else if (payload.panel === "file") file.value = payload.state as FileState;
    else top.value = payload.state as TopBarState;
    await nextTick();
    measure();
  });
  /* Tools come and go and menus open and close: measure again after each. */
  resize = new ResizeObserver(measure);
  mutations = new MutationObserver(() => requestAnimationFrame(measure));
  mutations.observe(document.body, { childList: true, subtree: true });
  /* Hover, which WebKit doesn't track in a window without the keyboard (pointerHover.ts). */
  unlistenPointer = await followPointer();
  unlistenMenus = await listen<Panel>(PANEL_MENU_OPEN, ({ payload }) => {
    if (payload !== props.panel) closeHere.value++;
  });
  void emit(PANEL_HELLO, props.panel).catch(() => {});
});

onBeforeUnmount(() => {
  window.removeEventListener("contextmenu", blockContextMenu);
  unlisten?.();
  unlistenPointer?.();
  unlistenMenus?.();
  resize?.disconnect();
  mutations?.disconnect();
});

function onPanelMounted() {
  const box = panelRef.value?.root;
  if (box) resize?.observe(box);
  measure();
}
</script>

<template>
  <div
    class="floating-panel"
    :class="`floating-${panel}`"
    :style="{ padding: `${topPad}px ${PAD}px ${PAD}px ${PAD}px`, '--panel-pad': `${PAD}px` }"
  >
    <template v-if="ready">
      <ToolIsland v-if="panel === 'tools'" ref="panelRef" :state="toolsState!" @action="onAction" @vue:mounted="onPanelMounted" />
      <ZoomBar v-else-if="panel === 'zoom'" ref="panelRef" :state="zoom!" @action="onAction" @vue:mounted="onPanelMounted" />
      <FilePanel v-else-if="panel === 'file'" ref="panelRef" mode="icon" :state="file!" @action="onAction" @vue:mounted="onPanelMounted" />
      <TopBarIsland v-else ref="panelRef" :state="topState!" floating @action="onAction" @vue:mounted="onPanelMounted" />
    </template>
  </div>
</template>
