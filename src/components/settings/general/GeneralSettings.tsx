import React from "react";
import { useTranslation } from "react-i18next";
import { type } from "@tauri-apps/plugin-os";
import { MicrophoneSelector } from "../MicrophoneSelector";
import {
  AudioSourceSelector,
  SystemAudioDeviceSelector,
} from "../AudioSourceSelector";
import { ChannelSelector } from "../ChannelSelector";
import { ShortcutInput } from "../ShortcutInput";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { OutputDeviceSelector } from "../OutputDeviceSelector";
import { ShortcutActivationSetting } from "../ShortcutActivation";
import { AudioFeedback } from "../AudioFeedback";
import { useSettings } from "../../../hooks/useSettings";
import { VolumeSlider } from "../VolumeSlider";
import { MuteWhileRecording } from "../MuteWhileRecording";
import { TeamsCallNotice } from "../TeamsCallNotice";
import { TeamsMicSync } from "../TeamsMicSync";
import { ModelSettingsCard } from "./ModelSettingsCard";

export const GeneralSettings: React.FC = () => {
  const { t } = useTranslation();
  const { audioFeedbackEnabled, getSetting } = useSettings();
  const isLinux = type() === "linux";
  const isWindows = type() === "windows";
  const audioSource = isWindows ? getSetting("audio_source") : "microphone";
  const usesMicrophone = audioSource !== "system";
  const usesSystemAudio =
    audioSource === "system" || audioSource === "microphone_and_system";
  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <SettingsGroup title={t("settings.general.title")}>
        <ShortcutInput shortcutId="transcribe" grouped={true} />
        <ShortcutActivationSetting descriptionMode="tooltip" grouped={true} />
        {/* Cancel shortcut remains hidden on Linux because of dynamic shortcut instability. */}
        {!isLinux && <ShortcutInput shortcutId="cancel" grouped={true} />}
      </SettingsGroup>
      <ModelSettingsCard />
      <SettingsGroup title={t("settings.sound.title")}>
        {isWindows && (
          <AudioSourceSelector descriptionMode="tooltip" grouped={true} />
        )}
        {usesMicrophone && (
          <>
            <MicrophoneSelector descriptionMode="tooltip" grouped={true} />
            <ChannelSelector descriptionMode="tooltip" grouped={true} />
          </>
        )}
        {usesSystemAudio && (
          <SystemAudioDeviceSelector descriptionMode="tooltip" grouped={true} />
        )}
        {isWindows && usesMicrophone && (
          <TeamsMicSync descriptionMode="tooltip" grouped={true} />
        )}
        {isWindows && (
          <TeamsCallNotice descriptionMode="tooltip" grouped={true} />
        )}
        {/* Muting the output would silence the captured system audio. */}
        {!usesSystemAudio && (
          <MuteWhileRecording descriptionMode="tooltip" grouped={true} />
        )}
        <AudioFeedback descriptionMode="tooltip" grouped={true} />
        <OutputDeviceSelector
          descriptionMode="tooltip"
          grouped={true}
          disabled={!audioFeedbackEnabled}
        />
        <VolumeSlider disabled={!audioFeedbackEnabled} />
      </SettingsGroup>
    </div>
  );
};
