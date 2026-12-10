import { computed, ref, type Ref } from "vue";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, errorMessage } from "../api";
import { env, settings, showToast, type CaptureDoc } from "../store";
import { ALL_FORMATS, FORMAT_INFO } from "../formats";
import { fileManagerName } from "../platform";
import type { ExportFormat } from "../types";

/**
 * Save and Save As for an editor's capture, in `format`. The editor runs
 * these for its file menu, wherever that menu is drawn, and for Cmd+S.
 */
export function useExport(options: {
  capture: () => CaptureDoc;
  render: () => Promise<Uint8Array>;
  ready: () => boolean;
  format: Ref<ExportFormat>;
}) {
  const { capture, render, ready, format } = options;
  const busy = ref(false);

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
    if (!ready() || busy.value) return;
    busy.value = true;
    try {
      const png = await render();
      const path = await api.saveImage(png, {
        format: format.value,
        dir: settings.value?.saveDir ?? "",
        name: capture().name,
      });
      savedToast(path);
    } catch (err) {
      showToast(errorMessage(err), "error");
    } finally {
      busy.value = false;
    }
  }

  async function saveAs() {
    if (!ready() || busy.value) return;
    const ext = format.value;
    const picked = await saveDialog({
      title: "Save screenshot",
      defaultPath: `${folder.value}${separator.value}${capture().name}.${ext}`,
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
      const png = await render();
      savedToast(await api.saveImage(png, { format: finalFormat, path }));
      format.value = finalFormat;
    } catch (err) {
      showToast(errorMessage(err), "error");
    } finally {
      busy.value = false;
    }
  }

  return { save, saveAs, busy };
}
