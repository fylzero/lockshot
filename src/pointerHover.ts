import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/*
 * Hover for the floating windows beside the editor (macOS): the tools, the
 * zoom bar, the file icon and its menu. They never take the keyboard, so
 * shortcuts keep going to the editor, and WebKit doesn't apply CSS :hover in
 * non-key windows and fires erratic mousemove/mouseout/mouseleave events
 * across transparent gaps and overlapping child windows.
 *
 * So Rust/AppKit (follow_pointer in toolbar.rs) is the single source of truth
 * for the pointer's position in each floating window:
 *
 * - The element under the pointer and its ancestors get `data-pointer-over`,
 *   which styles.css uses in place of :hover inside `.panel-page` windows
 *   (clicking a button in a non-key `accept_first_mouse` window latches
 *   WebKit's native :hover onto that button and never clears it when the
 *   pointer leaves). An attribute, not a class, because Vue overwrites bound
 *   class lists.
 * - Elements the pointer enters or leaves receive synthetic mouseenter and
 *   mouseleave events, which drive hover menus like the Format submenu.
 * - WebKit's own trusted mouseenter/mouseleave are suppressed in capture phase
 *   so crossing transparent gaps never fights the tracked pointer position.
 */

const POINTER_EVENT = "panel-pointer";
const ATTRIBUTE = "data-pointer-over";

let under: Element[] = [];

/** Mark what's under (x, y) as hovered, and send mouseenter and mouseleave where it changed. */
function hoverAt(x: number, y: number) {
  const inside = x >= 0 && y >= 0 && x < innerWidth && y < innerHeight;
  const hit = inside ? document.elementFromPoint(x, y) : null;
  const next: Element[] = [];
  for (let el = hit; el && el !== document.body && el !== document.documentElement; el = el.parentElement) next.unshift(el);
  const init = { clientX: x, clientY: y };
  for (const el of under) {
    if (next.includes(el)) continue;
    el.removeAttribute(ATTRIBUTE);
    if (el.isConnected) el.dispatchEvent(new MouseEvent("mouseleave", init));
  }
  for (const el of next) {
    if (under.includes(el)) continue;
    el.setAttribute(ATTRIBUTE, "");
    el.dispatchEvent(new MouseEvent("mouseenter", init));
  }
  under = next;
}

/** Ignore WebKit's flaky native mouseenter/mouseleave in non-key transparent windows. */
function suppressNativeHover(event: MouseEvent) {
  if (event.isTrusted) event.stopImmediatePropagation();
}

/** Forget what was under the pointer, as when a menu closes and its items go. */
export function clearPointerHover() {
  for (const el of under) el.removeAttribute(ATTRIBUTE);
  under = [];
}

/** Start working out hover for this page from Rust's pointer stream. */
export async function followPointer(): Promise<UnlistenFn> {
  window.addEventListener("mouseenter", suppressNativeHover, true);
  window.addEventListener("mouseleave", suppressNativeHover, true);
  const unlisten = await listen<[number, number]>(POINTER_EVENT, ({ payload }) => hoverAt(payload[0], payload[1]));
  return () => {
    unlisten();
    window.removeEventListener("mouseenter", suppressNativeHover, true);
    window.removeEventListener("mouseleave", suppressNativeHover, true);
    clearPointerHover();
  };
}
