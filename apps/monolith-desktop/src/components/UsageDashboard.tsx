// UsageDashboard — 设置 → 用量的完整看板（Cursor 风）：顶部统计卡 +
// 按日累计堆叠面积图（SVG 手绘）+ 模型图例列表 + CSV 导出。
// 数据源：usage_daily（本地日期 × 模型聚合，真实 usage_records，绝不伪造）。
// 2026-08-13 归位：原临时挂在 Code 欢迎页（顶替了会话热力图看板），按用户
// 要求迁入设置用量区；Code 欢迎页恢复原 UsageHeatmap。

import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { Check, Download, Loader2 } from "lucide-react";
import {
  exportUsageCsv,
  getUsageDaily,
  isTauriRuntime,
  listItems,
  listSessions,
  type DailyModelUsage,
  type Session,
} from "../lib/ipc";
import { useLocale } from "../lib/i18n";

const DAY_MS = 24 * 60 * 60 * 1000;
const HOUR_MS = 60 * 60 * 1000;
const MAX_MESSAGE_SESSIONS = 60;
const MAX_ITEMS_PER_SESSION = 1000;
const HEATMAP_COLUMNS = 26;
const HEATMAP_ROWS = 7;
const HEATMAP_CELL_COUNT = HEATMAP_COLUMNS * HEATMAP_ROWS;

type UsageRange = "7d" | "30d" | "90d";
type UsageView = "overview" | "activity";

const USAGE_RANGES: UsageRange[] = ["7d", "30d", "90d"];
const RANGE_DAYS: Record<UsageRange, number> = { "7d": 7, "30d": 30, "90d": 90 };

const MODEL_COLORS = ["#4f86e8", "#79a7f2", "#a6c5f6", "#6c75d9", "#8c94e8"];
/** 合并序列（Other）用主题中性色，与模型色区分且双主题可读 */
const OTHER_SERIES_COLOR = "var(--muted-2)";
/** 累计图单列模型上限；超出合并进 Other */
const MAX_CHART_SERIES = 8;
/** SVG 逻辑坐标边长（preserveAspectRatio="none" 拉伸铺满容器） */
const CHART_SPACE = 1000;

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
  const result = startOfLocalDay(now);
  result.setDate(result.getDate() - (RANGE_DAYS[range] - 1));
  return result;
}

function intervalEnd(now: Date, intervalHours: number) {
  const result = new Date(now);
  result.setMinutes(0, 0, 0);
  result.setHours(Math.floor(result.getHours() / intervalHours) * intervalHours + intervalHours);
  return result;
}

function heatmapWindow(range: UsageRange, now: Date) {
  if (range === "90d") {
    return { end: intervalEnd(now, 12), bucketMs: 12 * HOUR_MS, bucketCount: 90 * 2 };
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

function heatmapCellTitle(cell: HeatmapCell, locale: string, taskLabel: string) {
  if (!cell.start || !cell.end) return undefined;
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

// ── 累计图数据管线（纯函数） ──────────────────────────

type ChartSeries = {
  key: string;
  name: string;
  color: string;
  inputTokens: number;
  outputTokens: number;
  callCount: number;
  totalTokens: number;
  /** 逐日累计 token（与 days 轴对齐） */
  cumulative: number[];
};

type ChartBand = { series: ChartSeries; lower: number[]; upper: number[] };

type UsageChart = {
  series: ChartSeries[];
  bands: ChartBand[];
  maxValue: number;
  totalInput: number;
  totalOutput: number;
  totalCalls: number;
};

/** 范围内的本地日期轴（YYYY-MM-DD 升序，从范围起点到今天） */
function dayAxis(range: UsageRange, now: Date): string[] {
  const start = rangeStart(range, now);
  return Array.from({ length: RANGE_DAYS[range] }, (_, index) => {
    const day = new Date(start);
    day.setDate(start.getDate() + index);
    return dateKey(day);
  });
}

type SeriesAccumulator = {
  key: string;
  name: string;
  inputTokens: number;
  outputTokens: number;
  callCount: number;
  totalTokens: number;
  perDay: number[];
};

/** usage_daily 行 → 按 token 总量排序的模型序列（超过上限合并 Other）+ 堆叠带 */
function buildUsageChart(rows: DailyModelUsage[], days: string[], otherLabel: string): UsageChart {
  const dayIndex = new Map(days.map((day, index) => [day, index]));
  const byModel = new Map<string, SeriesAccumulator>();
  let totalInput = 0;
  let totalOutput = 0;
  let totalCalls = 0;

  for (const row of rows) {
    const index = dayIndex.get(row.day);
    if (index == null) continue;
    let entry = byModel.get(row.model_id);
    if (!entry) {
      entry = {
        key: row.model_id,
        name: row.model_name,
        inputTokens: 0,
        outputTokens: 0,
        callCount: 0,
        totalTokens: 0,
        perDay: Array.from({ length: days.length }, () => 0),
      };
      byModel.set(row.model_id, entry);
    }
    const tokens = row.input_tokens + row.output_tokens;
    entry.perDay[index] += tokens;
    entry.inputTokens += row.input_tokens;
    entry.outputTokens += row.output_tokens;
    entry.callCount += row.call_count;
    entry.totalTokens += tokens;
    totalInput += row.input_tokens;
    totalOutput += row.output_tokens;
    totalCalls += row.call_count;
  }

  const ranked = [...byModel.values()].sort((a, b) => b.totalTokens - a.totalTokens);
  const accumulators = ranked.slice(0, MAX_CHART_SERIES);
  const overflow = ranked.slice(MAX_CHART_SERIES);
  if (overflow.length > 0) {
    const other: SeriesAccumulator = {
      key: "__other__",
      name: otherLabel,
      inputTokens: 0,
      outputTokens: 0,
      callCount: 0,
      totalTokens: 0,
      perDay: Array.from({ length: days.length }, () => 0),
    };
    for (const entry of overflow) {
      for (let index = 0; index < days.length; index += 1) other.perDay[index] += entry.perDay[index];
      other.inputTokens += entry.inputTokens;
      other.outputTokens += entry.outputTokens;
      other.callCount += entry.callCount;
      other.totalTokens += entry.totalTokens;
    }
    accumulators.push(other);
  }

  const series: ChartSeries[] = accumulators.map((entry, index) => {
    let running = 0;
    return {
      key: entry.key,
      name: entry.name,
      color: entry.key === "__other__" ? OTHER_SERIES_COLOR : MODEL_COLORS[index % MODEL_COLORS.length],
      inputTokens: entry.inputTokens,
      outputTokens: entry.outputTokens,
      callCount: entry.callCount,
      totalTokens: entry.totalTokens,
      cumulative: entry.perDay.map((value) => {
        running += value;
        return running;
      }),
    };
  });

  // 堆叠：series[0]（用量最大者）在最底层，Other 永远在最顶层
  const base = Array.from({ length: days.length }, () => 0);
  const bands: ChartBand[] = series.map((entry) => {
    const lower = [...base];
    for (let index = 0; index < base.length; index += 1) base[index] += entry.cumulative[index];
    return { series: entry, lower, upper: [...base] };
  });
  const maxValue = Math.max(1, ...base);

  return { series, bands, maxValue, totalInput, totalOutput, totalCalls };
}

function chartX(index: number, count: number) {
  return count <= 1 ? CHART_SPACE : (index / (count - 1)) * CHART_SPACE;
}

function chartY(value: number, maxValue: number) {
  return CHART_SPACE - (value / maxValue) * CHART_SPACE;
}

/** 堆叠带多边形：上边界从左到右 + 下边界从右到左闭合 */
function bandPolygonPoints(band: ChartBand, maxValue: number) {
  const count = band.upper.length;
  const top = band.upper.map((value, index) => `${chartX(index, count).toFixed(1)},${chartY(value, maxValue).toFixed(1)}`);
  const bottom = band.lower
    .map((value, index) => `${chartX(index, count).toFixed(1)},${chartY(value, maxValue).toFixed(1)}`)
    .reverse();
  return [...top, ...bottom].join(" ");
}

/** 带的上边界折线（一模型一色一线） */
function edgePolylinePoints(band: ChartBand, maxValue: number) {
  const count = band.upper.length;
  return band.upper
    .map((value, index) => `${chartX(index, count).toFixed(1)},${chartY(value, maxValue).toFixed(1)}`)
    .join(" ");
}

/** 均匀取 X 轴刻度下标（含首尾） */
function xTickIndexes(count: number, target: number): number[] {
  if (count <= target) return Array.from({ length: count }, (_, index) => index);
  const ticks = new Set<number>();
  for (let index = 0; index < target; index += 1) {
    ticks.add(Math.round((index / (target - 1)) * (count - 1)));
  }
  return [...ticks].sort((a, b) => a - b);
}

export function UsageDashboard() {
  const { locale, t } = useLocale();
  const [view, setView] = useState<UsageView>("overview");
  const [range, setRange] = useState<UsageRange>("30d");
  const [exportPhase, setExportPhase] = useState<"idle" | "busy" | "done" | "error">("idle");
  const [exportedRows, setExportedRows] = useState(0);
  const exportResetTimer = useRef<number | null>(null);
  useEffect(() => () => {
    if (exportResetTimer.current != null) window.clearTimeout(exportResetTimer.current);
  }, []);

  const tauri = isTauriRuntime();
  const usageStartMs = useMemo(() => rangeStart(range, new Date()).getTime(), [range]);
  const days = useMemo(() => dayAxis(range, new Date()), [range]);

  const { data: dailyRows = [], isLoading: usageLoading, isError: usageError } = useQuery({
    queryKey: ["usage-daily", range, usageStartMs],
    queryFn: () => getUsageDaily(usageStartMs),
    enabled: tauri,
    staleTime: 30_000,
  });
  const { data: sessions = [], isError: sessionsError } = useQuery({
    queryKey: ["usage-overview-sessions"],
    queryFn: () => listSessions(5000, 0),
    staleTime: 30_000,
  });

  const chart = useMemo(() => buildUsageChart(dailyRows, days, t("other")), [dailyRows, days, locale, t]);
  const totalTokens = chart.totalInput + chart.totalOutput;
  const hasUsage = tauri && !usageError && chart.totalCalls > 0;

  // ── 活动视图（原热力图 + 会话指标）────────────────────
  const filteredSessions = useMemo(() => {
    const start = rangeStart(range, new Date());
    return sessions.filter((session) => session.created_at_ms >= start.getTime());
  }, [range, sessions]);

  const messageRoots = useMemo(
    () => filteredSessions.filter((session) => session.root_thread_id).slice(0, MAX_MESSAGE_SESSIONS),
    [filteredSessions],
  );
  const messageQueryKey = messageRoots.map((session) => `${session.id}:${session.updated_at_ms}`).join("|");
  const { data: messageSummary } = useQuery({
    queryKey: ["usage-overview-messages", range, messageQueryKey],
    // 消息数要逐会话拉取 items，开销大：仅在活动视图激活时查询
    enabled: view === "activity" && messageRoots.length > 0,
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

  const activity = useMemo(() => {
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
  // 取不到的指标直接省略格子，不显示占位符，绝不伪造。
  const activityMetrics = ([
    [t("usageSessions"), filteredSessions.length.toLocaleString(locale)],
    [t("usageMessages"), messages],
    [t("usageActiveDays"), activity.activeDays.toLocaleString(locale)],
    [t("currentStreak"), `${activity.currentStreak}${t("daySuffix")}`],
    [t("longestStreak"), `${activity.longestStreak}${t("daySuffix")}`],
    [t("peakHour"), activity.peakHour],
  ] as Array<[string, string]>).filter(([, value]) => value !== "—");

  async function handleExport() {
    if (!tauri || exportPhase === "busy") return;
    let nextPhase: "done" | "error" | null = null;
    try {
      const path = await saveDialog({
        defaultPath: "monolith-usage.csv",
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!path) return; // 用户取消：保持 idle
      setExportPhase("busy");
      const rows = await exportUsageCsv(path, usageStartMs);
      setExportedRows(rows);
      nextPhase = "done";
    } catch (error) {
      console.error("export usage csv failed", error);
      nextPhase = "error";
    }
    setExportPhase(nextPhase ?? "idle");
    if (exportResetTimer.current != null) window.clearTimeout(exportResetTimer.current);
    exportResetTimer.current = window.setTimeout(() => setExportPhase("idle"), 2500);
  }

  const lastBand = chart.bands[chart.bands.length - 1];
  const xTicks = xTickIndexes(days.length, range === "7d" ? 7 : 5);

  return (
    <section className="usage-overview usage-page" aria-label={t("usage")}>
      <header className="usage-overview-toolbar">
        <div className="usage-overview-tabs">
          <button type="button" className={view === "overview" ? "is-active" : ""} onClick={() => setView("overview")}>{t("overview")}</button>
          <button type="button" className={view === "activity" ? "is-active" : ""} onClick={() => setView("activity")}>{t("usageActivity")}</button>
        </div>
        <div className="usage-toolbar-right">
          <div className="usage-range-tabs" aria-label={t("usageRange")}>
            {USAGE_RANGES.map((value) => (
              <button type="button" key={value} className={range === value ? "is-active" : ""} onClick={() => setRange(value)}>
                {value}
              </button>
            ))}
          </div>
          {view === "overview" && (
            <button
              type="button"
              className={`usage-export-button${exportPhase === "done" ? " is-done" : ""}`}
              onClick={() => void handleExport()}
              disabled={!tauri || exportPhase === "busy"}
              title={`${t("download")} CSV`}
            >
              {exportPhase === "busy" ? (
                <Loader2 size={13} className="spin" aria-hidden="true" />
              ) : exportPhase === "done" ? (
                <Check size={13} aria-hidden="true" />
              ) : (
                <Download size={13} aria-hidden="true" />
              )}
              <span>
                {exportPhase === "done"
                  ? exportedRows.toLocaleString(locale)
                  : exportPhase === "error"
                    ? t("failed")
                    : "CSV"}
              </span>
            </button>
          )}
        </div>
      </header>

      {view === "overview" ? (
        !hasUsage ? (
          <div className="usage-model-empty">{tauri && usageLoading ? t("loading") : t("noUsageYet")}</div>
        ) : (
          <>
            <div className="usage-stat-row">
              <div className="usage-stat-card">
                <span className="usage-stat-label">{t("totalTokens")}</span>
                <strong className="usage-stat-value">{formatTokens(totalTokens, locale)}</strong>
              </div>
              <div className="usage-stat-card usage-stat-card-split">
                <div className="usage-stat-mini">
                  <span>{t("inputTokens")}</span>
                  <strong>{formatTokens(chart.totalInput, locale)}</strong>
                </div>
                <div className="usage-stat-mini">
                  <span>{t("outputTokens")}</span>
                  <strong>{formatTokens(chart.totalOutput, locale)}</strong>
                </div>
              </div>
              <div className="usage-stat-card">
                <span className="usage-stat-label">{t("usageCalls")}</span>
                <strong className="usage-stat-value">{chart.totalCalls.toLocaleString(locale)}</strong>
              </div>
            </div>

            <div className="usage-chart" aria-label={t("totalTokens")}>
              <div className="usage-chart-axis" aria-hidden="true">
                <span>{formatTokens(chart.maxValue, locale)}</span>
                <span>{formatTokens(Math.round(chart.maxValue / 2), locale)}</span>
                <span>0</span>
              </div>
              <div className="usage-chart-plot">
                <svg
                  className="usage-chart-svg"
                  viewBox={`0 0 ${CHART_SPACE} ${CHART_SPACE}`}
                  preserveAspectRatio="none"
                  role="img"
                  aria-label={t("totalTokens")}
                >
                  {chart.bands.map((band) => (
                    <g key={band.series.key}>
                      <polygon
                        points={bandPolygonPoints(band, chart.maxValue)}
                        fill={band.series.color}
                        fillOpacity={0.4}
                        stroke="none"
                      />
                      <polyline
                        points={edgePolylinePoints(band, chart.maxValue)}
                        fill="none"
                        stroke={band.series.color}
                        strokeWidth={1.6}
                        strokeLinejoin="round"
                        strokeLinecap="round"
                        vectorEffect="non-scaling-stroke"
                      />
                    </g>
                  ))}
                  {/* hover 命中列：原生 <title> 给出当日累计精确值 */}
                  {days.map((day, index) => {
                    const count = days.length;
                    const left = index === 0 ? 0 : (chartX(index - 1, count) + chartX(index, count)) / 2;
                    const right = index === count - 1 ? CHART_SPACE : (chartX(index, count) + chartX(index + 1, count)) / 2;
                    const lines = [
                      `${day} · ${t("total")} ${(lastBand?.upper[index] ?? 0).toLocaleString(locale)}`,
                      ...chart.series
                        .filter((entry) => entry.cumulative[index] > 0)
                        .map((entry) => `${entry.name} · ${entry.cumulative[index].toLocaleString(locale)}`),
                    ];
                    return (
                      <rect key={day} x={left} y={0} width={right - left} height={CHART_SPACE} fill="transparent">
                        <title>{lines.join("\n")}</title>
                      </rect>
                    );
                  })}
                </svg>
                <div className="usage-chart-xlabels" aria-hidden="true">
                  {xTicks.map((index) => (
                    <span
                      key={index}
                      className={`usage-chart-xlabel${index === 0 ? " is-first" : ""}${index === days.length - 1 ? " is-last" : ""}`}
                      style={{ left: `${days.length <= 1 ? 0 : (index / (days.length - 1)) * 100}%` }}
                    >
                      {days[index].slice(5)}
                    </span>
                  ))}
                </div>
              </div>
            </div>

            <div className="usage-model-list usage-legend-list" aria-label={t("models")}>
              {chart.series.map((series) => {
                const percent = totalTokens > 0 ? (series.totalTokens / totalTokens) * 100 : 0;
                return (
                  <div className="usage-model-row" key={series.key}>
                    <span className="usage-model-dot" style={{ background: series.color }} />
                    <strong>{series.name}</strong>
                    <span>
                      {t("tokensInOut", {
                        input: formatTokens(series.inputTokens, locale),
                        output: formatTokens(series.outputTokens, locale),
                      })}
                      {" · "}
                      {series.callCount.toLocaleString(locale)} {t("usageCalls")}
                    </span>
                    <b>{percent.toFixed(1)}%</b>
                  </div>
                );
              })}
            </div>
          </>
        )
      ) : (
        <>
          <div className="usage-metric-grid">
            {activityMetrics.map(([label, value]) => (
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
            data-slot-minutes={activity.slotMinutes}
          >
            {activity.columns.map((column, columnIndex) => (
              <div className="usage-compact-week" key={columnIndex}>
                {column.map((cell, cellIndex) => (
                  <span
                    key={cell.start?.getTime() ?? `placeholder-${columnIndex}-${cellIndex}`}
                    className={`usage-compact-cell level-${cell.level}${cell.placeholder ? " is-placeholder" : ""}`}
                    title={heatmapCellTitle(cell, locale, t("usageTasks"))}
                    aria-hidden={cell.placeholder || undefined}
                  />
                ))}
              </div>
            ))}
          </div>
        </>
      )}

      <p className={sessionsError || usageError || !tauri ? "usage-overview-note is-error" : "usage-overview-note"}>
        {sessionsError || usageError || !tauri ? t("usageUnavailable") : t("localUsageNote")}
      </p>
    </section>
  );
}
