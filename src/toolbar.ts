import type { RedactMode, TextOutline, Tool } from "./annotate";
import type { CaptureMode, ExportFormat } from "./types";

/*
 * The editor's tool column. It draws in the editor, or on macOS in a window
 * of its own beside it (the floating toolbar), so what it shows and what a
 * press on it does travel as plain data: ToolbarState in, ToolbarAction out.
 */

/* Arrow, the most used, gets its own button, left of the shape tools. */
export const ARROW_TOOL = { id: "arrow" as Tool, label: "Arrow", key: "A" };
/* The other drawing tools share one button that shows whichever is picked and opens a menu of the rest. */
export const SHAPE_TOOLS: { id: Tool; label: string; key: string }[] = [
  { id: "line", label: "Line", key: "L" },
  { id: "rect", label: "Rectangle", key: "R" },
  { id: "ellipse", label: "Ellipse", key: "O" },
  { id: "pen", label: "Pen", key: "P" },
  { id: "highlighter", label: "Highlighter", key: "H" },
  { id: "step", label: "Numbered step", key: "N" },
];
export const OTHER_TOOLS: { id: Tool; label: string; key: string }[] = [
  { id: "text", label: "Text", key: "T" },
  { id: "crop", label: "Crop", key: "C" },
];
/* Redact has its own menu button, after Text, picking how it hides an area. */
export const REDACT_TOOL = { id: "blur" as Tool, label: "Redact", key: "B" };
export const TOOLS = [ARROW_TOOL, ...SHAPE_TOOLS, ...OTHER_TOOLS, REDACT_TOOL];
export const COLORS = ["#f5418c", "#e40010", "#fc7502", "#fef236", "#06e617", "#00caeb", "#a233ff", "#ffffff", "#000000"];
export const SIZES = [
  { label: "Extra small", stroke: 2, text: 16, step: 11 },
  { label: "Small", stroke: 4, text: 22, step: 14 },
  { label: "Medium", stroke: 7, text: 32, step: 18 },
  { label: "Large", stroke: 11, text: 46, step: 24 },
  { label: "Extra large", stroke: 16, text: 64, step: 32 },
];
/** Text size bounds and default, in screen points (matching `settings.textSize`). */
export const DEFAULT_TEXT_SIZE = 26;
export const MIN_TEXT_SIZE = 6;
export const MAX_TEXT_SIZE = 2000;
export const REDACT_MODES: { id: RedactMode; label: string }[] = [
  { id: "pixelate", label: "Pixelate" },
  { id: "white", label: "Redact white" },
  { id: "black", label: "Redact black" },
];
export const OUTLINES: { id: TextOutline; label: string }[] = [
  { id: "auto", label: "Automatic" },
  { id: "black", label: "Black" },
  { id: "white", label: "White" },
  { id: "none", label: "None" },
];

/** Everything the tool column shows. */
export interface ToolbarState {
  tool: Tool;
  shapeTool: Tool;
  color: string;
  sizeIndex: number;
  textOutline: TextOutline;
  redactMode: RedactMode;
  canOutline: boolean;
  canUndo: boolean;
  canRedo: boolean;
  canReset: boolean;
  /** Bumped when a press elsewhere in the editor should close an open menu. */
  closeMenus: number;
}

/** What a press on the tool column asks the editor to do. */
export type ToolbarAction =
  | { type: "tool"; tool: Tool }
  | { type: "color"; color: string }
  | { type: "size"; index: number }
  | { type: "outline"; outline: TextOutline }
  | { type: "redact"; mode: RedactMode }
  | { type: "undo" }
  | { type: "redo" }
  | { type: "reset" };

/** Zoom bounds shared between the editor and the zoom slider. */
export const MIN_ZOOM = 0.05;
export const MAX_ZOOM = 4;

const LOG_ZOOM_RATIO = Math.log(MAX_ZOOM / MIN_ZOOM);

/** Map a zoom factor to a normalized logarithmic slider position in [0, 1]. */
export function zoomToSlider(zoom: number): number {
  const clamped = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
  return Math.log(clamped / MIN_ZOOM) / LOG_ZOOM_RATIO;
}

/** Map a normalized logarithmic slider position in [0, 1] back to a zoom factor. */
export function sliderToZoom(pos: number): number {
  const clamped = Math.min(1, Math.max(0, pos));
  return MIN_ZOOM * Math.exp(clamped * LOG_ZOOM_RATIO);
}

/** What the zoom bar shows. */
export interface ZoomState {
  /** Exact zoom factor (e.g. 1 = 100%), for the slider. */
  zoom: number;
  /** The zoom, as a whole percentage. */
  percent: number;
  /** A new capture is opening: no zoom shown or lit up yet. */
  opening: boolean;
  fit: boolean;
  actual: boolean;
  /** The image's size in pixels, after any crop. */
  width: number;
  height: number;
}

export type ZoomAction =
  | { type: "out" }
  | { type: "in" }
  | { type: "set"; zoom: number }
  | { type: "wheel"; dy: number }
  | { type: "fit" }
  | { type: "actual" }
  | { type: "toggleMaximize" };

/** What the file icon and its menu show. */
export interface FileState {
  /** The file name, without the extension. */
  name: string;
  format: ExportFormat;
  /** The formats this system can write. */
  formats: ExportFormat[];
  /** The image has loaded and can be exported. */
  ready: boolean;
  /** The editor is the visible tab. */
  active: boolean;
  /** A text box is being typed in; rendering would end that. */
  typing: boolean;
  /** A save is under way. */
  saving: boolean;
  /** Bumped on every edit to the image. */
  revision: number;
  /** Bumped when a press elsewhere in the editor should close the menu. */
  closeMenus: number;
  /** The floating icon's menu is open (it draws in a window of its own). */
  menuOpen: boolean;
}

export type FileAction =
  /** Close the floating icon's menu. */
  | { type: "closeMenu" }
  /** The floating icon was clicked: the editor opens or closes its menu, beside its right edge. */
  | { type: "menu" }
  /** Write the image for the drag press `id` (see drag_out.rs). */
  | { type: "write"; id: string }
  | { type: "save" }
  | { type: "saveAs" }
  | { type: "copy" }
  | { type: "format"; format: ExportFormat };

/** One tab entry shown in the floating/docked top bar. */
export interface TopBarTab {
  id: string;
  title: string;
  kind: "editor" | "settings" | "changelog";
  captureId: string | null;
}

/** One capture mode item in the top bar's ⋮ menu. */
export interface TopBarCaptureItem {
  mode: CaptureMode;
  label: string;
  shortcut: string;
}

/** Everything the editor's floating top bar shows. */
export interface TopBarState {
  tabs: TopBarTab[];
  active: string;
  appVersion: string;
  changelogActive: boolean;
  settingsActive: boolean;
  updateReady: boolean;
  availableVersion: string | null;
  screenAllowed: boolean;
  captureItems: TopBarCaptureItem[];
  /** Maximum width in CSS pixels so the floating pill never overflows the screen. */
  maxWidth: number;
  /** Bumped when a press elsewhere in the editor should close an open menu. */
  closeMenus: number;
}

/** What a press or rename on the floating top bar asks the app to do. */
export type TopBarAction =
  | { type: "activate"; id: string }
  | { type: "close"; id: string }
  | { type: "rename"; captureId: string; name: string }
  | { type: "copyName"; captureId: string; withExtension: boolean }
  | { type: "capture"; mode: CaptureMode }
  | { type: "changelog" }
  | { type: "github" }
  | { type: "settings" }
  | { type: "update" }
  | { type: "toggleMaximize" };

/*
 * On macOS the tools, the zoom bar, the file icon and the top bar each float
 * in a window of their own beside the editor: the tools to its left, the zoom
 * bar below it, the file icon to its right, and the top bar above it. Rust
 * decides when each floats; the app/editor draws whichever doesn't.
 */
export type Panel = "tools" | "zoom" | "file" | "top";

/** Which panels float beside the editor (the rest sit inside it). */
export interface Floating {
  tools: boolean;
  zoom: boolean;
  file: boolean;
  top: boolean;
}

/** The visible editor sends each panel what to show: { panel, state }. */
export const PANEL_STATE = "panel-state";
/** A panel's window sends a press back: { panel, action }. */
export const PANEL_ACTION = "panel-action";
/** A panel's window asks for its state when it loads. */
export const PANEL_HELLO = "panel-hello";
/** Rust says which panels float: Floating. */
export const PANEL_FLOATING = "panel-floating";
/**
 * A menu opened in a floating panel (payload: the panel). Only one menu shows
 * at a time across the editor and its floating windows: the others close.
 */
export const PANEL_MENU_OPEN = "panel-menu-open";
