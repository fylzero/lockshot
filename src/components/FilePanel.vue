<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import Icon from "./Icon.vue";
import FileBadge from "./FileBadge.vue";
import { ALL_FORMATS, FORMAT_INFO } from "../formats";
import { modKey } from "../platform";
import type { ExportFormat } from "../types";
import type { FileAction, FileState } from "../toolbar";

/*
 * The draggable file icon and the menu a click on it opens: Save, Save As,
 * Copy, and the format to export in. It draws in the editor's lower-right
 * edge, or on macOS in a window of its own right of the editor. It shows
 * `state` and reports presses as actions; the editor renders and saves.
 * The file name is edited in the capture's tab (double-click it).
 *
 * While the icon floats, its window holds the icon alone (`mode` "icon") and
 * the menu draws in a window of its own beside it (`mode` "menu"), open while
 * the editor says so (`state.menuOpen`). Growing the icon's window to hold
 * the menu moved the icon for a frame every time. The menu window is sized
 * for the Format submenu too, which it always lays out, hidden until opened,
 * so that window never changes size while it shows.
 */
const props = withDefaults(defineProps<{ state: FileState; mode?: "full" | "icon" | "menu" }>(), { mode: "full" });
const emit = defineEmits<{ action: [action: FileAction] }>();

function supported(f: ExportFormat) {
  return props.state.formats.includes(f);
}

const root = ref<HTMLElement | null>(null);
const open = ref(false);
/** The Format submenu, opened by hovering or clicking its row. */
const formatsOpen = ref(false);
/** Short grace period on leaving the Format row/submenu so diagonal moves to the submenu stay open. */
const SUBMENU_CLOSE_DELAY = 200;
let closeFormatsTimer: ReturnType<typeof setTimeout> | undefined;

function cancelCloseFormats() {
  clearTimeout(closeFormatsTimer);
  closeFormatsTimer = undefined;
}

function openFormats() {
  cancelCloseFormats();
  formatsOpen.value = true;
}

function scheduleCloseFormats() {
  cancelCloseFormats();
  closeFormatsTimer = setTimeout(() => {
    closeFormatsTimer = undefined;
    formatsOpen.value = false;
  }, SUBMENU_CLOSE_DELAY);
}

function toggleFormats() {
  cancelCloseFormats();
  formatsOpen.value = !formatsOpen.value;
}

function closeOnOutside(event: PointerEvent) {
  /* A press on the icon itself is left to the icon: its click toggles the menu. */
  if (!root.value?.contains(event.target as Node)) setOpen(false);
}

function closeOnEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  /* Don't let the editor also treat this Escape as "deselect" or "cancel crop". */
  event.stopPropagation();
  if (formatsOpen.value) {
    cancelCloseFormats();
    formatsOpen.value = false;
  } else setOpen(false);
}

function setOpen(next: boolean) {
  open.value = next;
  cancelCloseFormats();
  formatsOpen.value = false;
  if (next) {
    window.addEventListener("pointerdown", closeOnOutside, true);
    window.addEventListener("keydown", closeOnEscape, true);
    window.addEventListener("blur", close);
  } else {
    window.removeEventListener("pointerdown", closeOnOutside, true);
    window.removeEventListener("keydown", closeOnEscape, true);
    window.removeEventListener("blur", close);
  }
}

function close() {
  if (props.mode === "menu") {
    cancelCloseFormats();
    formatsOpen.value = false;
    if (props.state.menuOpen) emit("action", { type: "closeMenu" });
  } else setOpen(false);
}

/** Whether the menu shows: the editor decides for the floating icon's menu. */
const shown = computed(() => (props.mode === "menu" ? props.state.menuOpen : open.value));
watch(
  () => props.state.menuOpen,
  () => {
    cancelCloseFormats();
    formatsOpen.value = false;
  },
);

function toggle() {
  setOpen(!open.value);
}

function onBadgeClick() {
  if (props.mode === "icon") emit("action", { type: "menu" });
  else toggle();
}

/* A press elsewhere in the editor closes the menu (the editor closes the floating icon's menu itself). */
watch(
  () => props.state.closeMenus,
  () => {
    if (props.mode !== "menu") close();
  },
);
onBeforeUnmount(() => {
  cancelCloseFormats();
  if (props.mode !== "menu") setOpen(false);
});

function pickFormat(next: ExportFormat) {
  if (!supported(next)) return;
  emit("action", { type: "format", format: next });
  close();
}

/** Close the menu, then do what was picked. */
function run(action: FileAction) {
  close();
  emit("action", action);
}

defineExpose({ root, toggle, close });
</script>

<template>
  <div ref="root" class="file-corner" :class="{ 'file-menu-anchor': mode === 'menu' }">
    <FileBadge
      v-if="mode !== 'menu'"
      :state="state"
      @click="onBadgeClick"
      @write="(id) => emit('action', { type: 'write', id })"
    />
    <div v-if="shown && mode !== 'icon'" class="menu-pop file-pop" role="menu">
      <button class="menu-item" role="menuitem" :disabled="!state.ready || state.saving" @click="run({ type: 'save' })">
        <Icon name="check" />
        <span>Save</span>
        <kbd>{{ modKey }}S</kbd>
      </button>
      <button class="menu-item" role="menuitem" :disabled="!state.ready || state.saving" @click="run({ type: 'saveAs' })">
        <Icon name="saveAs" />
        <span>Save As…</span>
        <kbd>{{ modKey }}⇧S</kbd>
      </button>
      <button class="menu-item" role="menuitem" :disabled="!state.ready" @click="run({ type: 'copy' })">
        <Icon name="copy" />
        <span>Copy to clipboard</span>
        <kbd>{{ modKey }}C</kbd>
      </button>
      <div class="menu-divider" role="separator" />
      <div class="submenu" @mouseenter="openFormats" @mouseleave="scheduleCloseFormats">
        <button
          class="menu-item"
          :class="{ open: formatsOpen }"
          role="menuitem"
          aria-haspopup="menu"
          :aria-expanded="formatsOpen"
          @click="toggleFormats"
        >
          <Icon name="image" />
          <span>Format</span>
          <span class="submenu-value">.{{ state.format }}</span>
          <Icon name="chevron" class="submenu-chevron" />
        </button>
        <div
          v-if="formatsOpen || mode === 'menu'"
          class="menu-pop format-pop"
          :class="{ concealed: !formatsOpen }"
          role="menu"
        >
          <button
            v-for="f in ALL_FORMATS"
            :key="f"
            class="menu-item"
            :class="{ active: state.format === f }"
            role="menuitemradio"
            :aria-checked="state.format === f"
            :disabled="!supported(f)"
            :title="supported(f) ? FORMAT_INFO[f].note : 'Not available on this system'"
            @click="pickFormat(f)"
          >
            <span class="format-chip" :style="{ background: FORMAT_INFO[f].color }">{{ FORMAT_INFO[f].label }}</span>
            <span class="format-note">{{ supported(f) ? FORMAT_INFO[f].note : "Not available" }}</span>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
