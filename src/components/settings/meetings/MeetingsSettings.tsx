import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  AudioLines,
  Ban,
  Check,
  Copy,
  Download,
  FileText,
  Info,
  Loader2,
  Lock,
  MoreHorizontal,
  Pencil,
  RotateCcw,
  SlidersHorizontal,
  Trash2,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import {
  commands,
  type Meeting,
  type MeetingSummary,
  type ModelInfo,
  type SpeakerVoice,
  type Utterance,
} from "@/bindings";
import { MeetingJobProgress } from "./MeetingJobProgress";
import { MeetingQueue, QueuedNotice } from "./MeetingQueue";
import { VoicesDialog } from "./VoicesDialog";
import { speakerColor } from "./speakerColors";
import { Button } from "../../ui/Button";
import { EditableTitle } from "../../ui/EditableTitle";
import { ClaudeIcon } from "../../icons/ClaudeIcon";
import {
  AudioPlayer,
  AudioPlayerGroup,
  type AudioPlayerHandle,
} from "../../ui/AudioPlayer";
import { copyToClipboard } from "../history/clipboard";
import {
  useMeetingStore,
  type MeetingRetranscribeOptions,
} from "../../../stores/meetingStore";

const formatTs = (secs: number) => {
  const s = Math.max(0, Math.floor(secs));
  const mm = String(Math.floor(s / 60) % 60).padStart(2, "0");
  const ss = String(s % 60).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${mm}:${ss}` : `${mm}:${ss}`;
};

const formatDate = (unix: number) =>
  new Date(unix * 1000).toLocaleString(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  });

const formatDay = (unix: number) =>
  new Date(unix * 1000).toLocaleDateString(undefined, {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
  });

const formatTimeOfDay = (unix: number) =>
  new Date(unix * 1000).toLocaleTimeString(undefined, { timeStyle: "short" });

/** The fixed "Reunión 2026-10-09 18:06" part of a meeting title. */
const titlePrefix = (meeting: Meeting) =>
  meeting.name && meeting.title.endsWith(` - ${meeting.name}`)
    ? meeting.title.slice(0, -(meeting.name.length + 3))
    : meeting.title;

const utteranceDomId = (index: number) => `meeting-utterance-${index}`;

// ---- Grouping by date -------------------------------------------------------

interface MeetingGroup {
  key: string;
  label: string;
  items: MeetingSummary[];
}

const DAY_MS = 24 * 3600 * 1000;
const startOfDay = (d: Date) =>
  new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

/** Buckets meetings (newest first) into Today / Yesterday / This week / month. */
const groupMeetings = (
  meetings: MeetingSummary[],
  t: TFunction,
): MeetingGroup[] => {
  const today = startOfDay(new Date());
  const groups: MeetingGroup[] = [];
  for (const m of meetings) {
    const date = new Date(m.started_at * 1000);
    const day = startOfDay(date);
    let key: string;
    let label: string;
    if (day >= today) {
      key = "today";
      label = t("meetings.groups.today");
    } else if (day >= today - DAY_MS) {
      key = "yesterday";
      label = t("meetings.groups.yesterday");
    } else if (day >= today - 6 * DAY_MS) {
      key = "week";
      label = t("meetings.groups.thisWeek");
    } else {
      key = `${date.getFullYear()}-${date.getMonth()}`;
      label = date.toLocaleDateString(undefined, {
        month: "long",
        year: "numeric",
      });
    }
    const last = groups[groups.length - 1];
    if (last && last.key === key) last.items.push(m);
    else groups.push({ key, label, items: [m] });
  }
  return groups;
};

// Accent for the utterance under the playhead, matching the speaker color.
const SPEAKER_BORDERS = [
  "border-sky-400",
  "border-emerald-400",
  "border-amber-400",
  "border-fuchsia-400",
  "border-rose-400",
  "border-lime-400",
  "border-cyan-400",
  "border-orange-400",
  "border-violet-400",
  "border-teal-400",
  "border-yellow-400",
  "border-pink-400",
  "border-indigo-400",
  "border-green-400",
  "border-red-400",
  "border-blue-400",
];
const speakerBorder = (speaker: number) =>
  speaker > 0
    ? SPEAKER_BORDERS[(speaker - 1) % SPEAKER_BORDERS.length]
    : "border-mid-gray";

/** Start a touch early so the first syllable isn't clipped. */
const SEEK_LEAD_SECS = 0.3;

/** After the user scrolls the transcript, don't auto-follow the playhead. */
const AUTOFOLLOW_PAUSE_MS = 4000;

interface TranscriptProps {
  utterances: Utterance[];
  nameFor: (speaker: number) => string;
  onSpeakerClick?: (speaker: number) => void;
  onSeek?: (seconds: number) => void;
  /** Playhead position; the utterance containing it is highlighted. */
  activeTime?: number | null;
}

const Transcript: React.FC<TranscriptProps> = ({
  utterances,
  nameFor,
  onSpeakerClick,
  onSeek,
  activeTime,
}) => {
  const { t } = useTranslation();
  const seek = (start: number) => onSeek?.(Math.max(0, start - SEEK_LEAD_SECS));

  return (
    <div className="space-y-1">
      {utterances.map((u, i) => {
        const active =
          activeTime != null && activeTime >= u.start && activeTime < u.end;
        return (
          <div
            key={`${u.start}-${i}`}
            id={utteranceDomId(i)}
            className={`border-l-2 pl-2 py-1 rounded-r transition-colors ${
              active
                ? `${speakerBorder(u.speaker)} bg-mid-gray/10`
                : "border-transparent"
            } ${u.provisional ? "opacity-60" : ""}`}
          >
            <div className="flex items-baseline gap-2 text-xs">
              {onSeek ? (
                <button
                  type="button"
                  className="text-mid-gray tabular-nums hover:text-logo-primary hover:underline cursor-pointer"
                  title={t("meetings.detail.playFrom")}
                  onClick={() => seek(u.start)}
                >
                  {formatTs(u.start)}
                </button>
              ) : (
                <span className="text-mid-gray tabular-nums">
                  {formatTs(u.start)}
                </span>
              )}
              <button
                type="button"
                className={`font-semibold ${speakerColor(u.speaker)} ${
                  onSpeakerClick
                    ? "hover:underline cursor-pointer"
                    : "cursor-default"
                }`}
                onClick={() => onSpeakerClick?.(u.speaker)}
              >
                {nameFor(u.speaker)}
              </button>
            </div>
            <p
              className={`text-sm leading-relaxed ${
                onSeek ? "cursor-pointer hover:text-text" : ""
              }`}
              title={onSeek ? t("meetings.detail.playFrom") : undefined}
              onClick={() => {
                // Let the user select text to copy without jumping the audio.
                if (!onSeek || window.getSelection()?.toString()) return;
                seek(u.start);
              }}
            >
              {u.text}
            </p>
          </div>
        );
      })}
    </div>
  );
};

interface SpeakerStripProps {
  utterances: Utterance[];
  nameFor: (speaker: number) => string;
  hint: string;
  /** Jump to a speaker's first utterance (its index and start time). */
  onJump: (index: number, start: number) => void;
  onRename: (speaker: number) => void;
  /** Names recognised or suggested from the speakers' voices. */
  voices: SpeakerVoice[];
  onConfirmVoice: (voice: SpeakerVoice) => void;
  onDismissVoice: (voice: SpeakerVoice) => void;
}

/** One compact pill per detected speaker, to find and hear each voice. */
const SpeakerStrip: React.FC<SpeakerStripProps> = ({
  utterances,
  nameFor,
  hint,
  onJump,
  onRename,
  voices,
  onConfirmVoice,
  onDismissVoice,
}) => {
  const { t } = useTranslation();
  // Every utterance index per speaker, so repeated clicks can walk through
  // them (the first one is often a short or noisy intervention).
  const speakers = new Map<number, number[]>();
  utterances.forEach((u, index) => {
    const seen = speakers.get(u.speaker);
    if (seen) seen.push(index);
    else speakers.set(u.speaker, [index]);
  });
  // Last speaker clicked and which of their utterances we jumped to. Clicking
  // another speaker resets it for everyone.
  const lastJump = useRef<{ speaker: number; n: number } | null>(null);
  useEffect(() => {
    lastJump.current = null;
  }, [utterances]);

  const jumpToNext = (speaker: number, indices: number[]) => {
    const last = lastJump.current;
    const n = last?.speaker === speaker ? (last.n + 1) % indices.length : 0;
    lastJump.current = { speaker, n };
    onJump(indices[n], utterances[indices[n]].start);
  };
  // Known speakers by id; the unknown speaker (0) last.
  const sorted = [...speakers.entries()].sort(([a], [b]) =>
    a === 0 ? 1 : b === 0 ? -1 : a - b,
  );
  if (sorted.length === 0) return null;

  return (
    <div className="flex items-center gap-3 min-w-0">
      <span
        className="inline-flex items-center gap-1 shrink-0 text-[11px] font-medium text-mid-gray uppercase tracking-wide"
        title={hint}
      >
        {t("meetings.detail.speakers")}
        <Info size={12} />
      </span>
      <div className="flex-1 min-w-0 flex gap-1.5 overflow-x-auto pb-1">
        {sorted.map(([speaker, indices]) => {
          const voice = voices.find((v) => v.speaker === speaker);
          return (
            <div
              key={speaker}
              className="group shrink-0 inline-flex items-center rounded-full border border-mid-gray/25 bg-mid-gray/5 hover:bg-mid-gray/15 transition-colors"
            >
              <button
                type="button"
                className="inline-flex items-center gap-1.5 ps-2.5 pe-1.5 py-1 text-xs cursor-pointer"
                title={t("meetings.detail.jumpToSpeaker")}
                onClick={() => jumpToNext(speaker, indices)}
              >
                <span
                  className={`size-2 rounded-full bg-current ${speakerColor(speaker)}`}
                />
                <span className="font-medium max-w-[9rem] truncate">
                  {nameFor(speaker)}
                </span>
                <span className="text-mid-gray tabular-nums">
                  {indices.length}
                </span>
              </button>
              <button
                type="button"
                className="pe-2 ps-0.5 py-1 text-mid-gray opacity-0 group-hover:opacity-100 focus:opacity-100 hover:text-logo-primary cursor-pointer"
                title={t("meetings.detail.renameSpeaker")}
                onClick={() => onRename(speaker)}
              >
                <Pencil size={11} />
              </button>
              {voice?.applied && (
                <button
                  type="button"
                  className="pe-2 py-1 text-logo-primary hover:opacity-70 cursor-pointer"
                  aria-label={t("meetings.voices.recognized")}
                  title={t("meetings.voices.recognized")}
                  onClick={() => onConfirmVoice(voice)}
                >
                  <AudioLines size={12} />
                </button>
              )}
              {voice && !voice.applied && (
                <span className="inline-flex items-center gap-0.5 border-s border-mid-gray/25 ps-2 pe-1.5 text-xs text-logo-primary">
                  <span className="max-w-[9rem] truncate">
                    {t("meetings.voices.suggestion", { name: voice.name })}
                  </span>
                  <button
                    type="button"
                    className="p-1 rounded-full hover:bg-mid-gray/20 cursor-pointer"
                    aria-label={t("meetings.voices.confirm", {
                      name: voice.name,
                    })}
                    title={t("meetings.voices.confirm", { name: voice.name })}
                    onClick={() => onConfirmVoice(voice)}
                  >
                    <Check size={12} />
                  </button>
                  <button
                    type="button"
                    className="p-1 rounded-full text-mid-gray hover:bg-mid-gray/20 cursor-pointer"
                    aria-label={t("meetings.voices.dismiss")}
                    title={t("meetings.voices.dismiss")}
                    onClick={() => onDismissVoice(voice)}
                  >
                    <X size={12} />
                  </button>
                </span>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
};

/** The recording-state icon shown at the end of a list row. */
const AudioBadge: React.FC<{ meeting: MeetingSummary }> = ({ meeting: m }) => {
  const { t } = useTranslation();
  if (!m.audio_available) {
    return (
      <span title={t("meetings.list.audioDeleted")}>
        <VolumeX size={14} className="text-mid-gray/60" />
      </span>
    );
  }
  if (m.keep_audio) {
    return (
      <span
        className="inline-flex items-center text-logo-primary"
        title={t("meetings.list.audioKept")}
      >
        <Volume2 size={14} />
        <Lock size={10} />
      </span>
    );
  }
  return (
    <span
      className="text-logo-primary"
      title={t("meetings.list.audioAvailable", {
        date: formatDate(m.audio_expires_at ?? m.started_at),
      })}
    >
      <Volume2 size={14} />
    </span>
  );
};

export const MeetingsSettings: React.FC = () => {
  const { t } = useTranslation();
  const models = useMeetingStore((state) => state.models);
  const meetings = useMeetingStore((state) => state.meetings);
  const job = useMeetingStore((state) => state.job);
  const queue = useMeetingStore((state) => state.queue);
  const openRequest = useMeetingStore((state) => state.openRequest);
  const consumeOpenRequest = useMeetingStore(
    (state) => state.consumeOpenRequest,
  );
  const refreshList = useMeetingStore((state) => state.refreshMeetings);
  const downloadModels = useMeetingStore((state) => state.downloadModels);
  const cancelJob = useMeetingStore((state) => state.cancel);
  const retranscribe = useMeetingStore((state) => state.retranscribe);
  const updatedMeeting = useMeetingStore((state) => state.updatedMeeting);
  const [selected, setSelected] = useState<Meeting | null>(null);
  const [showOptions, setShowOptions] = useState(false);
  const [asrModels, setAsrModels] = useState<ModelInfo[]>([]);
  const [optModel, setOptModel] = useState("");
  const [optEnhance, setOptEnhance] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [editingTitle, setEditingTitle] = useState<string | null>(null);
  const [editingSpeaker, setEditingSpeaker] = useState<{
    speaker: number;
    name: string;
  } | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [voicesOpen, setVoicesOpen] = useState(false);
  // Names offered while typing a speaker's.
  const [peopleNames, setPeopleNames] = useState<string[]>([]);
  const playerRef = useRef<AudioPlayerHandle>(null);
  const transcriptRef = useRef<HTMLDivElement>(null);
  const lastUserScrollRef = useRef(0);
  const [playhead, setPlayhead] = useState<number | null>(null);

  const groups = useMemo(() => groupMeetings(meetings, t), [meetings, t]);

  const genericName = useCallback(
    (speaker: number) =>
      speaker > 0
        ? t("meetings.speaker", { n: speaker })
        : t("meetings.unknownSpeaker"),
    [t],
  );

  const meetingByHistory = useMeetingStore((state) => state.meetingByHistory);
  // History entry whose in-progress job the user is watching (new recordings
  // have no saved meeting yet), plus the meeting it already had at click time.
  const [watching, setWatching] = useState<{
    historyId: number;
    previous: number | undefined;
  } | null>(null);

  const openMeeting = useCallback(async (id: number) => {
    const res = await commands.getMeeting(id);
    if (res.status === "ok") {
      setWatching(null);
      setSelected(res.data);
      setMenuOpen(false);
    } else setError(res.error);
  }, []);

  // The watched job finished and produced a meeting: open it. The next one
  // in the queue may already be running.
  useEffect(() => {
    if (!watching || job?.history_id === watching.historyId) return;
    const id = meetingByHistory[watching.historyId];
    if (id !== undefined && id !== watching.previous) openMeeting(id);
  }, [watching, job, meetingByHistory, openMeeting]);

  const openJob = () => {
    if (!job) return;
    if (job.meeting_id !== null) {
      openMeeting(job.meeting_id);
    } else if (job.history_id !== null) {
      setWatching({
        historyId: job.history_id,
        previous: meetingByHistory[job.history_id],
      });
      setSelected(null);
      setMenuOpen(false);
    }
  };
  const watchingJob =
    !!job &&
    !selected &&
    watching !== null &&
    job.meeting_id === null &&
    job.history_id === watching.historyId;
  const jobCardActive =
    !!job &&
    (job.meeting_id !== null ? selected?.id === job.meeting_id : watchingJob);

  // The open meeting is being redone, or will be.
  const selectedJob = selected
    ? queue.find((item) => item.meeting_id === selected.id)
    : undefined;

  useEffect(() => {
    refreshList();
  }, [refreshList]);

  // A re-transcription replaced the open meeting's transcript: reload it.
  useEffect(() => {
    if (!updatedMeeting) return;
    if (selected?.id === updatedMeeting.id) openMeeting(updatedMeeting.id);
    // Only react to new updates, not to switching meetings.
  }, [updatedMeeting]);

  // Installed models that can time their output, to re-transcribe with.
  useEffect(() => {
    if (!showOptions) return;
    void commands.getAvailableModels().then((res) => {
      if (res.status === "ok") {
        setAsrModels(
          res.data.filter(
            (m) => m.is_downloaded && m.engine_type === "TranscribeCpp",
          ),
        );
      }
    });
  }, [showOptions]);

  // "View meeting" from History (or a toast) lands here.
  useEffect(() => {
    if (openRequest === null) return;
    const id = consumeOpenRequest();
    if (id !== null) openMeeting(id);
  }, [openRequest, consumeOpenRequest, openMeeting]);

  // A different meeting starts with its own player: drop the old playhead.
  const selectedId = selected?.id;
  useEffect(() => {
    setPlayhead(null);
  }, [selectedId]);

  // Follow the playhead inside the transcript block, unless the user is
  // scrolling it themselves.
  const activeIndex =
    selected && playhead
      ? selected.utterances.findIndex(
          (u) => playhead >= u.start && playhead < u.end,
        )
      : -1;
  useEffect(() => {
    if (activeIndex < 0) return;
    if (Date.now() - lastUserScrollRef.current < AUTOFOLLOW_PAUSE_MS) return;
    document
      .getElementById(utteranceDomId(activeIndex))
      ?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }, [activeIndex]);

  const markUserScroll = () => {
    lastUserScrollRef.current = Date.now();
  };

  const nameFor = (meeting: Meeting) => (speaker: number) =>
    meeting.speaker_names[String(speaker)] ?? genericName(speaker);

  const saveSpeakerName = async () => {
    if (!selected || !editingSpeaker) return;
    const res = await commands.renameMeetingSpeaker(
      selected.id,
      editingSpeaker.speaker,
      editingSpeaker.name,
    );
    setEditingSpeaker(null);
    if (res.status === "error") setError(res.error);
    openMeeting(selected.id);
  };

  const confirmVoice = async (voice: SpeakerVoice) => {
    if (!selected) return;
    const res = await commands.renameMeetingSpeaker(
      selected.id,
      voice.speaker,
      voice.name,
    );
    if (res.status === "error") setError(res.error);
    openMeeting(selected.id);
  };

  const dismissVoice = async (voice: SpeakerVoice) => {
    if (!selected) return;
    const res = await commands.dismissSpeakerVoice(selected.id, voice.speaker);
    if (res.status === "error") setError(res.error);
    openMeeting(selected.id);
  };

  const saveTitle = async () => {
    if (!selected || editingTitle === null) return;
    const res = await commands.renameMeeting(selected.id, editingTitle.trim());
    setEditingTitle(null);
    if (res.status === "error") setError(res.error);
    openMeeting(selected.id);
    refreshList();
  };

  const copyMeeting = async () => {
    if (!selected) return;
    const res = await commands.exportMeetingMarkdown(selected.id);
    if (res.status === "ok" && (await copyToClipboard(res.data))) {
      setNotice(t("meetings.detail.copied"));
    }
  };

  const copyForClaude = async () => {
    if (!selected) return;
    const res = await commands.exportMeetingPrompt(selected.id);
    if (res.status === "error") {
      setError(res.error);
    } else if (await copyToClipboard(res.data)) {
      setNotice(t("meetings.detail.copiedForClaude"));
    }
  };

  const setClaudeExcluded = async (excluded: boolean) => {
    setMenuOpen(false);
    if (!selected) return;
    const res = await commands.setMeetingClaudeExcluded(selected.id, excluded);
    if (res.status === "error") setError(res.error);
    openMeeting(selected.id);
  };

  const renameJob = async (title: string) => {
    if (job?.history_id == null) return;
    const res = await commands.renameHistoryEntry(job.history_id, title);
    if (res.status === "error") setError(res.error);
  };

  const copyRawMeeting = async () => {
    if (!selected) return;
    const res = await commands.getMeetingRawTranscript(selected.id);
    if (res.status === "error") {
      setError(t("meetings.detail.rawUnavailable"));
      return;
    }
    if (await copyToClipboard(res.data)) {
      setNotice(t("meetings.detail.copiedRaw"));
    }
  };

  const saveMarkdown = async () => {
    if (!selected) return;
    const res = await commands.saveMeetingMarkdown(selected.id);
    if (res.status === "ok") {
      setNotice(t("meetings.detail.saved", { path: res.data }));
    } else {
      setError(res.error);
    }
  };

  const deleteMeeting = async () => {
    setMenuOpen(false);
    if (!selected || !window.confirm(t("meetings.detail.confirmDelete"))) {
      return;
    }
    const res = await commands.deleteMeeting(selected.id);
    if (res.status === "error") setError(res.error);
    setSelected(null);
    refreshList();
  };

  const setKeepAudio = async (keep: boolean) => {
    if (!selected) return;
    const res = await commands.setMeetingKeepAudio(selected.id, keep);
    if (res.status === "error") setError(res.error);
    openMeeting(selected.id);
    refreshList();
  };

  const deleteAudio = async () => {
    setMenuOpen(false);
    if (!selected || !window.confirm(t("meetings.detail.confirmDeleteAudio"))) {
      return;
    }
    const res = await commands.deleteMeetingAudio(selected.id);
    if (res.status === "error") setError(res.error);
    setPlayhead(null);
    openMeeting(selected.id);
    refreshList();
  };

  const closeMenu = () => {
    setMenuOpen(false);
    setShowOptions(false);
  };

  const startRetranscribe = async (options?: MeetingRetranscribeOptions) => {
    closeMenu();
    if (
      !selected ||
      !window.confirm(t("meetings.detail.retranscribeConfirm"))
    ) {
      return;
    }
    setError(null);
    setNotice(null);
    await retranscribe(selected.id, options);
  };

  const startRenameSpeaker = (speaker: number) => {
    if (!selected) return;
    setEditingSpeaker({
      speaker,
      name: selected.speaker_names[String(speaker)] ?? "",
    });
    void commands.listKnownPeople().then((res) => {
      if (res.status === "ok") setPeopleNames(res.data.map((p) => p.name));
    });
  };

  const jumpTo = (index: number, start: number) => {
    // A deliberate jump: let the view move even if the user scrolled recently.
    lastUserScrollRef.current = 0;
    document
      .getElementById(utteranceDomId(index))
      ?.scrollIntoView({ behavior: "smooth", block: "center" });
    if (selected?.audio_available) {
      playerRef.current?.seekTo(Math.max(0, start - SEEK_LEAD_SECS));
    }
  };

  const loadAudio = async () => {
    if (!selected) return null;
    const res = await commands.getMeetingAudioPath(selected.id);
    return res.status === "ok" ? convertFileSrc(res.data, "asset") : null;
  };

  const download = async () => {
    setError(null);
    await downloadModels();
  };

  const percent =
    models && models.total > 0
      ? Math.round((models.downloaded / models.total) * 100)
      : 0;

  // ---- Detail pane --------------------------------------------------------
  const detailView = selected ? (
    (() => {
      const names = nameFor(selected);
      const speakerCount = new Set(selected.utterances.map((u) => u.speaker))
        .size;
      return (
        <div className="flex-1 min-w-0 min-h-0 flex flex-col rounded-xl border border-mid-gray/20 overflow-hidden">
          {/* Header: compact, always visible */}
          <div className="shrink-0 space-y-2.5 px-5 pt-4 pb-3">
            <div className="flex items-start gap-3">
              <div className="flex-1 min-w-0">
                <p className="text-[11px] text-mid-gray tabular-nums truncate">
                  {titlePrefix(selected)}
                </p>
                {editingTitle !== null ? (
                  <input
                    autoFocus
                    className="w-full bg-transparent border-b border-mid-gray/40 text-xl font-semibold focus:outline-none"
                    placeholder={t("meetings.detail.namePlaceholder")}
                    value={editingTitle}
                    onChange={(e) => setEditingTitle(e.target.value)}
                    onBlur={saveTitle}
                    onKeyDown={(e) => e.key === "Enter" && saveTitle()}
                  />
                ) : (
                  <button
                    type="button"
                    className={`group inline-flex items-center gap-2 max-w-full text-left text-xl font-semibold cursor-pointer ${
                      selected.name ? "" : "text-mid-gray font-normal italic"
                    }`}
                    title={t("meetings.detail.rename")}
                    onClick={() => setEditingTitle(selected.name)}
                  >
                    <span className="truncate">
                      {selected.name || t("meetings.detail.namePlaceholder")}
                    </span>
                    <Pencil
                      size={14}
                      className="shrink-0 text-mid-gray opacity-0 group-hover:opacity-100"
                    />
                  </button>
                )}
              </div>
              <div className="relative flex items-center gap-1.5 shrink-0">
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={copyMeeting}
                  title={t("meetings.detail.copy")}
                >
                  <span className="inline-flex items-center gap-1">
                    <Copy size={14} />
                    {t("meetings.detail.copy")}
                  </span>
                </Button>
                <button
                  type="button"
                  aria-label={t("meetings.detail.copyForClaude")}
                  title={t("meetings.detail.copyForClaude")}
                  className="size-8 inline-flex items-center justify-center rounded-md border border-mid-gray/20 text-text/70 hover:bg-mid-gray/15 hover:text-[#d97757] cursor-pointer transition-colors"
                  onClick={copyForClaude}
                >
                  <ClaudeIcon size={15} />
                </button>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={copyRawMeeting}
                  title={t("meetings.detail.copyRawTitle")}
                >
                  <span className="inline-flex items-center gap-1">
                    <FileText size={14} />
                    {t("meetings.detail.copyRaw")}
                  </span>
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={saveMarkdown}
                  title={t("meetings.detail.save")}
                >
                  <span className="inline-flex items-center gap-1">
                    <Download size={14} />
                    {t("meetings.detail.save")}
                  </span>
                </Button>
                <button
                  type="button"
                  aria-label={t("meetings.detail.more")}
                  title={t("meetings.detail.more")}
                  aria-expanded={menuOpen}
                  className="size-8 inline-flex items-center justify-center rounded-md border border-mid-gray/20 hover:bg-mid-gray/15 cursor-pointer"
                  onClick={() => setMenuOpen((v) => !v)}
                >
                  <MoreHorizontal size={16} />
                </button>
                {menuOpen && (
                  <>
                    <button
                      type="button"
                      aria-hidden="true"
                      tabIndex={-1}
                      className="fixed inset-0 z-10 cursor-default"
                      onClick={closeMenu}
                    />
                    <div
                      className={`absolute right-0 top-full mt-1 z-20 rounded-lg border border-mid-gray/25 bg-background shadow-lg py-1 ${
                        showOptions ? "w-72" : "min-w-48"
                      }`}
                    >
                      {selected.audio_available && (
                        <>
                          <button
                            type="button"
                            disabled={selectedJob !== undefined}
                            className="w-full flex items-center gap-2 px-3 py-2 text-sm hover:bg-mid-gray/15 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                            onClick={() => void startRetranscribe()}
                          >
                            <RotateCcw size={14} />
                            {t("meetings.detail.retranscribe")}
                          </button>
                          <button
                            type="button"
                            disabled={selectedJob !== undefined}
                            className="w-full flex items-center gap-2 px-3 py-2 text-sm hover:bg-mid-gray/15 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                            onClick={() => setShowOptions((v) => !v)}
                          >
                            <SlidersHorizontal size={14} />
                            {t("meetings.detail.retranscribeWithOptions")}
                          </button>
                          {showOptions && (
                            <div className="mx-2 my-1 space-y-2 rounded-md border border-mid-gray/20 bg-mid-gray/5 p-2.5">
                              <label className="block space-y-1">
                                <span className="text-xs text-mid-gray">
                                  {t("settings.history.retranscribeModel")}
                                </span>
                                <select
                                  value={optModel}
                                  onChange={(e) => setOptModel(e.target.value)}
                                  className="w-full rounded-md border border-mid-gray/25 bg-background px-2 py-1 text-sm"
                                >
                                  <option value="">
                                    {t(
                                      "meetings.detail.retranscribeModelDefault",
                                    )}
                                  </option>
                                  {asrModels.map((m) => (
                                    <option key={m.id} value={m.id}>
                                      {m.name}
                                    </option>
                                  ))}
                                </select>
                              </label>
                              <label
                                className="flex items-start gap-2 text-sm cursor-pointer"
                                title={t(
                                  "settings.history.retranscribeEnhanceHint",
                                )}
                              >
                                <input
                                  type="checkbox"
                                  checked={optEnhance}
                                  onChange={(e) =>
                                    setOptEnhance(e.target.checked)
                                  }
                                  className="mt-0.5"
                                />
                                <span>
                                  {t("settings.history.retranscribeEnhance")}
                                </span>
                              </label>
                              <button
                                type="button"
                                disabled={selectedJob !== undefined}
                                onClick={() =>
                                  void startRetranscribe({
                                    model: optModel || undefined,
                                    enhance: optEnhance,
                                  })
                                }
                                className="w-full rounded-md bg-logo-primary px-3 py-1.5 text-sm font-medium text-white hover:opacity-90 cursor-pointer disabled:opacity-40"
                              >
                                {t("settings.history.retranscribeRun")}
                              </button>
                            </div>
                          )}
                          <div className="my-1 border-t border-mid-gray/15" />
                        </>
                      )}
                      <button
                        type="button"
                        role="menuitemcheckbox"
                        aria-checked={selected.claude_excluded}
                        title={t("meetings.detail.claudeExcludeHint")}
                        className="w-full flex items-center gap-2 px-3 py-2 text-sm hover:bg-mid-gray/15 cursor-pointer"
                        onClick={() =>
                          void setClaudeExcluded(!selected.claude_excluded)
                        }
                      >
                        {selected.claude_excluded ? (
                          <Check size={14} />
                        ) : (
                          <Ban size={14} />
                        )}
                        {t("meetings.detail.claudeExclude")}
                      </button>
                      <div className="my-1 border-t border-mid-gray/15" />
                      {selected.audio_available && (
                        <button
                          type="button"
                          className="w-full flex items-center gap-2 px-3 py-2 text-sm text-red-400 hover:bg-mid-gray/15 cursor-pointer"
                          onClick={deleteAudio}
                        >
                          <VolumeX size={14} />
                          {t("meetings.detail.deleteAudio")}
                        </button>
                      )}
                      <button
                        type="button"
                        className="w-full flex items-center gap-2 px-3 py-2 text-sm text-red-400 hover:bg-mid-gray/15 cursor-pointer"
                        onClick={deleteMeeting}
                      >
                        <Trash2 size={14} />
                        {t("meetings.detail.delete")}
                      </button>
                    </div>
                  </>
                )}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-mid-gray">
              <span>{formatDay(selected.started_at)}</span>
              <span>·</span>
              <span className="tabular-nums">
                {formatTimeOfDay(selected.started_at)}
              </span>
              <span>·</span>
              <span className="tabular-nums">
                {formatTs(selected.ended_at - selected.started_at)}
              </span>
              <span>·</span>
              <span>
                {t("meetings.list.speakers", { count: speakerCount })}
              </span>
              <div className="flex-1" />
              {selected.audio_available ? (
                <>
                  {!selected.keep_audio &&
                    selected.audio_expires_at != null && (
                      <span
                        title={t("meetings.detail.audioExpires", {
                          date: formatDate(selected.audio_expires_at),
                        })}
                      >
                        {t("meetings.detail.expiresShort", {
                          date: new Date(
                            selected.audio_expires_at * 1000,
                          ).toLocaleDateString(undefined, {
                            day: "numeric",
                            month: "short",
                          }),
                        })}
                      </span>
                    )}
                  <button
                    type="button"
                    aria-pressed={selected.keep_audio}
                    title={
                      selected.keep_audio
                        ? t("meetings.detail.audioKept")
                        : t("meetings.detail.keepAudio")
                    }
                    className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 cursor-pointer transition-colors ${
                      selected.keep_audio
                        ? "border-logo-primary/50 bg-logo-primary/15 text-logo-primary"
                        : "border-mid-gray/25 hover:bg-mid-gray/15"
                    }`}
                    onClick={() => setKeepAudio(!selected.keep_audio)}
                  >
                    <Lock size={11} />
                    {t("meetings.detail.keepShort")}
                  </button>
                </>
              ) : (
                <span className="inline-flex items-center gap-1">
                  <VolumeX size={12} />
                  {t("meetings.detail.audioDeleted")}
                </span>
              )}
            </div>

            {selected.audio_available && (
              <AudioPlayerGroup>
                {/* Keyed by meeting: the player caches the loaded audio, so
                    switching meetings must remount it or it keeps playing
                    the previous meeting's recording. */}
                <AudioPlayer
                  key={selected.id}
                  ref={playerRef}
                  onLoadRequest={loadAudio}
                  onTimeUpdate={setPlayhead}
                  className="rounded-lg bg-mid-gray/10 px-3 py-2"
                />
              </AudioPlayerGroup>
            )}

            <SpeakerStrip
              utterances={selected.utterances}
              nameFor={names}
              hint={
                selected.audio_available
                  ? t("meetings.detail.renameSpeakerHint")
                  : t("meetings.detail.renameSpeakerHintNoAudio")
              }
              onJump={jumpTo}
              onRename={startRenameSpeaker}
              voices={selected.voices}
              onConfirmVoice={(voice) => void confirmVoice(voice)}
              onDismissVoice={(voice) => void dismissVoice(voice)}
            />

            {editingSpeaker && (
              <div className="flex items-center gap-2">
                <label className="text-xs text-mid-gray">
                  {t("meetings.detail.renameSpeakerPrompt", {
                    speaker: genericName(editingSpeaker.speaker),
                  })}
                </label>
                <input
                  autoFocus
                  list="known-people"
                  className="flex-1 bg-transparent border-b border-mid-gray/40 text-sm focus:outline-none"
                  value={editingSpeaker.name}
                  onChange={(e) =>
                    setEditingSpeaker({
                      ...editingSpeaker,
                      name: e.target.value,
                    })
                  }
                  onBlur={saveSpeakerName}
                  onKeyDown={(e) => e.key === "Enter" && saveSpeakerName()}
                />
                <datalist id="known-people">
                  {peopleNames.map((name) => (
                    <option key={name} value={name} />
                  ))}
                </datalist>
              </div>
            )}
            {notice && <p className="text-xs text-mid-gray">{notice}</p>}
            {error && <p className="text-xs text-red-400">{error}</p>}
          </div>

          {/* Transcript: scrolls on its own */}
          <div
            ref={transcriptRef}
            className="flex-1 min-h-0 overflow-y-auto border-t border-mid-gray/20 px-5 py-3"
            onWheel={markUserScroll}
            onTouchMove={markUserScroll}
            onPointerDown={markUserScroll}
          >
            {selectedJob && !selectedJob.running && (
              <QueuedNotice item={selectedJob} />
            )}
            {job?.meeting_id === selected.id ? (
              <MeetingJobProgress job={job} />
            ) : (
              <Transcript
                utterances={selected.utterances}
                nameFor={names}
                onSeek={
                  selected.audio_available
                    ? (seconds) => playerRef.current?.seekTo(seconds)
                    : undefined
                }
                activeTime={playhead || null}
                onSpeakerClick={startRenameSpeaker}
              />
            )}
          </div>
        </div>
      );
    })()
  ) : watchingJob && job ? (
    <div className="flex-1 min-w-0 min-h-0 flex flex-col rounded-xl border border-mid-gray/20 overflow-hidden">
      <div className="shrink-0 px-5 pt-4 pb-3">
        <p className="text-[11px] text-mid-gray">
          {t("meetings.detail.processingTitle")}
        </p>
        <EditableTitle
          key={job.history_id}
          value={job.name}
          fallback={t("meetings.detail.namePlaceholder")}
          placeholder={t("meetings.detail.namePlaceholder")}
          hint={t("meetings.detail.rename")}
          onSave={renameJob}
        />
      </div>
      <div className="flex-1 min-h-0 overflow-y-auto px-5 pb-4">
        <MeetingJobProgress job={job} />
      </div>
    </div>
  ) : (
    <div className="flex-1 min-w-0 flex items-center justify-center rounded-xl border border-dashed border-mid-gray/30 p-10 text-sm text-mid-gray text-center">
      {t("meetings.detail.selectPrompt")}
    </div>
  );

  // ---- Master / detail layout -------------------------------------------
  return (
    <div className="flex w-full max-w-6xl h-full min-h-0 gap-4">
      <div className="w-80 shrink-0 min-h-0 flex flex-col gap-3">
        <div className="shrink-0 flex items-center justify-between px-1">
          <h2 className="text-xs font-medium text-mid-gray uppercase tracking-wide">
            {t("meetings.list.title")}
          </h2>
          <div className="flex items-center gap-2">
            <button
              type="button"
              className="cursor-pointer text-mid-gray hover:text-text"
              title={t("meetings.voices.title")}
              aria-label={t("meetings.voices.title")}
              onClick={() => setVoicesOpen(true)}
            >
              <AudioLines size={14} />
            </button>
            <details className="relative">
              <summary
                className="list-none cursor-pointer text-mid-gray hover:text-text"
                title={t("meetings.list.info")}
                aria-label={t("meetings.list.info")}
              >
                <Info size={14} />
              </summary>
              <div className="absolute right-0 top-full mt-1 z-20 w-72 space-y-2 rounded-lg border border-mid-gray/25 bg-background p-3 text-xs text-mid-gray shadow-lg">
                <p>{t("meetings.description")}</p>
                <p>{t("meetings.howTo")}</p>
              </div>
            </details>
          </div>
        </div>

        {job && (
          <div
            role="button"
            tabIndex={0}
            onClick={openJob}
            onKeyDown={(e) => e.key === "Enter" && openJob()}
            className={`shrink-0 rounded-lg border p-3 flex items-center gap-3 cursor-pointer transition-colors ${
              jobCardActive
                ? "border-logo-primary bg-logo-primary/15"
                : "border-mid-gray/20 hover:bg-mid-gray/10"
            }`}
          >
            <Loader2
              size={16}
              className="shrink-0 animate-spin text-logo-primary"
            />
            <div className="flex-1 min-w-0 space-y-1">
              <p className="text-xs truncate">
                {t("meetings.diarize.running", {
                  percent: Math.round(job.progress * 100),
                })}
              </p>
              <div className="h-1 rounded bg-mid-gray/20 overflow-hidden">
                <div
                  className="h-full bg-logo-primary transition-[width]"
                  style={{ width: `${Math.round(job.progress * 100)}%` }}
                />
              </div>
            </div>
            <button
              type="button"
              aria-label={t("meetings.diarize.cancel")}
              title={t("meetings.diarize.cancel")}
              className="size-7 shrink-0 inline-flex items-center justify-center rounded-md hover:bg-mid-gray/20 cursor-pointer"
              onClick={(e) => {
                e.stopPropagation();
                const running = queue.find((item) => item.running);
                if (running) void cancelJob(running.id);
              }}
            >
              <X size={14} />
            </button>
          </div>
        )}

        <MeetingQueue />

        {models && !models.ready && (
          <div className="shrink-0 rounded-lg border border-mid-gray/20 p-3 space-y-2">
            <p className="text-sm font-medium">{t("meetings.models.title")}</p>
            <p className="text-xs text-mid-gray">
              {t("meetings.models.description")}
            </p>
            <Button
              variant="primary"
              size="sm"
              disabled={models.downloading}
              onClick={download}
            >
              {models.downloading
                ? t("meetings.models.downloading", { percent })
                : t("meetings.models.download")}
            </Button>
          </div>
        )}

        {error && !selected && (
          <p className="shrink-0 text-xs text-red-400">{error}</p>
        )}

        <div className="flex-1 min-h-0 overflow-y-auto rounded-lg border border-mid-gray/20">
          {meetings.length === 0 ? (
            <p className="p-4 text-sm text-mid-gray">
              {t("meetings.list.empty")}
            </p>
          ) : (
            groups.map((group) => (
              <section key={group.key}>
                <h3 className="sticky top-0 z-10 flex items-center justify-between bg-background/95 backdrop-blur px-4 py-1.5 text-[11px] font-medium uppercase tracking-wide text-mid-gray border-b border-mid-gray/10">
                  <span>{group.label}</span>
                  <span className="tabular-nums">{group.items.length}</span>
                </h3>
                {group.items.map((m) => {
                  const isSelected = selected?.id === m.id;
                  return (
                    <button
                      key={m.id}
                      type="button"
                      title={m.title}
                      aria-current={isSelected ? "true" : undefined}
                      className={`w-full text-left ps-3.5 pe-4 py-2.5 border-b border-mid-gray/10 border-s-2 cursor-pointer transition-colors ${
                        isSelected
                          ? "bg-logo-primary/15 border-s-logo-primary"
                          : "border-s-transparent hover:bg-mid-gray/10"
                      }`}
                      onClick={() => openMeeting(m.id)}
                    >
                      <p
                        className={`text-sm truncate ${
                          m.name
                            ? "font-medium"
                            : "font-normal italic text-mid-gray"
                        }`}
                      >
                        {m.name || t("meetings.list.unnamed")}
                      </p>
                      <div className="mt-0.5 flex items-center justify-between gap-2 text-xs text-mid-gray">
                        <span className="truncate tabular-nums">
                          {formatTimeOfDay(m.started_at)} ·{" "}
                          {formatTs(m.ended_at - m.started_at)} ·{" "}
                          {t("meetings.list.speakers", {
                            count: m.speaker_count,
                          })}
                        </span>
                        <span className="shrink-0">
                          <AudioBadge meeting={m} />
                        </span>
                      </div>
                      {m.preview && (
                        <p className="mt-0.5 text-xs text-mid-gray/80 truncate">
                          {m.preview}
                        </p>
                      )}
                    </button>
                  );
                })}
              </section>
            ))
          )}
        </div>
      </div>
      {detailView}
      {voicesOpen && <VoicesDialog onClose={() => setVoicesOpen(false)} />}
    </div>
  );
};
