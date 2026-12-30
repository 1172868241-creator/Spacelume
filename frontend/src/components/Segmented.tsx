export const APP_KIND_FILTERS = ['全部', '应用', '游戏'] as const;
export type AppKindFilter = (typeof APP_KIND_FILTERS)[number];

export interface SegmentedProps {
  value: AppKindFilter;
  onChange(value: AppKindFilter): void;
}

/** 应用与游戏页的类型分段控件：全部 / 应用 / 游戏。 */
export function Segmented({ value, onChange }: SegmentedProps) {
  return (
    <div className="seg" role="group" aria-label="按类型筛选">
      {APP_KIND_FILTERS.map((item) => {
        const active = item === value;
        return (
          <button
            key={item}
            type="button"
            className={active ? 'on' : undefined}
            aria-pressed={active}
            onClick={() => onChange(item)}
          >
            {item}
          </button>
        );
      })}
    </div>
  );
}
