import { fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FileThumb } from './FileThumb';

const THUMB_A = 'data:image/png;base64,AAAA';
const THUMB_B = 'data:image/png;base64,BBBB';

/** 可手动触发相交回调的 IntersectionObserver 替身（记录构造参数、观察目标与 disconnect）。 */
class MockIntersectionObserver implements IntersectionObserver {
  static instances: MockIntersectionObserver[] = [];

  readonly root: Element | Document | null = null;
  readonly rootMargin: string;
  readonly scrollMargin = '0px';
  readonly thresholds: readonly number[] = [0];
  readonly observed: Element[] = [];
  disconnected = false;
  private readonly handler: IntersectionObserverCallback;

  constructor(handler: IntersectionObserverCallback, options?: IntersectionObserverInit) {
    this.handler = handler;
    this.rootMargin = options?.rootMargin ?? '0px';
    MockIntersectionObserver.instances.push(this);
  }

  observe(target: Element): void {
    this.observed.push(target);
  }

  unobserve(_target: Element): void {}

  disconnect(): void {
    this.disconnected = true;
  }

  takeRecords(): IntersectionObserverEntry[] {
    return [];
  }

  /** 模拟一次相交/不相交回调（即使已 disconnect 也允许手动调用，用来验证不会二次请求）。 */
  trigger(isIntersecting: boolean): void {
    const entries = this.observed.map((target) => ({
      boundingClientRect: target.getBoundingClientRect(),
      intersectionRatio: isIntersecting ? 1 : 0,
      intersectionRect: target.getBoundingClientRect(),
      isIntersecting,
      rootBounds: null,
      target,
      time: 0,
    }));
    this.handler(entries, this);
  }
}

beforeEach(() => {
  MockIntersectionObserver.instances = [];
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('FileThumb 占位与图片展示', () => {
  it('无 src 时只渲染 44px 占位（aria-hidden），不渲染 img；无 IntersectionObserver 时挂载即请求一次', () => {
    const onRequest = vi.fn();
    const { container } = render(<FileThumb path={'C:\\Temp\\a.png'} onRequest={onRequest} />);

    expect(container.querySelector('img')).toBeNull();
    const placeholder = container.querySelector('span.file-thumb');
    expect(placeholder).not.toBeNull();
    expect(placeholder?.getAttribute('aria-hidden')).toBe('true');
    expect(placeholder?.querySelector('svg')).not.toBeNull();
    expect(onRequest).toHaveBeenCalledTimes(1);
    expect(onRequest).toHaveBeenCalledWith('C:\\Temp\\a.png');
  });

  it('有 src 时渲染 <img class="file-thumb" alt="">（不拖拽），不再请求也不创建观察器', () => {
    vi.stubGlobal('IntersectionObserver', MockIntersectionObserver);
    const onRequest = vi.fn();
    const { container } = render(<FileThumb path={'C:\\Temp\\a.png'} src={THUMB_A} onRequest={onRequest} />);

    const img = container.querySelector('img.file-thumb');
    expect(img).not.toBeNull();
    expect(img?.getAttribute('src')).toBe(THUMB_A);
    expect(img?.getAttribute('alt')).toBe('');
    expect(img?.getAttribute('draggable')).toBe('false');
    expect(container.querySelector('span.file-thumb')).toBeNull();
    expect(MockIntersectionObserver.instances).toHaveLength(0);
    expect(onRequest).not.toHaveBeenCalled();
  });

  it('图片 onError 后回退占位，换新 src 后重新渲染并再次尝试加载', () => {
    const onRequest = vi.fn();
    const { container, rerender } = render(<FileThumb path={'C:\\Temp\\a.png'} src={THUMB_A} onRequest={onRequest} />);
    const firstImg = container.querySelector('img.file-thumb');
    if (firstImg === null) throw new Error('缺少缩略图 img');

    fireEvent.error(firstImg);
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('span.file-thumb')).not.toBeNull();
    // 失败只回退占位：不因同一路径重新触发请求。
    expect(onRequest).not.toHaveBeenCalled();

    rerender(<FileThumb path={'C:\\Temp\\a.png'} src={THUMB_B} onRequest={onRequest} />);
    const secondImg = container.querySelector('img.file-thumb');
    expect(secondImg).not.toBeNull();
    expect(secondImg?.getAttribute('src')).toBe(THUMB_B);
    expect(container.querySelector('span.file-thumb')).toBeNull();
    expect(onRequest).not.toHaveBeenCalled();

    if (secondImg === null) throw new Error('换新 src 后缺少缩略图 img');
    fireEvent.error(secondImg);
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('span.file-thumb')).not.toBeNull();
  });
});

describe('FileThumb 懒加载观察', () => {
  it('接近视口（相交）前不请求；进入视口只请求一次并立即 disconnect', () => {
    vi.stubGlobal('IntersectionObserver', MockIntersectionObserver);
    const onRequest = vi.fn();
    const { container } = render(<FileThumb path={'C:\\Temp\\a.png'} onRequest={onRequest} />);

    expect(MockIntersectionObserver.instances).toHaveLength(1);
    const observer = MockIntersectionObserver.instances[0];
    if (observer === undefined) throw new Error('缺少 IntersectionObserver 实例');
    expect(observer.rootMargin).toBe('120px');
    expect(observer.observed).toHaveLength(1);
    expect(observer.observed[0]).toBe(container.querySelector('span.file-thumb'));
    expect(onRequest).not.toHaveBeenCalled();

    // 未进入视口（不相交）不请求、不断开观察。
    observer.trigger(false);
    expect(onRequest).not.toHaveBeenCalled();
    expect(observer.disconnected).toBe(false);

    // 进入视口：请求一次并断开观察。
    observer.trigger(true);
    expect(onRequest).toHaveBeenCalledTimes(1);
    expect(onRequest).toHaveBeenCalledWith('C:\\Temp\\a.png');
    expect(observer.disconnected).toBe(true);

    // 再次回调也不会重复请求同一路径。
    observer.trigger(true);
    expect(onRequest).toHaveBeenCalledTimes(1);
  });

  it('IntersectionObserver 存在但回调数组为空时不请求', () => {
    vi.stubGlobal('IntersectionObserver', MockIntersectionObserver);
    const onRequest = vi.fn();
    render(<FileThumb path={'C:\\Temp\\a.png'} onRequest={onRequest} />);
    const observer = MockIntersectionObserver.instances[0];
    if (observer === undefined) throw new Error('缺少 IntersectionObserver 实例');
    observer.observed.length = 0;
    observer.trigger(true);
    expect(onRequest).not.toHaveBeenCalled();
  });
});
