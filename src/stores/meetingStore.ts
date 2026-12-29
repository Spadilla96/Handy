import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import {
  commands,
  type DiarizationJob,
  type DiarizeFailedEvent,
  type MeetingModelsStatus,
  type MeetingSavedEvent,
  type MeetingSummary,
  type MeetingUpdatedEvent,
  type QueueItem,
} from "@/bindings";
import i18n from "@/i18n";

/** Choices for a new meeting (e.g. an imported file); empty = defaults. */
export interface MeetingStartOptions extends MeetingRetranscribeOptions {
  /** Meeting name shown in the list. */
  name?: string;
}

/** Per-run choices for re-transcribing a meeting; empty = defaults. */
export interface MeetingRetranscribeOptions {
  /** Model id for the text (default: Whisper Large v3 Turbo). */
  model?: string;
  /** Apply high-pass + volume normalization before transcribing. */
  enhance?: boolean;
}

/** A job error from the backend as a message for the user. */
const jobErrorMessage = (error: string) =>
  error === "models-missing"
    ? i18n.t("meetings.errors.modelsMissing")
    : error === "already-queued"
      ? i18n.t("meetings.errors.alreadyQueued")
      : error === "interrupted"
        ? i18n.t("meetings.errors.interrupted")
        : error === "no-audio"
          ? i18n.t("meetings.errors.noAudio")
          : i18n.t("meetings.diarize.failed", { error });

interface MeetingStore {
  initialized: boolean;
  models: MeetingModelsStatus | null;
  /** Progress of the meeting being processed. */
  job: DiarizationJob | null;
  /** Every job in order, the running one first. */
  queue: QueueItem[];
  meetings: MeetingSummary[];
  /** History entry id -> id of the meeting created from it. */
  meetingByHistory: Record<number, number>;
  /** Meeting the Meetings page should open next (set from elsewhere). */
  openRequest: number | null;
  /** Bumped to ask the app to switch to the Meetings page. */
  navigateNonce: number;
  /** Last meeting whose transcript was replaced (bumped on each one). */
  updatedMeeting: { id: number; nonce: number } | null;

  initialize: () => Promise<void>;
  refreshMeetings: () => Promise<void>;
  refreshModels: () => Promise<void>;
  refreshQueue: () => Promise<void>;
  downloadModels: () => Promise<boolean>;
  diarize: (historyId: number, options?: MeetingStartOptions) => Promise<void>;
  retranscribe: (
    meetingId: number,
    options?: MeetingRetranscribeOptions,
  ) => Promise<void>;
  /** After queueing a job: refresh the queue, and say so if it must wait. */
  announceQueued: (isJob: (item: QueueItem) => boolean) => Promise<void>;
  /** Stop a job or take it out of the queue. */
  cancel: (jobId: number) => Promise<void>;
  showMeeting: (meetingId: number) => void;
  consumeOpenRequest: () => number | null;
}

const indexByHistory = (meetings: MeetingSummary[]) => {
  const map: Record<number, number> = {};
  // Newest first, so the latest meeting for an entry wins.
  for (const m of [...meetings].reverse()) {
    if (m.source_history_id != null) map[m.source_history_id] = m.id;
  }
  return map;
};

export const useMeetingStore = create<MeetingStore>()((set, get) => ({
  initialized: false,
  models: null,
  job: null,
  queue: [],
  meetings: [],
  meetingByHistory: {},
  openRequest: null,
  navigateNonce: 0,
  updatedMeeting: null,

  initialize: async () => {
    if (get().initialized) return;
    set({ initialized: true });

    listen<MeetingModelsStatus>("meeting-models-progress", (event) =>
      set({ models: event.payload }),
    );
    listen<DiarizationJob>("meeting-diarize-progress", (event) =>
      set({ job: event.payload }),
    );
    listen("transcription-queue-changed", () => get().refreshQueue());
    listen<MeetingSavedEvent>("meeting-saved", async (event) => {
      set({ job: null });
      await get().refreshMeetings();
      const { meeting_id } = event.payload;
      toast.success(i18n.t("meetings.diarize.done"), {
        action: {
          label: i18n.t("meetings.diarize.view"),
          onClick: () => get().showMeeting(meeting_id),
        },
      });
    });
    listen<MeetingUpdatedEvent>("meeting-updated", async (event) => {
      const { meeting_id } = event.payload;
      set((state) => ({
        job: null,
        updatedMeeting: {
          id: meeting_id,
          nonce: (state.updatedMeeting?.nonce ?? 0) + 1,
        },
      }));
      await get().refreshMeetings();
      toast.success(i18n.t("meetings.detail.retranscribeDone"));
    });
    // Recordings past their retention period were deleted in the background.
    listen("meeting-audio-cleaned", () => get().refreshMeetings());
    listen<DiarizeFailedEvent>("meeting-diarize-failed", (event) => {
      set({ job: null });
      if (!event.payload.cancelled) {
        toast.error(jobErrorMessage(event.payload.message));
      }
    });
    listen<DiarizeFailedEvent>("history-retranscribe-failed", (event) => {
      if (event.payload.cancelled) return;
      console.error("Re-transcription failed:", event.payload.message);
      toast.error(
        event.payload.message === "interrupted"
          ? i18n.t("meetings.errors.interrupted")
          : i18n.t("settings.history.retranscribeError"),
      );
    });

    // Set at once: a job that ends meanwhile must not come back.
    set({ job: await commands.getDiarizationJob() });
    await Promise.all([
      get().refreshQueue(),
      get().refreshMeetings(),
      get().refreshModels(),
    ]);
  },

  refreshMeetings: async () => {
    const res = await commands.listMeetings();
    if (res.status === "ok") {
      set({ meetings: res.data, meetingByHistory: indexByHistory(res.data) });
    }
  },

  refreshModels: async () => {
    set({ models: await commands.getMeetingModelsStatus() });
  },

  refreshQueue: async () => {
    set({ queue: await commands.getTranscriptionQueue() });
  },

  downloadModels: async () => {
    const res = await commands.downloadMeetingModels();
    await get().refreshModels();
    if (res.status === "error") {
      toast.error(res.error);
      return false;
    }
    return true;
  },

  diarize: async (historyId, options) => {
    const res = options
      ? await commands.diarizeHistoryEntryWithOptions(
          historyId,
          options.name || null,
          options.model || null,
          options.enhance ?? null,
        )
      : await commands.diarizeHistoryEntry(historyId);
    if (res.status === "error") {
      toast.error(jobErrorMessage(res.error));
      return;
    }
    await get().announceQueued(
      (item) => item.kind === "meeting" && item.history_id === historyId,
    );
  },

  retranscribe: async (meetingId, options) => {
    const res = await commands.retranscribeMeeting(
      meetingId,
      options?.model || null,
      options?.enhance ?? null,
    );
    if (res.status === "error") {
      toast.error(jobErrorMessage(res.error));
      return;
    }
    await get().announceQueued(
      (item) =>
        item.kind === "retranscribe_meeting" && item.meeting_id === meetingId,
    );
  },

  announceQueued: async (isJob) => {
    await get().refreshQueue();
    if (get().queue.findIndex(isJob) > 0) {
      toast.success(i18n.t("meetings.queue.added"));
    }
  },

  cancel: async (jobId) => {
    await commands.cancelTranscriptionJob(jobId);
  },

  showMeeting: (meetingId) =>
    set((state) => ({
      openRequest: meetingId,
      navigateNonce: state.navigateNonce + 1,
    })),

  consumeOpenRequest: () => {
    const id = get().openRequest;
    if (id !== null) set({ openRequest: null });
    return id;
  },
}));
