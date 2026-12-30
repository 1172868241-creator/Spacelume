import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createDemoApi, type SpacelumeApi } from '../lib/data';
import { useFilePreviews } from './useFilePreviews';

type ThumbLoader = (path: string) => Promise<string | null>;

interface Deferred<T> {
  promise: Promise<T>;
  resolve(value: T): void;
  reject(reason: unknown): void;
}

function deferred<T>(): Deferred<T> {
  let resolveFn: ((value: T) => void) | null = null;
  let rejectFn: ((reason: unknown) => void) | null = null;
  const promise = new Promise<T>((resolve, reject) => {
    resolveFn = resolve;
    rejectFn = reject;
  });
  return {
    promise,
    resolve(value: T) {
      resolveFn?.(value);
    },
    reject(reason: unknown) {
      rejectFn?.(reason);
    },
  };
}

function makeApi(getFileThumbnail: ThumbLoader): SpacelumeApi {
  return { ...createDemoApi(), getFileThumbnail };
}

function take(pending: Map<string, Deferred<string | null>>, path: string): Deferred<string | null> {
  const item = pending.get(path);
  if (item === undefined) throw new Error(`路径尚未发起请求：${path}`);
  return item;
}

beforeEach(() => {
  window.localStorage.clear();
});

describe('useFilePreviews 并发与去重', () => {
  it('同一 hook 实例最大并发 2：前一个在途请求完成后才发起队列中的下一个', async () => {
    const pending = new Map<string, Deferred<string | null>>();
    const getFileThumbnail = vi.fn((path: string): Promise<string | null> => {
      const item = deferred<string | null>();
      pending.set(path, item);
      return item.promise;
    });
    const api = makeApi(getFileThumbnail);
    const paths = ['a', 'b', 'c', 'd', 'e'];
    const { result } = renderHook(() => useFilePreviews(api, paths));

    act(() => {
      for (const path of paths) result.current.request(path);
    });
    expect(getFileThumbnail.mock.calls.map((call) => call[0])).toEqual(['a', 'b']);
    expect(result.current.previews).toEqual({});

    await act(async () => {
      take(pending, 'a').resolve('data:a');
      await take(pending, 'a').promise;
    });
    await waitFor(() => {
      expect(getFileThumbnail.mock.calls.map((call) => call[0])).toEqual(['a', 'b', 'c']);
    });
    expect(result.current.previews).toEqual({ a: 'data:a' });

    await act(async () => {
      take(pending, 'b').resolve('data:b');
      await take(pending, 'b').promise;
    });
    await waitFor(() => {
      expect(getFileThumbnail.mock.calls.map((call) => call[0])).toEqual(['a', 'b', 'c', 'd']);
    });

    await act(async () => {
      take(pending, 'c').resolve('data:c');
      await take(pending, 'c').promise;
    });
    await waitFor(() => {
      expect(getFileThumbnail.mock.calls.map((call) => call[0])).toEqual(['a', 'b', 'c', 'd', 'e']);
    });

    await act(async () => {
      take(pending, 'd').resolve('data:d');
      await take(pending, 'd').promise;
    });
    await act(async () => {
      take(pending, 'e').resolve(null);
      await take(pending, 'e').promise;
    });
    await waitFor(() => {
      expect(result.current.previews).toEqual({ a: 'data:a', b: 'data:b', c: 'data:c', d: 'data:d' });
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(5);
    expect(window.localStorage.length).toBe(0);
  });

  it('同一路径去重：请求中、成功后重复 request 都不会再次调用；成功结果缓存在内存', async () => {
    const pending = new Map<string, Deferred<string | null>>();
    const getFileThumbnail = vi.fn((path: string): Promise<string | null> => {
      const item = deferred<string | null>();
      pending.set(path, item);
      return item.promise;
    });
    const api = makeApi(getFileThumbnail);
    const { result } = renderHook(() => useFilePreviews(api, ['a']));

    act(() => {
      result.current.request('a');
      result.current.request('a');
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);

    await act(async () => {
      take(pending, 'a').resolve('data:a');
      await take(pending, 'a').promise;
    });
    await waitFor(() => {
      expect(result.current.previews).toEqual({ a: 'data:a' });
    });

    act(() => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);
    expect(result.current.previews).toEqual({ a: 'data:a' });
    expect(window.localStorage.length).toBe(0);
  });

  it('返回 null 时静默保持无图，再次 request 也不重试', async () => {
    const getFileThumbnail = vi.fn<ThumbLoader>().mockResolvedValue(null);
    const api = makeApi(getFileThumbnail);
    const { result } = renderHook(() => useFilePreviews(api, ['a']));

    await act(async () => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);
    expect(result.current.previews).toEqual({});

    await act(async () => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);
    expect(result.current.previews).toEqual({});
  });

  it('单请求 reject 时静默保持占位（不抛错、不写预览），之后不自动重试', async () => {
    const getFileThumbnail = vi.fn<ThumbLoader>().mockRejectedValue(new Error('缩略图读取失败'));
    const api = makeApi(getFileThumbnail);
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { result } = renderHook(() => useFilePreviews(api, ['a']));

    await act(async () => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);
    expect(result.current.previews).toEqual({});

    await act(async () => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);
    expect(result.current.previews).toEqual({});
    expect(errorSpy).not.toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it('API 未提供 getFileThumbnail（示例模式）时不发请求、保持占位且不抛错', () => {
    const api = createDemoApi();
    const { result } = renderHook(() => useFilePreviews(api, ['a', 'b']));

    expect(() => {
      act(() => {
        result.current.request('a');
        result.current.request('b');
      });
    }).not.toThrow();
    expect(result.current.previews).toEqual({});
  });
});

describe('useFilePreviews 列表变化与卸载', () => {
  it('paths 移除后清理对应预览与请求记录，仍在列表的缓存保留；重新加入后可再次请求', async () => {
    const getFileThumbnail = vi.fn(async (path: string): Promise<string | null> => `data:${path}`);
    const api = makeApi(getFileThumbnail);
    const { result, rerender } = renderHook(({ list }: { list: string[] }) => useFilePreviews(api, list), {
      initialProps: { list: ['a', 'b'] },
    });

    await act(async () => {
      result.current.request('a');
      result.current.request('b');
    });
    await waitFor(() => {
      expect(result.current.previews).toEqual({ a: 'data:a', b: 'data:b' });
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(2);

    rerender({ list: ['b'] });
    await waitFor(() => {
      expect(result.current.previews).toEqual({ b: 'data:b' });
    });
    // 仍在列表里的 b 继续命中缓存，不重复请求。
    await act(async () => {
      result.current.request('b');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(2);

    // a 重新加入后已无旧记录，可以再次请求并写入新结果。
    rerender({ list: ['a', 'b'] });
    await act(async () => {
      result.current.request('a');
    });
    await waitFor(() => {
      expect(result.current.previews).toEqual({ a: 'data:a', b: 'data:b' });
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(3);
  });

  it('paths 移除后在途请求的旧结果被忽略；重新加入后发起新请求并用新结果', async () => {
    const pending = new Map<string, Deferred<string | null>>();
    const getFileThumbnail = vi.fn((path: string): Promise<string | null> => {
      const item = deferred<string | null>();
      pending.set(path, item);
      return item.promise;
    });
    const api = makeApi(getFileThumbnail);
    const { result, rerender } = renderHook(({ list }: { list: string[] }) => useFilePreviews(api, list), {
      initialProps: { list: ['a'] },
    });

    act(() => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);

    rerender({ list: [] });
    expect(result.current.previews).toEqual({});

    // 旧请求在路径移除后才完成：结果丢弃，不写入预览。
    await act(async () => {
      take(pending, 'a').resolve('data:old');
      await take(pending, 'a').promise;
    });
    expect(result.current.previews).toEqual({});

    // 重新加入可再次请求，旧请求令牌已失效，新结果正常生效。
    rerender({ list: ['a'] });
    act(() => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(2);

    await act(async () => {
      take(pending, 'a').resolve('data:new');
      await take(pending, 'a').promise;
    });
    await waitFor(() => {
      expect(result.current.previews).toEqual({ a: 'data:new' });
    });
  });

  it('卸载后完成的请求不再更新状态、不报错', async () => {
    const pending = deferred<string | null>();
    const getFileThumbnail = vi.fn<ThumbLoader>().mockReturnValue(pending.promise);
    const api = makeApi(getFileThumbnail);
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { result, unmount } = renderHook(() => useFilePreviews(api, ['a']));

    act(() => {
      result.current.request('a');
    });
    expect(getFileThumbnail).toHaveBeenCalledTimes(1);

    unmount();
    await act(async () => {
      pending.resolve('data:a');
      await pending.promise;
    });
    expect(result.current.previews).toEqual({});
    expect(errorSpy).not.toHaveBeenCalled();
    errorSpy.mockRestore();
  });
});
