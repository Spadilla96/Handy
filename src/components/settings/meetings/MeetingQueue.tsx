import React from "react";
import { Clock, Loader2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { QueueItem } from "@/bindings";
import { useMeetingStore } from "@/stores/meetingStore";

const RemoveButton: React.FC<{ id: number; label: string }> = ({
  id,
  label,
}) => {
  const cancel = useMeetingStore((state) => state.cancel);
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className="size-7 shrink-0 inline-flex items-center justify-center rounded-md hover:bg-mid-gray/20 cursor-pointer"
      onClick={() => void cancel(id)}
    >
      <X size={14} />
    </button>
  );
};

/**
 * What is waiting behind the running meeting, in order. A plain
 * re-transcription has no meeting card, so it is shown here while it runs.
 */
export const MeetingQueue: React.FC = () => {
  const { t, i18n } = useTranslation();
  const queue = useMeetingStore((state) => state.queue);
  const waiting = queue.filter((item) => !item.running);
  const runningText = queue.find(
    (item) => item.running && item.kind === "text",
  );
  if (waiting.length === 0 && !runningText) return null;

  const title = (item: QueueItem) =>
    item.name ||
    new Intl.DateTimeFormat(i18n.language, {
      day: "numeric",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
    }).format(new Date(item.recorded_at * 1000));

  return (
    <div className="shrink-0 max-h-56 overflow-y-auto rounded-lg border border-mid-gray/20 p-2 text-xs">
      {runningText && (
        <div className="flex items-center gap-2 px-1">
          <Loader2
            size={14}
            className="shrink-0 animate-spin text-logo-primary"
          />
          <span className="flex-1 min-w-0 truncate">
            {t("meetings.queue.transcribing", { title: title(runningText) })}
          </span>
          <RemoveButton id={runningText.id} label={t("meetings.queue.stop")} />
        </div>
      )}
      {waiting.length > 0 && (
        <>
          <p className="px-1 py-1 font-medium text-mid-gray">
            {t("meetings.queue.title", { total: waiting.length })}
          </p>
          <ol>
            {waiting.map((item, i) => (
              <li key={item.id} className="flex items-center gap-2 px-1">
                <span className="w-4 shrink-0 text-end tabular-nums text-mid-gray">
                  {i + 1}
                </span>
                <span className="flex-1 min-w-0 truncate" title={title(item)}>
                  {title(item)}
                </span>
                {item.kind !== "meeting" && (
                  <span className="shrink-0 text-mid-gray">
                    {t(`meetings.queue.kind.${item.kind}`)}
                  </span>
                )}
                <RemoveButton
                  id={item.id}
                  label={t("meetings.queue.remove")}
                />
              </li>
            ))}
          </ol>
        </>
      )}
    </div>
  );
};

/** Says that a recording or meeting is waiting its turn, and takes it out. */
export const QueuedNotice: React.FC<{ item: QueueItem }> = ({ item }) => {
  const { t } = useTranslation();
  const position = useMeetingStore(
    (state) =>
      state.queue.filter((q) => !q.running).findIndex((q) => q.id === item.id) +
      1,
  );
  return (
    <div className="mb-3 flex items-center gap-2 rounded-md border border-mid-gray/20 bg-mid-gray/5 py-1 ps-3 pe-1 text-xs">
      <Clock size={14} className="shrink-0 text-logo-primary" />
      <span className="flex-1 min-w-0">
        {t(`meetings.queue.waiting.${item.kind}`, { position })}
      </span>
      <RemoveButton id={item.id} label={t("meetings.queue.remove")} />
    </div>
  );
};
