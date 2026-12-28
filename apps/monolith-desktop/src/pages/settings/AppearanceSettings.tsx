// 外观：主题三档（store.theme）+ 强调色（html[data-accent] / useAccent）。
// 无界面字号档 token，不做字号设置。

import { flushSync } from "react-dom";
import { useEffect, useRef, useState } from "react";
import { Monitor, Moon, Sun, Plus, X } from "lucide-react";
import type { MouseEvent, ReactNode } from "react";
import { useAccent } from "../../components/theme/use-accent";
import { ACCENTS } from "../../components/theme/theme-config";
import { applyThemeWithTransition } from "../../components/theme/theme-transition";
import { useAppStore, type Theme } from "../../store/app";
import { cn } from "../../lib/utils";
import { useLocale } from "../../lib/i18n";
import { SettingRow } from "./SettingsPrimitives";
import { getExample } from "open-bot-avatar";
import { mountAvatar, type MountedAvatar } from "open-bot-avatar/dom";
import { fluffy } from "open-bot-avatar/materials/fluffy";
import { validateAvatar } from "open-bot-avatar";
import { useDialogFocus } from "../../lib/useDialogFocus";
import {
  AVATAR_CHOICES,
  importCustomAvatar,
  readCustomAvatars,
  readAvatarChoice,
  setAvatarChoice,
  contrastEyeColor,
  type AvatarChoice,
  type CustomAvatar,
} from "../../components/ChatAvatar";

function resolveDark(theme: Theme): boolean {
  if (theme === "dark") return true;
  if (theme === "light") return false;
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

function AvatarPreview({ choice, accent }: { choice: AvatarChoice | string; accent: string }) {
  const hostRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!hostRef.current) return;
    const custom = readCustomAvatars().find((avatar) => avatar.id === choice);
    const exampleId = choice === "automatic" ? "chat" : String(choice);
    const definition = custom?.definition ?? getExample(exampleId);
    if (!definition) return;
    const accent = getComputedStyle(document.documentElement).getPropertyValue("--primary").trim();
    const eyeColor = contrastEyeColor(accent);
    const mounted: MountedAvatar = mountAvatar(hostRef.current, {
      definition,
      color: accent || "#059669",
      eyeColor,
      state: "idle",
      material: fluffy,
      followPointer: false,
      label: "",
      depth: 6,
      reducedMotion: "system",
      renderer: "canvas",
    });
    return () => mounted.destroy();
  }, [choice, accent]);

  return <div ref={hostRef} className="settings-avatar-preview" aria-hidden="true" />;
}

const AVATAR_LABELS: Record<AvatarChoice, string> = {
  automatic: "Automatic",
  chat: "Chat",
  sprout: "Sprout",
  mug: "Mug",
  lightbulb: "Lightbulb",
};

function CustomAvatarModal({ onClose, onImported }: { onClose: () => void; onImported: (avatar: CustomAvatar) => void }) {
  const dialogRef = useDialogFocus<HTMLDivElement>(onClose);
  const [avatarJson, setAvatarJson] = useState("");
  const [avatarImportError, setAvatarImportError] = useState("");

  return (
    <div className="feature-dialog-backdrop" role="presentation" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <section ref={dialogRef} tabIndex={-1} className="feature-dialog" role="dialog" aria-modal="true" aria-labelledby="custom-avatar-title">
        <header>
          <h2 id="custom-avatar-title">Add custom avatar</h2>
          <button type="button" className="feature-icon-button" aria-label="Close" onClick={onClose}><X size={16} /></button>
        </header>
        <div className="feature-dialog-body">
          <label className="settings-avatar-import">
            <span>Open Bot Avatar JSON</span>
            <textarea
              value={avatarJson}
              onChange={(event) => {
                setAvatarJson(event.target.value);
                setAvatarImportError("");
              }}
              placeholder={'{\n  "version": 1,\n  "id": "custom",\n  "name": "Custom",\n  "body": { "path": "M20 20 H80 V80 H20 Z" },\n  "eyes": { "x": 50, "y": 46, "spacing": 15, "scale": 1 }\n}'}
              rows={10}
              aria-label="Custom avatar JSON"
            />
          </label>
          {avatarImportError && <p className="settings-avatar-import-error" role="alert">{avatarImportError}</p>}
        </div>
        <footer>
          <button type="button" className="feature-button is-secondary" onClick={onClose}>Cancel</button>
          <button
            type="button"
            className="feature-button is-primary"
            disabled={!avatarJson.trim()}
            onClick={() => {
              try {
                const parsed = JSON.parse(avatarJson) as unknown;
                const validation = validateAvatar(parsed);
                if (!validation.ok) {
                  setAvatarImportError(validation.errors.join(" "));
                  return;
                }
                if (!validation.value) {
                  setAvatarImportError("The avatar JSON could not be validated.");
                  return;
                }
                onImported(importCustomAvatar(validation.value));
              } catch (error) {
                setAvatarImportError(error instanceof Error ? error.message : "Invalid avatar JSON.");
              }
            }}
          >
            Add avatar
          </button>
        </footer>
      </section>
    </div>
  );
}

export function AppearanceSettings() {
  const { t } = useLocale();
  const theme = useAppStore((state) => state.theme);
  const setTheme = useAppStore((state) => state.setTheme);
  const { accent, setAccent, setCustomAccent } = useAccent();
  const [avatarChoice, setAvatarChoiceState] = useState<AvatarChoice | string>(() => readAvatarChoice());
  const [customAvatars, setCustomAvatars] = useState<CustomAvatar[]>(() => readCustomAvatars());
  const [avatarModalOpen, setAvatarModalOpen] = useState(false);
  const [customColor, setCustomColor] = useState(() => window.localStorage.getItem("monolith.customAccent") ?? "#14b8a6");
  const themeOptions: Array<{ value: Theme; icon: ReactNode; label: string }> = [
    { value: "system", icon: <Monitor size={15} />, label: t("system") },
    { value: "light", icon: <Sun size={15} />, label: t("light") },
    { value: "dark", icon: <Moon size={15} />, label: t("dark") },
  ];

  const changeTheme = (key: Theme, event: MouseEvent<HTMLButtonElement>) => {
    if (key === theme) return;
    const targetDark = resolveDark(key);
    if (resolveDark(theme) === targetDark) {
      setTheme(key);
      return;
    }
    const rect = event.currentTarget.getBoundingClientRect();
    applyThemeWithTransition(targetDark, () => flushSync(() => setTheme(key)), {
      x: rect.left + rect.width / 2,
      y: rect.top + rect.height / 2,
    });
  };

  return (
    <div className="settings-form-stack">
      <SettingRow
        title={t("theme")}
        control={
          <div className="settings-theme-segment" role="radiogroup" aria-label={t("theme")}>
            {themeOptions.map((option) => (
              <button
                key={option.value}
                type="button"
                role="radio"
                aria-checked={theme === option.value}
                aria-label={option.label}
                title={option.label}
                className={cn(theme === option.value && "is-active")}
                onClick={(event) => changeTheme(option.value, event)}
              >
                {option.icon}
              </button>
            ))}
          </div>
        }
      />
      <SettingRow
        title={t("accentColor")}
        control={
          <div className="settings-accent-swatches" role="radiogroup" aria-label={t("accentColor")}>
            {ACCENTS.filter((preset) => preset.key !== "custom").map((preset) => (
              <button
                key={preset.key}
                type="button"
                role="radio"
                aria-checked={accent === preset.key}
                aria-label={preset.label}
                title={preset.label}
                className={cn("settings-accent-swatch", accent === preset.key && "is-active")}
                style={{ background: preset.swatch }}
                onClick={() => setAccent(preset.key)}
              />
            ))}
            <label
              className={cn("settings-accent-swatch settings-accent-swatch-custom", accent === "custom" && "is-active")}
              title="Custom color"
            >
              <input
                type="color"
                aria-label="Custom accent color"
                value={customColor}
                onChange={(event) => {
                  const next = event.target.value;
                  setCustomColor(next);
                  setCustomAccent(next);
                }}
              />
            </label>
          </div>
        }
      />
      <SettingRow
        title="App avatar"
        description="Choose the animated mascot used in chat and on the Welcome screen."
        control={
          <button type="button" className="feature-button is-secondary" onClick={() => setAvatarModalOpen(true)}>
            <Plus size={14} />
            Add avatar
          </button>
        }
      />
      <div className="settings-avatar-options" role="radiogroup" aria-label="App avatar">
        {AVATAR_CHOICES.map((choice) => (
          <button
            key={choice}
            type="button"
            role="radio"
            aria-checked={avatarChoice === choice}
            className={cn("settings-avatar-option", avatarChoice === choice && "is-active")}
            onClick={() => {
              setAvatarChoice(choice);
              setAvatarChoiceState(choice);
            }}
          >
            <AvatarPreview choice={choice} accent={accent} />
            <span>{AVATAR_LABELS[choice]}</span>
          </button>
        ))}
        {customAvatars.map((avatar) => (
          <button
            key={avatar.id}
            type="button"
            role="radio"
            aria-checked={avatarChoice === avatar.id}
            className={cn("settings-avatar-option", avatarChoice === avatar.id && "is-active")}
            onClick={() => {
              setAvatarChoice(avatar.id);
              setAvatarChoiceState(avatar.id);
            }}
          >
            <AvatarPreview choice={avatar.id} accent={accent} />
            <span>{avatar.name}</span>
          </button>
        ))}
      </div>
      {avatarModalOpen && (
        <CustomAvatarModal
          onClose={() => setAvatarModalOpen(false)}
          onImported={(avatar) => {
            setCustomAvatars(readCustomAvatars());
            setAvatarChoice(avatar.id);
            setAvatarChoiceState(avatar.id);
            setAvatarModalOpen(false);
          }}
        />
      )}
    </div>
  );
}
