import { create } from "zustand";
import { toast } from "sonner";
import { commands } from "@/bindings";
import i18n from "@/i18n";
import { useMeetingStore } from "./meetingStore";

/** Extensions Handy can decode (see `decode_to_16k_mono` in Rust). */
export const IMPORT_EXTENSIONS = [
  "mp3",
  "m4a",
  "mp4",
  "aac",
  "wav",
  "flac",
  "ogg",
  "oga",
];

export interface ImportOptions {
  /** Process as a meeting (speaker separation) instead of plain text. */
  meeting: boolean;
  /** Meeting name; empty = default title. */
  name: string;
  /** Text model id for the meeting; empty = default. */
  model: string;
  /** Audio enhancement for the meeting. */
  enhance: boolean;
}

interface ImportStore {
  /** Entry History should select after an import (bumped by `nonce`). */
  focusId: number | null;
  nonce: number;
  /** Imported entry whose plain transcription is running. */
  transcribingId: number | null;
  /** Import `path`, then transcribe it or start the meeting. Resolves once
   *  the entry exists (true) or the import failed (false). */
  importFile: (path: string, options: ImportOptions) => Promise<boolean>;
  /** Read and clear `focusId` (History selects it once). */
  consumeFocus: () => number | null;
}

const importErrorMessage = (error: string) =>
  error === "unsupported-format"
    ? i18n.t("import.errors.unsupportedFormat")
    : error === "empty-audio"
      ? i18n.t("import.errors.emptyAudio")
      : i18n.t("import.errors.failed", { error });

/** Before importing a meeting: no other meeting running, models present
 *  (same checks as the History meeting button). False = don't import. */
const meetingReady = async (): Promise<boolean> => {
  const meetings = useMeetingStore.getState();
  if (meetings.job !== null) {
    toast.error(i18n.t("settings.history.meetingBusy"));
    return false;
  }
  await meetings.refreshModels();
  if (useMeetingStore.getState().models?.ready) return true;
  if (!window.confirm(i18n.t("settings.history.meetingDownloadConfirm"))) {
    return false;
  }
  return meetings.downloadModels();
};

export const useImportStore = create<ImportStore>()((set, get) => ({
  focusId: null,
  nonce: 0,
  transcribingId: null,

  consumeFocus: () => {
    const id = get().focusId;
    if (id !== null) set({ focusId: null });
    return id;
  },

  importFile: async (path, options) => {
    if (options.meeting && !(await meetingReady())) return false;
    const res = await commands.importAudioFile(path);
    if (res.status === "error") {
      toast.error(importErrorMessage(res.error));
      return false;
    }
    const id = res.data.id;
    set((state) => ({ focusId: id, nonce: state.nonce + 1 }));

    if (options.meeting) {
      void useMeetingStore.getState().diarize(id, {
        name: options.name.trim() || undefined,
        model: options.model || undefined,
        enhance: options.enhance,
      });
      return true;
    }

    set({ transcribingId: id });
    void commands
      .retryHistoryEntryTranscription(id, null, false)
      .then((result) => {
        if (result.status === "error") {
          toast.error(
            result.error === "retranscribe_busy"
              ? i18n.t("settings.history.retranscribeBusy")
              : i18n.t("settings.history.retranscribeError"),
          );
        }
      })
      .finally(() =>
        set((state) =>
          state.transcribingId === id ? { transcribingId: null } : {},
        ),
      );
    return true;
  },
}));
