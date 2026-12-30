import { useEffect, useState } from 'react';
import type { AppSummary, SpacelumeApi } from '../lib/data';

/** 无图标时共享的空表：引用稳定，避免空结果反复触发重渲染。 */
const NO_ICONS: Record<string, string> = {};

/** 只保留非空字符串值：空串、null 等异常项丢弃，不当作可用图标。 */
function pickIcons(raw: Record<string, string>): Record<string, string> {
  const icons: Record<string, string> = {};
  for (const [id, value] of Object.entries(raw)) {
    if (typeof value === 'string' && value.length > 0) icons[id] = value;
  }
  return icons;
}

/**
 * 批量加载应用 / 游戏真实图标（`SpacelumeApi.listAppIcons`），返回 `AppSummary.id → data URL`。
 * - 仅在 API 提供 `listAppIcons` 且 `apps` 非空时发起一次请求；否则返回 `{}` 并清掉旧图标。
 * - `api` 或 `apps` 引用变化时重新加载；卸载或依赖变化后丢弃过期结果（cancelled）。
 * - 请求失败静默降级为 `{}`（图标只是增强显示，不抛错、不影响主数据加载）。
 * 失败/无 loader 的 `setIcons` 不改变 deps，所以不会造成 effect 循环。
 */
export function useAppIcons(api: SpacelumeApi, apps: readonly AppSummary[]): Record<string, string> {
  const [icons, setIcons] = useState<Record<string, string>>(NO_ICONS);

  useEffect(() => {
    let cancelled = false;
    const listAppIcons = api.listAppIcons;
    if (listAppIcons === undefined || apps.length === 0) {
      setIcons(NO_ICONS);
      return () => {
        cancelled = true;
      };
    }

    const load = async (): Promise<void> => {
      try {
        const raw = await listAppIcons(apps.map((app) => app.id));
        if (cancelled) return;
        setIcons(pickIcons(raw));
      } catch {
        // 后端整体失败（或图标不可用）时静默回退字形徽章。
        if (!cancelled) setIcons(NO_ICONS);
      }
    };
    void load();

    return () => {
      cancelled = true;
    };
  }, [api, apps]);

  return icons;
}
