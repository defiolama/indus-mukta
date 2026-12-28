import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { getUsageOverview, isTauriRuntime, listItems, listSessions, type Session } from "../lib/ipc";
import { useLocale } from "../lib/i18n";

const DAY_MS = 24 * 60 * 60 * 1000;
const HOUR_MS = 60 * 60 * 1000;
const MAX_MESSAGE_SESSIONS = 60;
const MAX_ITEMS_PER_SESSION = 1000;
const HEATMAP_COLUMNS = 26;
const HEATMAP_ROWS = 7;
const HEATMAP_CELL_COUNT = HEATMAP_COLUMNS * HEATMAP_ROWS;

type UsageRange = "all" | "30d" | "7d";
type UsageView = "overview" | "models";

const MODEL_COLORS = ["#4f86e8", "#79a7f2", "#a6c5f6", "#6c75d9", "#8c94e8"];

type HeatmapCell = {
  start: Date | null;
  end: Date | null;
  count: number;
  level: number;
  placeholder: boolean;
};

function startOfLocalDay(value: Date) {
  return new Date(value.getFullYear(), value.getMonth(), value.getDate());
}

function dateKey(value: Date) {
  const year = value.getFullYear();
  const month = String(value.getMonth() + 1).padStart(2, "0");
  const day = String(value.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function rangeStart(range: UsageRange, now: Date) {
  if (range === "all") return null;
  const result = startOfLocalDay(now);
  result.setDate(result.getDate() - (range === "30d" ? 29 : 6));
  return result;
}

function intervalEnd(now: Date, intervalHours: number) {
  const result = new Date(now);
  result.setMinutes(0, 0, 0);
  result.setHours(Math.floor(result.getHours() / intervalHours) * intervalHours + intervalHours);
  return result;
}

function heatmapWindow(range: UsageRange, now: Date) {
  if (range === "all") {
    const end = startOfLocalDay(now);
    end.setDate(end.getDate() + 1);
    return { end, bucketMs: DAY_MS, bucketCount: HEATMAP_CELL_COUNT };
  }

  if (range === "30d") {
    return { end: intervalEnd(now, 4), bucketMs: 4 * HOUR_MS, bucketCount: 30 * 6 };
  }

  return { end: intervalEnd(now, 1), bucketMs: HOUR_MS, bucketCount: 7 * 24 };
}

function buildHeatmap(range: UsageRange, sessions: Session[], now: Date) {
  const { end, bucketMs, bucketCount } = heatmapWindow(range, now);
  const startMs = end.getTime() - bucketCount * bucketMs;
  const counts = Array.from({ length: bucketCount }, () => 0);

  for (const session of sessions) {
    const index = Math.floor((session.created_at_ms - startMs) / bucketMs);
    if (index >= 0 && index < bucketCount) counts[index] += 1;
  }

  const placeholders: HeatmapCell[] = Array.from(
    { length: HEATMAP_CELL_COUNT - bucketCount },
    () => ({ start: null, end: null, count: 0, level: 0, placeholder: true }),
  );
  const activeCells: HeatmapCell[] = counts.map((count, index) => {
    const cellStart = new Date(startMs + index * bucketMs);
    return {
      start: cellStart,
      end: new Date(cellStart.getTime() + bucketMs),
      count,
      level: count === 0 ? 0 : Math.min(4, count),
      placeholder: false,
    };
  });
  const cells = [...placeholders, ...activeCells];
  const columns = Array.from({ length: HEATMAP_COLUMNS }, (_, columnIndex) => (
    cells.slice(columnIndex * HEATMAP_ROWS, (columnIndex + 1) * HEATMAP_ROWS)
  ));

  return { columns, slotMinutes: bucketMs / 60_000 };
}

function heatmapCellTitle(cell: HeatmapCell, range: UsageRange, locale: string, taskLabel: string) {
  if (!cell.start || !cell.end) return undefined;
  if (range === "all") {
    return `${new Intl.DateTimeFormat(locale, { year: "numeric", month: "short", day: "numeric" }).format(cell.start)} · ${cell.count}${taskLabel}`;
  }

  const formatter = new Intl.DateTimeFormat(locale, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
  return `${formatter.format(cell.start)} – ${formatter.format(new Date(cell.end.getTime() - 1))} · ${cell.count}${taskLabel}`;
}

function countStreaks(sessions: Session[], today: Date) {
  const activeKeys = Array.from(new Set(sessions.map((session) => dateKey(new Date(session.created_at_ms))))).sort();
  if (activeKeys.length === 0) return { current: 0, longest: 0 };

  let longest = 1;
  let running = 1;
  for (let index = 1; index < activeKeys.length; index += 1) {
    const previous = new Date(`${activeKeys[index - 1]}T00:00:00`);
    const current = new Date(`${activeKeys[index]}T00:00:00`);
    if (Math.round((current.getTime() - previous.getTime()) / DAY_MS) === 1) {
      running += 1;
      longest = Math.max(longest, running);
    } else {
      running = 1;
    }
  }

  const todayKey = dateKey(today);
  const yesterday = new Date(today);
  yesterday.setDate(yesterday.getDate() - 1);
  const activeSet = new Set(activeKeys);
  let cursor = activeSet.has(todayKey) ? new Date(today) : activeSet.has(dateKey(yesterday)) ? yesterday : null;
  let current = 0;
  while (cursor && activeSet.has(dateKey(cursor))) {
    current += 1;
    cursor.setDate(cursor.getDate() - 1);
  }

  return { current, longest };
}

function peakHour(sessions: Session[], locale: string) {
  if (sessions.length === 0) return "—";
  const counts = Array.from({ length: 24 }, () => 0);
  for (const session of sessions) counts[new Date(session.created_at_ms).getHours()] += 1;
  const hour = counts.indexOf(Math.max(...counts));
  const sample = new Date();
  sample.setHours(hour, 0, 0, 0);
  return new Intl.DateTimeFormat(locale, { hour: "numeric" }).format(sample);
}

function formatTokens(value: number, locale: string) {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(value >= 10_000_000 ? 0 : 1)}M`;
  if (value >= 1_000) return `${(value / 1_000).toFixed(value >= 100_000 ? 0 : 1)}K`;
  return value.toLocaleString(locale);
}

function compactDailyUsage(days: Array<{ day: string; input_tokens: number; output_tokens: number }>) {
  const limit = 12;
  if (days.length <= limit) return days;
  const groupSize = Math.ceil(days.length / limit);
  const result = [];
  for (let index = 0; index < days.length; index += groupSize) {
    const group = days.slice(index, index + groupSize);
    result.push({
      day: group[group.length - 1].day,
      input_tokens: group.reduce((total, item) => total + item.input_tokens, 0),
      output_tokens: group.reduce((total, item) => total + item.output_tokens, 0),
    });
  }
  return result;
}

export function UsageHeatmap() {
  const { locale, t } = useLocale();
  const [view, setView] = useState<UsageView>("overview");
  const [range, setRange] = useState<UsageRange>("all");
  const usageStartMs = useMemo(() => rangeStart(range, new Date())?.getTime(), [range]);
  const tauri = isTauriRuntime();
  const { data: sessions = [], isError } = useQuery({
    queryKey: ["usage-overview-sessions"],
    queryFn: () => listSessions(5000, 0),
    staleTime: 30_000,
  });
  const { data: usageSummary, isError: usageError } = useQuery({
    queryKey: ["usage-overview-tokens", range, usageStartMs],
    queryFn: () => getUsageOverview(usageStartMs),
    enabled: tauri,
    staleTime: 30_000,
  });

  const filteredSessions = useMemo(() => {
    const start = rangeStart(range, new Date());
    return start ? sessions.filter((session) => session.created_at_ms >= start.getTime()) : sessions;
  }, [range, sessions]);

  const messageRoots = useMemo(
    () => filteredSessions.filter((session) => session.root_thread_id).slice(0, MAX_MESSAGE_SESSIONS),
    [filteredSessions],
  );
  const messageQueryKey = messageRoots.map((session) => `${session.id}:${session.updated_at_ms}`).join("|");
  const { data: messageSummary } = useQuery({
    queryKey: ["usage-overview-messages", range, messageQueryKey],
    enabled: messageRoots.length > 0,
    staleTime: 30_000,
    queryFn: async () => {
      const results = await Promise.all(
        messageRoots.map((session) => listItems(session.root_thread_id!, MAX_ITEMS_PER_SESSION, 0)),
      );
      const count = results.reduce(
        (total, items) => total + items.filter((item) => item.kind === "message" && (item.role === "user" || item.role === "assistant")).length,
        0,
      );
      const truncated = filteredSessions.filter((session) => session.root_thread_id).length > MAX_MESSAGE_SESSIONS
        || results.some((items) => items.length === MAX_ITEMS_PER_SESSION);
      return { count, truncated };
    },
  });

  const overview = useMemo(() => {
    const today = startOfLocalDay(new Date());
    const heatmap = buildHeatmap(range, sessions, new Date());
    const activeDays = new Set(filteredSessions.map((session) => dateKey(new Date(session.created_at_ms)))).size;
    const streaks = countStreaks(filteredSessions, today);
    return {
      ...heatmap,
      activeDays,
      currentStreak: streaks.current,
      longestStreak: streaks.longest,
      peakHour: peakHour(filteredSessions, locale),
    };
  }, [filteredSessions, locale, range, sessions]);

  const messages = messageRoots.length === 0
    ? "0"
    : messageSummary
      ? `${messageSummary.count.toLocaleString(locale)}${messageSummary.truncated ? "+" : ""}`
      : "—";
  const totalTokens = usageSummary
    ? usageSummary.total_input_tokens + usageSummary.total_output_tokens
    : null;
  const chartDays = useMemo(() => compactDailyUsage(usageSummary?.daily ?? []), [usageSummary?.daily]);
  const chartMaximum = Math.max(
    1,
    ...chartDays.map((day) => day.input_tokens + day.output_tokens),
  );
  // 取不到的指标直接省略格子，不显示占位符，绝不伪造。
  const metrics = ([
    [t("usageSessions"), filteredSessions.length.toLocaleString(locale)],
    [t("usageMessages"), messages],
    [t("totalTokens"), totalTokens == null ? "—" : formatTokens(totalTokens, locale)],
    [t("usageActiveDays"), overview.activeDays.toLocaleString(locale)],
    [t("currentStreak"), `${overview.currentStreak}${t("daySuffix")}`],
    [t("longestStreak"), `${overview.longestStreak}${t("daySuffix")}`],
    [t("peakHour"), overview.peakHour],
    [t("favoriteModel"), usageSummary?.models[0]?.model_name ?? "—"],
  ] as Array<[string, string]>).filter(([, value]) => value !== "—");

  return (
    <section className="usage-overview" aria-label={t("usageActivity")}>
      <header className="usage-overview-toolbar">
        <div className="usage-overview-tabs">
          <button type="button" className={view === "overview" ? "is-active" : ""} onClick={() => setView("overview")}>{t("overview")}</button>
          <button type="button" className={view === "models" ? "is-active" : ""} onClick={() => setView("models")}>{t("models")}</button>
        </div>
        <div className="usage-range-tabs" aria-label={t("usageRange")}>
          {(["all", "30d", "7d"] as UsageRange[]).map((value) => (
            <button type="button" key={value} className={range === value ? "is-active" : ""} onClick={() => setRange(value)}>
              {value === "all" ? t("all") : value}
            </button>
          ))}
        </div>
      </header>

      {view === "overview" ? (
        <>
          <div className="usage-metric-grid">
            {metrics.map(([label, value]) => (
              <div className="usage-metric" key={label}>
                <span>{label}</span>
                <strong>{value}</strong>
              </div>
            ))}
          </div>

          <div
            className="usage-compact-grid"
            aria-label={t("usageActivity")}
            data-range={range}
            data-slot-minutes={overview.slotMinutes}
          >
            {overview.columns.map((column, columnIndex) => (
              <div className="usage-compact-week" key={columnIndex}>
                {column.map((cell, cellIndex) => (
                  <span
                    key={cell.start?.getTime() ?? `placeholder-${columnIndex}-${cellIndex}`}
                    className={`usage-compact-cell level-${cell.level}${cell.placeholder ? " is-placeholder" : ""}`}
                    title={heatmapCellTitle(cell, range, locale, t("usageTasks"))}
                    aria-hidden={cell.placeholder || undefined}
                  />
                ))}
              </div>
            ))}
          </div>

          <p className={isError || usageError || !tauri ? "usage-overview-note is-error" : "usage-overview-note"}>
            {isError || usageError || !tauri ? t("usageUnavailable") : t("localUsageNote")}
          </p>
        </>
      ) : usageSummary?.models.length ? (
        <div className="usage-model-view">
          {chartDays.length > 0 && (
            <div className="usage-model-chart" aria-label={t("totalTokens")}>
              <div className="usage-model-axis" aria-hidden="true">
                <span>{formatTokens(chartMaximum, locale)}</span>
                <span>{formatTokens(Math.round(chartMaximum / 2), locale)}</span>
                <span>0</span>
              </div>
              <div className="usage-model-bars">
                {chartDays.map((day) => {
                  const tokens = day.input_tokens + day.output_tokens;
                  return (
                    <div className="usage-model-bar-column" key={day.day} title={`${day.day} · ${tokens.toLocaleString(locale)}`}>
                      <span style={{ height: `${Math.max(3, (tokens / chartMaximum) * 100)}%` }} />
                      <small>{day.day.slice(5)}</small>
                    </div>
                  );
                })}
              </div>
            </div>
          )}
          <div className="usage-model-list">
            {usageSummary.models.map((model, index) => {
              const modelTotal = model.input_tokens + model.output_tokens;
              const percentage = totalTokens ? (modelTotal / totalTokens) * 100 : 0;
              return (
                <div className="usage-model-row" key={model.model_id}>
                  <span className="usage-model-dot" style={{ background: MODEL_COLORS[index % MODEL_COLORS.length] }} />
                  <strong>{model.model_name}</strong>
                  <span>{formatTokens(model.input_tokens, locale)} in · {formatTokens(model.output_tokens, locale)} out</span>
                  <b>{percentage.toFixed(1)}%</b>
                </div>
              );
            })}
          </div>
        </div>
      ) : (
        <div className="usage-model-empty">{t("usageNoModelData")}</div>
      )}
    </section>
  );
}
