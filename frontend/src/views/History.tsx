import { useEffect, useState } from 'react';
import { PageHeader } from '../components/Topbar';
import { errorMessage, type HistoryChange, type HistoryDays, type HistoryReport, type SpacelumeApi } from '../lib/data';
import { formatBytes } from '../lib/format';

export interface HistoryViewProps {
  api: SpacelumeApi;
  /** 总览数据刷新键（`overview.scanned_at`）：扫描完成后变化，触发重新读取历史。 */
  refreshKey?: string | number;
}

type HistoryTab = 'category' | 'dir' | 'app';

const RANGES: readonly { days: HistoryDays; label: string }[] = [
  { days: 7, label: '近 7 天' },
  { days: 30, label: '近 30 天' },
  { days: 90, label: '近 90 天' },
];

const TABS: readonly { id: HistoryTab; label: string }[] = [
  { id: 'category', label: '分类' },
  { id: 'dir', label: '一级目录' },
  { id: 'app', label: '应用' },
];

/** 增长 / 减少两列各自最多展示的行数（计数仍为全部变化项数）。 */
const TOP_ROWS = 8;

function formatMoment(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  if (Number.isNaN(date.getTime())) return '时间未知';
  const pad = (value: number): string => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function formatDelta(delta: number): string {
  if (delta > 0) return `+${formatBytes(delta)}`;
  if (delta < 0) return `-${formatBytes(Math.abs(delta))}`;
  return formatBytes(0);
}

function HistoryRow({ change }: { change: HistoryChange }) {
  const up = change.delta_bytes > 0;
  const title = `${change.name}：基线 ${formatBytes(change.baseline_bytes)} → 最新 ${formatBytes(change.latest_bytes)}，变化 ${formatDelta(change.delta_bytes)}`;
  return (
    <li className="hist-row" title={title}>
      <div className="hist-main">
        <span className="hist-name" title={change.name}>
          {change.name}
        </span>
        <span className="hist-bytes">
          最新 {formatBytes(change.latest_bytes)} · 基线 {formatBytes(change.baseline_bytes)}
        </span>
      </div>
      <span className={up ? 'hist-delta up' : 'hist-delta down'}>{formatDelta(change.delta_bytes)}</span>
    </li>
  );
}

/**
 * 变化页（使用历史，docs/design.md §3.9）：
 * 顶部时间窗口（7/30/90 天，默认 30）与快照数；主卡显示基线→最新对比、合计变化与
 * 分类 / 一级目录 / 应用三个维度的增长、减少列表（最多各 8 行）。
 */
export function HistoryView({ api, refreshKey }: HistoryViewProps) {
  const [days, setDays] = useState<HistoryDays>(30);
  const [tab, setTab] = useState<HistoryTab>('category');
  const [report, setReport] = useState<HistoryReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadToken, setReloadToken] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    api.getHistory(days).then(
      (next) => {
        if (cancelled) return;
        setReport(next);
        setLoading(false);
      },
      (reason: unknown) => {
        if (cancelled) return;
        setError(errorMessage(reason));
        setLoading(false);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, days, refreshKey, reloadToken]);

  const pointsCount = report?.points.length ?? 0;

  let body;
  if (error !== null) {
    body = (
      <div className="card hist-card">
        <p className="form-error hist-error" role="alert">
          读取历史变化失败：{error}
        </p>
        <button type="button" className="btn sm" onClick={() => setReloadToken((value) => value + 1)}>
          重试
        </button>
      </div>
    );
  } else if (loading) {
    body = (
      <div className="card hist-card">
        <p className="empty hist-empty">正在读取历史变化…</p>
      </div>
    );
  } else if (report === null || report.latest === null || report.baseline === null) {
    body = (
      <div className="card hist-card">
        <p className="empty hist-empty">还没有历史快照：完成一次扫描后会自动记下第一份基线。</p>
      </div>
    );
  } else {
    const { latest, baseline } = report;
    const single = report.points.length <= 1 || latest.id === baseline.id;
    const changes = tab === 'category' ? report.categories : tab === 'dir' ? report.directories : report.apps;
    const growth = changes.filter((item) => item.delta_bytes > 0);
    const shrink = changes.filter((item) => item.delta_bytes < 0);
    // 增长列按 delta 降序（最大增长在前）；减少列按减少幅度从大到小（delta 升序，最大减少在前）。
    const growthRows = growth.slice(0, TOP_ROWS);
    const shrinkRows = [...shrink].reverse().slice(0, TOP_ROWS);
    const totalDelta = latest.total_bytes - baseline.total_bytes;
    const totalTitle = `基线 ${formatBytes(baseline.total_bytes)} → 最新 ${formatBytes(latest.total_bytes)}，变化 ${formatDelta(totalDelta)}`;

    body = (
      <div className="card hist-card">
        <div className="hist-compare">
          <div className="hist-point">
            <span className="hist-label">对比基线</span>
            <span className="hist-time">{formatMoment(baseline.captured_at)}</span>
          </div>
          <span className="hist-arrow" aria-hidden="true">
            →
          </span>
          <div className="hist-point">
            <span className="hist-label">最新</span>
            <span className="hist-time">{formatMoment(latest.captured_at)}</span>
          </div>
          {single ? (
            <span className="hist-total">最新快照即基线</span>
          ) : (
            <span className="hist-total" title={totalTitle}>
              合计 {formatDelta(totalDelta)}
            </span>
          )}
        </div>
        <p className="hist-note">历史按记录当时的分类口径保存；之后手动改分类不会回改旧快照。</p>
        <div className="hist-tabs" role="group" aria-label="查看维度">
          {TABS.map((item) => (
            <button
              key={item.id}
              type="button"
              className={tab === item.id ? 'btn sm on' : 'btn sm'}
              aria-pressed={tab === item.id}
              onClick={() => setTab(item.id)}
            >
              {item.label}
            </button>
          ))}
        </div>
        {growth.length === 0 && shrink.length === 0 ? (
          <p className="empty hist-empty">
            {single
              ? '目前只有 1 份快照，先记下基线：之后扫描数据有变化时再来看。'
              : `目前只有 ${report.points.length} 份快照，还没有可比较的增减：之后扫描数据有变化时再来看。`}
          </p>
        ) : (
          <div className="hist-cols">
            <section className="hist-col" aria-label="增长">
              <div className="hist-col-head">
                <h3 className="hist-title">增长</h3>
                <span className="hist-count">{growth.length} 项</span>
              </div>
              {growthRows.length === 0 ? (
                <p className="empty hist-empty">这段时间没有增长的项</p>
              ) : (
                <ul className="hist-list">
                  {growthRows.map((item) => (
                    <HistoryRow key={item.key} change={item} />
                  ))}
                </ul>
              )}
            </section>
            <section className="hist-col" aria-label="减少">
              <div className="hist-col-head">
                <h3 className="hist-title">减少</h3>
                <span className="hist-count">{shrink.length} 项</span>
              </div>
              {shrinkRows.length === 0 ? (
                <p className="empty hist-empty">这段时间没有减少的项</p>
              ) : (
                <ul className="hist-list">
                  {shrinkRows.map((item) => (
                    <HistoryRow key={item.key} change={item} />
                  ))}
                </ul>
              )}
            </section>
          </div>
        )}
      </div>
    );
  }

  return (
    <section className="view" data-view="history">
      <PageHeader title="变化" subtitle="空间随时间的变化 · 对比分类、一级目录与应用的占用增减" />
      <div className="hist-bar card">
        <div className="hist-ranges" role="group" aria-label="时间范围">
          {RANGES.map((range) => (
            <button
              key={range.days}
              type="button"
              className={days === range.days ? 'btn sm on' : 'btn sm'}
              aria-pressed={days === range.days}
              onClick={() => setDays(range.days)}
            >
              {range.label}
            </button>
          ))}
        </div>
        <span className="hist-meta">已记录 {pointsCount} 份快照</span>
      </div>
      {body}
    </section>
  );
}
