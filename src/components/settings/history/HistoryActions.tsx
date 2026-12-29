import React, { useState } from "react";
import { Clock, Loader2, Users } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useMeetingStore } from "../../../stores/meetingStore";
import { MeetingTitleDialog } from "./MeetingTitleDialog";

/** Square icon button, same look as the Meetings detail header actions. */
export const IconButton: React.FC<{
  onClick: () => void;
  title: string;
  disabled?: boolean;
  active?: boolean;
  children: React.ReactNode;
}> = ({ onClick, title, disabled, active, children }) => (
  <button
    type="button"
    onClick={onClick}
    disabled={disabled}
    aria-label={title}
    title={title}
    className={`min-w-8 h-8 px-1.5 rounded-md border flex items-center justify-center transition-colors cursor-pointer disabled:cursor-not-allowed disabled:opacity-40 ${
      active
        ? "border-logo-primary/40 bg-logo-primary/15 text-logo-primary hover:bg-logo-primary/25"
        : "border-mid-gray/20 text-text/70 hover:bg-mid-gray/15 hover:text-text"
    }`}
  >
    {children}
  </button>
);

/** Turns an entry's recording into a speaker-labeled meeting, or opens it. */
export const MeetingButton: React.FC<{
  historyId: number;
  /** Whether the user already titled the entry (the meeting inherits it). */
  titled: boolean;
}> = ({ historyId, titled }) => {
  const { t } = useTranslation();
  const meetingId = useMeetingStore(
    (state) => state.meetingByHistory[historyId],
  );
  const item = useMeetingStore((state) =>
    state.queue.find(
      (q) => q.kind === "meeting" && q.history_id === historyId,
    ),
  );
  const progress = useMeetingStore((state) =>
    state.job?.history_id === historyId ? state.job.progress : 0,
  );
  const models = useMeetingStore((state) => state.models);
  const diarize = useMeetingStore((state) => state.diarize);
  const cancel = useMeetingStore((state) => state.cancel);
  const showMeeting = useMeetingStore((state) => state.showMeeting);
  const downloadModels = useMeetingStore((state) => state.downloadModels);
  const refreshModels = useMeetingStore((state) => state.refreshModels);
  const [downloading, setDownloading] = useState(false);
  const [askingTitle, setAskingTitle] = useState(false);

  if (item && !item.running) {
    return (
      <IconButton
        onClick={() => void cancel(item.id)}
        title={t("settings.history.meetingQueued")}
        active
      >
        <Clock width={15} height={15} />
      </IconButton>
    );
  }

  if (item || downloading) {
    const percent = downloading
      ? models && models.total > 0
        ? Math.round((models.downloaded / models.total) * 100)
        : 0
      : Math.round(progress * 100);
    return (
      <IconButton
        onClick={() => item && void cancel(item.id)}
        title={
          downloading
            ? t("meetings.models.downloading", { percent })
            : t("settings.history.meetingProcessing", { percent })
        }
        active
      >
        <span className="inline-flex items-center gap-1">
          <Loader2 width={15} height={15} className="animate-spin" />
          <span className="text-[10px] tabular-nums">{percent}%</span>
        </span>
      </IconButton>
    );
  }

  if (meetingId !== undefined) {
    return (
      <IconButton
        onClick={() => showMeeting(meetingId)}
        title={t("settings.history.viewMeeting")}
        active
      >
        <Users width={15} height={15} />
      </IconButton>
    );
  }

  const start = async () => {
    await refreshModels();
    if (!useMeetingStore.getState().models?.ready) {
      if (!window.confirm(t("settings.history.meetingDownloadConfirm"))) {
        return;
      }
      setDownloading(true);
      const ok = await downloadModels();
      setDownloading(false);
      if (!ok) return;
    }
    // Asked up front: once processing starts it is easily forgotten.
    if (titled) await diarize(historyId);
    else setAskingTitle(true);
  };

  return (
    <>
      <IconButton
        onClick={start}
        title={t("settings.history.markMeeting")}
      >
        <Users width={15} height={15} />
      </IconButton>
      {askingTitle && (
        <MeetingTitleDialog
          onClose={() => setAskingTitle(false)}
          onProcess={(title) => {
            setAskingTitle(false);
            void diarize(historyId, title ? { name: title } : undefined);
          }}
        />
      )}
    </>
  );
};
