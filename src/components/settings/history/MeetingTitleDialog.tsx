import React, { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";

interface MeetingTitleDialogProps {
  onClose: () => void;
  /** Start processing; an empty title means "without a title". */
  onProcess: (title: string) => void;
}

/** Asks for the meeting's title before the (long) processing starts. */
export const MeetingTitleDialog: React.FC<MeetingTitleDialogProps> = ({
  onClose,
  onProcess,
}) => {
  const { t } = useTranslation();
  const [title, setTitle] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const trimmed = title.trim();

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={t("settings.history.meetingTitle.title")}
      closeLabel={t("common.close")}
      initialFocusRef={inputRef as React.RefObject<HTMLElement>}
      className="sm:max-w-md"
      contentFades={false}
      footer={
        <>
          <Button variant="secondary" size="sm" onClick={() => onProcess("")}>
            {t("settings.history.meetingTitle.skip")}
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={!trimmed}
            onClick={() => onProcess(trimmed)}
          >
            {t("settings.history.meetingTitle.process")}
          </Button>
        </>
      }
    >
      <input
        ref={inputRef}
        className="w-full rounded-md border border-mid-gray/25 bg-transparent px-3 py-2 text-sm focus:outline-none focus:border-logo-primary"
        aria-label={t("settings.history.meetingTitle.title")}
        placeholder={t("settings.history.meetingTitle.placeholder")}
        value={title}
        onChange={(e) => setTitle(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && trimmed) onProcess(trimmed);
        }}
      />
    </Dialog>
  );
};
