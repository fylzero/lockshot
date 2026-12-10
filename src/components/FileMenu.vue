<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import Icon from "./Icon.vue";
import { api, errorMessage } from "../api";
import { env, settings, showToast, type CaptureDoc } from "../store";
import { ALL_FORMATS, FORMAT_INFO } from "../formats";
import { fileManagerName, modKey } from "../platform";
import type { ExportFormat } from "../types";

/*
 * The file icon in the preview's lower-right corner (the slot) and the menu
 * a click on it opens: Save, Save As, Copy, and the format to export in.
 * The file name is edited in the capture's tab (double-click it).
 */
const props = defineProps<{
  capture: CaptureDoc;
  render: () => Promise<Uint8Array>;
  ready: boolean;
}>();
const emit = defineEmits<{ copy: [] }>();

/* Shared with the editor, whose draggable file icon exports in this format. */
const format = defineModel<ExportFormat>("format", { required: true });
const busy = ref(false);

/* Every new capture starts from the default format in Settings. */
watch(
  () => props.capture.id,
  () => {
    format.value = settings.value?.format ?? "png";
  },
);

/** Where Save writes; change it in Settings › General. */
const folder = computed(() => settings.value?.saveDir || env.defaultSaveDir);
const separator = computed(() => (env.os === "windows" ? "\\" : "/"));

function supported(f: ExportFormat) {
  return env.formats.includes(f);
}

function savedToast(path: string) {
  const name = path.split(/[\\/]/).pop() ?? path;
  showToast(`Saved ${name}`, "info", {
    label: `Show in ${fileManagerName}`,
    run: () => void api.revealPath(path).catch((err) => showToast(errorMessage(err), "error")),
  });
}

async function save() {
  if (!props.ready || busy.value) return;
  busy.value = true;
  try {
    const png = await props.render();
    const path = await api.saveImage(png, {
      format: format.value,
      dir: settings.value?.saveDir ?? "",
      name: props.capture.name,
    });
    savedToast(path);
  } catch (err) {
    showToast(errorMessage(err), "error");
  } finally {
    busy.value = false;
  }
}

async function saveAs() {
  if (!props.ready || busy.value) return;
  const ext = format.value;
  const picked = await saveDialog({
    title: "Save screenshot",
    defaultPath: `${folder.value}${separator.value}${props.capture.name}.${ext}`,
    filters: [
      { name: FORMAT_INFO[ext].label, extensions: ext === "jpg" ? ["jpg", "jpeg"] : ext === "tiff" ? ["tiff", "tif"] : [ext] },
      ...ALL_FORMATS.filter((f) => f !== ext && supported(f)).map((f) => ({ name: FORMAT_INFO[f].label, extensions: [f] })),
    ],
  });
  if (!picked) return;

  /* An extension typed in the dialog picks the format. */
  const typed = picked.split(".").pop()?.toLowerCase();
  const alias: Record<string, ExportFormat> = { jpeg: "jpg", tif: "tiff" };
  const chosen = (typed && (alias[typed] ?? (ALL_FORMATS.includes(typed as ExportFormat) ? typed : null))) as ExportFormat | null;
  const finalFormat = chosen && supported(chosen) ? chosen : format.value;
  const path = chosen ? picked : `${picked}.${finalFormat}`;

  busy.value = true;
  try {
    const png = await props.render();
    savedToast(await api.saveImage(png, { format: finalFormat, path }));
    format.value = finalFormat;
  } catch (err) {
    showToast(errorMessage(err), "error");
  } finally {
    busy.value = false;
  }
}

/* ---- The menu, styled like the toolbar's menus ---- */

const root = ref<HTMLElement | null>(null);
const open = ref(false);
/** The Format submenu, opened by hovering or clicking its row. */
const formatsOpen = ref(false);

function closeOnOutside(event: PointerEvent) {
  /* A press on the icon itself is left to the icon: its click toggles the menu. */
  if (!root.value?.contains(event.target as Node)) setOpen(false);
}

function closeOnEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  /* Don't let the editor also treat this Escape as "deselect" or "cancel crop". */
  event.stopPropagation();
  if (formatsOpen.value) formatsOpen.value = false;
  else setOpen(false);
}

function setOpen(next: boolean) {
  open.value = next;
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
  setOpen(false);
}

function toggle() {
  setOpen(!open.value);
}

function pickFormat(next: ExportFormat) {
  if (!supported(next)) return;
  format.value = next;
  setOpen(false);
}

/** Close the menu, then do what was picked. */
function runAction(action: () => unknown) {
  setOpen(false);
  void action();
}

onBeforeUnmount(close);

defineExpose({ save, saveAs, toggle, close });
</script>

<template>
  <div ref="root" class="file-corner">
    <slot />
    <div v-if="open" class="menu-pop file-pop" role="menu">
      <button class="menu-item" role="menuitem" :disabled="!ready || busy" @click="runAction(save)">
        <Icon name="check" />
        <span>Save</span>
        <kbd>{{ modKey }}S</kbd>
      </button>
      <button class="menu-item" role="menuitem" :disabled="!ready || busy" @click="runAction(saveAs)">
        <Icon name="saveAs" />
        <span>Save As…</span>
        <kbd>{{ modKey }}⇧S</kbd>
      </button>
      <button class="menu-item" role="menuitem" :disabled="!ready" @click="runAction(() => emit('copy'))">
        <Icon name="copy" />
        <span>Copy to clipboard</span>
        <kbd>{{ modKey }}C</kbd>
      </button>
      <div class="menu-divider" role="separator" />
      <div class="submenu" @mouseenter="formatsOpen = true" @mouseleave="formatsOpen = false">
        <button
          class="menu-item"
          :class="{ open: formatsOpen }"
          role="menuitem"
          aria-haspopup="menu"
          :aria-expanded="formatsOpen"
          @click="formatsOpen = !formatsOpen"
        >
          <Icon name="image" />
          <span>Format</span>
          <span class="submenu-value">.{{ format }}</span>
          <Icon name="chevron" class="submenu-chevron" />
        </button>
        <div v-if="formatsOpen" class="menu-pop format-pop" role="menu">
          <button
            v-for="f in ALL_FORMATS"
            :key="f"
            class="menu-item"
            :class="{ active: format === f }"
            role="menuitemradio"
            :aria-checked="format === f"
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
