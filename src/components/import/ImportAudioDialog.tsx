import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { FileAudio, Loader2 } from "lucide-react";
import { commands, type ModelInfo } from "@/bindings";
import { Dialog } from "../ui/Dialog";
import { useImportStore } from "../../stores/importStore";

const fileNameOf = (path: string) => path.split(/[\\/]/).pop() ?? path;
const stemOf = (name: string) => name.replace(/\.[^.]+$/, "");

interface ImportAudioDialogProps {
  /** File picked by the user; `null` keeps the dialog closed. */
  path: string | null;
  onClose: () => void;
}

/**
 * Asks, right after a file is picked, whether it is a meeting and with which
 * options, then imports it into History.
 */
export const ImportAudioDialog: React.FC<ImportAudioDialogProps> = ({
  path,
  onClose,
}) => {
  const { t } = useTranslation();
  const importFile = useImportStore((s) => s.importFile);
  const [meeting, setMeeting] = useState(false);
  const [name, setName] = useState("");
  const [model, setModel] = useState("");
  const [enhance, setEnhance] = useState(true);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [importing, setImporting] = useState(false);

  const fileName = path ? fileNameOf(path) : "";

  // A new file starts from the defaults.
  useEffect(() => {
    if (!path) return;
    setMeeting(false);
    setName(stemOf(fileNameOf(path)));
    setModel("");
    setEnhance(true);
    setImporting(false);
  }, [path]);

  useEffect(() => {
    if (!meeting || models.length > 0) return;
    void commands.getAvailableModels().then((res) => {
      if (res.status === "ok") {
        setModels(res.data.filter((m) => m.is_downloaded));
      }
    });
  }, [meeting, models.length]);

  const submit = async () => {
    if (!path || importing) return;
    setImporting(true);
    const ok = await importFile(path, { meeting, name, model, enhance });
    setImporting(false);
    if (ok) onClose();
  };

  return (
    <Dialog
      open={path !== null}
      onOpenChange={(open) => !open && !importing && onClose()}
      title={t("import.title")}
      closeLabel={t("import.cancel")}
      dismissible={!importing}
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            disabled={importing}
            className="h-9 px-4 rounded-lg text-sm border border-mid-gray/25 hover:bg-mid-gray/15 cursor-pointer disabled:opacity-40"
          >
            {t("import.cancel")}
          </button>
          <button
            type="button"
            onClick={() => void submit()}
            disabled={importing}
            className="inline-flex items-center gap-2 h-9 px-4 rounded-lg text-sm font-semibold text-white bg-background-ui hover:bg-background-ui/80 cursor-pointer disabled:opacity-60"
          >
            {importing && <Loader2 size={14} className="animate-spin" />}
            {importing ? t("import.converting") : t("import.import")}
          </button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-center gap-2 text-sm min-w-0">
          <FileAudio size={16} className="shrink-0 text-mid-gray" />
          <span className="truncate" title={path ?? undefined}>
            {fileName}
          </span>
        </div>

        <label className="flex items-center justify-between gap-3 rounded-lg border border-mid-gray/20 px-3 py-2.5 cursor-pointer">
          <span className="text-sm font-medium">{t("import.isMeeting")}</span>
          <input
            type="checkbox"
            role="switch"
            checked={meeting}
            onChange={(e) => setMeeting(e.target.checked)}
            disabled={importing}
            className="size-4 accent-logo-primary"
          />
        </label>

        {meeting && (
          <div className="space-y-3 rounded-lg border border-mid-gray/20 bg-mid-gray/5 p-3">
            <label className="block space-y-1">
              <span className="text-xs text-mid-gray">
                {t("import.meetingName")}
              </span>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                disabled={importing}
                className="w-full rounded-md border border-mid-gray/25 bg-background px-2 py-1.5 text-sm"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-xs text-mid-gray">{t("import.model")}</span>
              <select
                value={model}
                onChange={(e) => setModel(e.target.value)}
                disabled={importing}
                className="w-full rounded-md border border-mid-gray/25 bg-background px-2 py-1.5 text-sm"
              >
                <option value="">{t("import.modelDefault")}</option>
                {models.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.name}
                  </option>
                ))}
              </select>
            </label>
            <label
              className="flex items-start gap-2 text-sm cursor-pointer"
              title={t("settings.history.retranscribeEnhanceHint")}
            >
              <input
                type="checkbox"
                checked={enhance}
                onChange={(e) => setEnhance(e.target.checked)}
                disabled={importing}
                className="mt-0.5"
              />
              <span>{t("import.enhance")}</span>
            </label>
          </div>
        )}
      </div>
    </Dialog>
  );
};
