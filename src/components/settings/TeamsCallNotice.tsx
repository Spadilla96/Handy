import React from "react";
import { useTranslation } from "react-i18next";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { useSettings } from "../../hooks/useSettings";

interface TeamsCallNoticeProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const TeamsCallNotice: React.FC<TeamsCallNoticeProps> = React.memo(
  ({ descriptionMode = "tooltip", grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    const enabled = getSetting("teams_call_notice") ?? true;

    return (
      <ToggleSwitch
        checked={enabled}
        onChange={(value) => updateSetting("teams_call_notice", value)}
        isUpdating={isUpdating("teams_call_notice")}
        label={t("settings.sound.teamsCallNotice.label")}
        description={t("settings.sound.teamsCallNotice.description")}
        descriptionMode={descriptionMode}
        grouped={grouped}
      />
    );
  },
);
