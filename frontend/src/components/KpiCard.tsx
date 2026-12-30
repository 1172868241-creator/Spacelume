import { clampPercent } from '../lib/format';

export interface KpiCardProps {
  label: string;
  value: string;
  unit?: string;
  hint: string;
  barPct?: number;
}

/** 总览 KPI 卡：标签 + 大数值（可带单位）+ 副文 + 可选 5px 进度条。 */
export function KpiCard({ label, value, unit, hint, barPct }: KpiCardProps) {
  return (
    <div className="card kpi">
      <div className="k-label">{label}</div>
      <div className="k-value">
        {value}
        {unit !== undefined ? <small>{unit}</small> : null}
      </div>
      <div className="k-sub" title={hint}>
        {hint}
      </div>
      {barPct !== undefined ? (
        <div className="track">
          <i style={{ width: `${clampPercent(barPct)}%` }} />
        </div>
      ) : null}
    </div>
  );
}
