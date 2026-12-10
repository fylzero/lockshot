<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import Icon from "./Icon.vue";
import { modKey } from "../platform";
import type { RedactMode, TextOutline, Tool } from "../annotate";
import {
  ARROW_TOOL,
  COLORS,
  OTHER_TOOLS,
  OUTLINES,
  REDACT_MODES,
  REDACT_TOOL,
  SHAPE_TOOLS,
  SIZES,
  type ToolbarAction,
  type ToolbarState,
} from "../toolbar";

/*
 * The editor's tool column, in the editor or in the floating toolbar window.
 * It shows `state` and reports presses as actions; the editor does the rest.
 * Its menus are its own, so they open and close the same in either place.
 */
const props = defineProps<{ state: ToolbarState }>();
const emit = defineEmits<{ action: [action: ToolbarAction] }>();

type Menu = "shape" | "color" | "size" | "outline" | "redact";
const openMenu = ref<Menu | null>(null);
const root = ref<HTMLElement | null>(null);

const s = computed(() => props.state);
const currentShapeTool = computed(() => SHAPE_TOOLS.find((t) => t.id === s.value.shapeTool)!);
const currentRedact = computed(() => REDACT_MODES.find((m) => m.id === s.value.redactMode)!);
const outlineLabel = computed(() => OUTLINES.find((o) => o.id === s.value.textOutline)!.label);
const styleDisabled = computed(() => s.value.tool === "crop");
const outlineDisabled = computed(() => styleDisabled.value || !s.value.canOutline);

function closeOnOutside(event: PointerEvent) {
  const target = event.target as HTMLElement | null;
  if (!target?.closest(`[data-menu="${openMenu.value}"]`)) setMenu(null);
}

function closeOnEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  /* Escape closes the menu first; the editor's own Escape (deselect, cancel crop) waits for the next one. */
  event.stopPropagation();
  setMenu(null);
}

function setMenu(menu: Menu | null) {
  openMenu.value = menu;
  if (menu) {
    window.addEventListener("pointerdown", closeOnOutside, true);
    window.addEventListener("keydown", closeOnEscape, true);
  } else {
    window.removeEventListener("pointerdown", closeOnOutside, true);
    window.removeEventListener("keydown", closeOnEscape, true);
  }
}

function toggleMenu(menu: Menu) {
  setMenu(openMenu.value === menu ? null : menu);
}

watch(
  () => props.state.closeMenus,
  () => setMenu(null),
);
watch([styleDisabled, outlineDisabled], ([noStyle, noOutline]) => {
  if (noStyle && (openMenu.value === "color" || openMenu.value === "size")) setMenu(null);
  if (noOutline && openMenu.value === "outline") setMenu(null);
});
onBeforeUnmount(() => setMenu(null));

function act(action: ToolbarAction, close = true) {
  emit("action", action);
  if (close) setMenu(null);
}

function pickTool(tool: Tool) {
  act({ type: "tool", tool });
}

/* The drawing-tools and redact buttons also pick the tool they show, so one
   click can go straight to drawing without choosing from the menu. */
function pickAndToggle(tool: Tool, menu: "shape" | "redact") {
  emit("action", { type: "tool", tool });
  toggleMenu(menu);
}

function pickColor(color: string, close = true) {
  act({ type: "color", color }, close);
}

function pickSize(index: number) {
  act({ type: "size", index });
}

function pickOutline(outline: TextOutline) {
  act({ type: "outline", outline });
}

function pickRedact(mode: RedactMode) {
  act({ type: "redact", mode });
}

/* Clicking the toolbar mustn't take focus from the text box being typed in,
   or it would close before the new color or size reaches it. The custom
   color field still needs its own clicks. */
function onMouseDown(event: MouseEvent) {
  if ((event.target as HTMLElement).tagName !== "INPUT") event.preventDefault();
}

defineExpose({ root });
</script>

<template>
  <div ref="root" class="tool-island" @mousedown="onMouseDown">
    <div class="tool-group">
      <button
        class="tool"
        :class="{ active: s.tool === ARROW_TOOL.id }"
        :title="`${ARROW_TOOL.label} (${ARROW_TOOL.key})`"
        :aria-label="ARROW_TOOL.label"
        @click="pickTool(ARROW_TOOL.id)"
      >
        <Icon :name="ARROW_TOOL.id" />
      </button>
      <div class="tool-menu" data-menu="shape">
        <button
          class="tool menu-trigger"
          :class="{ active: s.tool === s.shapeTool, open: openMenu === 'shape' }"
          :title="`Drawing tools: ${currentShapeTool.label}`"
          aria-label="Drawing tools"
          aria-haspopup="menu"
          :aria-expanded="openMenu === 'shape'"
          @click="pickAndToggle(s.shapeTool, 'shape')"
        >
          <Icon :name="s.shapeTool" />
          <Icon name="chevron" class="chevron" />
        </button>
        <div v-if="openMenu === 'shape'" class="menu-pop" role="menu">
          <button
            v-for="t in SHAPE_TOOLS"
            :key="t.id"
            class="menu-item"
            :class="{ active: s.tool === t.id }"
            role="menuitemradio"
            :aria-checked="s.tool === t.id"
            @click="pickTool(t.id)"
          >
            <Icon :name="t.id" />
            <span>{{ t.label }}</span>
            <kbd>{{ t.key }}</kbd>
          </button>
        </div>
      </div>
      <template v-for="t in OTHER_TOOLS" :key="t.id">
        <button
          class="tool"
          :class="{ active: s.tool === t.id }"
          :title="`${t.label} (${t.key})`"
          :aria-label="t.label"
          @click="pickTool(t.id)"
        >
          <Icon :name="t.id" />
        </button>
        <div v-if="t.id === 'text'" class="tool-menu" data-menu="redact">
          <button
            class="tool menu-trigger"
            :class="{ active: s.tool === 'blur', open: openMenu === 'redact' }"
            :title="`Redact: ${currentRedact.label} (${REDACT_TOOL.key})`"
            aria-label="Redact"
            aria-haspopup="menu"
            :aria-expanded="openMenu === 'redact'"
            @click="pickAndToggle('blur', 'redact')"
          >
            <Icon v-if="s.redactMode === 'pixelate'" name="blur" />
            <span v-else class="redact-sample" :class="`redact-${s.redactMode}`" />
            <Icon name="chevron" class="chevron" />
          </button>
          <div v-if="openMenu === 'redact'" class="menu-pop" role="menu">
            <button
              v-for="m in REDACT_MODES"
              :key="m.id"
              class="menu-item"
              :class="{ active: s.tool === 'blur' && s.redactMode === m.id }"
              role="menuitemradio"
              :aria-checked="s.tool === 'blur' && s.redactMode === m.id"
              @click="pickRedact(m.id)"
            >
              <Icon v-if="m.id === 'pixelate'" name="blur" />
              <span v-else class="redact-sample" :class="`redact-${m.id}`" />
              <span>{{ m.label }}</span>
            </button>
          </div>
        </div>
      </template>
    </div>

    <!-- Style controls stay in place (disabled when not applicable) so the column never changes size. -->
    <span class="divider" />
    <div class="tool-group">
      <div class="tool-menu" data-menu="color">
        <button
          class="tool menu-trigger"
          :class="{ open: openMenu === 'color' }"
          :disabled="styleDisabled"
          :title="`Color ${s.color}`"
          aria-label="Color"
          aria-haspopup="menu"
          :aria-expanded="openMenu === 'color'"
          @click="toggleMenu('color')"
        >
          <span class="swatch-dot" :style="{ background: s.color }" />
          <Icon name="chevron" class="chevron" />
        </button>
        <div v-if="openMenu === 'color'" class="menu-pop swatch-grid" role="menu">
          <button
            v-for="c in COLORS"
            :key="c"
            class="swatch"
            :class="{ active: s.color === c }"
            :style="{ background: c }"
            :title="c"
            :aria-label="`Color ${c}`"
            @click="pickColor(c)"
          />
          <label class="swatch swatch-custom" :class="{ active: !COLORS.includes(s.color) }" title="Custom color">
            <input type="color" :value="s.color" @input="pickColor(($event.target as HTMLInputElement).value, false)" />
          </label>
        </div>
      </div>

      <div class="tool-menu" data-menu="size">
        <button
          class="tool menu-trigger"
          :class="{ open: openMenu === 'size' }"
          :disabled="styleDisabled"
          :title="`Size: ${SIZES[s.sizeIndex].label}`"
          aria-label="Size"
          aria-haspopup="menu"
          :aria-expanded="openMenu === 'size'"
          @click="toggleMenu('size')"
        >
          <span class="size-slot">
            <span class="size-dot" :style="{ width: `${4 + s.sizeIndex * 2.5}px`, height: `${4 + s.sizeIndex * 2.5}px` }" />
          </span>
          <Icon name="chevron" class="chevron" />
        </button>
        <div v-if="openMenu === 'size'" class="menu-pop" role="menu">
          <button
            v-for="(size, i) in SIZES"
            :key="size.label"
            class="menu-item"
            :class="{ active: s.sizeIndex === i }"
            role="menuitemradio"
            :aria-checked="s.sizeIndex === i"
            @click="pickSize(i)"
          >
            <span class="size-slot">
              <span class="size-dot" :style="{ width: `${4 + i * 2.5}px`, height: `${4 + i * 2.5}px` }" />
            </span>
            <span>{{ size.label }}</span>
            <kbd>{{ i + 1 }}</kbd>
          </button>
        </div>
      </div>

      <div class="tool-menu" data-menu="outline">
        <button
          class="tool menu-trigger"
          :class="{ open: openMenu === 'outline' }"
          :disabled="outlineDisabled"
          :title="`Text outline: ${outlineLabel}`"
          aria-label="Text outline"
          aria-haspopup="menu"
          :aria-expanded="openMenu === 'outline'"
          @click="toggleMenu('outline')"
        >
          <span class="outline-sample" :class="`outline-${s.textOutline}`" :style="{ color: s.color }">A</span>
          <Icon name="chevron" class="chevron" />
        </button>
        <div v-if="openMenu === 'outline'" class="menu-pop" role="menu">
          <span class="menu-label">Text outline</span>
          <button
            v-for="o in OUTLINES"
            :key="o.id"
            class="menu-item"
            :class="{ active: s.textOutline === o.id }"
            role="menuitemradio"
            :aria-checked="s.textOutline === o.id"
            @click="pickOutline(o.id)"
          >
            <span class="outline-sample" :class="`outline-${o.id}`" :style="{ color: s.color }">A</span>
            <span>{{ o.label }}</span>
          </button>
        </div>
      </div>
    </div>

    <span class="divider" />
    <div class="tool-group">
      <button class="tool" :disabled="!s.canUndo" :title="`Undo (${modKey}Z)`" aria-label="Undo" @click="act({ type: 'undo' })">
        <Icon name="undo" />
      </button>
      <button class="tool" :disabled="!s.canRedo" :title="`Redo (${modKey}⇧Z)`" aria-label="Redo" @click="act({ type: 'redo' })">
        <Icon name="redo" />
      </button>
      <!-- One reset for everything, always there (disabled until there's something to clear),
           so the column never changes size. A selected annotation goes with the Delete key. -->
      <button
        class="tool"
        :disabled="!s.canReset"
        title="Remove every annotation and the crop"
        aria-label="Reset"
        @click="act({ type: 'reset' })"
      >
        <Icon name="trash" />
      </button>
    </div>
  </div>
</template>
