import { useEffect, useMemo, useRef, useState } from "react";
import { getExample, validateAvatar, type AvatarDefinition } from "open-bot-avatar";
import { mountAvatar, type MountedAvatar } from "open-bot-avatar/dom";
import { fluffy } from "open-bot-avatar/materials/fluffy";
import { useAccent } from "./theme/use-accent";

type LiveAvatarStage = "idle" | "sent" | "active";
export type AvatarChoice = "automatic" | "chat" | "sprout" | "mug" | "lightbulb";
type AvatarReaction = "idle" | "thinking" | "working" | "waiting" | "blocked" | "done";

interface ChatAvatarProps {
  sessionId: string;
  stage: LiveAvatarStage;
  shouldIntroduce: boolean;
  placement?: "session" | "welcome";
}

export const AVATAR_CHOICES: readonly AvatarChoice[] = ["automatic", "chat", "sprout", "mug", "lightbulb"];
export const AVATAR_STORAGE_KEY = "monolith.avatar";
export const CUSTOM_AVATARS_STORAGE_KEY = "monolith.customAvatars";
const EXAMPLE_IDS = ["chat", "sprout", "mug", "lightbulb"] as const;

export interface CustomAvatar {
  id: string;
  name: string;
  definition: AvatarDefinition;
}

export function readCustomAvatars(): CustomAvatar[] {
  try {
    const parsed = JSON.parse(window.localStorage.getItem(CUSTOM_AVATARS_STORAGE_KEY) ?? "[]") as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((item): item is CustomAvatar => {
      if (!item || typeof item !== "object") return false;
      const row = item as Record<string, unknown>;
      if (typeof row.id !== "string" || typeof row.name !== "string" || !row.definition) return false;
      return validateAvatar(row.definition).ok;
    });
  } catch {
    return [];
  }
}

export function importCustomAvatar(definition: AvatarDefinition): CustomAvatar {
  const validation = validateAvatar(definition);
  if (!validation.ok) {
    throw new Error(validation.errors.join(" "));
  }
  const id = `custom-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  const custom: CustomAvatar = {
    id,
    name: definition.name?.trim() || "Custom avatar",
    definition,
  };
  const current = readCustomAvatars();
  window.localStorage.setItem(CUSTOM_AVATARS_STORAGE_KEY, JSON.stringify([...current, custom]));
  window.dispatchEvent(new Event("monolith-avatar-change"));
  return custom;
}

export function readAvatarChoice(): AvatarChoice | string {
  const stored = window.localStorage.getItem(AVATAR_STORAGE_KEY);
  if (AVATAR_CHOICES.includes(stored as AvatarChoice) || readCustomAvatars().some((avatar) => avatar.id === stored)) {
    return stored as AvatarChoice | string;
  }
  return "automatic";
}

export function setAvatarChoice(choice: AvatarChoice | string) {
  window.localStorage.setItem(AVATAR_STORAGE_KEY, choice);
  window.dispatchEvent(new Event("monolith-avatar-change"));
}

function chooseAutomaticExampleId(sessionId: string): string {
  let hash = 0;
  for (let index = 0; index < sessionId.length; index += 1) {
    hash = ((hash << 5) - hash + sessionId.charCodeAt(index)) | 0;
  }
  return EXAMPLE_IDS[Math.abs(hash) % EXAMPLE_IDS.length];
}

export function contrastEyeColor(color: string): string {
  const normalized = color.trim().replace("#", "");
  if (!/^[0-9a-f]{6}$/i.test(normalized)) return "#151515";
  const r = parseInt(normalized.slice(0, 2), 16);
  const g = parseInt(normalized.slice(2, 4), 16);
  const b = parseInt(normalized.slice(4, 6), 16);
  const luminance = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  return luminance > 0.42 ? "#151515" : "#ffffff";
}

export function ChatAvatar({ sessionId, stage, shouldIntroduce, placement = "session" }: ChatAvatarProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const mountedRef = useRef<MountedAvatar | null>(null);
  const [settled, setSettled] = useState(!shouldIntroduce);
  const [choice, setChoice] = useState<AvatarChoice | string>(() => readAvatarChoice());
  const [reaction, setReaction] = useState<AvatarReaction>("idle");
  const reactionTimerRef = useRef<number | null>(null);
  const { accent } = useAccent();

  useEffect(() => {
    const refresh = () => setChoice(readAvatarChoice());
    window.addEventListener("monolith-avatar-change", refresh);
    return () => window.removeEventListener("monolith-avatar-change", refresh);
  }, []);

  const definition = useMemo(() => {
    if (choice !== "automatic" && readCustomAvatars().some((avatar) => avatar.id === choice)) {
      return readCustomAvatars().find((avatar) => avatar.id === choice)?.definition;
    }
    const exampleId = choice === "automatic" ? chooseAutomaticExampleId(sessionId) : String(choice);
    return getExample(exampleId);
  }, [choice, sessionId]);

  useEffect(() => {
    if (!shouldIntroduce || stage !== "idle") {
      setSettled(true);
      return;
    }

    setSettled(false);
    const timer = window.setTimeout(
      () => setSettled(true),
      window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 1100,
    );
    return () => window.clearTimeout(timer);
  }, [sessionId, shouldIntroduce, stage]);

  useEffect(() => {
    if (!hostRef.current || !definition) return;

    const accent = getComputedStyle(document.documentElement).getPropertyValue("--primary").trim();
    const eyeColor = contrastEyeColor(accent);
    mountedRef.current = mountAvatar(hostRef.current, {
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

    return () => {
      mountedRef.current?.destroy();
      mountedRef.current = null;
    };
  }, [accent, definition]);

  useEffect(() => {
    mountedRef.current?.update({
      state: reaction !== "idle"
        ? reaction
        : stage === "sent"
          ? "thinking"
          : stage === "active"
            ? "working"
            : "idle",
    });
  }, [reaction, stage]);

  useEffect(() => () => {
    if (reactionTimerRef.current != null) window.clearTimeout(reactionTimerRef.current);
  }, []);

  const react = () => {
    const reactions: AvatarReaction[] = ["thinking", "working", "waiting", "blocked", "done"];
    const available = reactions.filter((candidate) => candidate !== reaction);
    const next = available[Math.floor(Math.random() * available.length)];
    setReaction(next);
    if (reactionTimerRef.current != null) window.clearTimeout(reactionTimerRef.current);
    reactionTimerRef.current = window.setTimeout(
      () => setReaction("idle"),
      window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 450 : 1400,
    );
  };

  return (
    <div
      className={`chat-avatar-host chat-avatar-${placement}${settled ? " is-settled" : " is-intro"}${stage !== "idle" ? " is-active" : ""}${reaction !== "idle" ? " is-reaction" : ""}`}
      role="button"
      tabIndex={0}
      aria-label="Animate avatar"
      onClick={react}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          react();
        }
      }}
    >
      <div ref={hostRef} className="chat-avatar-canvas" />
    </div>
  );
}
