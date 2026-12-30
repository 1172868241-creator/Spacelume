import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { SpacelumeApi } from '../lib/data';

/** 同一 hook 实例内同时进行的缩略图请求上限。 */
const MAX_CONCURRENT = 2;

/** 按单个路径取缩略图/音频封面；无图或不支持时返回 null。 */
type ThumbnailLoader = (path: string) => Promise<string | null>;

type PreviewUpdater = (updater: (prev: Record<string, string>) => Record<string, string>) => void;

interface PreviewEngine {
  /** 请求某个路径的预览；无 loader、已请求过（成功或失败）时忽略。 */
  request(path: string, loader: ThumbnailLoader | undefined): void;
  /** 只保留仍在当前候选列表里的路径：清理其余预览与请求记录，并作废其在途结果。 */
  retain(paths: readonly string[]): void;
  activate(): void;
  deactivate(): void;
}

/**
 * 清理名单预览的有界懒加载引擎（每个 hook 实例一个）：
 * - `attempted` 记录已经请求过的路径（成功、返回 null、reject 都算），同一路径只请求一次、不自动重试；
 * - 队列按请求顺序推进，同时最多 {@link MAX_CONCURRENT} 个在途请求；
 * - 每个在途请求带递增令牌；路径被移出候选列表或 hook 卸载后令牌失效/active 为 false，
 *   过期结果直接丢弃，不写入状态；
 * - 只把非空字符串结果写入内存状态；失败/无图静默保持占位。
 */
function createPreviewEngine(update: PreviewUpdater): PreviewEngine {
  const attempted = new Set<string>();
  const queued = new Set<string>();
  const tokens = new Map<string, number>();
  let queue: string[] = [];
  let inFlight = 0;
  let nextToken = 0;
  let active = true;
  let loader: ThumbnailLoader | undefined;

  function pump(): void {
    if (!active || loader === undefined) return;
    while (inFlight < MAX_CONCURRENT && queue.length > 0) {
      const path = queue.shift();
      if (path === undefined) break;
      queued.delete(path);
      const token = nextToken + 1;
      nextToken = token;
      tokens.set(path, token);
      inFlight += 1;
      void run(path, token, loader);
    }
  }

  async function run(path: string, token: number, load: ThumbnailLoader): Promise<void> {
    let source: string | null = null;
    try {
      source = await load(path);
    } catch {
      // 单文件预览失败静默回退占位，不重复请求、不弹提示。
      source = null;
    }
    inFlight -= 1;
    if (active && tokens.get(path) === token) {
      tokens.delete(path);
      if (typeof source === 'string' && source.length > 0) {
        const value = source;
        update((prev) => (prev[path] === value ? prev : { ...prev, [path]: value }));
      }
    }
    // 无论结果是否过期都要推进队列，避免在途计数空占导致后续请求停住。
    pump();
  }

  function request(path: string, nextLoader: ThumbnailLoader | undefined): void {
    if (typeof nextLoader !== 'function') return;
    loader = nextLoader;
    if (attempted.has(path) || queued.has(path)) return;
    attempted.add(path);
    queued.add(path);
    queue.push(path);
    pump();
  }

  function retain(paths: readonly string[]): void {
    const allowed = new Set(paths);
    const removed: string[] = [];
    for (const path of attempted) {
      if (!allowed.has(path)) removed.push(path);
    }
    if (removed.length === 0) return;
    for (const path of removed) {
      attempted.delete(path);
      queued.delete(path);
      // 删除令牌让该路径的在途旧结果失效；重新加入后会分配新令牌再次请求。
      tokens.delete(path);
    }
    const gone = new Set(removed);
    queue = queue.filter((path) => !gone.has(path));
    update((prev) => {
      let changed = false;
      const next: Record<string, string> = {};
      for (const [path, value] of Object.entries(prev)) {
        if (gone.has(path)) changed = true;
        else next[path] = value;
      }
      return changed ? next : prev;
    });
  }

  return {
    request,
    retain,
    activate(): void {
      active = true;
    },
    deactivate(): void {
      active = false;
    },
  };
}

export interface FilePreviews {
  /** 当前内存中的成功预览：路径 → PNG data URL。 */
  previews: Readonly<Record<string, string>>;
  /** 候选行接近视口（或无 IntersectionObserver 时挂载）后调用；重复调用安全。 */
  request(path: string): void;
}

/**
 * 清理名单缩略图/音频封面懒加载（docs/design.md §3.6 / §4）：
 * - 只在 `request(path)` 被调用时入队，`api.getFileThumbnail` 不存在时不发请求、保持占位；
 * - 同一路径只请求一次（成功/无图/失败都记入已请求），仅内存保存成功结果，不写任何持久化存储；
 * - `paths` 变化时清理已不在列表中的预览与请求记录，之后重新加入可以再次请求；
 * - 卸载后完成的请求结果被丢弃，不更新状态。
 */
export function useFilePreviews(api: SpacelumeApi, paths: readonly string[]): FilePreviews {
  const [previews, setPreviews] = useState<Record<string, string>>({});
  const engineRef = useRef<PreviewEngine | null>(null);
  if (engineRef.current === null) {
    engineRef.current = createPreviewEngine(setPreviews);
  }
  const engine = engineRef.current;

  useEffect(() => {
    engine.activate();
    return () => {
      engine.deactivate();
    };
  }, [engine]);

  useEffect(() => {
    engine.retain(paths);
  }, [engine, paths]);

  const request = useCallback(
    (path: string): void => {
      engine.request(path, api.getFileThumbnail);
    },
    [api, engine],
  );

  return useMemo(() => ({ previews, request }), [previews, request]);
}
