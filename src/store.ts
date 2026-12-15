import { reactive, ref, watch } from "vue";
import { api, errorMessage } from "./api";
import { themePreference } from "./theme";
import type { CaptureReady, ExportFormat, OsName, Settings, SystemShortcut } from "./types";
import { formatFilename } from "./filename";
import type { Floating } from "./toolbar";
import { systemClashes } from "./hotkeys";

export const settings = ref<Settings | null>(null);
export const env = reactive({
  defaultSaveDir: "",
  settingsPath: "",
  formats: [] as ExportFormat[],
  os: "macos" as OsName,
  hotkeyErrors: [] as string[],
});

/**
 * The OS's own screenshot shortcuts. Refreshed whenever the window comes
 * back to the front, so a warning about one clears as soon as the user has
 * turned it off in System Settings.
 */
export const systemShortcuts = ref<SystemShortcut[]>([]);

/**
 * Whether captures can run (false only on macOS without Screen Recording).
 * The capture buttons grey out while it's false. The permission cards keep
 * it current as they poll.
 */
export const screenAllowed = ref(true);

export async function refreshScreenAllowed() {
  try {
    screenAllowed.value = (await api.permissionStatus()).screen !== "denied";
  } catch {
    /* keep the last answer */
  }
}

/**
 * Re-read the OS's screenshot shortcuts. `keysFreed` says the caller just
 * freed some itself, so register the hotkeys again even though the list it
 * already stored shows no change.
 */
export async function refreshSystemShortcuts(keysFreed = false) {
  const before = clashKeys();
  try {
    systemShortcuts.value = await api.systemScreenshotShortcuts();
  } catch {
    systemShortcuts.value = [];
  }
  /* macOS just gave a key back: register again so it reaches Lockshot now. */
  const after = clashKeys();
  if (keysFreed || before.some((k) => !after.includes(k))) {
    try {
      env.hotkeyErrors = await api.reregisterHotkeys();
    } catch {
      /* The warning has cleared either way; a failure shows up as usual. */
    }
  }
}

function clashKeys() {
  return systemClashes(settings.value?.hotkeys, systemShortcuts.value).map((c) => c.accelerator);
}

if (typeof window !== "undefined") {
  window.addEventListener("focus", () => void refreshSystemShortcuts());
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") void refreshSystemShortcuts();
  });
}

/** A capture open in an editor tab, with the file name and export format it uses. */
export type CaptureDoc = CaptureReady & { name: string; takenAt: Date; format: ExportFormat };

/** Which of the editor's panels float in windows beside it (macOS, set by Rust) instead of sitting inside. */
export const floating = ref<Floating>({ tools: false, zoom: false, file: false, top: false });

let floatingSync: Promise<void> = Promise.resolve();

/** Ask Rust whether the editor's panels and floating top bar should float, keeping `floating` in sync. */
export function syncFloating(want: boolean, top = want) {
  floatingSync = api
    .toolbarWant(want, top)
    .then((next) => {
      floating.value = next;
    })
    .catch(() => {});
  return floatingSync;
}

/** Resolves once the latest floating-panel check has updated `floating`. */
export function waitForFloating() {
  return floatingSync;
}

/** Every open capture, in tab order. Each gets its own Editor tab. */
export const captures = ref<CaptureDoc[]>([]);

export const toast = ref<{
  id: number;
  message: string;
  kind: "info" | "error";
  action?: { label: string; run: () => void };
} | null>(null);
let toastTimer: ReturnType<typeof setTimeout> | undefined;

export function showToast(
  message: string,
  kind: "info" | "error" = "info",
  action?: { label: string; run: () => void },
) {
  clearTimeout(toastTimer);
  toast.value = { id: Date.now(), message, kind, action };
  /* Errors and toasts with a button (like Undo) stay long enough to act on. */
  const ms = action ? 10000 : kind === "error" ? 7000 : 4000;
  toastTimer = setTimeout(() => (toast.value = null), ms);
}

export function dismissToast() {
  clearTimeout(toastTimer);
  toast.value = null;
}

export async function loadSettings() {
  const boot = await api.bootstrap();
  env.defaultSaveDir = boot.defaultSaveDir;
  env.settingsPath = boot.settingsPath;
  env.formats = boot.formats;
  env.os = boot.os;
  env.hotkeyErrors = boot.hotkeyErrors;
  settings.value = boot.settings;
  themePreference.value = boot.settings.theme;
  void refreshSystemShortcuts();
  void refreshScreenAllowed();
}

let saveTimer: ReturnType<typeof setTimeout> | undefined;

/** Persist everything but hotkeys a moment after the last edit. */
export function saveSettingsSoon() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(async () => {
    if (!settings.value) return;
    try {
      const saved = await api.updateSettings(settings.value);
      settings.value = { ...saved, hotkeys: settings.value.hotkeys };
    } catch (err) {
      showToast(errorMessage(err), "error");
    }
  }, 300);
}

/* The native blur lives on the window, so push it whenever the setting changes. */
watch(
  () => settings.value?.blur,
  (blur) => {
    if (blur !== undefined) void api.setWindowBlur(Math.round(blur)).catch(() => undefined);
  },
);

watch(
  () => settings.value?.theme,
  (theme) => {
    if (theme) themePreference.value = theme;
  },
);

watch(
  () => settings.value?.multipleTabs,
  (allowed) => {
    if (allowed !== false || captures.value.length <= 1) return;
    /* Keep the most recent capture and release the rest when tabs are turned off. */
    const keep = captures.value[captures.value.length - 1];
    for (const prev of captures.value) {
      if (prev.id !== keep.id) void api.releaseCapture(prev.id).catch(() => undefined);
    }
    captures.value = [keep];
  },
);

/** The name a capture gets from the file name template in Settings, stamped with when it was taken. */
export function defaultCaptureName(capture: CaptureReady & { takenAt: Date }) {
  return formatFilename(settings.value?.filenameTemplate ?? "", capture.takenAt, capture);
}

/** Add a capture as a new editor tab (or replace existing captures when multiple tabs are off). */
export function openCapture(ready: CaptureReady): CaptureDoc {
  const existing = captures.value.find((c) => c.id === ready.id);
  if (existing) return existing;
  if (settings.value?.multipleTabs === false) {
    for (const prev of captures.value) {
      void api.releaseCapture(prev.id).catch(() => undefined);
    }
    captures.value = [];
  }
  const takenAt = new Date();
  const doc: CaptureDoc = {
    ...ready,
    takenAt,
    name: ready.name || defaultCaptureName({ ...ready, takenAt }),
    format: settings.value?.format ?? "png",
  };
  captures.value.push(doc);
  return doc;
}

/** Close a capture's tab and let Rust free its pixels. */
export function closeCapture(id: string) {
  captures.value = captures.value.filter((c) => c.id !== id);
  void api.releaseCapture(id).catch(() => undefined);
}

export const OPENABLE_EXTENSIONS = ["png", "jpg", "jpeg", "gif", "bmp", "tiff", "tif", "heic", "heif"];

/** Pick an image file and open it in the editor. */
export async function openImageFile() {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({
    title: "Open image",
    multiple: false,
    filters: [{ name: "Images", extensions: OPENABLE_EXTENSIONS }],
  });
  if (typeof picked !== "string") return;
  try {
    await api.openImage(picked);
  } catch (err) {
    showToast(errorMessage(err), "error");
  }
}
