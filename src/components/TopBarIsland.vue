<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import Icon from "./Icon.vue";
import { api } from "../api";
import { vTabOverflow } from "../tabOverflow";
import type { CaptureMode } from "../types";
import type { TopBarAction, TopBarState, TopBarTab } from "../toolbar";

/*
 * The slim floating top bar for editor captures: floats in a window of its own
 * above the editor on macOS when there is room, or docks as a centered pill
 * inside the top of the editor on Windows/Linux or near the top screen edge.
 */
const props = defineProps<{
  state: TopBarState;
  floating?: boolean;
  /** True when rendered in a non-overlapping flex strip above Settings/Change Log. */
  inline?: boolean;
}>();
const emit = defineEmits<{ action: [action: TopBarAction] }>();

const root = ref<HTMLElement | null>(null);
defineExpose({ root });

const TAB_ICONS: Record<TopBarTab["kind"], string> = {
  editor: "image",
  settings: "settings",
  changelog: "changelog",
};

/* ---- ⋮ capture menu & tab context menu ---- */

const captureMenu = ref<HTMLElement | null>(null);
const menuOpen = ref(false);
const tabContextMenu = ref<HTMLElement | null>(null);
const contextTab = ref<TopBarTab | null>(null);
const contextMenuPos = ref({ x: 12, y: 36 });

function closeOnOutside(event: PointerEvent) {
  const target = event.target as Node;
  if (menuOpen.value && !captureMenu.value?.contains(target)) closeMenu();
  if (contextTab.value && !tabContextMenu.value?.contains(target)) closeContextMenu();
}

function closeOnEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  event.preventDefault();
  event.stopPropagation();
  closeAllMenus();
}

function attachMenuListeners() {
  window.addEventListener("pointerdown", closeOnOutside, true);
  window.addEventListener("keydown", closeOnEscape, true);
  window.addEventListener("blur", closeAllMenus);
}

function detachMenuListenersIfNone() {
  if (menuOpen.value || contextTab.value) return;
  window.removeEventListener("pointerdown", closeOnOutside, true);
  window.removeEventListener("keydown", closeOnEscape, true);
  window.removeEventListener("blur", closeAllMenus);
}

function openMenu() {
  closeContextMenu();
  menuOpen.value = true;
  attachMenuListeners();
}

function closeMenu() {
  if (!menuOpen.value) return;
  menuOpen.value = false;
  detachMenuListenersIfNone();
}

function openTabContextMenu(event: MouseEvent, tab: TopBarTab) {
  if (!tab.captureId) return;
  closeMenu();
  const box = root.value?.getBoundingClientRect();
  if (box) {
    /* Clamp x >= 12 so the menu's shadow never reaches left of the floating window's origin. */
    contextMenuPos.value = {
      x: Math.max(12, Math.round(event.clientX - box.left)),
      y: Math.round(box.height + 4),
    };
  }
  contextTab.value = tab;
  attachMenuListeners();
}

function closeContextMenu() {
  if (!contextTab.value) return;
  contextTab.value = null;
  detachMenuListenersIfNone();
}

function closeAllMenus() {
  menuOpen.value = false;
  contextTab.value = null;
  detachMenuListenersIfNone();
}

function contextRename() {
  const tab = contextTab.value;
  closeContextMenu();
  if (tab) void startRename(tab);
}

function contextCopyName(withExtension: boolean) {
  const tab = contextTab.value;
  closeContextMenu();
  if (tab?.captureId) {
    emit("action", { type: "copyName", captureId: tab.captureId, withExtension });
  }
}

watch(
  () => props.state.closeMenus,
  () => closeAllMenus(),
);

onBeforeUnmount(closeAllMenus);

function chooseCapture(mode: CaptureMode) {
  closeMenu();
  emit("action", { type: "capture", mode });
}

/* ---- Inline tab rename (double-click capture filename) ---- */

const renamingId = ref<string | null>(null);
const draft = ref("");
const renameInput = ref<HTMLInputElement[]>([]);

function finishOnOutside(event: PointerEvent) {
  if (event.target !== renameInput.value[0]) finishRename(false);
}

function finishOnBlur() {
  finishRename(false);
}

function stopRenameWatch() {
  window.removeEventListener("pointerdown", finishOnOutside, true);
  window.removeEventListener("blur", finishOnBlur);
}

async function startRename(tab: TopBarTab) {
  if (!tab.captureId) return;
  closeAllMenus();
  renamingId.value = tab.captureId;
  draft.value = tab.title;
  if (props.floating) {
    await api.topbarEditing(true).catch(() => {});
  }
  window.addEventListener("pointerdown", finishOnOutside, true);
  window.addEventListener("blur", finishOnBlur);
  await nextTick();
  renameInput.value[0]?.focus();
  renameInput.value[0]?.select();
}

function finishRename(refocusMain = true) {
  const captureId = renamingId.value;
  if (!captureId) return;
  renamingId.value = null;
  stopRenameWatch();
  emit("action", { type: "rename", captureId, name: draft.value });
  if (props.floating) {
    void api.topbarEditing(false, refocusMain).catch(() => {});
  }
}

function cancelRename() {
  if (!renamingId.value) return;
  renamingId.value = null;
  stopRenameWatch();
  if (props.floating) {
    void api.topbarEditing(false, true).catch(() => {});
  }
}

/* If the tab being renamed disappears, drop focusability cleanly. */
watch(
  () => props.state.tabs,
  (tabs) => {
    if (renamingId.value && !tabs.some((t) => t.captureId === renamingId.value)) {
      cancelRename();
    }
  },
);

onBeforeUnmount(() => {
  if (renamingId.value) {
    renamingId.value = null;
    stopRenameWatch();
    if (props.floating) void api.topbarEditing(false, false).catch(() => {});
  }
});

/* ---- Dragging the editor window from anywhere on the top bar ---- */

const DRAG_THRESHOLD = 4;
let dragDblClickAt: { x: number; y: number } | null = null;
let pendingDrag: { x: number; y: number } | null = null;
let suppressClickTimer: ReturnType<typeof setTimeout> | undefined;
let suppressNextClick = false;

function isImmediateDragTarget(event: MouseEvent) {
  const target = event.target as HTMLElement | null;
  if (!target) return false;
  if (target.closest(".top-bar-drag")) return true;
  return (
    target.classList.contains("top-bar-island") ||
    target.classList.contains("top-bar-tabs") ||
    target.classList.contains("top-bar-divider") ||
    target.classList.contains("top-bar-tools")
  );
}

function clearPendingDrag() {
  pendingDrag = null;
  window.removeEventListener("mousemove", onPendingDragMove, true);
  window.removeEventListener("mouseup", onPendingDragEnd, true);
  window.removeEventListener("blur", onPendingDragEnd);
}

function scheduleClearSuppressClick() {
  clearTimeout(suppressClickTimer);
  suppressClickTimer = setTimeout(() => {
    suppressNextClick = false;
  }, 100);
}

function onDragMouseUp() {
  window.removeEventListener("mouseup", onDragMouseUp, true);
  window.removeEventListener("blur", onDragMouseUp);
  /* Clear only after mouseup so drags longer than a fraction of a second still
     suppress the trailing click on release (when the pointer is still over the button). */
  scheduleClearSuppressClick();
}

function onPendingDragEnd() {
  clearPendingDrag();
}

function armSuppressClick() {
  suppressNextClick = true;
  clearTimeout(suppressClickTimer);
  window.addEventListener("mouseup", onDragMouseUp, true);
  window.addEventListener("blur", onDragMouseUp);
}

function onBarClickCapture(event: MouseEvent) {
  if (!suppressNextClick) return;
  suppressNextClick = false;
  clearTimeout(suppressClickTimer);
  window.removeEventListener("mouseup", onDragMouseUp, true);
  window.removeEventListener("blur", onDragMouseUp);
  event.preventDefault();
  event.stopPropagation();
}

function onPendingDragMove(event: MouseEvent) {
  if (!pendingDrag) return;
  if ((event.buttons & 1) === 0) {
    clearPendingDrag();
    return;
  }
  if (Math.hypot(event.clientX - pendingDrag.x, event.clientY - pendingDrag.y) < DRAG_THRESHOLD) return;
  clearPendingDrag();
  armSuppressClick();
  void api.startWindowDrag().catch(() => {});
}

function onBarMouseDown(event: MouseEvent) {
  if (event.button !== 0) return;
  /* A fresh press always starts clean. */
  suppressNextClick = false;
  clearTimeout(suppressClickTimer);
  window.removeEventListener("mouseup", onDragMouseUp, true);
  window.removeEventListener("blur", onDragMouseUp);

  const target = event.target as HTMLElement | null;
  if (!target || target.closest("input, textarea, .menu-pop")) return;

  if (isImmediateDragTarget(event)) {
    if (event.detail === 2) {
      dragDblClickAt = { x: event.clientX, y: event.clientY };
      return;
    }
    if (event.detail !== 1) return;
    dragDblClickAt = null;
    event.preventDefault();
    void api.startWindowDrag().catch(() => {});
    return;
  }

  /* On tabs and buttons, wait for a small pointer move before starting a window drag
     so normal clicks and double-click-to-rename keep working untouched. */
  if (event.detail !== 1) {
    clearPendingDrag();
    return;
  }
  pendingDrag = { x: event.clientX, y: event.clientY };
  window.addEventListener("mousemove", onPendingDragMove, true);
  window.addEventListener("mouseup", onPendingDragEnd, true);
  window.addEventListener("blur", onPendingDragEnd);
}

function onBarMouseUp(event: MouseEvent) {
  clearPendingDrag();
  if (!dragDblClickAt) return;
  const start = dragDblClickAt;
  dragDblClickAt = null;
  if (
    event.button === 0 &&
    event.detail === 2 &&
    event.clientX === start.x &&
    event.clientY === start.y &&
    isImmediateDragTarget(event)
  ) {
    emit("action", { type: "toggleMaximize" });
  }
}

onBeforeUnmount(() => {
  clearPendingDrag();
  window.removeEventListener("mouseup", onDragMouseUp, true);
  window.removeEventListener("blur", onDragMouseUp);
  clearTimeout(suppressClickTimer);
});
</script>

<template>
  <div
    ref="root"
    class="top-bar-island"
    :class="{ docked: !floating && !inline, inline }"
    :style="floating && state.maxWidth ? { maxWidth: `${state.maxWidth}px` } : undefined"
    role="tablist"
    aria-label="Open views"
    @click.capture="onBarClickCapture"
    @mousedown="onBarMouseDown"
    @mouseup="onBarMouseUp"
  >
    <div class="top-bar-drag" title="Drag to move window (double-click to maximize)" aria-hidden="true">
      <svg viewBox="0 0 10 14" fill="currentColor">
        <circle cx="3" cy="3" r="1.15" />
        <circle cx="7" cy="3" r="1.15" />
        <circle cx="3" cy="7" r="1.15" />
        <circle cx="7" cy="7" r="1.15" />
        <circle cx="3" cy="11" r="1.15" />
        <circle cx="7" cy="11" r="1.15" />
      </svg>
    </div>

    <div v-tab-overflow class="top-bar-tabs">
      <div
        v-for="tab in state.tabs"
        :key="tab.id"
        class="top-bar-tab"
        :class="{ active: state.active === tab.id }"
        role="tab"
        :aria-selected="state.active === tab.id"
        @click="emit('action', { type: 'activate', id: tab.id })"
        @auxclick.middle="emit('action', { type: 'close', id: tab.id })"
        @contextmenu.prevent.stop="openTabContextMenu($event, tab)"
      >
        <Icon :name="TAB_ICONS[tab.kind]" class="top-bar-tab-icon" />
        <span v-if="tab.captureId && renamingId === tab.captureId" class="top-bar-tab-title tab-rename" :data-value="draft">
          <input
            ref="renameInput"
            v-model="draft"
            type="text"
            spellcheck="false"
            aria-label="File name"
            @click.stop
            @dblclick.stop
            @mousedown.stop
            @keydown.enter.prevent="finishRename(true)"
            @keydown.esc.prevent.stop="cancelRename"
            @blur="finishRename(false)"
          />
        </span>
        <span
          v-else
          class="top-bar-tab-title"
          :title="tab.captureId ? `${tab.title} — double-click to rename` : tab.title"
          @dblclick.stop="startRename(tab)"
        >{{ tab.title }}</span>
        <button
          class="top-bar-tab-close"
          type="button"
          :aria-label="`Close ${tab.title}`"
          :title="`Close ${tab.title}`"
          @click.stop="emit('action', { type: 'close', id: tab.id })"
        >
          <Icon name="close" />
        </button>
      </div>
    </div>

    <div
      v-if="contextTab"
      ref="tabContextMenu"
      class="menu-pop top-bar-context-menu"
      :style="{ left: `${contextMenuPos.x}px`, top: `${contextMenuPos.y}px` }"
      role="menu"
    >
      <button class="menu-item" type="button" role="menuitem" @click="contextRename">
        <Icon name="pen" />
        <span>Rename</span>
      </button>
      <button class="menu-item" type="button" role="menuitem" @click="contextCopyName(false)">
        <Icon name="copy" />
        <span>Copy name</span>
      </button>
      <button class="menu-item" type="button" role="menuitem" @click="contextCopyName(true)">
        <Icon name="copy" />
        <span>Copy name with extension</span>
      </button>
    </div>

    <span class="top-bar-divider" aria-hidden="true" />

    <div class="top-bar-tools">
      <button
        v-if="state.updateReady"
        class="top-bar-tool update"
        type="button"
        :title="state.availableVersion ? `Update to v${state.availableVersion}` : 'Update available'"
        :aria-label="state.availableVersion ? `Update to v${state.availableVersion}` : 'Update available'"
        @click="emit('action', { type: 'update' })"
      >
        <Icon name="update" />
      </button>

      <div ref="captureMenu" class="tab-menu">
        <button
          class="top-bar-tool"
          :class="{ active: menuOpen }"
          type="button"
          title="Capture"
          aria-label="Capture"
          aria-haspopup="menu"
          :aria-expanded="menuOpen"
          @click="menuOpen ? closeMenu() : openMenu()"
        >
          <svg class="tab-tool-dots" viewBox="0 0 24 24" aria-hidden="true">
            <circle cx="12" cy="5.5" r="1.6" />
            <circle cx="12" cy="12" r="1.6" />
            <circle cx="12" cy="18.5" r="1.6" />
          </svg>
        </button>
        <div v-if="menuOpen" class="menu-pop tab-menu-pop top-bar-menu-pop" role="menu">
          <button
            v-for="item in state.captureItems"
            :key="item.mode"
            class="menu-item"
            type="button"
            role="menuitem"
            :disabled="!state.screenAllowed"
            :title="state.screenAllowed ? undefined : 'Allow Screen Recording to capture'"
            @click="chooseCapture(item.mode)"
          >
            <Icon :name="item.mode" />
            <span>{{ item.label }}</span>
            <kbd v-if="item.shortcut">{{ item.shortcut }}</kbd>
          </button>
        </div>
      </div>

      <button
        class="top-bar-version"
        :class="{ active: state.changelogActive }"
        type="button"
        title="Open the change log"
        @click="emit('action', { type: 'changelog' })"
      >
        <span class="tab-version-prefix">v</span>{{ state.appVersion }}
      </button>

      <button
        class="top-bar-tool"
        type="button"
        title="Open Lockshot on GitHub"
        aria-label="Open Lockshot on GitHub"
        @click="emit('action', { type: 'github' })"
      >
        <svg class="tab-tool-github" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8"
          />
        </svg>
      </button>

      <button
        class="top-bar-tool"
        :class="{ active: state.settingsActive }"
        type="button"
        title="Settings"
        aria-label="Settings"
        @click="emit('action', { type: 'settings' })"
      >
        <Icon name="settings" />
      </button>
    </div>
  </div>
</template>
