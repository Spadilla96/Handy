import React, { useCallback, useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { commands, type KnownPerson } from "@/bindings";
import { Dialog } from "../../ui/Dialog";

interface VoicesDialogProps {
  onClose: () => void;
}

/** The people Handy recognises by voice: rename, merge or forget them. */
export const VoicesDialog: React.FC<VoicesDialogProps> = ({ onClose }) => {
  const { t } = useTranslation();
  const [people, setPeople] = useState<KnownPerson[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const res = await commands.listKnownPeople();
    if (res.status === "ok") setPeople(res.data);
    else setError(res.error);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const rename = async (from: string, to: string) => {
    if (!to || to === from) return;
    const merges = people?.some(
      (p) => p.name !== from && p.name.toLowerCase() === to.toLowerCase(),
    );
    if (
      merges &&
      !window.confirm(t("meetings.voices.confirmMerge", { from, to }))
    ) {
      await refresh();
      return;
    }
    const res = await commands.renameKnownPerson(from, to);
    setError(res.status === "error" ? res.error : null);
    await refresh();
  };

  const forget = async (name: string) => {
    if (!window.confirm(t("meetings.voices.confirmForget", { name }))) return;
    const res = await commands.forgetKnownPerson(name);
    setError(res.status === "error" ? res.error : null);
    await refresh();
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={t("meetings.voices.title")}
      description={t("meetings.voices.description")}
      closeLabel={t("common.close")}
    >
      {error && <p className="pb-2 text-xs text-red-400">{error}</p>}
      {people?.length === 0 && (
        <p className="py-4 text-sm text-mid-gray">
          {t("meetings.voices.empty")}
        </p>
      )}
      <ul className="divide-y divide-mid-gray/15">
        {people?.map((person) => (
          <li
            // Remounts after a rename, so the field shows the saved name.
            key={`${person.name}-${person.samples}`}
            className="flex items-center gap-3 py-1.5"
          >
            <input
              className="flex-1 min-w-0 bg-transparent border-b border-transparent text-sm hover:border-mid-gray/30 focus:border-logo-primary focus:outline-none"
              aria-label={t("meetings.voices.name")}
              defaultValue={person.name}
              onBlur={(e) => void rename(person.name, e.target.value.trim())}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
              }}
            />
            <span className="shrink-0 text-xs text-mid-gray tabular-nums">
              {t("meetings.voices.samples", { count: person.samples })}
            </span>
            <button
              type="button"
              className="shrink-0 rounded-md p-1.5 text-mid-gray hover:bg-mid-gray/15 hover:text-red-400 cursor-pointer"
              aria-label={t("meetings.voices.forget", { name: person.name })}
              title={t("meetings.voices.forget", { name: person.name })}
              onClick={() => void forget(person.name)}
            >
              <Trash2 size={14} />
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
};
