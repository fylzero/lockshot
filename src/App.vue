<script setup lang="ts">
import { getVersion } from "@tauri-apps/api/app";
import { emit as emitEvent, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import TabBar from "./components/TabBar.vue";
import TopBarIsland from "./components/TopBarIsland.vue";
import { useTabs } from "./tabs";
import { isMac } from "./platform";
import Modal from "./components/Modal.vue";
import { useUpdater } from "./composables/useUpdater";
import { api, errorMessage } from "./api";
import { formatAccelerator } from "./hotkeys";
import {
  OPENABLE_EXTENSIONS,
  captures,
  defaultCaptureName,
  dismissToast,
  env,
  loadSettings,
  openCapture,
  screenAllowed,
  settings,
  showToast,
  toast,
  floating,
  syncFloating,
} from "./store";
import {
  PANEL_ACTION,
  PANEL_FLOATING,
  PANEL_HELLO,
  PANEL_MENU_OPEN,
  PANEL_STATE,
  type Floating,
  type Panel,
  type TopBarAction,
  type TopBarState,
} from "./toolbar";
import { toastLayerClass } from "./toastPosition";
import type { CaptureMode, CaptureReady, Settings } from "./types";

const GITHUB_URL = "https://github.com/fylzero/lockshot";
const CAPTURE_ITEMS: { mode: CaptureMode; label: string }[] = [
  { mode: "area", label: "Capture area" },
  { mode: "window", label: "Capture window" },
  { mode: "scroll", label: "Scrolling capture" },
  { mode: "screen", label: "Capture screen" },
];

const router = useRouter();
const route = useRoute();
const EditorView = defineAsyncComponent(() => import("./views/EditorView.vue"));

const { tabs, active: activeTab, activate: activateTab, close: closeTab } = useTabs(router, route);
/** Every view except Home/Onboarding and hidden /idle uses the slim floating top bar. */
const usesTopBar = computed(() => activeTab.value !== "home" && activeTab.value !== "idle");
const isIdle = computed(() => activeTab.value === "idle");

/* On macOS the editor's tools, zoom bar and file icon float on captures,
   while the top bar stays floating across captures, Settings and Change Log. */
if (isMac) {
  watch(
    () => [activeTab.value.startsWith("editor:"), usesTopBar.value] as const,
    ([editing, showTop]) => {
      void syncFloating(editing, showTop);
    },
    { immediate: true },
  );
}

/**
 * ⌘W / Ctrl+W: close the active tab, working back toward Home; on Home, hide
 * the window (Lockshot keeps running in the menu bar / tray).
 */
function closeActiveTabOrWindow() {
  if (activeTab.value === "home" || activeTab.value === "idle") void api.hideMain();
  else closeTab(activeTab.value);
}

/* macOS sends ⌘W through the menu; elsewhere the page sees Ctrl+W itself. */
function onWindowKeydown(event: KeyboardEvent) {
  if (isMac || !event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
  if (event.key.toLowerCase() !== "w") return;
  event.preventDefault();
  closeActiveTabOrWindow();
}

/** The capture whose editor tab is showing, if any. */
const activeCapture = computed(() => (route.name === "editor" ? String(route.params.id) : null));
const unlisten: UnlistenFn[] = [];

/* Window opacity and Background color in Appearance settings, for the stage behind the image. */
const shellStyle = computed(() => {
  const style: Record<string, string | number> = { "--editor-opacity": settings.value?.opacity ?? 1 };
  const hex = /^#([0-9a-f]{6})$/i.exec(settings.value?.backgroundColor ?? "")?.[1];
  if (hex) {
    const n = parseInt(hex, 16);
    style["--editor-rgb"] = `${(n >> 16) & 255} ${(n >> 8) & 255} ${n & 255}`;
  }
  return style;
});

const OPENABLE = new RegExp(`\\.(${OPENABLE_EXTENSIONS.join("|")})$`, "i");
const {
  status: updateStatus,
  statusText: updateStatusText,
  currentVersion,
  availableVersion,
  updateReady,
  busy: updateBusy,
  promptOpen,
  checkForUpdates,
  installUpdate,
  dismissPrompt,
  showPrompt,
  startAutoChecks,
} = useUpdater();

const appVersion = ref("");
void getVersion()
  .then((value) => {
    appVersion.value = value;
  })
  .catch(() => {});

const windowWidth = ref(typeof window !== "undefined" ? window.innerWidth : 1200);
const topCloseMenus = ref(0);

function syncWindowState() {
  windowWidth.value = window.innerWidth;
}

const topBarState = computed<TopBarState>(() => {
  const screenMax = typeof screen !== "undefined" && screen.availWidth ? screen.availWidth - 48 : 1200;
  /* When captures are open, keep only capture tabs in the pill — Settings and
     Change Log highlight their own icon/version button instead of adding a tab.
     When no captures are open (e.g. opened from the tray), show the active
     utility view so the pill still has a label and close × button. */
  const visibleTabs = captures.value.length > 0 ? tabs.value.filter((t) => t.kind === "editor") : tabs.value;
  return {
    tabs: visibleTabs.map((t) => ({
      id: t.id,
      title: t.title,
      kind: t.kind,
      captureId: t.capture?.id ?? null,
    })),
    active: activeTab.value,
    appVersion: appVersion.value,
    changelogActive: route.path === "/changelog",
    settingsActive: activeTab.value === "settings",
    updateReady: updateReady.value,
    availableVersion: availableVersion.value ?? null,
    screenAllowed: screenAllowed.value,
    captureItems: CAPTURE_ITEMS.map((item) => {
      const acc = settings.value?.hotkeys[item.mode];
      return {
        mode: item.mode,
        label: item.label,
        shortcut: acc ? formatAccelerator(acc, env.os) : "",
      };
    }),
    maxWidth: Math.min(Math.max(520, windowWidth.value), Math.max(520, screenMax)),
    closeMenus: topCloseMenus.value,
  };
});

function sendTopPanel() {
  if (!isMac || !usesTopBar.value) return;
  void emitEvent(PANEL_STATE, { panel: "top" as Panel, state: topBarState.value }).catch(() => {});
}

watch([topBarState, usesTopBar], sendTopPanel, { immediate: true });

async function onTopBarAction(action: TopBarAction) {
  switch (action.type) {
    case "activate":
      activateTab(action.id);
      break;
    case "close":
      closeTab(action.id);
      break;
    case "rename": {
      const cap = captures.value.find((c) => c.id === action.captureId);
      if (cap) cap.name = action.name.trim() || defaultCaptureName(cap);
      break;
    }
    case "copyName": {
      const cap = captures.value.find((c) => c.id === action.captureId);
      if (!cap) break;
      const text = action.withExtension ? `${cap.name}.${cap.format}` : cap.name;
      try {
        await writeText(text);
        showToast(`Copied "${text}".`);
      } catch (err) {
        showToast(`Could not copy name: ${errorMessage(err)}`, "error");
      }
      break;
    }
    case "capture":
      try {
        await api.capture(action.mode);
      } catch (err) {
        showToast(errorMessage(err), "error");
      }
      break;
    case "changelog":
      if (activeTab.value === "changelog" && captures.value.length > 0) closeTab("changelog");
      else void router.push("/changelog");
      break;
    case "github":
      try {
        await openUrl(GITHUB_URL);
      } catch {
        /* stay quiet if the OS cannot open the URL */
      }
      break;
    case "settings":
      if (activeTab.value === "settings" && captures.value.length > 0) closeTab("settings");
      else activateTab("settings");
      break;
    case "update":
      showPrompt();
      break;
    case "toggleMaximize":
      void getCurrentWindow().toggleMaximize().catch(() => {});
      break;
  }
}

function onWindowPointerDown(event: PointerEvent) {
  if (!(event.target as HTMLElement | null)?.closest(".top-bar-island")) {
    topCloseMenus.value++;
  }
}

/** Check for Updates… from the app/tray menu or the change log: always report back. */
async function checkForUpdatesNow() {
  if (activeTab.value === "idle") void router.replace("/");
  if (updateStatus.value === "checking") {
    showToast("Already checking for updates…");
    return;
  }
  if (updateStatus.value === "downloading" || updateStatus.value === "installing") {
    showPrompt();
    return;
  }
  await checkForUpdates({ prompt: true });
  if (updateStatus.value === "up-to-date") showToast("You're on the latest version.");
  else if (updateStatus.value === "error") showToast(updateStatusText.value, "error");
}

function onContextMenu(event: MouseEvent) {
  /* The webview's default menu (Reload, Inspect) only gets in the way. */
  const target = event.target as HTMLElement | null;
  if (!target?.closest("input, textarea")) event.preventDefault();
}

onMounted(async () => {
  window.addEventListener("contextmenu", onContextMenu);
  window.addEventListener("keydown", onWindowKeydown);
  window.addEventListener("pointerdown", onWindowPointerDown, true);
  window.addEventListener("resize", syncWindowState);
  void syncWindowState();
  try {
    unlisten.push(await getCurrentWindow().onResized(syncWindowState));
  } catch {
    /* Not running in Tauri (browser dev mock). */
  }
  unlisten.push(
    await listen<string>("navigate", (event) => {
      void api.takePendingRoute();
      void router.push(event.payload);
    }),
    /* Every capture or opened image gets a new editor tab. */
    await listen<CaptureReady>("capture-ready", (event) => {
      const doc = openCapture(event.payload);
      void router.push(`/editor/${doc.id}`);
    }),
    /* Drop an image file anywhere on the window to open it in the editor. */
    await getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type !== "drop") return;
      /* A drag-out from the export bar landing back on Lockshot. */
      if (event.payload.paths.some((p) => /[\\/]lockshot-drag[\\/]/.test(p))) return;
      const file = event.payload.paths.find((p) => OPENABLE.test(p));
      if (file) void api.openImage(file).catch((err) => showToast(errorMessage(err), "error"));
      else if (event.payload.paths.length) showToast("Lockshot opens PNG, JPG, GIF, BMP, TIFF and HEIC images.", "error");
    }),
    /* Save Without Editing toggled from the tray menu. */
    await listen<Settings>("settings-changed", (event) => {
      if (settings.value) settings.value = { ...event.payload, hotkeys: settings.value.hotkeys };
    }),
    await listen<Floating>(PANEL_FLOATING, (event) => {
      floating.value = event.payload;
    }),
    await listen<{ panel: Panel; action: TopBarAction }>(PANEL_ACTION, ({ payload }) => {
      if (payload.panel === "top") void onTopBarAction(payload.action);
    }),
    await listen<Panel>(PANEL_HELLO, ({ payload }) => {
      if (payload === "top") sendTopPanel();
    }),
    await listen<Panel>(PANEL_MENU_OPEN, ({ payload }) => {
      if (payload !== "top") topCloseMenus.value++;
    }),
    await listen("check-for-updates", () => void checkForUpdatesNow()),
    await listen("open-home-if-idle", () => {
      if (activeTab.value === "idle") void router.replace("/");
    }),
    await listen("close-tab-or-window", () => closeActiveTabOrWindow()),
    await listen<string>("capture-error", (event) => {
      showToast(event.payload, "error");
    }),
  );
  try {
    await loadSettings();
  } catch (err) {
    showToast(`Could not load settings: ${errorMessage(err)}`, "error");
  }
  /* Captures or routes requested before this page finished loading. */
  const pendingCaptures = await api.pendingCaptures().catch(() => []);
  let lastOpenedId: string | null = null;
  for (const cap of pendingCaptures) {
    lastOpenedId = openCapture(cap).id;
  }
  const pending = await api.takePendingRoute().catch(() => null);
  if (pending) void router.push(pending);
  else if (lastOpenedId) void router.push(`/editor/${lastOpenedId}`);
  else if (settings.value?.onboarded && "__TAURI_INTERNALS__" in window) void router.replace("/idle");
  /*
   * Look for a newer release now and every few hours. The tab bar shows an
   * icon; the prompt opens when the window is in front, and a notification
   * says so while Lockshot is only in the menu bar.
   */
  unlisten.push(startAutoChecks(() => settings.value?.autoCheckUpdates ?? true));
});

onBeforeUnmount(() => {
  window.removeEventListener("contextmenu", onContextMenu);
  window.removeEventListener("keydown", onWindowKeydown);
  window.removeEventListener("pointerdown", onWindowPointerDown, true);
  window.removeEventListener("resize", syncWindowState);
  unlisten.forEach((fn) => fn());
});
</script>

<template>
  <div class="shell" :class="{ 'see-through': (settings?.opacity ?? 1) < 1, idle: isIdle || !settings }" :style="shellStyle">
    <TabBar v-if="settings && activeTab === 'home'" />
    <div v-else-if="usesTopBar && !floating.top && !activeCapture" class="top-bar-dock-strip">
      <TopBarIsland :state="topBarState" inline @action="onTopBarAction" />
    </div>
    <TopBarIsland v-else-if="usesTopBar && !floating.top && activeCapture" :state="topBarState" @action="onTopBarAction" />

    <main v-if="settings" class="content" :class="{ 'editor-active': activeCapture }">
      <EditorView
        v-for="capture in captures"
        v-show="activeCapture === capture.id"
        :key="capture.id"
        :capture="capture"
        :active="activeCapture === capture.id"
      />
      <RouterView v-if="!activeCapture" />
    </main>

    <Modal v-if="promptOpen" title="Update available" @close="updateBusy ? undefined : dismissPrompt()">
      <p>Lockshot {{ availableVersion }} is available. You have {{ currentVersion }}.</p>
      <p
        v-if="updateStatus === 'downloading' || updateStatus === 'installing' || updateStatus === 'error'"
        class="muted"
        style="font-size: 12px"
      >
        {{ updateStatusText }}
      </p>
      <template #actions>
        <button class="ghost" type="button" :disabled="updateBusy" @click="dismissPrompt">Later</button>
        <button class="primary" type="button" :disabled="updateBusy" @click="installUpdate">Install and restart</button>
      </template>
    </Modal>

    <div class="toast-layer" :class="toastLayerClass(settings?.toastPosition)" aria-live="polite">
      <Transition name="toast">
        <div v-if="toast" :key="toast.id" class="toast" :class="{ error: toast.kind === 'error' }">
          <span>{{ toast.message }}</span>
          <button v-if="toast.action" class="toast-action" type="button" @click="toast.action.run(); dismissToast()">
            {{ toast.action.label }}
          </button>
          <button class="toast-close" type="button" aria-label="Dismiss" @click="dismissToast">
            <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
              <path
                d="M3.72 3.72a.75.75 0 0 1 1.06 0L8 6.94l3.22-3.22a.75.75 0 1 1 1.06 1.06L9.06 8l3.22 3.22a.75.75 0 1 1-1.06 1.06L8 9.06l-3.22 3.22a.75.75 0 0 1-1.06-1.06L6.94 8 3.72 4.78a.75.75 0 0 1 0-1.06Z"
              />
            </svg>
          </button>
        </div>
      </Transition>
    </div>
  </div>
</template>
