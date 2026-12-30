import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createDemoApi, demoCacheFolders, type CacheFolder, type SpacelumeApi } from '../lib/data';
import { useCacheFolders } from './useCacheFolders';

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

function makeApi(listCacheFolders: SpacelumeApi['listCacheFolders']): SpacelumeApi {
  return { ...createDemoApi(), listCacheFolders };
}

describe('useCacheFolders', () => {
  it('未进入清理页不请求；进入后按扫描键只加载一次，扫描刷新后重新加载', async () => {
    const listCacheFolders = vi.fn(async (): Promise<CacheFolder[]> => demoCacheFolders());
    const api = makeApi(listCacheFolders);
    const { result, rerender } = renderHook(({ active, key }) => useCacheFolders(api, active, key), {
      initialProps: { active: false, key: 'scan-1' },
    });
    expect(result.current.loading).toBe(false);
    expect(listCacheFolders).not.toHaveBeenCalled();

    rerender({ active: true, key: 'scan-1' });
    expect(result.current.loading).toBe(true);
    await waitFor(() => expect(result.current.folders).toHaveLength(3));
    expect(result.current.loading).toBe(false);
    expect(result.current.error).toBeNull();
    expect(listCacheFolders).toHaveBeenCalledTimes(1);

    // 同一扫描键重新渲染不重复请求。
    rerender({ active: false, key: 'scan-1' });
    rerender({ active: true, key: 'scan-1' });
    expect(listCacheFolders).toHaveBeenCalledTimes(1);

    rerender({ active: true, key: 'scan-2' });
    await waitFor(() => expect(listCacheFolders).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(result.current.loading).toBe(false));
  });

  it('失败展示错误并保留可重试；重试成功后清除错误', async () => {
    const first = deferred<CacheFolder[]>();
    const listCacheFolders = vi
      .fn<SpacelumeApi['listCacheFolders']>()
      .mockImplementationOnce(() => first.promise)
      .mockResolvedValueOnce(demoCacheFolders());
    const api = makeApi(listCacheFolders);
    const { result } = renderHook(() => useCacheFolders(api, true, 'scan-1'));
    expect(result.current.loading).toBe(true);
    await act(async () => {
      first.reject(new Error('数据库读取失败'));
    });
    await waitFor(() => expect(result.current.error).toBe('数据库读取失败'));
    expect(result.current.loading).toBe(false);
    expect(result.current.folders).toEqual([]);

    act(() => result.current.reload());
    expect(result.current.loading).toBe(true);
    await waitFor(() => expect(result.current.folders).toHaveLength(3));
    expect(result.current.error).toBeNull();
    expect(result.current.loading).toBe(false);
    expect(listCacheFolders).toHaveBeenCalledTimes(2);
  });

  it('扫描键变化时忽略旧请求晚到的结果', async () => {
    const oldRequest = deferred<CacheFolder[]>();
    const newFolders = demoCacheFolders().slice(0, 1);
    const listCacheFolders = vi
      .fn<SpacelumeApi['listCacheFolders']>()
      .mockImplementationOnce(() => oldRequest.promise)
      .mockResolvedValueOnce(newFolders);
    const api = makeApi(listCacheFolders);
    const { result, rerender } = renderHook(({ key }) => useCacheFolders(api, true, key), {
      initialProps: { key: 'scan-1' },
    });
    await waitFor(() => expect(listCacheFolders).toHaveBeenCalledTimes(1));
    rerender({ key: 'scan-2' });
    await waitFor(() => expect(result.current.folders).toEqual(newFolders));
    await act(async () => {
      oldRequest.resolve(demoCacheFolders());
    });
    expect(result.current.folders).toEqual(newFolders);
  });
});
