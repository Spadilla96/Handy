import React, { useState } from "react";
import { Pencil } from "lucide-react";

interface EditableTitleProps {
  /** The title the user gave; empty when there is none. */
  value: string;
  /** Shown while there is no title. */
  fallback: string;
  placeholder: string;
  /** Tooltip of the title, which is a button. */
  hint: string;
  fallbackClassName?: string;
  /** Called with the trimmed title, only when it changed. */
  onSave: (title: string) => Promise<void> | void;
}

/** A heading that turns into a text field when clicked. Enter or leaving the
 *  field saves; Escape discards. */
export const EditableTitle: React.FC<EditableTitleProps> = ({
  value,
  fallback,
  placeholder,
  hint,
  fallbackClassName = "text-mid-gray font-normal italic",
  onSave,
}) => {
  const [draft, setDraft] = useState<string | null>(null);

  const save = () => {
    if (draft === null) return;
    const title = draft.trim();
    setDraft(null);
    if (title !== value) void onSave(title);
  };

  if (draft !== null) {
    return (
      <input
        autoFocus
        className="w-full bg-transparent border-b border-mid-gray/40 text-xl font-semibold focus:outline-none"
        aria-label={hint}
        placeholder={placeholder}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => {
          if (e.key === "Enter") save();
          if (e.key === "Escape") setDraft(null);
        }}
      />
    );
  }

  return (
    <button
      type="button"
      className={`group inline-flex items-center gap-2 max-w-full text-left text-xl font-semibold cursor-pointer ${
        value ? "" : fallbackClassName
      }`}
      title={hint}
      onClick={() => setDraft(value)}
    >
      <span className="truncate">{value || fallback}</span>
      <Pencil
        size={14}
        className="shrink-0 text-mid-gray opacity-0 group-hover:opacity-100"
      />
    </button>
  );
};
