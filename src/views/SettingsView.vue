<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import Icon from "../components/Icon.vue";
import HotkeyRecorder from "../components/HotkeyRecorder.vue";
import JsonEditor from "../components/JsonEditor.vue";
import PermissionCard from "../components/PermissionCard.vue";
import InputPermissionCard from "../components/InputPermissionCard.vue";
import SystemShortcutNotice from "../components/SystemShortcutNotice.vue";
import ToastPositionPicker from "../components/ToastPositionPicker.vue";
import { api, errorMessage } from "../api";
import { env, saveSettingsSoon, settings, showToast, systemShortcuts } from "../store";
import { ALL_FORMATS, FORMAT_INFO } from "../formats";
import { DEFAULT_TEMPLATE, FILENAME_TOKENS, formatFilename } from "../filename";
import { DEFAULT_DUPLICATE_HOTKEY, HOTKEY_ACTIONS, formatAccelerator, pcKeyboardPreset, systemClashes, systemPreset } from "../hotkeys";
import { THEME_OPTIONS, resolvedTheme } from "../theme";
import { fileManagerName, isMac, isWindows, modKey } from "../platform";
import type { HotkeyAction, ToastPosition } from "../types";

const GITHUB_URL = "https://github.com/fylzero/lockshot";

async function openGitHub() {
  try {
    await openUrl(GITHUB_URL);
  } catch {
    /* stay quiet if the OS cannot open the URL */
  }
}

/* A custom value from the JSON editor shows up in the list too. */
const scrollPageLimits = computed(() =>
  [...new Set([50, 100, 200, 500, 1000, settings.value?.scrollMaxPages ?? 200])].sort((a, b) => a - b),
);

/* Window opacity, Background blur, Background color, and Gutter. */
const DEFAULT_OPACITY = 0.8;
const DEFAULT_BLUR = 4;
const DEFAULT_BACKGROUND = "#dedede";
const DEFAULT_GUTTER = 0;
/* macOS takes a blur radius; Windows only has its on/off Acrylic blur; Linux has none. */
const blurSupported = isMac || isWindows;
const blurHint = isMac
  ? "Softens what shows through the background. Needs opacity below 100%."
  : isWindows
    ? "Turns on the Windows Acrylic blur behind the background. Windows has no strength setting, so any amount is the same."
    : "Linux has no standard way to blur behind a window.";
const blurLabel = computed(() => {
  const blur = settings.value?.blur ?? 0;
  if (!blurSupported || blur === 0) return "Off";
  return isWindows ? "On" : `${Math.round(blur)}px`;
});

/* The theme's own background behind the image, from --editor-rgb in styles.css. */
const themeBackground = computed(() => (resolvedTheme.value === "light" ? "#ffffff" : "#08090c"));
const backgroundColor = computed(() => settings.value?.backgroundColor || themeBackground.value);
function setBackgroundColor(value: string) {
  if (!settings.value) return;
  settings.value.backgroundColor = value;
  saveSettingsSoon();
}

function setToastPosition(position: ToastPosition) {
  if (!settings.value) return;
  settings.value.toastPosition = position;
  saveSettingsSoon();
  showToast("Toasts will show here.");
}

const SECTIONS = [
  { id: "general", label: "General", icon: "settings" },
  { id: "editor", label: "Editor", icon: "pen" },
  { id: "capture", label: "Capture", icon: "area" },
  { id: "scrolling", label: "Scrolling", icon: "scroll" },
  { id: "appearance", label: "Appearance", icon: "appearance" },
  { id: "hotkeys", label: "Hotkeys", icon: "keyboard" },
  { id: "permissions", label: "Permissions", icon: "shield" },
  { id: "json", label: "JSON", icon: "document" },
];

/* Screens for "Open the editor on"; a saved one that is unplugged stays listed. */
const screens = ref<string[]>([]);
api
  .screens()
  .then((names) => (screens.value = names))
  .catch(() => {});
const screenOptions = computed(() => {
  const saved = settings.value?.editorScreen ?? "";
  const options = screens.value.map((name) => ({ value: name, label: name }));
  if (saved && !screens.value.includes(saved)) {
    options.push({ value: saved, label: `${saved} (not connected)` });
  }
  return options;
});

const route = useRoute();
const router = useRouter();
/* Unknown sections (like the old About page) fall back to General. */
const section = computed(() => {
  const id = route.params.section as string;
  return SECTIONS.some((s) => s.id === id) ? id : "general";
});
const hotkeyError = ref("");

const preview = computed(() =>
  formatFilename(settings.value?.filenameTemplate ?? DEFAULT_TEMPLATE, new Date(), { width: 1440, height: 900 }),
);

function openFolder(path: string) {
  api.openFolder(path).catch((err) => showToast(errorMessage(err), "error"));
}

async function chooseFolder() {
  const picked = await open({ directory: true, defaultPath: settings.value?.saveDir || env.defaultSaveDir });
  if (typeof picked === "string" && settings.value) {
    settings.value.saveDir = picked;
    saveSettingsSoon();
  }
}

async function chooseQuickSaveFolder() {
  const picked = await open({
    directory: true,
    defaultPath: settings.value?.quickSaveDir || settings.value?.saveDir || env.defaultSaveDir,
  });
  if (typeof picked === "string" && settings.value) {
    settings.value.quickSaveDir = picked;
    saveSettingsSoon();
  }
}

function insertToken(token: string) {
  if (!settings.value) return;
  settings.value.filenameTemplate += token;
  saveSettingsSoon();
}

async function setHotkey(action: HotkeyAction, accelerator: string) {
  hotkeyError.value = "";
  try {
    const saved = await api.setHotkey(action, accelerator);
    if (settings.value) settings.value.hotkeys = saved.hotkeys;
    env.hotkeyErrors = [];
  } catch (err) {
    hotkeyError.value = errorMessage(err);
  }
}

function setDuplicateHotkey(accelerator: string) {
  hotkeyError.value = "";
  if (!settings.value) return;
  settings.value.duplicateHotkey = accelerator;
  saveSettingsSoon();
}

async function resetHotkeys() {
  hotkeyError.value = "";
  try {
    const saved = await api.resetHotkeys();
    if (settings.value) settings.value.hotkeys = saved.hotkeys;
    env.hotkeyErrors = [];
    showToast("Hotkeys reset to the defaults.");
  } catch (err) {
    hotkeyError.value = errorMessage(err);
    const fresh = await api.bootstrap().catch(() => null);
    if (fresh && settings.value) settings.value.hotkeys = fresh.settings.hotkeys;
  }
}

const preset = computed(() => systemPreset(env.os));
const pcPreset = computed(() => pcKeyboardPreset(env.os));
const clashCount = computed(() => systemClashes(settings.value?.hotkeys, systemShortcuts.value).length);

async function applyPreset(which = preset.value) {
  if (!which) return;
  for (const [action, accelerator] of Object.entries(which.hotkeys)) {
    await setHotkey(action as HotkeyAction, accelerator);
    if (hotkeyError.value) return;
  }
  const os = env.os === "macos" ? "macOS" : "Windows";
  showToast(
    clashCount.value
      ? `Almost there: turn off ${os}'s own screenshot shortcut, as shown at the top.`
      : which === pcPreset.value
        ? "Now using PrtSc on your PC keyboard."
        : "Now using the system screenshot keys.",
  );
}

async function openKeyboardSettings() {
  try {
    await api.openSystemSettings("keyboard-shortcuts");
  } catch (err) {
    showToast(errorMessage(err), "error");
  }
}

/* ---- JSON ---- */

const JSON_FILTERS = [{ name: "JSON", extensions: ["json"] }];
const json = ref("");
const savedJson = ref("");
const jsonError = ref("");
const jsonBusy = ref(false);
const jsonDirty = computed(() => json.value !== savedJson.value);
const jsonErrorLine = computed(() => Number(jsonError.value.match(/^Line (\d+),/)?.[1]) || null);

async function loadJson() {
  try {
    json.value = savedJson.value = await api.settingsJson();
    jsonError.value = "";
  } catch (err) {
    jsonError.value = errorMessage(err);
  }
}

/* Show the latest settings, unless there are edits here to keep. */
watch(
  [section, settings],
  () => {
    if (section.value === "json" && !jsonDirty.value) void loadJson();
  },
  { immediate: true, deep: true },
);

async function saveJson() {
  if (jsonBusy.value) return;
  jsonBusy.value = true;
  try {
    settings.value = await api.applySettingsJson(json.value);
    env.hotkeyErrors = (await api.bootstrap()).hotkeyErrors;
    await loadJson();
    showToast("Settings saved.");
  } catch (err) {
    jsonError.value = errorMessage(err);
  } finally {
    jsonBusy.value = false;
  }
}

function revertJson() {
  json.value = savedJson.value;
  jsonError.value = "";
}

async function importJson() {
  const picked = await open({ title: "Import settings", multiple: false, filters: JSON_FILTERS });
  if (typeof picked !== "string") return;
  try {
    json.value = await api.importSettingsJson(picked);
    jsonError.value = "";
    showToast("Imported. Look it over, then Save to use it.");
  } catch (err) {
    jsonError.value = errorMessage(err);
  }
}

async function exportJson() {
  const picked = await saveDialog({
    title: "Export settings",
    defaultPath: "lockshot-settings.json",
    filters: JSON_FILTERS,
  });
  if (!picked) return;
  try {
    await api.exportSettingsJson(picked);
    showToast(
      jsonDirty.value ? "Exported your saved settings, without the unsaved edits." : "Settings exported.",
      "info",
      { label: `Show in ${fileManagerName}`, run: () => void api.revealPath(picked) },
    );
  } catch (err) {
    showToast(errorMessage(err), "error");
  }
}

async function copyJson() {
  try {
    await writeText(json.value);
    showToast("JSON copied.");
  } catch (err) {
    showToast(errorMessage(err), "error");
  }
}

function onJsonKeydown(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
    event.preventDefault();
    void saveJson();
  }
}

const EDITOR_KEYS = [
  ["V", "Select and move"], [`${modKey} click`, "Select multiple"], ["A", "Arrow"], ["L", "Line"], ["R", "Rectangle"], ["O", "Ellipse"],
  ["P", "Pen"], ["H", "Highlighter"], ["T", "Text"], ["N", "Numbered step"], ["B", "Pixelate"],
  ["C", "Crop"], ["1–4", "Stroke size"], ["⇧ drag", "Straight lines and strokes, squares"],
  [`${modKey}Z`, "Undo"], [`${modKey}⇧Z`, "Redo"], [`${modKey}C`, "Copy image"],
  [`${modKey}S`, "Save"], [`${modKey}⇧S`, "Save As"], [`${modKey}0`, "Zoom to fit"],
];
</script>

<template>
  <div v-if="settings" class="settings">
    <nav class="settings-nav">
      <RouterLink
        v-for="s in SECTIONS"
        :key="s.id"
        :to="`/settings/${s.id}`"
        :class="{ active: section === s.id }"
      >
        <Icon :name="s.icon" /> {{ s.label }}
        <span v-if="s.id === 'hotkeys' && (env.hotkeyErrors.length || clashCount)" class="dot" />
      </RouterLink>
    </nav>

    <div class="settings-body" :class="{ fill: section === 'json' }">
      <div class="settings-inner">
        <!-- General -->
      <template v-if="section === 'general'">
        <h2>General</h2>
        <p class="muted">How Lockshot starts, runs in the background, and stays up to date.</p>

        <div class="card">
          <div class="row">
            <div class="row-label">
              Launch at login
              <small>Start Lockshot in the {{ env.os === 'macos' ? 'menu bar' : 'tray' }} so the hotkeys work right away.</small>
            </div>
            <label class="switch">
              <input v-model="settings.launchAtLogin" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
          <div v-if="env.os === 'macos'" class="row">
            <div class="row-label">
              Keep running in the background
              <small>⌘Q closes the window and leaves Lockshot in the menu bar so the hotkeys keep working. Quit from the menu bar icon to stop it.</small>
            </div>
            <label class="switch">
              <input v-model="settings.keepRunningInBackground" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
          <div class="row">
            <div class="row-label">
              Check for updates automatically
              <small>Looks for a new version when Lockshot starts and every few hours. You get a notification when one is ready, and Lockshot asks before installing it.</small>
            </div>
            <label class="switch">
              <input v-model="settings.autoCheckUpdates" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
          <div class="row">
            <div class="row-label">
              Settings file
              <small>{{ env.settingsPath }}</small>
            </div>
            <div class="row-control">
              <button @click="api.revealSettingsFile().catch((e) => showToast(errorMessage(e), 'error'))">
                Show in {{ fileManagerName }}
              </button>
              <button @click="router.push('/settings/json')">Edit JSON</button>
            </div>
          </div>
        </div>

        <div class="card about-card">
          <img src="/app-icon.png" alt="Lockshot" class="about-mascot" />
          <div class="about-body">
            <div class="about-head">
              <div class="about-title">Lockshot</div>
              <button
                class="about-github"
                type="button"
                title="Open Lockshot on GitHub"
                aria-label="Open Lockshot on GitHub"
                @click="openGitHub"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                  <path
                    d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8"
                  />
                </svg>
              </button>
            </div>
            <p class="muted">
              Fast, open source screenshot and markup tool for macOS, Windows, and Linux. Part of the RazorKode tool
              suite alongside Shipyard, Recon, Dispatch, Conduit, and Airwave.
            </p>
            <p class="muted small-copy">MIT License · Copyright © 2026 RazorKode LLC</p>
          </div>
        </div>
      </template>

      <!-- Editor -->
      <template v-else-if="section === 'editor'">
        <h2>Editor</h2>
        <p class="muted">How the editor opens, sizes itself, and handles tabs.</p>

        <div class="card">
          <div class="row">
            <div class="row-label">
              Open the editor on
              <small>Lockshot always opens on the desktop you're on. Pick a screen to keep it there; if that screen is unplugged it opens where you captured.</small>
            </div>
            <div class="row-control">
              <select v-model="settings.editorScreen" @change="saveSettingsSoon">
                <option value="">The screen you captured on</option>
                <option v-for="screen in screenOptions" :key="screen.value" :value="screen.value">{{ screen.label }}</option>
              </select>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Position the editor
              <small>Where the window appears after a capture. Over the captured area opens right where you selected, and centers full-screen captures and opened images.</small>
            </div>
            <div class="row-control">
              <select v-model="settings.editorPosition" @change="saveSettingsSoon">
                <option value="center">Center of screen</option>
                <option value="capture">Over the captured area</option>
                <option value="last">Last window position</option>
              </select>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Resize the window to each capture
              <small>The window grows or shrinks to show a capture or opened image at 1:1, up to the size of the screen.</small>
            </div>
            <label class="switch">
              <input v-model="settings.resizeWindowToCapture" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
          <div class="row">
            <div class="row-label">
              Always open captures at 1:1
              <small>Show every pixel at its real size and scroll to see the rest. Off, a capture opens at 1:1 when it fits and is shrunk to fit when it doesn't.</small>
            </div>
            <label class="switch">
              <input v-model="settings.alwaysActualSize" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
          <div class="row">
            <div class="row-label">
              Allow multiple screenshots in tabs
              <small>Keep each capture open in its own tab. Off, taking or opening a new screenshot replaces the current one.</small>
            </div>
            <label class="switch">
              <input v-model="settings.multipleTabs" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
        </div>
      </template>

      <!-- Capture -->
      <template v-else-if="section === 'capture'">
        <h2>Capture</h2>
        <p class="muted">Where captures go, what they're called, and quick-save behavior.</p>

        <div class="card">
          <div class="card-title">Saving</div>
          <div class="row">
            <div class="row-label">
              Save folder
              <small>{{ settings.saveDir || `${env.defaultSaveDir} (default)` }}</small>
            </div>
            <div class="row-control">
              <button v-if="settings.saveDir" class="ghost" @click="settings.saveDir = ''; saveSettingsSoon()">Use default</button>
              <button class="ghost" :title="`Open in ${fileManagerName}`" @click="openFolder(settings.saveDir || env.defaultSaveDir)">Open</button>
              <button @click="chooseFolder"><Icon name="folder" /> Choose…</button>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Default format
              <small>{{ FORMAT_INFO[settings.format].note }}. You can still pick another format for each capture.</small>
            </div>
            <div class="row-control">
              <select v-model="settings.format" @change="saveSettingsSoon">
                <option v-for="f in ALL_FORMATS" :key="f" :value="f" :disabled="!env.formats.includes(f)">
                  {{ FORMAT_INFO[f].label }}{{ env.formats.includes(f) ? "" : " (unavailable)" }}
                </option>
              </select>
            </div>
          </div>
          <div v-if="settings.format === 'jpg'" class="row">
            <div class="row-label">
              JPG quality
              <small>Higher keeps more detail and makes bigger files.</small>
            </div>
            <div class="row-control">
              <input v-model.number="settings.jpegQuality" type="range" min="40" max="100" step="5" @change="saveSettingsSoon" />
              <span style="width: 2.5rem; text-align: right">{{ settings.jpegQuality }}</span>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              File name
              <small>Preview: <code>{{ preview }}.{{ settings.format }}</code></small>
            </div>
            <div class="row-control">
              <input v-model="settings.filenameTemplate" type="text" spellcheck="false" :placeholder="DEFAULT_TEMPLATE" @input="saveSettingsSoon" />
              <button class="ghost" title="Reset" @click="settings.filenameTemplate = DEFAULT_TEMPLATE; saveSettingsSoon()">
                <Icon name="reset" />
              </button>
            </div>
          </div>
          <div class="token-list">
            <button v-for="t in FILENAME_TOKENS" :key="t.token" :title="`Inserts ${t.example}`" @click="insertToken(t.token)">
              {{ t.token }}
            </button>
          </div>
          <div class="row">
            <div class="row-label">
              Copy every capture to the clipboard
              <small>Paste straight into chat or docs without saving. Also applies to saves without editing.</small>
            </div>
            <label class="switch">
              <input v-model="settings.copyOnCapture" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
        </div>

        <div class="card">
          <div class="card-title">Save without editing</div>
          <div class="row">
            <div class="row-label">
              Save without editing
              <small>
                Captures go straight to a file in the default format instead of opening the editor. A notice shows
                each one, with Edit for the ones that need markup. Also in the {{ env.os === 'macos' ? 'menu bar' : 'tray' }} menu.
              </small>
            </div>
            <label class="switch">
              <input v-model="settings.quickSave" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
          <div class="row">
            <div class="row-label">
              Folder for saves without editing
              <small>{{ settings.quickSaveDir || "Same as the save folder" }}</small>
            </div>
            <div class="row-control">
              <button v-if="settings.quickSaveDir" class="ghost" @click="settings.quickSaveDir = ''; saveSettingsSoon()">
                Use save folder
              </button>
              <button class="ghost" :title="`Open in ${fileManagerName}`" @click="openFolder(settings.quickSaveDir || settings.saveDir || env.defaultSaveDir)">
                Open
              </button>
              <button @click="chooseQuickSaveFolder"><Icon name="folder" /> Choose…</button>
            </div>
          </div>
        </div>
      </template>

      <!-- Scrolling -->
      <template v-else-if="section === 'scrolling'">
        <h2>Scrolling capture</h2>
        <p class="muted">How Scrolling Capture steps through long pages and chat threads.</p>

        <div class="card">
          <div class="row">
            <div class="row-label">
              Direction
              <small>
                Lockshot scrolls the area you select and saves a page at a time to a new folder in the folder for
                saves without editing. Chat apps keep older messages above, so scroll up to save a thread's history.
              </small>
            </div>
            <div class="row-control">
              <select v-model="settings.scrollDirection" @change="saveSettingsSoon">
                <option value="down">Down, to the end</option>
                <option value="up">Up, to the top</option>
              </select>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Wait after each scroll
              <small>Time for the app to load and draw the next messages. Raise it if pages come out half drawn.</small>
            </div>
            <div class="row-control">
              <input v-model.number="settings.scrollDelayMs" type="range" min="100" max="3000" step="100" @change="saveSettingsSoon" />
              <span style="width: 4rem; text-align: right">{{ (settings.scrollDelayMs / 1000).toFixed(1) }} s</span>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Page limit
              <small>Stops a feed that never ends from filling the disk.</small>
            </div>
            <div class="row-control">
              <select v-model.number="settings.scrollMaxPages" @change="saveSettingsSoon">
                <option v-for="n in scrollPageLimits" :key="n" :value="n">{{ n }} pages</option>
              </select>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Save
              <small>
                The long image joins the pages into one tall picture, without the overlap. Very long threads are split
                into parts of about 30,000 pixels. It is a PNG, or a JPEG when that is your default format.
              </small>
            </div>
            <div class="row-control">
              <select v-model="settings.scrollOutput" @change="saveSettingsSoon">
                <option value="both">Pages and a long image</option>
                <option value="image">Just the long image</option>
                <option value="pages">Just the pages</option>
              </select>
            </div>
          </div>
          <div v-if="env.os === 'macos'" class="row">
            <div class="row-label">
              Save the text
              <small>Reads the messages off the pages into Text.txt, on this Mac. Adds a few seconds at the end of a long run.</small>
            </div>
            <label class="switch">
              <input v-model="settings.scrollText" type="checkbox" @change="saveSettingsSoon" />
              <span />
            </label>
          </div>
        </div>
      </template>

      <!-- Appearance -->
      <template v-else-if="section === 'appearance'">
        <h2>Appearance</h2>
        <p class="muted">How Lockshot looks.</p>

        <div class="card">
          <div class="row">
            <div class="row-label">
              Theme
              <small>System follows your light or dark appearance setting.</small>
            </div>
            <div class="segmented" role="group" aria-label="Theme">
              <button
                v-for="t in THEME_OPTIONS"
                :key="t.id"
                type="button"
                :class="{ active: settings.theme === t.id }"
                :aria-pressed="settings.theme === t.id"
                @click="settings.theme = t.id; saveSettingsSoon()"
              >
                {{ t.label }}
              </button>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Toast position
              <small>Where messages like “Copied” pop up in the window.</small>
            </div>
            <ToastPositionPicker :model-value="settings.toastPosition" @update:model-value="setToastPosition" />
          </div>
          <div class="row">
            <div class="row-label">
              Background color
              <small>Behind the image in the editor. Reset goes back to #dedede.</small>
            </div>
            <div class="row-control">
              <label class="color-chip" title="Pick a color">
                <span class="color-chip-dot" :style="{ background: backgroundColor }" />
                <code>{{ settings.backgroundColor || "Theme" }}</code>
                <input
                  type="color"
                  :value="backgroundColor"
                  aria-label="Background color"
                  @input="setBackgroundColor(($event.target as HTMLInputElement).value)"
                />
              </label>
              <button
                class="ghost"
                title="Reset"
                :disabled="settings.backgroundColor.toLowerCase() === DEFAULT_BACKGROUND"
                @click="setBackgroundColor(DEFAULT_BACKGROUND)"
              >
                <Icon name="reset" />
              </button>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Window opacity
              <small>How solid the background behind the image is. Lower shows the desktop through it.</small>
            </div>
            <div class="row-control">
              <input
                v-model.number="settings.opacity"
                type="range"
                min="0.05"
                max="1"
                step="0.05"
                aria-label="Window opacity"
                @input="saveSettingsSoon"
              />
              <span style="width: 3rem; text-align: right">{{ Math.round(settings.opacity * 100) }}%</span>
              <button
                class="ghost"
                title="Reset"
                :disabled="settings.opacity === DEFAULT_OPACITY"
                @click="settings.opacity = DEFAULT_OPACITY; saveSettingsSoon()"
              >
                <Icon name="reset" />
              </button>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Background blur
              <small>{{ blurHint }}</small>
            </div>
            <div class="row-control">
              <input
                v-model.number="settings.blur"
                type="range"
                min="0"
                max="40"
                step="1"
                aria-label="Background blur"
                :disabled="!blurSupported"
                @input="saveSettingsSoon"
              />
              <span style="width: 3rem; text-align: right">{{ blurLabel }}</span>
              <button
                class="ghost"
                title="Reset"
                :disabled="!blurSupported || settings.blur === DEFAULT_BLUR"
                @click="settings.blur = DEFAULT_BLUR; saveSettingsSoon()"
              >
                <Icon name="reset" />
              </button>
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              Gutter
              <small>Space around the image in the editor. At 0px the image sits right against the window's edges.</small>
            </div>
            <div class="row-control">
              <input
                v-model.number="settings.gutter"
                type="range"
                min="0"
                max="100"
                step="1"
                aria-label="Gutter"
                @input="saveSettingsSoon"
              />
              <span style="width: 3rem; text-align: right">{{ settings.gutter }}px</span>
              <button
                class="ghost"
                title="Reset"
                :disabled="settings.gutter === DEFAULT_GUTTER"
                @click="settings.gutter = DEFAULT_GUTTER; saveSettingsSoon()"
              >
                <Icon name="reset" />
              </button>
            </div>
          </div>
        </div>
      </template>

      <!-- Hotkeys -->
      <template v-else-if="section === 'hotkeys'">
        <h2>Hotkeys</h2>
        <p class="muted">Click a shortcut, then press the keys you want. They work from any app. <kbd>Esc</kbd> cancels, <kbd>Delete</kbd> turns one off.</p>

        <div v-if="env.hotkeyErrors.length" class="notice bad">
          <Icon name="info" />
          <div>
            <strong>Some hotkeys could not be registered</strong>
            <p v-for="e in env.hotkeyErrors" :key="e" class="muted">{{ e }}</p>
            <p class="muted">Pick a different combination below, or free it up in the app that owns it.</p>
          </div>
        </div>
        <SystemShortcutNotice />
        <div v-if="hotkeyError" class="notice bad">
          <Icon name="info" />
          <div><strong>{{ hotkeyError }}</strong></div>
        </div>

        <div class="card">
          <div v-for="a in HOTKEY_ACTIONS" :key="a.id" class="row">
            <div class="row-label">
              {{ a.label }}
              <small>{{ a.hint }}</small>
            </div>
            <div class="row-control">
              <HotkeyRecorder
                :value="settings.hotkeys[a.id]"
                :label="a.label"
                @change="setHotkey(a.id, $event)"
                @invalid="hotkeyError = $event"
              />
            </div>
          </div>
          <div class="row">
            <div class="row-label">
              <small>Defaults: area {{ formatAccelerator("Alt+Shift+4", env.os) }}, window {{ formatAccelerator("Alt+Shift+5", env.os) }}, scrolling {{ formatAccelerator("Alt+Shift+6", env.os) }}, screen {{ formatAccelerator("Alt+Shift+3", env.os) }}, open {{ formatAccelerator("Alt+Shift+L", env.os) }}</small>
            </div>
            <div class="row-control">
              <button v-if="env.os === 'macos' && preset" @click="applyPreset(preset)">{{ preset.label }}</button>
              <button @click="resetHotkeys">{{ env.os === "macos" ? "Use ⌥" : "Use Alt" }}</button>
              <button v-if="pcPreset" @click="applyPreset(pcPreset)">{{ pcPreset.label }}</button>
              <button v-else-if="preset" @click="applyPreset(preset)">{{ preset.label }}</button>
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-title">Use the system screenshot keys for Lockshot</div>
          <div class="row">
            <div class="row-label">
              <template v-if="env.os === 'macos'">
                macOS keeps <kbd>⌘⇧3</kbd>, <kbd>⌘⇧4</kbd> and <kbd>⌘⇧5</kbd> for its own Screenshot app. To hand them to Lockshot:
                <ol class="steps">
                  <li>Click <strong>Open keyboard settings</strong> below. It opens the Keyboard Shortcuts window (or the Keyboard page: click <strong>Keyboard Shortcuts…</strong> there).</li>
                  <li>Click <strong>Screenshots</strong> in the list on the left, untick the shortcuts you want Lockshot to have, and click <strong>Done</strong>.</li>
                  <li>Come back here and click <strong>{{ preset?.label }}</strong>.</li>
                </ol>
                <p class="muted">
                  Using a PC keyboard? macOS sees its <kbd>PrtSc</kbd> key as <kbd>F13</kbd>, which nothing else uses,
                  so click <strong>{{ pcPreset?.label }}</strong> above: <kbd>PrtSc</kbd> captures an area and
                  <kbd>Shift</kbd>+<kbd>PrtSc</kbd> the whole screen. No system settings to change.
                </p>
              </template>
              <template v-else-if="env.os === 'windows'">
                Windows sends <kbd>PrtSc</kbd> to the Snipping Tool by default. To hand it to Lockshot:
                <ol class="steps">
                  <li>Open <strong>Settings › Accessibility › Keyboard</strong>.</li>
                  <li>Turn off <strong>Use the Print screen key to open screen capture</strong> (Snipping Tool).</li>
                  <li>If OneDrive or Dropbox also claims <kbd>PrtSc</kbd>, turn that off in their settings too.</li>
                  <li>Come back here and click <strong>{{ preset?.label }}</strong>.</li>
                </ol>
              </template>
              <template v-else>
                Most desktops bind <kbd>PrtSc</kbd> to their own screenshot tool. To hand it to Lockshot:
                <ol class="steps">
                  <li>Open your desktop's keyboard settings (GNOME: <strong>Settings › Keyboard › View and Customize Shortcuts › Screenshots</strong>; KDE: <strong>System Settings › Shortcuts › Spectacle</strong>).</li>
                  <li>Remove the <kbd>PrtSc</kbd> bindings.</li>
                  <li>On X11, click <strong>{{ preset?.label }}</strong>. On Wayland, add custom shortcuts that run <code>lockshot --area</code> and <code>lockshot --screen</code>.</li>
                </ol>
              </template>
            </div>
          </div>
          <div v-if="env.os !== 'linux'" class="row">
            <div class="row-label" />
            <div class="row-control">
              <button @click="openKeyboardSettings"><Icon name="external" /> Open keyboard settings</button>
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-title">While capturing</div>
          <div class="row">
            <div class="row-label muted">
              Drag to select an area · click once for the whole screen · in Capture window, click the highlighted window · <kbd>Esc</kbd> or right-click to cancel.
              Captures also start from the Lockshot icon in the {{ env.os === "macos" ? "menu bar" : "system tray" }}.
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-title">In the editor</div>
          <div class="row">
            <div class="row-label">
              Duplicate annotation
              <small>Duplicates the selected annotation or annotations nearby. Right-clicking an annotation also offers Duplicate.</small>
            </div>
            <div class="row-control">
              <HotkeyRecorder
                :value="settings.duplicateHotkey"
                label="Duplicate annotation"
                @change="setDuplicateHotkey($event)"
                @invalid="hotkeyError = $event"
              />
              <button
                v-if="settings.duplicateHotkey !== DEFAULT_DUPLICATE_HOTKEY"
                class="ghost"
                title="Reset to default"
                @click="setDuplicateHotkey(DEFAULT_DUPLICATE_HOTKEY)"
              >
                <Icon name="reset" />
              </button>
            </div>
          </div>
          <div class="row" style="display: grid; grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr)); gap: 0.4rem 1rem">
            <div v-for="[k, label] in EDITOR_KEYS" :key="k" class="muted" style="display: flex; gap: 0.5rem; align-items: center">
              <kbd>{{ k }}</kbd> {{ label }}
            </div>
          </div>
        </div>
      </template>

      <!-- Permissions -->
      <template v-else-if="section === 'permissions'">
        <h2>Permissions</h2>
        <p class="muted">What your OS needs to let Lockshot capture the screen.</p>
        <PermissionCard />
        <InputPermissionCard />
      </template>

      <!-- JSON -->
      <template v-else>
        <div class="json-head">
          <div>
            <h2>JSON</h2>
            <p class="muted json-path" :title="env.settingsPath">{{ env.settingsPath }}</p>
          </div>
          <div class="row-control">
            <button @click="api.revealSettingsFile().catch((e) => showToast(errorMessage(e), 'error'))">Reveal</button>
            <button @click="importJson"><Icon name="import" /> Import</button>
            <button @click="exportJson"><Icon name="export" /> Export</button>
            <button v-if="jsonDirty" class="ghost" @click="revertJson">Revert</button>
            <button class="primary" :disabled="!jsonDirty || jsonBusy" @click="saveJson">Save</button>
          </div>
        </div>

        <div v-if="jsonError" class="notice bad">
          <Icon name="info" />
          <div><strong>{{ jsonError }}</strong></div>
        </div>

        <div class="json-wrap" @keydown="onJsonKeydown">
          <button class="json-copy" @click="copyJson"><Icon name="copy" /> Copy</button>
          <JsonEditor v-model="json" :error-line="jsonErrorLine" />
        </div>
      </template>
      </div>
    </div>
  </div>
</template>
