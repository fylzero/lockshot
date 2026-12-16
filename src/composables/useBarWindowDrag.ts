import { onBeforeUnmount } from "vue";
import { api } from "../api";

const DRAG_THRESHOLD = 4;

export interface BarWindowDragOptions {
  /** Selector for interactive controls that must never initiate a window drag (e.g. text inputs, sliders, menus). */
  ignoreSelector: string;
  /** Returns true for non-clickable surfaces where a single press should start dragging immediately (and double-click maximizes). */
  isImmediateTarget: (target: HTMLElement) => boolean;
  /** Called when the user double-clicks an immediate drag surface. */
  onToggleMaximize: () => void;
}

/**
 * Allows dragging the editor window from anywhere on a floating or docked bar:
 * immediate on non-clickable surfaces, and after a small drag threshold on
 * buttons/tabs so normal clicks and double-clicks keep working untouched.
 */
export function useBarWindowDrag(options: BarWindowDragOptions) {
  let dragDblClickAt: { x: number; y: number } | null = null;
  let pendingDrag: { x: number; y: number } | null = null;
  let suppressClickTimer: ReturnType<typeof setTimeout> | undefined;
  let suppressNextClick = false;

  function isImmediateDragTarget(event: MouseEvent) {
    const target = event.target as HTMLElement | null;
    if (!target) return false;
    return options.isImmediateTarget(target);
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
    if (!target || target.closest(options.ignoreSelector)) return;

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

    /* On buttons and tabs, wait for a small pointer move before starting a window drag
       so normal clicks and double-clicks keep working untouched. */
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
      options.onToggleMaximize();
    }
  }

  onBeforeUnmount(() => {
    clearPendingDrag();
    window.removeEventListener("mouseup", onDragMouseUp, true);
    window.removeEventListener("blur", onDragMouseUp);
    clearTimeout(suppressClickTimer);
  });

  return {
    onBarClickCapture,
    onBarMouseDown,
    onBarMouseUp,
  };
}
