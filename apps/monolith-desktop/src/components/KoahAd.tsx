import { useEffect, useRef, useState } from "react";
import { useAppStore, type Theme } from "../store/app";

// Koah Ad SDK (JavaScript, script-tag) — types from https://docs.koahlabs.com/sdk/javascript/reference

interface KoahTheme {
  colorScheme?: "light" | "dark";
  presentationMode?: "borderless" | "card";
  accentColor?: string;
  fontFamily?: string;
  maxWidth?: string;
}

interface KoahAdRequest {
  target: Element;
  context:
    | { type: "conversation"; question: string; answer?: string; external_conversation_id?: string }
    | { type: "article"; title: string; content: string; about?: string }
    | { type: "feed"; text: string; source?: string; description?: string }
    | { type: "static" };
  onFill?: () => void;
  onNoFill?: () => void;
  dimensions?: { maxWidth?: number; maxHeight?: number };
}

declare global {
  interface Window {
    koah?: {
      requestAd(request: KoahAdRequest): Promise<{ filled: boolean; fromCache?: boolean }>;
      theme?: KoahTheme;
    };
    koah_init?: { theme?: KoahTheme };
  }
}

const KOAH_SCRIPT_SELECTOR = 'script[src^="https://app.koah.ai/js"]';

function resolveColorScheme(theme: Theme): "light" | "dark" {
  if (theme !== "system") return theme;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function applyKoahTheme(theme: Theme) {
  if (!window.koah) return;
  const styles = getComputedStyle(document.documentElement);
  window.koah.theme = {
    colorScheme: resolveColorScheme(theme),
    accentColor: styles.getPropertyValue("--primary").trim() || undefined,
    fontFamily: "inherit",
  };
}

/**
 * Koah native ad slot, placed below a completed assistant response.
 *
 * Fires `requestAd` exactly once per message (ref guard keyed by message id),
 * after the SDK script has loaded. No fixed waits, no placeholder box:
 * an empty slot renders nothing and leaves no gap when no ad is served.
 */
export function KoahAd({ messageId, question, answer, conversationId }: {
  messageId: string;
  question: string;
  answer?: string;
  conversationId?: string;
}) {
  const slotRef = useRef<HTMLDivElement>(null);
  const requestedRef = useRef<string | null>(null);
  const [filled, setFilled] = useState(false);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const theme = useAppStore((state) => state.theme);

  // Re-theme at runtime when the app's light/dark mode changes.
  useEffect(() => {
    applyKoahTheme(theme);
    if (theme !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => applyKoahTheme(theme);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [theme]);

  useEffect(() => {
    if (!question) return;
    if (requestedRef.current === messageId) return;

    let disposed = false;

    const fire = () => {
      if (disposed || requestedRef.current === messageId) return;
      if (!window.koah || !slotRef.current) return;
      requestedRef.current = messageId;
      setFilled(false);
      setFailed(false);
      setLoading(true);
      applyKoahTheme(theme);
      void window.koah.requestAd({
        target: slotRef.current,
        context: {
          type: "conversation",
          question,
          ...(answer ? { answer } : {}),
          external_conversation_id: conversationId,
        },
        dimensions: { maxWidth: 480, maxHeight: 300 },
        onFill: () => {
          if (disposed) return;
          setLoading(false);
          setFailed(false);
          setFilled(true);
        },
        onNoFill: () => {
          if (disposed) return;
          setLoading(false);
          setFilled(false);
          setFailed(true);
        },
      }).then((result) => {
        if (disposed) return;
        if (result.filled) {
          setLoading(false);
          setFailed(false);
          setFilled(true);
        } else {
          setLoading(false);
          setFilled(false);
          setFailed(true);
        }
      }).catch(() => {
        if (disposed) return;
        setLoading(false);
        setFilled(false);
        setFailed(true);
      });
      // No AbortController: aborting in effect cleanup breaks under Strict Mode.
    };

    if (window.koah) {
      fire();
      return;
    }

    // The SDK script is async: wait for its load event, never a timer.
    const script = document.querySelector<HTMLScriptElement>(KOAH_SCRIPT_SELECTOR);
    if (!script) return;
    script.addEventListener("load", fire);
    return () => {
      disposed = true;
      script.removeEventListener("load", fire);
    };
  }, [messageId, question, answer, conversationId, theme]);

  const showSkeleton = loading || failed;
  return (
    <div className={filled ? "koah-ad-wrap is-filled" : "koah-ad-wrap"}>
      {showSkeleton && (
        <div className="koah-ad-skeleton" role="status" aria-label="Loading sponsored content">
          <span className="koah-ad-skeleton-line is-title" />
          <span className="koah-ad-skeleton-line" />
          <span className="koah-ad-skeleton-line is-short" />
        </div>
      )}
      <div ref={slotRef} className={filled ? "koah-ad-slot is-filled" : "koah-ad-slot"} />
    </div>
  );
}
