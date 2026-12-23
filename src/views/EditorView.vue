<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { writeImage } from "@tauri-apps/plugin-clipboard-manager";
import { emit as emitEvent, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import Icon from "../components/Icon.vue";
import ToolIsland from "../components/ToolIsland.vue";
import ZoomBar from "../components/ZoomBar.vue";
import FilePanel from "../components/FilePanel.vue";
import { useExport } from "../composables/useExport";
import type { ExportFormat } from "../types";
import {
  bounds,
  canvasToPng,
  drawShape,
  hitTest,
  newId,
  normalize,
  stepTip,
  renderFinal,
  TEXT_FONT,
  TEXT_LINE_HEIGHT,
  translate,
  type Rect,
  type RedactMode,
  type Shape,
  type StepShape,
  textOutlineColor,
  textOutlineWidth,
  measureTextWidth,
  type TextOutline,
  type TextShape,
  type Tool,
} from "../annotate";
import { env, floating, saveSettingsSoon, settings, showToast, waitForFloating, type CaptureDoc } from "../store";
import {
  COLORS,
  DEFAULT_TEXT_SIZE,
  MAX_TEXT_SIZE,
  MAX_ZOOM,
  MIN_TEXT_SIZE,
  MIN_ZOOM,
  REDACT_MODES,
  SHAPE_TOOLS,
  SIZES,
  PANEL_ACTION,
  PANEL_HELLO,
  PANEL_MENU_OPEN,
  PANEL_STATE,
  TOOLS,
  type FileAction,
  type FileState,
  type Panel,
  type ToolbarAction,
  type ToolbarState,
  type ZoomAction,
  type ZoomState,
} from "../toolbar";

/*
 * One editor per open capture. App.vue keeps every one alive and shows the
 * active tab's, so annotations and undo history survive switching tabs.
 */
const props = defineProps<{ capture: CaptureDoc; active: boolean }>();
import { api, errorMessage } from "../api";
import { DEFAULT_DUPLICATE_HOTKEY, formatAccelerator, matchesAccelerator } from "../hotkeys";
import { loadBitmap } from "../pixels";
import { isMac } from "../platform";

/* The last shape, color, size and redact mode picked, kept across restarts.
   The tool itself always starts on Arrow for each new capture. */
const STYLE_KEY = "editorStyle";
function readStoredStyle() {
  let saved: Record<string, unknown> = {};
  try {
    saved = JSON.parse(localStorage.getItem(STYLE_KEY) ?? "{}") ?? {};
  } catch {
    /* fall back to the defaults */
  }
  const size = saved.size as number;
  return {
    shapeTool: SHAPE_TOOLS.find((t) => t.id === saved.shapeTool)?.id ?? null,
    color: typeof saved.color === "string" && /^#[0-9a-f]{6}$/i.test(saved.color) ? saved.color : null,
    size: Number.isInteger(size) && size >= 0 && size < SIZES.length ? size : null,
    redact: REDACT_MODES.find((m) => m.id === saved.redact)?.id ?? null,
  };
}
const storedStyle = readStoredStyle();
const tool = ref<Tool>("arrow");
const shapeTool = ref<Tool>(storedStyle.shapeTool ?? "line");
const color = ref<string>(storedStyle.color ?? COLORS[0]);
/* Medium by default: bold enough to read at a glance on a full-screen capture. */
const sizeIndex = ref<number>(storedStyle.size ?? 2);
const textOutline = ref<TextOutline>("auto");
const redactMode = ref<RedactMode>(storedStyle.redact ?? "pixelate");
watch([shapeTool, color, sizeIndex, redactMode], ([shape, c, size, redact]) => {
  try {
    localStorage.setItem(STYLE_KEY, JSON.stringify({ shapeTool: shape, color: c, size, redact }));
  } catch {
    /* only a convenience: the defaults still work */
  }
});
const shapes = shallowRef<Shape[]>([]);
const crop = ref<Rect | null>(null);
/** The crop being drawn while the Crop tool is on; Apply commits it. */
const pendingCrop = ref<Rect | null>(null);
const selectedIds = ref<number[]>([]);
const editing = ref<TextShape | null>(null);
const editingText = ref("");
const resizingText = ref<"edit" | "canvas" | null>(null);
const past = ref<{ shapes: Shape[]; crop: Rect | null }[]>([]);
const future = ref<{ shapes: Shape[]; crop: Rect | null }[]>([]);
/** Bumped to close the tool column's open menu, on a press elsewhere in the editor. */
const closeMenus = ref(0);
const canvasContextMenu = ref<HTMLElement | null>(null);
const canvasContextMenuPos = ref<{ x: number; y: number } | null>(null);

const image = shallowRef<ImageBitmap | null>(null);
const loadError = ref("");
const canvas = ref<HTMLCanvasElement | null>(null);
const stage = ref<HTMLDivElement | null>(null);
const textArea = ref<HTMLTextAreaElement | null>(null);

const dpr = ref(window.devicePixelRatio || 1);
/** 1 = one image pixel per device pixel. */
const zoom = ref(1);
const fitMode = ref(true);
/*
 * Keep each axis centered when scrollbars appear and while resizing, until the
 * user scrolls that axis themselves. Once an axis fits again with no scrollbar,
 * it goes back to centered for the next time it overflows.
 */
let centeredX = true;
let centeredY = true;
let lastStage = { cw: 0, ch: 0, sw: 0, sh: 0, left: 0, top: 0 };
/** Image point kept fixed at a viewport offset across a zoom change (null = stage center). */
let zoomCenter: { x: number | null; y: number | null; viewX: number | null; viewY: number | null } | null = null;

const width = computed(() => image.value?.width ?? 0);
const height = computed(() => image.value?.height ?? 0);
/**
 * Image pixels per size unit. SIZES are in screen points, so at 100% zoom an
 * annotation is the same size on every capture, large or small, Retina or 1x.
 * Tracks `window.devicePixelRatio` reactively when the window moves between
 * displays of different densities (e.g. Retina laptop + 1x external monitor).
 */
const cssScale = computed(() => zoom.value / dpr.value);
/** The part of the image on screen: the applied crop, or all of it while cropping. */
const view = computed<Rect>(() =>
  crop.value && tool.value !== "crop" ? crop.value : { x: 0, y: 0, w: width.value, h: height.value },
);
const outputSize = computed(() => {
  const r = tool.value === "crop" && pendingCrop.value ? pendingCrop.value : crop.value;
  return r ? { width: Math.round(r.w), height: Math.round(r.h) } : { width: width.value, height: height.value };
});
const selectedShapes = computed(() => shapes.value.filter((s) => selectedIds.value.includes(s.id)));
const selectedShape = computed(() => (selectedIds.value.length === 1 ? selectedShapes.value[0] ?? null : null));
const canOutline = computed(
  () => tool.value === "text" || !!editing.value || selectedShapes.value.some((s) => s.kind === "text"),
);
const duplicateHotkey = computed(() => settings.value?.duplicateHotkey ?? DEFAULT_DUPLICATE_HOTKEY);
const duplicateShortcutLabel = computed(() =>
  duplicateHotkey.value ? formatAccelerator(duplicateHotkey.value, env.os) : "",
);

function textSizePoints() {
  return settings.value?.textSize ?? DEFAULT_TEXT_SIZE;
}

function sizeFor(kind: "stroke" | "text" | "step") {
  const points = kind === "text" ? textSizePoints() : SIZES[sizeIndex.value][kind];
  return Math.round(points * dpr.value);
}

function clampTextSizePx(sizePx: number) {
  const min = Math.round(MIN_TEXT_SIZE * dpr.value);
  const max = Math.round(MAX_TEXT_SIZE * dpr.value);
  return Math.max(min, Math.min(max, Math.round(sizePx)));
}

function setTextSizePoints(points: number) {
  if (!settings.value) return;
  const clamped = Math.max(MIN_TEXT_SIZE, Math.min(MAX_TEXT_SIZE, Math.round(points)));
  if (settings.value.textSize === clamped) return;
  settings.value.textSize = clamped;
  saveSettingsSoon();
}

function rememberTextSize(sizePx: number) {
  setTextSizePoints(sizePx / dpr.value);
}

/* ---- Loading ---- */

/** The image has not been shown yet: size the window to it when it first is. */
let firstShow = false;

/** A new image is being opened: hidden until its window size and zoom are settled. */
const opening = ref(true);

watch(
  () => props.capture.id,
  (id) => {
    reset();
    image.value?.close();
    image.value = null;
    loadError.value = "";
    opening.value = true;
    if (!id) {
      opening.value = false;
      return;
    }
    const { width: w, height: h } = props.capture;
    loadBitmap(`image/${id}`, w, h)
      .then(async (bitmap) => {
        if (props.capture.id !== id) {
          bitmap.close();
          return;
        }
        image.value?.close();
        image.value = bitmap;
        firstShow = true;
        opening.value = true;
        await nextTick();
        /* A new tab's image often loads before the tab is switched to; it
        opens when the tab shows (the active watcher). */
        if (props.active) await openImage();
        else draw();
        if (settings.value?.copyOnCapture) void copy(true);
      })
      .catch(() => {
        if (props.capture.id === id) {
          loadError.value = "This capture is no longer available. Take a new one.";
          opening.value = false;
          void api.revealMain().catch(() => {});
        }
      });
  },
  { immediate: true },
);

/** Space around the image in CSS pixels, from Settings › Appearance. */
const gutter = computed(() => settings.value?.gutter ?? 0);
const padLeft = computed(() => gutter.value);
const padRight = computed(() => gutter.value);
const padTop = computed(() => gutter.value);
const padBottom = computed(() => gutter.value);
const stageStyle = computed(() => ({
  paddingTop: `${padTop.value}px`,
  paddingRight: `${padRight.value}px`,
  paddingBottom: `${padBottom.value}px`,
  paddingLeft: `${padLeft.value}px`,
}));

/** The space the image needs at 1:1, in CSS pixels, with the stage's padding. */
function actualSizeNeed() {
  return {
    w: Math.ceil(view.value.w / dpr.value) + padLeft.value + padRight.value,
    h: Math.ceil(view.value.h / dpr.value) + padTop.value + padBottom.value,
  };
}

/** The stage's outer size (scrollbars included), kept current by ResizeObserver. */
const stageSize = ref({ w: 0, h: 0 });

/** The stage's size, scrollbars included, so a scrollbar never counts as chrome. */
function stageBox() {
  const rect = stage.value!.getBoundingClientRect();
  return { w: Math.floor(rect.width), h: Math.floor(rect.height) };
}

function measureStage() {
  if (!stage.value) return;
  const box = stageBox();
  if (stageSize.value.w !== box.w || stageSize.value.h !== box.h) stageSize.value = box;
}

/**
 * True when the image at its current zoom fits inside the stage without
 * scrollbars. Hiding overflow when both axes fit avoids scrollbar hysteresis
 * when zooming back down to 1:1 from >100%.
 */
const stageFits = computed(() => {
  if (fitMode.value) return true;
  const { w, h } = stageSize.value;
  if (!w || !h || !view.value.w || !view.value.h) return false;
  const needW = Math.ceil(view.value.w * cssScale.value - 1e-6) + padLeft.value + padRight.value;
  const needH = Math.ceil(view.value.h * cssScale.value - 1e-6) + padTop.value + padBottom.value;
  return needW <= w && needH <= h;
});

/** Wait for the page to render a few frames, or give up after a moment. */
function nextFrames(count: number) {
  return new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, 150);
    const step = (left: number) =>
      requestAnimationFrame(() => {
        if (left <= 1) {
          clearTimeout(timer);
          resolve();
        } else step(left - 1);
      });
    step(count);
  });
}

/**
 * Show a newly loaded image at 1:1 (100%), with the window sized to hold it
 * and no scrollbars. Only an image too big for the window even at the
 * screen's size is fitted instead. It stays hidden until that is settled,
 * so it never flashes at another zoom first.
 */
async function openImage() {
  if (!firstShow) return;
  firstShow = false;
  syncDpr();
  opening.value = true;
  fitMode.value = false;
  zoom.value = 1;
  try {
    if (isMac) await waitForFloating();
    await nextTick();
    if (settings.value?.resizeWindowToCapture) {
      await sizeWindowToImage();
    } else if (settings.value?.editorPosition !== "last" || props.capture.fullScreen) {
      await api.placeMainWindow(props.capture.id).catch(() => {});
    }
    if (!stage.value) return;
    const need = actualSizeNeed();
    measureStage();
    const box = stageBox();
    if (props.capture.fullScreen) {
      fitMode.value = true;
      fit();
    } else if (settings.value?.alwaysActualSize || (need.w <= box.w && need.h <= box.h)) {
      setZoom(1);
    } else {
      fitMode.value = true;
      fit();
    }
    /* Paint the canvas synchronously before revealing canvas-wrap so the first
       visible frame already contains the screenshot instead of the stage
       background (issue #69). */
    await nextTick();
    cancelAnimationFrame(frame);
    paint();
  } finally {
    opening.value = false;
  }
  await nextTick();
  const el = stage.value;
  if (el) {
    if (settings.value?.alwaysActualSize && !props.capture.fullScreen) {
      /* A capture bigger than the window starts at the top left. */
      el.scrollTo(0, 0);
      centeredX = el.scrollWidth <= el.clientWidth;
      centeredY = el.scrollHeight <= el.clientHeight;
      recordStage(el);
    } else {
      centeredX = true;
      centeredY = true;
      centerStageScroll();
      if (fitMode.value) recordStage(el);
    }
  }
  await nextFrames(2);
  void api.revealMain().catch(() => {});
}

function reset() {
  shapes.value = [];
  crop.value = null;
  pendingCrop.value = null;
  selectedIds.value = [];
  past.value = [];
  future.value = [];
  editing.value = null;
  resizingText.value = null;
  canvasContextMenuPos.value = null;
  centeredX = true;
  centeredY = true;
  zoomCenter = null;
  lastStage = { cw: 0, ch: 0, sw: 0, sh: 0, left: 0, top: 0 };
}

/* ---- History ---- */

function commit(next: Shape[], nextCrop: Rect | null = crop.value) {
  past.value.push({ shapes: shapes.value, crop: crop.value });
  if (past.value.length > 200) past.value.shift();
  future.value = [];
  shapes.value = next;
  crop.value = nextCrop;
  draw();
}

function undo() {
  const prev = past.value.pop();
  if (!prev) return;
  future.value.push({ shapes: shapes.value, crop: crop.value });
  shapes.value = prev.shapes;
  crop.value = prev.crop;
  selectedIds.value = [];
  if (tool.value === "crop") pendingCrop.value = prev.crop && { ...prev.crop };
  draw();
}

function redo() {
  const next = future.value.pop();
  if (!next) return;
  past.value.push({ shapes: shapes.value, crop: crop.value });
  shapes.value = next.shapes;
  crop.value = next.crop;
  selectedIds.value = [];
  if (tool.value === "crop") pendingCrop.value = next.crop && { ...next.crop };
  draw();
}

function deleteSelected() {
  if (!selectedIds.value.length) return;
  const ids = new Set(selectedIds.value);
  commit(shapes.value.filter((s) => !ids.has(s.id)));
  selectedIds.value = [];
}

function duplicateSelected() {
  const selected = selectedShapes.value;
  if (!selected.length || tool.value === "crop") return;
  const step = Math.round(16 * dpr.value);
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const s of selected) {
    const b = bounds(s);
    minX = Math.min(minX, b.x);
    minY = Math.min(minY, b.y);
    maxX = Math.max(maxX, b.x + b.w);
    maxY = Math.max(maxY, b.y + b.h);
  }
  const v = view.value;
  const dx = maxX + step > v.x + v.w && minX - step >= v.x ? -step : step;
  const dy = maxY + step > v.y + v.h && minY - step >= v.y ? -step : step;
  let nextStep = Math.max(0, ...shapes.value.map((s) => (s.kind === "step" ? s.n : 0))) + 1;
  const clones = selected.map((s) => {
    const moved = translate(s, dx, dy);
    if (moved.kind === "step") {
      return { ...moved, id: newId(), n: nextStep++ };
    }
    return { ...moved, id: newId() };
  });
  commit([...shapes.value, ...clones]);
  selectedIds.value = clones.map((c) => c.id);
}

function clearAll() {
  if (!shapes.value.length && !crop.value) return;
  commit([], null);
  selectedIds.value = [];
  pendingCrop.value = null;
}

/* ---- Crop ---- */

let toolBeforeCrop: Tool = "arrow";

function applyCrop() {
  const r = pendingCrop.value;
  if (r && r.w >= 1 && r.h >= 1) {
    const x = Math.max(0, Math.round(r.x));
    const y = Math.max(0, Math.round(r.y));
    const next = {
      x,
      y,
      w: Math.max(1, Math.min(width.value - x, Math.round(r.w))),
      h: Math.max(1, Math.min(height.value - y, Math.round(r.h))),
    };
    const same = crop.value && (["x", "y", "w", "h"] as const).every((k) => crop.value![k] === next[k]);
    if (!same) commit(shapes.value, next);
  }
  tool.value = toolBeforeCrop;
}

function cancelCrop() {
  tool.value = toolBeforeCrop;
}

/* Room the Apply / Cancel pair needs inside the crop box, in CSS pixels. */
const CROP_ACTIONS = { w: 150, h: 40 };

/**
 * Where Apply and Cancel sit: inside the crop box's lower-right corner, or
 * just below it when the box is too small to hold them.
 */
const cropActionsStyle = computed(() => {
  const r = tool.value === "crop" ? pendingCrop.value : null;
  if (!r || r.w * cssScale.value < 4 || r.h * cssScale.value < 4) return null;
  const right = (r.x + r.w) * cssScale.value;
  const bottom = (r.y + r.h) * cssScale.value;
  const fits = r.w * cssScale.value >= CROP_ACTIONS.w && r.h * cssScale.value >= CROP_ACTIONS.h;
  return fits
    ? { left: `${right - 8}px`, top: `${bottom - 8}px`, transform: "translate(-100%, -100%)" }
    : { left: `${right}px`, top: `${bottom + 8}px`, transform: "translateX(-100%)" };
});

/* ---- Zoom ---- */

/** Fill the stage with the image, past 1:1 too, so it keeps fitting as the window grows. */
function fit() {
  centeredX = true;
  centeredY = true;
  /* A hidden tab's stage measures 0; it refits when it becomes visible. */
  if (!stage.value || !view.value.w) return;
  const box = stageBox();
  if (!box.w || !box.h) return;
  const availW = Math.max(50, box.w - padLeft.value - padRight.value) * dpr.value;
  const availH = Math.max(50, box.h - padTop.value - padBottom.value) * dpr.value;
  zoom.value = Math.min(MAX_ZOOM, availW / view.value.w, availH / view.value.h);
}

/* The smallest window, as tauri.conf.json sets it. */
const MIN_WINDOW = { width: 760, height: 520 };

/**
 * Size the window so the stage holds the image at 1:1. The page can come
 * out smaller than asked (the macOS title bar is not always counted), and
 * the toolbar wraps onto more rows in a narrow window, so after each resize
 * this measures what the page actually got and asks again for the
 * difference. It stops once the image fits or the screen gives no more room.
 */
async function sizeWindowToImage() {
  if (props.capture.fullScreen) {
    if (!stage.value || !view.value.w) return;
    const image = actualSizeNeed();
    const before = [window.innerWidth, window.innerHeight];
    const resized = await api.sizeMainWindow(image.w, image.h, props.capture.id).catch(() => false);
    if (resized) await windowResized(before);
    return;
  }
  let ask: { w: number; h: number } | null = null;
  for (let pass = 0; pass < 4; pass++) {
    if (!stage.value || !view.value.w) return;
    const image = actualSizeNeed();
    const box = stageBox();
    /* The page size that holds the image. */
    const need = {
      w: window.innerWidth - box.w + image.w,
      h: window.innerHeight - box.h + image.h,
    };
    const target = {
      w: Math.max(MIN_WINDOW.width, need.w),
      h: Math.max(MIN_WINDOW.height, need.h),
    };
    if (ask === null) {
      ask = target;
      if (ask.w === window.innerWidth && ask.h === window.innerHeight) {
        if (settings.value?.editorPosition !== "last") {
          await api.sizeMainWindow(ask.w, ask.h, props.capture.id).catch(() => {});
        }
        return;
      }
    } else {
      if (window.innerWidth >= need.w && window.innerHeight >= need.h) return;
      /* Ask for more by however much the page came up short. */
      ask = {
        w: ask.w + Math.max(0, need.w - window.innerWidth),
        h: ask.h + Math.max(0, need.h - window.innerHeight),
      };
    }
    const before = [window.innerWidth, window.innerHeight];
    await api.sizeMainWindow(ask.w, ask.h, props.capture.id).catch(() => {});
    await windowResized(before);
    /* The screen would not give it any more room: Fit takes over. */
    if (window.innerWidth === before[0] && window.innerHeight === before[1]) return;
  }
}

/** Wait for the window to change from `before` and lay out, or give up after a moment. */
function windowResized(before: number[]) {
  return new Promise<void>((resolve) => {
    const started = performance.now();
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      window.removeEventListener("resize", onResize);
      resolve();
    };
    const timer = setTimeout(finish, 400);
    const onResize = () => {
      if (window.innerWidth !== before[0] || window.innerHeight !== before[1]) {
        const rafTimer = setTimeout(finish, 32);
        requestAnimationFrame(() => {
          clearTimeout(rafTimer);
          finish();
        });
      }
    };
    window.addEventListener("resize", onResize);
    const check = () => {
      if (done) return;
      const changed = window.innerWidth !== before[0] || window.innerHeight !== before[1];
      if (changed || performance.now() - started > 400) {
        /* One more frame so the toolbar has wrapped at the new width. */
        requestAnimationFrame(finish);
      } else {
        requestAnimationFrame(check);
      }
    };
    requestAnimationFrame(check);
  });
}

function recordStage(el: HTMLDivElement) {
  lastStage = {
    cw: el.clientWidth,
    ch: el.clientHeight,
    sw: el.scrollWidth,
    sh: el.scrollHeight,
    left: el.scrollLeft,
    top: el.scrollTop,
  };
}

function centerStageScroll() {
  const el = stage.value;
  if (!el || opening.value || !image.value || fitMode.value) return;
  if (!el.clientWidth || !el.clientHeight) return;

  const maxX = Math.max(0, el.scrollWidth - el.clientWidth);
  const maxY = Math.max(0, el.scrollHeight - el.clientHeight);

  if (maxX === 0) centeredX = true;
  else if (centeredX) el.scrollLeft = Math.round(maxX / 2);

  if (maxY === 0) centeredY = true;
  else if (centeredY) el.scrollTop = Math.round(maxY / 2);

  recordStage(el);
}

function onStageScroll() {
  closeCanvasContextMenu();
  const el = stage.value;
  if (!el || opening.value || fitMode.value) return;
  if (!el.clientWidth || !el.clientHeight) return;

  /* Ignore scroll events caused by a resize before ResizeObserver has run. */
  if (
    el.clientWidth !== lastStage.cw ||
    el.clientHeight !== lastStage.ch ||
    el.scrollWidth !== lastStage.sw ||
    el.scrollHeight !== lastStage.sh
  ) {
    return;
  }

  const maxX = Math.max(0, el.scrollWidth - el.clientWidth);
  const maxY = Math.max(0, el.scrollHeight - el.clientHeight);

  if (maxX === 0) centeredX = true;
  else if (el.scrollLeft !== lastStage.left) centeredX = false;

  if (maxY === 0) centeredY = true;
  else if (el.scrollTop !== lastStage.top) centeredY = false;

  lastStage.left = el.scrollLeft;
  lastStage.top = el.scrollTop;
}

function setZoom(next: number, anchor?: { clientX: number; clientY: number }) {
  const clamped = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, next));
  const el = stage.value;
  if (!opening.value && el && el.clientWidth && el.clientHeight && !zoomCenter) {
    const scale = cssScale.value;
    if (anchor && canvas.value) {
      const stageRect = el.getBoundingClientRect();
      const canvasRect = canvas.value.getBoundingClientRect();
      zoomCenter = {
        x: (anchor.clientX - canvasRect.left) / scale,
        y: (anchor.clientY - canvasRect.top) / scale,
        viewX: anchor.clientX - stageRect.left,
        viewY: anchor.clientY - stageRect.top,
      };
    } else {
      const maxX = Math.max(0, el.scrollWidth - el.clientWidth);
      const maxY = Math.max(0, el.scrollHeight - el.clientHeight);
      zoomCenter = {
        x: fitMode.value || maxX === 0 || centeredX ? null : (el.scrollLeft + el.clientWidth / 2 - padLeft.value) / scale,
        y: fitMode.value || maxY === 0 || centeredY ? null : (el.scrollTop + el.clientHeight / 2 - padTop.value) / scale,
        viewX: null,
        viewY: null,
      };
    }
    void nextTick(() => {
      const target = zoomCenter;
      zoomCenter = null;
      const stageEl = stage.value;
      if (!target || !stageEl || opening.value || fitMode.value || !stageEl.clientWidth || !stageEl.clientHeight) return;
      const newMaxX = Math.max(0, stageEl.scrollWidth - stageEl.clientWidth);
      const newMaxY = Math.max(0, stageEl.scrollHeight - stageEl.clientHeight);
      if (newMaxX === 0) {
        centeredX = true;
      } else if (target.x === null) {
        centeredX = true;
        stageEl.scrollLeft = Math.round(newMaxX / 2);
      } else {
        const vx = target.viewX ?? stageEl.clientWidth / 2;
        if (target.viewX !== null) centeredX = false;
        stageEl.scrollLeft = Math.round(
          Math.min(newMaxX, Math.max(0, padLeft.value + target.x * cssScale.value - vx)),
        );
      }
      if (newMaxY === 0) {
        centeredY = true;
      } else if (target.y === null) {
        centeredY = true;
        stageEl.scrollTop = Math.round(newMaxY / 2);
      } else {
        const vy = target.viewY ?? stageEl.clientHeight / 2;
        if (target.viewY !== null) centeredY = false;
        stageEl.scrollTop = Math.round(
          Math.min(newMaxY, Math.max(0, padTop.value + target.y * cssScale.value - vy)),
        );
      }
      recordStage(stageEl);
    });
  }
  fitMode.value = false;
  zoom.value = clamped;
}

/**
 * Subtle detent when wheel-zooming across 100%: land on exact 1:1 and absorb a
 * brief scroll budget before breaking through, while a fresh gesture leaves 1:1
 * immediately.
 */
const WHEEL_DETENT_BUDGET = 35;
const WHEEL_DETENT_IDLE_MS = 180;
let detentRemaining = 0;
let detentDir = 0;
let detentLastTime = 0;

function wheelZoom(dy: number, sensitivity: number, anchor?: { clientX: number; clientY: number }) {
  const now = performance.now();
  const dir = dy < 0 ? 1 : -1;
  const absDy = Math.abs(dy);

  if (zoom.value === 1 && detentRemaining > 0 && now - detentLastTime < WHEEL_DETENT_IDLE_MS && dir === detentDir) {
    detentLastTime = now;
    if (absDy <= detentRemaining) {
      detentRemaining -= absDy;
      return;
    }
    const leftover = (absDy - detentRemaining) * (dy < 0 ? -1 : 1);
    detentRemaining = 0;
    setZoom(zoom.value * Math.exp(-leftover * sensitivity), anchor);
    return;
  }

  detentRemaining = 0;
  const prev = zoom.value;
  const next = prev * Math.exp(-dy * sensitivity);
  const crossed = (prev < 1 && next >= 1) || (prev > 1 && next <= 1);
  const nearUnit = prev !== 1 && Math.abs(next - 1) < 0.008 && (dir > 0 ? prev < 1 : prev > 1);
  if (crossed || nearUnit) {
    setZoom(1, anchor);
    detentRemaining = WHEEL_DETENT_BUDGET;
    detentDir = dir;
    detentLastTime = now;
    return;
  }
  setZoom(next, anchor);
}

function onWheel(event: WheelEvent) {
  closeCanvasContextMenu();
  if (!(event.metaKey || event.ctrlKey || event.altKey)) return;
  event.preventDefault();
  if (event.deltaY === 0) return;
  /* Normalize line/page wheel deltas to pixels, then scale exponentially so
     trackpads (small deltas) and notched mice (large deltas) both feel smooth. */
  const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 120 : 1;
  const dy = Math.max(-100, Math.min(100, event.deltaY * unit));
  const isPinch = isMac && event.ctrlKey && !event.metaKey && !event.altKey;
  const sensitivity = isPinch ? 0.008 : 0.0025;
  wheelZoom(dy, sensitivity, { clientX: event.clientX, clientY: event.clientY });
}

let resizeObserver: ResizeObserver | undefined;

/* ---- Drawing ---- */

let frame = 0;
let draft: Shape | null = null;

function draw() {
  cancelAnimationFrame(frame);
  frame = requestAnimationFrame(paint);
}

function paint() {
  const img = image.value;
  const el = canvas.value;
  if (!img || !el) return;
  const v = view.value;
  const w = Math.max(1, Math.round(v.w));
  const h = Math.max(1, Math.round(v.h));
  if (el.width !== w) el.width = w;
  if (el.height !== h) el.height = h;
  const ctx = el.getContext("2d")!;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, el.width, el.height);
  ctx.translate(-v.x, -v.y);
  ctx.drawImage(img, 0, 0);
  for (const shape of shapes.value) {
    if (editing.value?.id === shape.id) continue;
    drawShape(ctx, shape);
  }
  if (draft) drawShape(ctx, draft);

  const line = Math.max(1, 1.5 / cssScale.value);
  const selected = selectedShapes.value;
  if (selected.length && !editing.value && tool.value !== "crop") {
    const pad = 4 / cssScale.value;
    ctx.save();
    ctx.setLineDash([6 / cssScale.value, 4 / cssScale.value]);
    ctx.lineWidth = line;
    ctx.strokeStyle = "#118777";
    for (const s of selected) {
      const b = bounds(s);
      ctx.strokeRect(b.x - pad, b.y - pad, b.w + pad * 2, b.h + pad * 2);
    }
    ctx.restore();
    const corner = selected.length === 1 ? resizeCorner(selected[0]) : null;
    if (corner) {
      /* Same look as the text box's resize dot. */
      const r = HANDLE_RADIUS / cssScale.value;
      ctx.save();
      ctx.shadowColor = "rgb(0 0 0 / 0.45)";
      ctx.shadowBlur = 4 / cssScale.value;
      ctx.shadowOffsetY = 1 / cssScale.value;
      ctx.beginPath();
      ctx.arc(corner.x, corner.y, r, 0, Math.PI * 2);
      ctx.fillStyle = "#118777";
      ctx.fill();
      ctx.shadowColor = "transparent";
      ctx.lineWidth = 2 / cssScale.value;
      ctx.strokeStyle = "#fff";
      ctx.stroke();
      ctx.restore();
    }
  }

  const shownCrop = tool.value === "crop" ? pendingCrop.value : null;
  if (shownCrop) {
    ctx.save();
    ctx.fillStyle = "rgb(0 0 0 / 0.55)";
    ctx.beginPath();
    ctx.rect(0, 0, img.width, img.height);
    ctx.rect(shownCrop.x, shownCrop.y, shownCrop.w, shownCrop.h);
    ctx.fill("evenodd");
    ctx.lineWidth = line;
    ctx.strokeStyle = "#fff";
    ctx.setLineDash([6 / cssScale.value, 4 / cssScale.value]);
    ctx.strokeRect(shownCrop.x, shownCrop.y, shownCrop.w, shownCrop.h);
    ctx.restore();
  }
}

watch([shapes, crop, pendingCrop, selectedIds, tool, zoom], draw);

watch(
  () => [view.value.x, view.value.y, view.value.w, view.value.h],
  async () => {
    await nextTick();
    if (fitMode.value) fit();
    else centerStageScroll();
    draw();
  },
);

function toImage(event: PointerEvent | MouseEvent) {
  const rect = canvas.value!.getBoundingClientRect();
  const v = view.value;
  return {
    x: v.x + ((event.clientX - rect.left) / rect.width) * v.w,
    y: v.y + ((event.clientY - rect.top) / rect.height) * v.h,
  };
}

function clampToImage(p: { x: number; y: number }) {
  return { x: Math.min(width.value, Math.max(0, p.x)), y: Math.min(height.value, Math.max(0, p.y)) };
}

function topShapeAt(x: number, y: number) {
  const slop = 6 / cssScale.value;
  for (let i = shapes.value.length - 1; i >= 0; i--) {
    if (hitTest(shapes.value[i], x, y, slop)) return shapes.value[i];
  }
  return null;
}

function insideRect(r: Rect | null, p: { x: number; y: number }) {
  return !!r && p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h;
}

/* ---- Resize dot ---- */

/** Radius of the corner dot, in CSS pixels. */
const HANDLE_RADIUS = 6;

type ResizableShape = Extract<Shape, { x1: number }>;

function isResizable(shape: Shape | null): shape is ResizableShape {
  return !!shape && (["arrow", "line", "rect", "ellipse", "blur"] as string[]).includes(shape.kind);
}

/** Lines and arrows resize by an end; boxes and ellipses by a corner. */
function isSegment(shape: ResizableShape) {
  return shape.kind === "line" || shape.kind === "arrow";
}

/**
 * Where the resize dot sits: the bottom-right corner of a box, ellipse,
 * redact area or text, or the lower-right end of a line or arrow.
 */
function resizeCorner(shape: Shape | null) {
  if (shape?.kind === "step") return stepTip(shape);
  if (shape?.kind === "text") {
    const b = bounds(shape);
    return { x: b.x + b.w, y: b.y + b.h };
  }
  if (!isResizable(shape)) return null;
  if (isSegment(shape)) {
    return shape.x2 + shape.y2 >= shape.x1 + shape.y1 ? { x: shape.x2, y: shape.y2 } : { x: shape.x1, y: shape.y1 };
  }
  const r = normalize(shape.x1, shape.y1, shape.x2, shape.y2);
  return { x: r.x + r.w, y: r.y + r.h };
}

/** Whether `p` is on the selected shape's resize dot. */
function onResizeCorner(p: { x: number; y: number }) {
  if (editing.value || tool.value === "crop") return false;
  const c = resizeCorner(selectedShape.value);
  return !!c && Math.hypot(p.x - c.x, p.y - c.y) * cssScale.value <= HANDLE_RADIUS + 4;
}

function toolCursor() {
  return tool.value === "text" ? "text" : "crosshair";
}

let drag: {
  start: { x: number; y: number };
  moved: boolean;
  /** Set while resizing a single annotation (corner, text scale, or stamp tip). */
  original?: Shape;
  /** Set when moving one or more selected annotations. */
  originals?: Shape[];
  /** When plain-clicking inside a multi-selection, narrow to this id if not dragged. */
  narrowToId?: number;
  /** Set while the Crop tool is drawing or moving the pending crop. */
  crop?: { mode: "draw" | "move"; before: Rect | null };
  /** Set while the resize dot is dragged: the point that stays put (a box's
      top-left corner or a line's other end), and for a line which end moves. */
  corner?: { x: number; y: number; end?: "start" | "end" };
  /** Set while the resize dot scales a text: its height when the drag began. */
  textHeight?: number;
  /** The highlighter's freehand path, kept while Shift straightens the stroke. */
  path?: number[];
  /** Set while a stamp's cone tip is dragged to point somewhere else. */
  tip?: boolean;
} | null = null;

function closeCanvasContextMenu() {
  canvasContextMenuPos.value = null;
}

function onCanvasContextMenu(event: MouseEvent) {
  if (!image.value || editing.value || tool.value === "crop") {
    closeCanvasContextMenu();
    return;
  }
  const p = toImage(event);
  const hit = topShapeAt(p.x, p.y);
  if (!hit) {
    closeCanvasContextMenu();
    return;
  }
  closeMenus.value++;
  if (!selectedIds.value.includes(hit.id)) {
    selectedIds.value = [hit.id];
    applyStyleFrom(hit);
    draw();
  }
  canvasContextMenuPos.value = { x: event.clientX, y: event.clientY };
  void nextTick(() => {
    const el = canvasContextMenu.value;
    const pos = canvasContextMenuPos.value;
    if (!el || !pos) return;
    const rect = el.getBoundingClientRect();
    const x = Math.max(8, Math.min(pos.x, window.innerWidth - rect.width - 8));
    const y = Math.max(8, Math.min(pos.y, window.innerHeight - rect.height - 8));
    canvasContextMenuPos.value = { x, y };
  });
}

function contextDuplicate() {
  closeCanvasContextMenu();
  duplicateSelected();
}

function contextDelete() {
  closeCanvasContextMenu();
  deleteSelected();
}

function onPointerDown(event: PointerEvent) {
  if (event.button !== 0 || !image.value) return;
  /* Keep the browser from moving focus to the canvas, which would blur the
     text box this click may be about to open. */
  event.preventDefault();
  closeMenus.value++;
  closeCanvasContextMenu();
  if (editing.value) {
    finishText();
    return;
  }
  const p = toImage(event);
  canvas.value!.setPointerCapture(event.pointerId);

  if (tool.value === "crop") {
    const before = pendingCrop.value && { ...pendingCrop.value };
    if (insideRect(pendingCrop.value, p)) {
      drag = { start: p, moved: false, crop: { mode: "move", before } };
    } else {
      const c = clampToImage(p);
      pendingCrop.value = { x: c.x, y: c.y, w: 0, h: 0 };
      drag = { start: p, moved: false, crop: { mode: "draw", before } };
    }
    return;
  }

  const selected = selectedShape.value;
  if (selected?.kind === "step" && onResizeCorner(p)) {
    drag = { start: p, moved: false, original: selected, tip: true };
    return;
  }
  if (selected?.kind === "text" && onResizeCorner(p)) {
    resizingText.value = "canvas";
    drag = { start: p, moved: false, original: selected, corner: { x: selected.x, y: selected.y }, textHeight: bounds(selected).h };
    return;
  }
  if (isResizable(selected) && onResizeCorner(p)) {
    let corner: NonNullable<NonNullable<typeof drag>["corner"]>;
    if (isSegment(selected)) {
      const c = resizeCorner(selected)!;
      const movesEnd = c.x === selected.x2 && c.y === selected.y2;
      corner = movesEnd
        ? { x: selected.x1, y: selected.y1, end: "end" }
        : { x: selected.x2, y: selected.y2, end: "start" };
    } else {
      const r = normalize(selected.x1, selected.y1, selected.x2, selected.y2);
      corner = { x: r.x, y: r.y };
    }
    drag = { start: p, moved: false, original: selected, corner };
    return;
  }

  /* Any tool grabs an annotation under the pointer: a click selects it,
     Cmd/Ctrl+click toggles it in a multi-selection, and a drag moves it. */
  const multi = event.metaKey || event.ctrlKey;
  const hit = topShapeAt(p.x, p.y);
  if (hit) {
    if (multi) {
      if (selectedIds.value.includes(hit.id)) {
        selectedIds.value = selectedIds.value.filter((id) => id !== hit.id);
        draw();
        return;
      }
      selectedIds.value = [...selectedIds.value, hit.id];
      applyStyleFrom(hit);
      drag = { start: p, moved: false, originals: selectedShapes.value };
      draw();
      return;
    }
    if (selectedIds.value.includes(hit.id) && selectedIds.value.length > 1) {
      drag = { start: p, moved: false, originals: selectedShapes.value, narrowToId: hit.id };
      draw();
      return;
    }
    selectedIds.value = [hit.id];
    applyStyleFrom(hit);
    drag = { start: p, moved: false, originals: [hit] };
    draw();
    return;
  }
  if (multi) return;
  selectedIds.value = [];

  switch (tool.value) {
    case "text":
      startText({
        id: newId(),
        kind: "text",
        color: color.value,
        size: sizeFor("text"),
        outline: textOutline.value,
        x: p.x,
        y: p.y - sizeFor("text") * 0.6,
        text: "",
      });
      return;
    case "step": {
      /* A click drops the stamp; dragging from it draws a cone to where
         the pointer lets go, pointing at the thing it numbers. */
      const n = Math.max(0, ...shapes.value.map((s) => (s.kind === "step" ? s.n : 0))) + 1;
      draft = { id: newId(), kind: "step", color: color.value, size: sizeFor("step"), x: p.x, y: p.y, n };
      break;
    }
    case "pen":
    case "highlighter":
      draft = { id: newId(), kind: tool.value, color: color.value, width: sizeFor("stroke"), points: [p.x, p.y] };
      break;
    default:
      draft = { id: newId(), kind: tool.value as "arrow", color: color.value, width: sizeFor("stroke"), x1: p.x, y1: p.y, x2: p.x, y2: p.y };
      if (tool.value === "blur") draft.redact = redactMode.value;
  }
  drag = { start: p, moved: false };
  if (draft.kind === "pen" || draft.kind === "highlighter") drag.path = [p.x, p.y];
  draw();
}

function onPointerMove(event: PointerEvent) {
  if (!drag) {
    if (canvas.value && image.value) {
      const p = toImage(event);
      const grab = tool.value === "crop" ? insideRect(pendingCrop.value, p) : !!topShapeAt(p.x, p.y);
      canvas.value.style.cursor = onResizeCorner(p) ? "nwse-resize" : grab ? "move" : toolCursor();
    }
    return;
  }
  let p = toImage(event);
  drag.moved ||= Math.hypot(p.x - drag.start.x, p.y - drag.start.y) * cssScale.value > 2;

  if (drag.crop) {
    if (drag.crop.mode === "move" && drag.crop.before) {
      const b = drag.crop.before;
      pendingCrop.value = {
        ...b,
        x: Math.min(width.value - b.w, Math.max(0, b.x + p.x - drag.start.x)),
        y: Math.min(height.value - b.h, Math.max(0, b.y + p.y - drag.start.y)),
      };
    } else {
      const c = clampToImage(p);
      const s = clampToImage(drag.start);
      pendingCrop.value = normalize(s.x, s.y, c.x, c.y);
    }
    return;
  }
  if (drag.corner && drag.textHeight && drag.original?.kind === "text") {
    /* Scale the text like the dot on the text box does: dragging down makes
       it bigger, with the top-left corner staying put. */
    if (!drag.moved) return;
    const original = drag.original;
    const h = Math.max(0, drag.textHeight + p.y - drag.start.y);
    const size = clampTextSizePx((original.size * h) / drag.textHeight);
    if (size === (shapes.value.find((s) => s.id === original.id) as TextShape | undefined)?.size) return;
    const resized = { ...original, size };
    shapes.value = shapes.value.map((s) => (s.id === resized.id ? resized : s));
    return;
  }
  if (drag.corner && isResizable(drag.original ?? null)) {
    if (!drag.moved) return;
    const original = drag.original as ResizableShape;
    const a = drag.corner;
    let dx = p.x - a.x;
    let dy = p.y - a.y;
    /* Resizing only moves the geometry: the stroke width stays the same. */
    if (a.end) {
      /* A line or arrow: the dragged end follows the pointer, the other
         stays put. Shift keeps it at 45° steps, as when drawing it. */
      let len = Math.hypot(dx, dy);
      let angle = Math.atan2(dy, dx);
      if (event.shiftKey) angle = Math.round(angle / (Math.PI / 4)) * (Math.PI / 4);
      len = Math.max(len, 4 / cssScale.value);
      const q = { x: a.x + Math.cos(angle) * len, y: a.y + Math.sin(angle) * len };
      const resized =
        a.end === "end" ? { ...original, x2: q.x, y2: q.y } : { ...original, x1: q.x, y1: q.y };
      shapes.value = shapes.value.map((s) => (s.id === resized.id ? resized : s));
      return;
    }
    /* Shift keeps the box square, as when drawing it. */
    if (event.shiftKey) {
      const side = Math.max(Math.abs(dx), Math.abs(dy));
      dx = Math.sign(dx || 1) * side;
      dy = Math.sign(dy || 1) * side;
    }
    /* Never let it shrink past a few screen pixels, or it would vanish. */
    const min = 4 / cssScale.value;
    if (Math.abs(dx) < min) dx = Math.sign(dx || 1) * min;
    if (Math.abs(dy) < min) dy = Math.sign(dy || 1) * min;
    const resized = { ...original, x1: a.x, y1: a.y, x2: a.x + dx, y2: a.y + dy };
    shapes.value = shapes.value.map((s) => (s.id === resized.id ? resized : s));
    return;
  }
  if (drag.tip && drag.original?.kind === "step") {
    if (!drag.moved) return;
    const aimed = { ...drag.original, ...aimStep(drag.original, p, event.shiftKey) };
    shapes.value = shapes.value.map((s) => (s.id === aimed.id ? aimed : s));
    return;
  }
  if (drag.originals) {
    if (!drag.moved) return;
    const dx = p.x - drag.start.x;
    const dy = p.y - drag.start.y;
    const byId = new Map(drag.originals.map((s) => [s.id, translate(s, dx, dy)]));
    shapes.value = shapes.value.map((s) => byId.get(s.id) ?? s);
    return;
  }
  if (!draft) return;
  if (draft.kind === "step") {
    if (drag.moved) Object.assign(draft, aimStep(draft, p, event.shiftKey));
  } else if ((draft.kind === "pen" || draft.kind === "highlighter") && drag.path) {
    /* Shift straightens the stroke from where it started: the highlighter
       always runs horizontally, the pen horizontally or vertically,
       whichever way the pointer has gone further. Letting go of Shift
       returns to the freehand path. */
    drag.path.push(p.x, p.y);
    const { x, y } = drag.start;
    const vertical = draft.kind === "pen" && Math.abs(p.y - y) > Math.abs(p.x - x);
    draft.points = !event.shiftKey ? [...drag.path] : vertical ? [x, y, x, p.y] : [x, y, p.x, y];
  } else if ("x2" in draft) {
    /* Shift keeps lines at 45° steps and boxes square. */
    if (event.shiftKey) {
      const dx = p.x - draft.x1;
      const dy = p.y - draft.y1;
      if (draft.kind === "arrow" || draft.kind === "line") {
        const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
        const len = Math.hypot(dx, dy);
        p = { x: draft.x1 + Math.cos(angle) * len, y: draft.y1 + Math.sin(angle) * len };
      } else {
        const side = Math.max(Math.abs(dx), Math.abs(dy));
        p = { x: draft.x1 + Math.sign(dx || 1) * side, y: draft.y1 + Math.sign(dy || 1) * side };
      }
    }
    draft.x2 = p.x;
    draft.y2 = p.y;
  }
  draw();
}

function onPointerUp() {
  if (!drag) return;
  const { moved, original, originals, narrowToId, crop: cropDrag, corner, textHeight } = drag;
  drag = null;
  if (resizingText.value === "canvas") resizingText.value = null;

  if (cropDrag) {
    const r = pendingCrop.value;
    /* A click, or a sliver too small to see, keeps the crop that was there. */
    if (cropDrag.mode === "draw" && !(r && r.w * cssScale.value > 4 && r.h * cssScale.value > 4)) {
      pendingCrop.value = cropDrag.before;
    }
    return;
  }
  if (originals) {
    if (moved) {
      /* The drag moved the shape(s) live; put the originals back so the
         history entry records where they started. */
      const now = shapes.value;
      const byId = new Map(originals.map((s) => [s.id, s]));
      shapes.value = now.map((s) => byId.get(s.id) ?? s);
      commit(now);
    } else if (narrowToId != null) {
      selectedIds.value = [narrowToId];
      const hit = originals.find((s) => s.id === narrowToId);
      if (hit) applyStyleFrom(hit);
    } else if (originals.length === 1 && tool.value === "text" && originals[0].kind === "text") {
      startText(originals[0]);
    }
    return;
  }
  if (original) {
    if (moved) {
      /* The drag resized the shape live; put the original back so the
         history entry records where it started. */
      const now = shapes.value;
      shapes.value = now.map((s) => (s.id === original.id ? original : s));
      commit(now);
      if (corner && textHeight && original.kind === "text") {
        const resized = now.find((s) => s.id === original.id);
        if (resized?.kind === "text") rememberTextSize(resized.size);
      }
    }
    return;
  }
  const shape = draft;
  draft = null;
  if (!shape) return;
  if (shape.kind === "step") {
    /* A cone too short to clear the circle is just a plain stamp. */
    if (!stepTip(shape)) {
      delete shape.tx;
      delete shape.ty;
    }
    commit([...shapes.value, shape]);
    return;
  }
  const tooSmall =
    "x2" in shape
      ? Math.hypot(shape.x2 - shape.x1, shape.y2 - shape.y1) * cssScale.value < 4
      : shape.kind !== "pen" && shape.kind !== "highlighter";
  if (tooSmall) {
    draw();
    return;
  }
  commit([...shapes.value, shape]);
}

/** The cone tip for a stamp aimed at `p`. Shift keeps it at 45° steps. */
function aimStep(shape: StepShape, p: { x: number; y: number }, snap: boolean) {
  if (!snap) return { tx: p.x, ty: p.y };
  const len = Math.hypot(p.x - shape.x, p.y - shape.y);
  const angle = Math.round(Math.atan2(p.y - shape.y, p.x - shape.x) / (Math.PI / 4)) * (Math.PI / 4);
  return { tx: shape.x + Math.cos(angle) * len, ty: shape.y + Math.sin(angle) * len };
}

/* ---- Style ---- */

/* Selecting a shape loads its color into the toolbar, and changing the
   color, size or outline restyles the selection (or the text being typed). */
function applyStyleFrom(shape: Shape) {
  if (shape.kind !== "blur") color.value = shape.color;
  else redactMode.value = shape.redact ?? "pixelate";
  if (shape.kind === "text") textOutline.value = shape.outline ?? "auto";
}

function restyleSelected(change: { color?: string; size?: number; outline?: TextOutline; redact?: RedactMode }) {
  const t = editing.value;
  if (t) {
    if (change.color) t.color = change.color;
    if (change.size != null) t.size = Math.round(SIZES[change.size].text * dpr.value);
    if (change.outline) t.outline = change.outline;
    return;
  }
  if (!selectedIds.value.length) return;
  const ids = new Set(selectedIds.value);
  commit(
    shapes.value.map((s) => {
      if (!ids.has(s.id)) return s;
      const next = { ...s } as Shape;
      if (change.color && next.kind !== "blur") next.color = change.color;
      if (change.outline && next.kind === "text") next.outline = change.outline;
      if (change.redact && next.kind === "blur") next.redact = change.redact;
      if (change.size != null) {
        const size = SIZES[change.size];
        if (next.kind === "text") next.size = Math.round(size.text * dpr.value);
        else if (next.kind === "step") next.size = Math.round(size.step * dpr.value);
        else next.width = Math.round(size.stroke * dpr.value);
      }
      return next;
    }),
  );
}

function pickTool(next: Tool) {
  tool.value = next;
  closeMenus.value++;
}

function pickColor(next: string) {
  color.value = next;
  restyleSelected({ color: next });
}

function pickSize(index: number) {
  sizeIndex.value = index;
  if (canOutline.value) setTextSizePoints(SIZES[index].text);
  restyleSelected({ size: index });
}

function pickOutline(next: TextOutline) {
  textOutline.value = next;
  restyleSelected({ outline: next });
}

function pickRedact(next: RedactMode) {
  tool.value = "blur";
  redactMode.value = next;
  restyleSelected({ redact: next });
}

/* A press anywhere in the editor but the tool column closes its menu, which
   also reaches the floating toolbar's. */
function onWindowPointerDown(event: PointerEvent) {
  /* The floating file icon's menu is in another window: any press here is outside it. */
  fileMenuOpen.value = false;
  const target = event.target as HTMLElement | null;
  if (!target?.closest(".canvas-context-menu")) closeCanvasContextMenu();
  if (!target?.closest(".tool-island, .file-corner")) closeMenus.value++;
}

/* Dragging empty gutter space around the image moves the editor window and its panels together. */
function onStageMouseDown(event: MouseEvent) {
  const el = stage.value;
  if (!el || editing.value || event.button !== 0 || event.detail !== 1 || event.target !== el) return;
  const rect = el.getBoundingClientRect();
  /* Do not hijack clicks on scrollbars. */
  if (event.clientX - rect.left >= el.clientWidth || event.clientY - rect.top >= el.clientHeight) return;
  event.preventDefault();
  void api.startWindowDrag().catch(() => {});
}

/* ---- The tool column, here or floating beside the window ---- */

const toolbarState = computed<ToolbarState>(() => ({
  tool: tool.value,
  shapeTool: shapeTool.value,
  color: color.value,
  sizeIndex: sizeIndex.value,
  textOutline: textOutline.value,
  redactMode: redactMode.value,
  canOutline: canOutline.value,
  canUndo: past.value.length > 0,
  canRedo: future.value.length > 0,
  canReset: shapes.value.length > 0 || !!crop.value,
  closeMenus: closeMenus.value,
}));

function onToolbarAction(action: ToolbarAction) {
  switch (action.type) {
    case "tool":
      tool.value = action.tool;
      break;
    case "color":
      pickColor(action.color);
      break;
    case "size":
      pickSize(action.index);
      break;
    case "outline":
      pickOutline(action.outline);
      break;
    case "redact":
      pickRedact(action.mode);
      break;
    case "undo":
      undo();
      break;
    case "redo":
      redo();
      break;
    case "reset":
      clearAll();
      break;
  }
}

/* ---- The zoom bar, here or floating below the window ---- */

const zoomState = computed<ZoomState>(() => ({
  zoom: zoom.value,
  percent: Math.round(zoom.value * 100),
  opening: opening.value,
  fit: fitMode.value,
  actual: !fitMode.value && zoom.value === 1,
  width: outputSize.value.width,
  height: outputSize.value.height,
}));

function onZoomAction(action: ZoomAction) {
  if (action.type === "out") setZoom(zoom.value / 1.25);
  else if (action.type === "in") setZoom(zoom.value * 1.25);
  else if (action.type === "set") setZoom(action.zoom);
  else if (action.type === "wheel") wheelZoom(action.dy, 0.0025);
  else if (action.type === "actual") setZoom(1);
  else if (action.type === "toggleMaximize") void getCurrentWindow().toggleMaximize().catch(() => {});
  else {
    fitMode.value = true;
    fit();
  }
}

/*
 * The floating panels (macOS) show the visible editor's tools and zoom and
 * send their presses here. They get their state before they float too, so
 * each can measure itself first.
 */
function sendPanel(panel: Panel) {
  if (!isMac || !props.active || !image.value || panel === "top") return;
  const state = panel === "tools" ? toolbarState.value : panel === "zoom" ? zoomState.value : fileState.value;
  void emitEvent(PANEL_STATE, { panel, state }).catch(() => {});
}
watch([toolbarState, () => props.active, image], () => sendPanel("tools"));
watch([zoomState, () => props.active, image], () => sendPanel("zoom"));
const unlisten: UnlistenFn[] = [];
void Promise.all([
  listen<{ panel: Panel; action: ToolbarAction | ZoomAction | FileAction }>(PANEL_ACTION, ({ payload }) => {
    if (!props.active || payload.panel === "top") return;
    if (payload.panel === "tools") onToolbarAction(payload.action as ToolbarAction);
    else if (payload.panel === "zoom") onZoomAction(payload.action as ZoomAction);
    else onFileAction(payload.action as FileAction);
  }),
  listen<Panel>(PANEL_HELLO, ({ payload }) => sendPanel(payload)),
  /* A floating panel opened a menu: only one menu at a time, so close the rest here. */
  listen<Panel>(PANEL_MENU_OPEN, ({ payload }) => {
    if (payload === "file") return;
    fileMenuOpen.value = false;
    insideFile.value?.close();
    /* Any other panel's menu closes the tools' too, wherever they are; the tools' own menu must stay. */
    if (payload !== "tools") closeMenus.value++;
  }),
])
  .then((fns) => unlisten.push(...fns))
  .catch(() => {});
onBeforeUnmount(() => unlisten.forEach((fn) => fn()));

/* ---- Text entry ---- */

const textBox = computed(() => {
  const t = editing.value;
  if (!t) return null;
  const fontSize = t.size * cssScale.value;
  const lines = editingText.value.split("\n");
  /* Hug the text: its real measured width (at least the "Text" placeholder),
     plus the outline on both sides, the dashed border and room for the caret. */
  const outline = textOutlineColor(t) ? textOutlineWidth(t.size) * cssScale.value : 0;
  const textWidth = Math.max(measureTextWidth(["Text"], fontSize), measureTextWidth(lines, fontSize));
  return {
    left: (t.x - view.value.x) * cssScale.value,
    top: (t.y - view.value.y) * cssScale.value,
    width: Math.ceil(textWidth + outline + 2 + Math.max(2, fontSize * 0.08)),
    height: lines.length * fontSize * TEXT_LINE_HEIGHT + 6,
    fontSize,
  };
});

const textStyle = computed(() => {
  const t = editing.value;
  const box = textBox.value;
  if (!t || !box) return {};
  const outline = textOutlineColor(t);
  return {
    left: `${box.left}px`,
    top: `${box.top}px`,
    fontSize: `${box.fontSize}px`,
    color: t.color,
    "--text-color": t.color,
    fontFamily: TEXT_FONT,
    lineHeight: String(TEXT_LINE_HEIGHT),
    width: `${box.width}px`,
    height: `${box.height}px`,
    WebkitTextStroke: outline ? `${textOutlineWidth(t.size) * cssScale.value}px ${outline}` : "0",
  };
});

const resizeHandleStyle = computed(() => {
  const box = textBox.value;
  if (!box) return {};
  return { left: `${box.left + box.width}px`, top: `${box.top + box.height}px` };
});

function startText(shape: TextShape) {
  /* A copy, so resizing and restyling never touch the shape in history. */
  editing.value = { ...shape };
  editingText.value = shape.text;
  draw();
  void nextTick(() => {
    textArea.value?.focus();
    textArea.value?.select();
  });
}

function finishText() {
  const t = editing.value;
  if (!t) return;
  editing.value = null;
  resize = null;
  if (resizingText.value === "edit") resizingText.value = null;
  const text = editingText.value.replace(/\s+$/, "");
  const exists = shapes.value.some((s) => s.id === t.id);
  if (!text) {
    if (exists) commit(shapes.value.filter((s) => s.id !== t.id));
    else draw();
    return;
  }
  const next = { ...t, text };
  commit(exists ? shapes.value.map((s) => (s.id === t.id ? next : s)) : [...shapes.value, next]);
  /* Leave it selected so the toolbar can still restyle it. */
  selectedIds.value = [t.id];
}

function onTextKey(event: KeyboardEvent) {
  if (event.key === "Escape" || (event.key === "Enter" && !event.shiftKey)) {
    event.preventDefault();
    finishText();
  }
  event.stopPropagation();
}

/* The dot on the text box's corner scales the text: dragging it down makes
   the text bigger, and the corner follows the pointer. */
let resize: { startY: number; startSize: number; startHeight: number; moved: boolean } | null = null;

const textSizeBadge = computed(() => {
  if (!resizingText.value) return null;
  let sizePx: number;
  let x: number;
  let y: number;
  if (resizingText.value === "edit") {
    const t = editing.value;
    const box = textBox.value;
    if (!t || !box) return null;
    sizePx = t.size;
    x = box.left + box.width;
    y = box.top + box.height;
  } else {
    const s = selectedShape.value;
    if (s?.kind !== "text") return null;
    const c = resizeCorner(s);
    if (!c) return null;
    sizePx = s.size;
    x = (c.x - view.value.x) * cssScale.value;
    y = (c.y - view.value.y) * cssScale.value;
  }
  const px = Math.max(MIN_TEXT_SIZE, Math.min(MAX_TEXT_SIZE, Math.round(sizePx / dpr.value)));
  const wrapW = view.value.w * cssScale.value;
  const wrapH = view.value.h * cssScale.value;
  const flipX = x + 70 > wrapW;
  const flipY = y + 36 > wrapH;
  return {
    label: `${px}px`,
    style: {
      left: `${x + (flipX ? -12 : 12)}px`,
      top: `${y + (flipY ? -12 : 12)}px`,
      transform: `translate(${flipX ? "-100%" : "0"}, ${flipY ? "-100%" : "0"})`,
    },
  };
});

function onResizeDown(event: PointerEvent) {
  const t = editing.value;
  if (event.button !== 0 || !t) return;
  event.preventDefault();
  event.stopPropagation();
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  const lines = editingText.value.split("\n").length;
  resize = { startY: event.clientY, startSize: t.size, startHeight: lines * t.size * TEXT_LINE_HEIGHT * cssScale.value, moved: false };
  resizingText.value = "edit";
}

function onResizeMove(event: PointerEvent) {
  const t = editing.value;
  if (!resize || !t) return;
  const h = Math.max(0, resize.startHeight + event.clientY - resize.startY);
  const next = clampTextSizePx((resize.startSize * h) / resize.startHeight);
  if (next !== t.size) {
    t.size = next;
    resize.moved = true;
  }
}

function onResizeUp() {
  const t = editing.value;
  if (resize?.moved && t) rememberTextSize(t.size);
  resize = null;
  if (resizingText.value === "edit") resizingText.value = null;
  textArea.value?.focus();
}

function onDoubleClick(event: MouseEvent) {
  if (tool.value === "crop") return;
  const p = toImage(event);
  const hit = topShapeAt(p.x, p.y);
  if (hit?.kind === "text") {
    selectedIds.value = [hit.id];
    startText(hit);
  }
}

/* ---- Output ---- */

async function renderPng() {
  if (!image.value) throw new Error("There is no capture to export.");
  if (editing.value) finishText();
  return canvasToPng(renderFinal(image.value, shapes.value, crop.value));
}

async function copy(quiet = false) {
  try {
    await writeImage(await renderPng());
    if (!quiet) showToast("Copied to the clipboard.");
  } catch (err) {
    showToast(`Could not copy: ${errorMessage(err)}`, "error");
  }
}

/** Picked in the file icon's menu; the icon drags out in it. */
const exportFormat = ref<ExportFormat>(props.capture.format);
/* Every new capture starts from the default format in Settings; keep capture.format in sync. */
watch(
  () => props.capture.id,
  () => {
    exportFormat.value = props.capture.format;
  },
);
watch(exportFormat, (next) => {
  props.capture.format = next;
});
/** Bumped on every edit, so the file icon knows when to write its file again. */
const revision = ref(0);
watch([shapes, crop, image], () => revision.value++);

/* ---- The file icon and its menu, here or floating right of the window ---- */

const exporter = useExport({
  capture: () => props.capture,
  render: renderPng,
  ready: () => !!image.value,
  format: exportFormat,
});

const fileState = computed<FileState>(() => ({
  name: props.capture.name,
  format: exportFormat.value,
  formats: env.formats,
  ready: !!image.value,
  active: props.active,
  typing: !!editing.value,
  saving: exporter.busy.value,
  revision: revision.value,
  closeMenus: closeMenus.value,
  menuOpen: fileMenuOpen.value,
}));

/** Render the image and write it for drag press `id`, wherever the icon was pressed. */
async function writeDragFile(id: string) {
  try {
    const png = await renderPng();
    await api.dragFile(png, { id, format: exportFormat.value, name: props.capture.name });
  } catch (err) {
    showToast(errorMessage(err), "error");
  }
}

/*
 * The floating icon's menu, in a window of its own beside the icon. It can't
 * take the keyboard or see presses in this window, so this opens and closes
 * it: a click on the icon toggles it; a press here, Escape, a pick in it, or
 * Lockshot losing focus closes it.
 */
const fileMenuOpen = ref(false);
/** The file icon and its menu, while drawn here. */
const insideFile = ref<InstanceType<typeof FilePanel> | null>(null);

function closeFileMenuOnEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  /* Don't let the editor also treat this Escape as "deselect" or "cancel crop". */
  event.stopPropagation();
  fileMenuOpen.value = false;
}

function closeFileMenu() {
  fileMenuOpen.value = false;
}

watch(fileMenuOpen, (open) => {
  /* Only one menu at a time: the floating panels close theirs. */
  if (open) void emitEvent(PANEL_MENU_OPEN, "file" satisfies Panel).catch(() => {});
  if (open) {
    window.addEventListener("keydown", closeFileMenuOnEscape, true);
    window.addEventListener("blur", closeFileMenu);
  } else {
    window.removeEventListener("keydown", closeFileMenuOnEscape, true);
    window.removeEventListener("blur", closeFileMenu);
  }
});
watch([closeMenus, () => floating.value.file, () => props.active, () => props.capture.id], closeFileMenu);
onBeforeUnmount(() => {
  /* Watchers stop before this, so take the listeners off here. */
  window.removeEventListener("keydown", closeFileMenuOnEscape, true);
  window.removeEventListener("blur", closeFileMenu);
});

function onFileAction(action: FileAction) {
  if (action.type === "menu") fileMenuOpen.value = !fileMenuOpen.value;
  else if (action.type === "closeMenu") closeFileMenu();
  else if (action.type === "write") void writeDragFile(action.id);
  else if (action.type === "save") void exporter.save();
  else if (action.type === "saveAs") void exporter.saveAs();
  else if (action.type === "copy") void copy();
  else if (env.formats.includes(action.format)) exportFormat.value = action.format;
}

watch([fileState, image], () => sendPanel("file"));

/* ---- Keyboard ---- */

function onKeyDown(event: KeyboardEvent) {
  /* Every open editor listens; only the visible one acts. */
  if (!props.active) return;
  const target = event.target as HTMLElement | null;
  if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT")) return;
  if (!image.value) return;
  const mod = event.metaKey || event.ctrlKey;
  const key = event.key.toLowerCase();

  if (key === "escape" && canvasContextMenuPos.value) {
    event.preventDefault();
    closeCanvasContextMenu();
    return;
  }

  if (mod && key === "z") {
    event.preventDefault();
    event.shiftKey ? redo() : undo();
  } else if (mod && key === "y") {
    event.preventDefault();
    redo();
  } else if (mod && key === "c") {
    event.preventDefault();
    void copy();
  } else if (mod && key === "s") {
    event.preventDefault();
    void (event.shiftKey ? exporter.saveAs() : exporter.save());
  } else if (mod && (key === "=" || key === "+")) {
    event.preventDefault();
    setZoom(zoom.value * 1.25);
  } else if (mod && key === "-") {
    event.preventDefault();
    setZoom(zoom.value / 1.25);
  } else if (mod && key === "0") {
    event.preventDefault();
    fitMode.value = true;
    fit();
  } else if (matchesAccelerator(event, duplicateHotkey.value)) {
    event.preventDefault();
    if (selectedIds.value.length && tool.value !== "crop") duplicateSelected();
  } else if (key === "escape") {
    if (tool.value === "crop") cancelCrop();
    else selectedIds.value = [];
  } else if (key === "enter" && tool.value === "crop") {
    event.preventDefault();
    applyCrop();
  } else if ((key === "delete" || key === "backspace") && selectedIds.value.length) {
    event.preventDefault();
    deleteSelected();
  } else if (!mod && !event.altKey) {
    const match = TOOLS.find((t) => t.key.toLowerCase() === key);
    if (match) pickTool(match.id);
    const n = Number(key);
    if (n >= 1 && n <= SIZES.length) pickSize(n - 1);
  }
}

watch(tool, (next, prev) => {
  if (editing.value) finishText();
  closeCanvasContextMenu();
  selectedIds.value = [];
  if (SHAPE_TOOLS.some((t) => t.id === next)) shapeTool.value = next;
  if (next === "crop") {
    toolBeforeCrop = prev;
    pendingCrop.value = crop.value && { ...crop.value };
  } else if (prev === "crop") {
    pendingCrop.value = null;
  }
  if (canvas.value) canvas.value.style.cursor = toolCursor();
});

watch(
  () => props.active,
  async (active) => {
    if (!active) return;
    await nextTick();
    if (firstShow) return openImage();
    if (fitMode.value) fit();
    else centerStageScroll();
    draw();
  },
);

let dprMedia: MediaQueryList | null = null;

function syncDpr() {
  const next = window.devicePixelRatio || 1;
  if (dpr.value !== next) dpr.value = next;
}

function watchDpr() {
  dprMedia?.removeEventListener("change", onDprChange);
  dprMedia = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
  dprMedia.addEventListener("change", onDprChange);
}

function onDprChange() {
  syncDpr();
  watchDpr();
  if (!props.active) return;
  if (fitMode.value) fit();
  else void nextTick(centerStageScroll);
  draw();
}

watch([closeMenus, () => props.active, () => props.capture.id], closeCanvasContextMenu);

onMounted(() => {
  window.addEventListener("keydown", onKeyDown);
  window.addEventListener("pointerdown", onWindowPointerDown, true);
  window.addEventListener("blur", closeCanvasContextMenu);
  watchDpr();
  measureStage();
  resizeObserver = new ResizeObserver(() => {
    syncDpr();
    measureStage();
    if (fitMode.value) fit();
    else centerStageScroll();
  });
  if (stage.value) resizeObserver.observe(stage.value);
});

watch(gutter, () => {
  if (fitMode.value) fit();
  else void nextTick(centerStageScroll);
});

watch(stage, (el, old) => {
  if (old) resizeObserver?.unobserve(old);
  if (el) resizeObserver?.observe(el);
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeyDown);
  window.removeEventListener("pointerdown", onWindowPointerDown, true);
  window.removeEventListener("blur", closeCanvasContextMenu);
  dprMedia?.removeEventListener("change", onDprChange);
  resizeObserver?.disconnect();
  cancelAnimationFrame(frame);
});
</script>

<template>
  <div class="editor">
    <div class="toolbar">
      <!-- Beside the window instead, on macOS, while there's room for it there. -->
      <ToolIsland v-if="!floating.tools" :state="toolbarState" @action="onToolbarAction" />
    </div>

    <div ref="stage" class="stage" :class="{ fitted: stageFits, loading: (!image || opening) && !loadError }" :style="stageStyle" @mousedown="onStageMouseDown" @scroll="onStageScroll" @wheel="onWheel">
      <p v-if="loadError" class="muted">{{ loadError }}</p>
      <div
        v-else-if="image"
        v-show="!opening"
        class="canvas-wrap"
        :style="{ width: `${view.w * cssScale}px`, height: `${view.h * cssScale}px` }"
      >
        <canvas
          ref="canvas"
          :style="{ width: `${view.w * cssScale}px`, height: `${view.h * cssScale}px`, cursor: 'crosshair' }"
          @pointerdown="onPointerDown"
          @pointermove="onPointerMove"
          @pointerup="onPointerUp"
          @pointercancel="onPointerUp"
          @dblclick="onDoubleClick"
          @contextmenu.prevent="onCanvasContextMenu"
        />
        <!-- Apply and Cancel ride in the crop box's lower-right corner. -->
        <div v-if="cropActionsStyle" class="crop-actions" :style="cropActionsStyle" @pointerdown.stop>
          <button class="primary" title="Apply the crop (Enter)" @click="applyCrop">
            <Icon name="check" />
            Apply
          </button>
          <button title="Leave the crop as it was (Esc)" @click="cancelCrop">Cancel</button>
        </div>
        <template v-if="editing">
          <textarea
            ref="textArea"
            v-model="editingText"
            class="text-entry"
            :style="textStyle"
            spellcheck="false"
            placeholder="Text"
            @keydown="onTextKey"
            @blur="finishText"
          />
          <span
            class="text-resize"
            :style="resizeHandleStyle"
            title="Drag up or down to resize the text"
            @pointerdown="onResizeDown"
            @pointermove="onResizeMove"
            @pointerup="onResizeUp"
            @pointercancel="onResizeUp"
          />
        </template>
        <span v-if="textSizeBadge" class="text-size-badge" :style="textSizeBadge.style" aria-hidden="true">
          {{ textSizeBadge.label }}
        </span>
      </div>
      <!-- Below the window instead, on macOS, while there's room for it there. -->
      <ZoomBar v-if="image && !opening && !floating.zoom" :state="zoomState" @action="onZoomAction" />
      <!-- Right of the window instead, on macOS, while there's room for it there. -->
      <FilePanel v-if="image && !opening && !floating.file" ref="insideFile" :state="fileState" @action="onFileAction" />
    </div>

    <div
      v-if="canvasContextMenuPos && selectedIds.length"
      ref="canvasContextMenu"
      class="menu-pop canvas-context-menu"
      :style="{ left: `${canvasContextMenuPos.x}px`, top: `${canvasContextMenuPos.y}px` }"
      role="menu"
    >
      <button class="menu-item" type="button" role="menuitem" @click="contextDuplicate">
        <Icon name="copy" />
        {{ selectedIds.length > 1 ? `Duplicate (${selectedIds.length})` : "Duplicate" }}
        <kbd v-if="duplicateShortcutLabel">{{ duplicateShortcutLabel }}</kbd>
      </button>
      <button class="menu-item danger" type="button" role="menuitem" @click="contextDelete">
        <Icon name="trash" />
        {{ selectedIds.length > 1 ? `Delete (${selectedIds.length})` : "Delete" }}
        <kbd>{{ isMac ? "⌫" : "Del" }}</kbd>
      </button>
    </div>
  </div>
</template>
