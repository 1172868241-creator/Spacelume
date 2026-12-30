import { useEffect, useRef, useState } from 'react';
import { ImageIcon } from './icons';

export interface FileThumbProps {
  /** 候选文件路径；只用于去重请求与重新请求判断，不参与渲染文本。 */
  path: string;
  /** 已加载的缩略图/音频封面（PNG data URL）；缺省、空串或加载失败时显示占位。 */
  src?: string;
  /** 接近视口时调用一次（无 IntersectionObserver 时挂载即调用）。 */
  onRequest(path: string): void;
}

/** 缩略图观察 rootMargin：提前 120px 开始请求，滚入时尽量已有图。 */
const OBSERVE_MARGIN = '120px';

/**
 * 清理名单候选行的 44px 缩略图/音频封面（docs/design.md §3.6）：
 * - 有可用图片时渲染装饰性 `<img class="file-thumb" alt="">`（不拖拽、`object-fit: cover`）；
 * - 无图/尚未加载/加载失败时渲染同尺寸占位 `<span class="file-thumb" aria-hidden="true">` + `ImageIcon`；
 * - 占位挂载后经 IntersectionObserver（rootMargin 120px）在接近视口时调用一次 `onRequest`，
 *   触发后即 disconnect；环境没有 IntersectionObserver 时立即调用。已有 `src` 时直接显示图片，不观察。
 * - 图片 `onError` 按当前 `src` 记录失败并回退占位；`src` 换成新值后重新尝试渲染新图。
 */
export function FileThumb({ path, src, onRequest }: FileThumbProps) {
  const placeholderRef = useRef<HTMLSpanElement>(null);
  const requestedPathRef = useRef<string | null>(null);
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const imageSrc = src ?? '';
  const hasImage = imageSrc.length > 0 && imageSrc !== failedSrc;

  useEffect(() => {
    if (hasImage) {
      // 已有图片（来自缓存或新到的预览）时直接显示，不观察也不请求；同时记下该路径已处理，
      // 之后这张图加载失败回退占位也不会重复触发同类请求（换新 src 仍会重新渲染尝试）。
      requestedPathRef.current = path;
      return;
    }
    if (requestedPathRef.current === path) return;
    const trigger = (): void => {
      if (requestedPathRef.current === path) return;
      requestedPathRef.current = path;
      onRequest(path);
    };
    const node = placeholderRef.current;
    if (node === null || typeof IntersectionObserver === 'undefined') {
      trigger();
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        observer.disconnect();
        trigger();
      },
      { rootMargin: OBSERVE_MARGIN },
    );
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, [hasImage, onRequest, path]);

  if (hasImage) {
    return (
      <img className="file-thumb" src={imageSrc} alt="" draggable={false} onError={() => setFailedSrc(imageSrc)} />
    );
  }

  return (
    <span ref={placeholderRef} className="file-thumb" aria-hidden="true">
      <ImageIcon />
    </span>
  );
}
