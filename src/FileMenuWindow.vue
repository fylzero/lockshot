<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import FilePanel from "./components/FilePanel.vue";
import { clearPointerHover, followPointer } from "./pointerHover";
import { PANEL_ACTION, PANEL_HELLO, PANEL_STATE, type FileAction, type FileState, type Panel } from "./toolbar";

/*
 * The floating file icon's menu, in a window of its own just left of the icon
 * (macOS). The editor says when it's open; Rust puts the window so the menu
 * sits beside the icon, as far from it as the tools' menus are from theirs.
 *
 * The window is sized for the menu and its Format submenu together, laid out
 * up front, so it never changes size while it shows. A press on its clear
 * part, outside the menus, counts as a press outside the menu: it closes.
 */

/** Room past the menus for their shadow (0 10px 28px), as in PanelWindow.vue. */
const MENU_SHADOW = { top: 36, x: 48, bottom: 56 };

/**
 * The space the tools' menus leave beside the tool column: they open 0.6rem
 * past their button, which sits inside the column's 0.25rem padding and 1px
 * border (styles.css). The same space goes between this menu and the paper.
 */
function besideGap() {
  const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
  return (0.6 - 0.25) * rem - 1;
}

const state = shallowRef<FileState | null>(null);
/** Where the menu's anchor sits in the window, so every menu fits in it from its top left. */
const at = ref({ left: MENU_SHADOW.x, top: MENU_SHADOW.top });
const page = ref<HTMLElement | null>(null);

let reported = "";
function report(layout: { size: [number, number]; anchor: [number, number] } | null) {
  const key = JSON.stringify(layout);
  if (key === reported) return;
  reported = key;
  void invoke("file_menu_layout", { layout }).catch(() => {});
}

/** Fit the menus into the window's top left, then tell Rust the window's size and where the menu's right middle is. */
async function measure(tries = 3) {
  if (!state.value?.menuOpen) return report(null);
  await nextTick();
  const menus = [...(page.value?.querySelectorAll<HTMLElement>(".menu-pop") ?? [])];
  const main = page.value?.querySelector<HTMLElement>(".file-pop");
  if (!main) return;
  const rects = menus.map((m) => m.getBoundingClientRect());
  const left = Math.min(...rects.map((r) => r.left)) - MENU_SHADOW.x;
  const top = Math.min(...rects.map((r) => r.top)) - MENU_SHADOW.top;
  const right = Math.max(...rects.map((r) => r.right)) + MENU_SHADOW.x;
  const bottom = Math.max(...rects.map((r) => r.bottom)) + MENU_SHADOW.bottom;
  if ((Math.abs(left) > 0.5 || Math.abs(top) > 0.5) && tries > 0) {
    /* Hidden still: move everything in, then measure again. */
    at.value = { left: Math.round(at.value.left - left), top: Math.round(at.value.top - top) };
    return measure(tries - 1);
  }
  const box = main.getBoundingClientRect();
  report({
    size: [Math.ceil(right - left), Math.ceil(bottom - top)],
    /* The point that touches the paper's outline: the menu's right middle, plus the gap. */
    anchor: [box.right - left + besideGap(), box.top + box.height / 2 - top],
  });
}

watch(state, (next) => {
  if (!next?.menuOpen) {
    /* Opened again later, it starts with nothing under the pointer. */
    clearPointerHover();
  }
  void measure();
});

function onAction(action: FileAction) {
  void emit(PANEL_ACTION, { panel: "file" satisfies Panel, action }).catch(() => {});
}

function onPress(event: PointerEvent) {
  if (!(event.target as HTMLElement | null)?.closest(".menu-pop:not(.concealed)")) onAction({ type: "closeMenu" });
}

/* The webview's own menu (Reload, Inspect) has no place here. */
function blockContextMenu(event: MouseEvent) {
  event.preventDefault();
}

let unlisten: UnlistenFn | undefined;
let unlistenPointer: UnlistenFn | undefined;
onMounted(async () => {
  window.addEventListener("contextmenu", blockContextMenu);
  unlisten = await listen<{ panel: Panel; state: FileState }>(PANEL_STATE, ({ payload }) => {
    if (payload.panel === "file") state.value = payload.state;
  });
  unlistenPointer = await followPointer();
  void emit(PANEL_HELLO, "file" satisfies Panel).catch(() => {});
});

onBeforeUnmount(() => {
  window.removeEventListener("contextmenu", blockContextMenu);
  unlisten?.();
  unlistenPointer?.();
});
</script>

<template>
  <div ref="page" class="file-menu-page" @pointerdown="onPress">
    <div v-if="state" class="file-menu-at" :style="{ left: `${at.left}px`, top: `${at.top}px` }">
      <FilePanel mode="menu" :state="state" @action="onAction" />
    </div>
  </div>
</template>

<style scoped>
.file-menu-page {
  position: fixed;
  inset: 0;
}

.file-menu-at {
  position: absolute;
}
</style>
