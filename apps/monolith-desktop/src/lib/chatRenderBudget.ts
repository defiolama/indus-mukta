// Avoid unbounded DOM creation, regex work and per-token repainting in the
// desktop WebView. The backend still stores the full completed response.
export const TEXT_PAGE_CHARS = 16_384;
export const MAX_LIVE_PREVIEW_CHARS = 32_768;
const MAX_RICH_LINES = 200;
const MAX_RICH_LINE_CHARS = 2_048;
const MAX_RICH_MARKERS = 1_000;

export function needsPlainTextPages(text: string): boolean {
  if (text.length > TEXT_PAGE_CHARS) return true;
  let lines = 1;
  let lineChars = 0;
  let markers = 0;
  for (const char of text) {
    if (char === "\n" || char === "\r") {
      if (++lines > MAX_RICH_LINES) return true;
      lineChars = 0;
    } else if (++lineChars > MAX_RICH_LINE_CHARS) {
      return true;
    }
    if ("*[]`|".includes(char) && ++markers > MAX_RICH_MARKERS) return true;
  }
  return false;
}

/** Bound the temporary live display and batch subscriber notifications. */
export class TextBuffer {
  private value = "";
  private limited = false;
  private listeners = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | undefined;

  append(chunk: string) {
    if (!chunk || this.limited) return;
    const remaining = MAX_LIVE_PREVIEW_CHARS - this.value.length;
    this.value += chunk.slice(0, remaining);
    if (chunk.length > remaining) {
      this.limited = true;
      this.value += "\n\n[Live preview limit reached. The completed response can be viewed after the turn.]";
    }
    if (this.listeners.size && this.timer === undefined) {
      this.timer = setTimeout(() => {
        this.timer = undefined;
        this.listeners.forEach(listener => listener());
      }, 32);
    }
  }

  get() {
    return this.value;
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
      if (!this.listeners.size && this.timer !== undefined) {
        clearTimeout(this.timer);
        this.timer = undefined;
      }
    };
  };
}
