<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import Icon from "./Icon.vue";
import { api } from "../api";
import { useBarWindowDrag } from "../composables/useBarWindowDrag";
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

const TAB_ICONS: Record<Exclude<TopBarTab["kind"], "home">, string> = {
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

const { onBarClickCapture, onBarMouseDown, onBarMouseUp } = useBarWindowDrag({
  ignoreSelector: "input, textarea, .menu-pop",
  isImmediateTarget(target) {
    if (target.closest(".top-bar-drag")) return true;
    return (
      target.classList.contains("top-bar-island") ||
      target.classList.contains("top-bar-tabs") ||
      target.classList.contains("top-bar-divider") ||
      target.classList.contains("top-bar-tools")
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

    <span v-if="state.tabs.length" class="top-bar-divider" aria-hidden="true" />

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
        <svg v-if="tab.kind === 'home'" class="top-bar-tab-icon" viewBox="0 0 64 64" aria-hidden="true">
          <g fill="none" stroke="currentColor" stroke-width="6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M8 22V12a4 4 0 0 1 4-4h10" />
            <path d="M42 8h10a4 4 0 0 1 4 4v10" />
            <path d="M56 42v10a4 4 0 0 1-4 4H42" />
            <path d="M22 56H12a4 4 0 0 1-4-4V42" />
          </g>
          <circle cx="32" cy="32" r="7" fill="currentColor" />
        </svg>
        <Icon v-else :name="TAB_ICONS[tab.kind]" class="top-bar-tab-icon" />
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
