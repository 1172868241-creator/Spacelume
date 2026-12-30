import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createDemoApi, type AppSummary, type SpacelumeApi } from '../lib/data';
import { useAppIcons } from './useAppIcons';

function makeApp(id: string, name: string): AppSummary {
  return { id, name, kind: '应用', folder_name: name, bytes: 0, locations: [] };
}

function makeApi(listAppIcons: (ids: string[]) => Promise<Record<string, string>>): SpacelumeApi {
  return { ...createDemoApi(), listAppIcons };
}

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

const apps: AppSummary[] = [makeApp('wechat', '微信'), makeApp('qq', 'QQ')];
const iconUrl = 'data:image/png;base64,AAAA';

describe('useAppIcons', () => {
  it('有 listAppIcons 且 apps 非空时调用一次，返回过滤空串后的图标表', async () => {
    const listAppIcons = vi.fn<(ids: string[]) => Promise<Record<string, string>>>();
    listAppIcons.mockResolvedValue({ wechat: iconUrl, qq: '' });
    const api = makeApi(listAppIcons);
    const { result } = renderHook(() => useAppIcons(api, apps));

    expect(result.current).toEqual({});
    await waitFor(() => {
      expect(result.current).toEqual({ wechat: iconUrl });
    });
    expect(listAppIcons).toHaveBeenCalledTimes(1);
    expect(listAppIcons).toHaveBeenCalledWith(['wechat', 'qq']);
  });

  it('API 未提供 listAppIcons（含示例模式）时返回空对象', () => {
    const api = createDemoApi();
    const { result } = renderHook(() => useAppIcons(api, apps));
    expect(result.current).toEqual({});
  });

  it('apps 为空时不调用 API，并清空已加载的图标', async () => {
    const listAppIcons = vi.fn<(ids: string[]) => Promise<Record<string, string>>>();
    listAppIcons.mockResolvedValue({ wechat: iconUrl });
    const api = makeApi(listAppIcons);
    const { result, rerender } = renderHook(({ list }: { list: AppSummary[] }) => useAppIcons(api, list), {
      initialProps: { list: apps },
    });
    await waitFor(() => {
      expect(result.current).toEqual({ wechat: iconUrl });
    });

    rerender({ list: [] });
    await waitFor(() => {
      expect(result.current).toEqual({});
    });
    expect(listAppIcons).toHaveBeenCalledTimes(1);
  });

  it('请求 reject 时静默降级为 {}，不抛错', async () => {
    const listAppIcons = vi.fn<(ids: string[]) => Promise<Record<string, string>>>();
    listAppIcons.mockRejectedValue(new Error('图标读取失败'));
    const api = makeApi(listAppIcons);
    const { result } = renderHook(() => useAppIcons(api, apps));

    await act(async () => {
      await Promise.resolve();
    });
    expect(listAppIcons).toHaveBeenCalledTimes(1);
    expect(result.current).toEqual({});
  });

  it('apps 引用变化时重新加载，并丢弃过期的旧结果', async () => {
    const first = deferred<Record<string, string>>();
    const second = deferred<Record<string, string>>();
    const listAppIcons = vi
      .fn<(ids: string[]) => Promise<Record<string, string>>>()
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const api = makeApi(listAppIcons);
    const nextApps = [makeApp('wechat', '微信')];
    const { result, rerender } = renderHook(({ list }: { list: AppSummary[] }) => useAppIcons(api, list), {
      initialProps: { list: apps },
    });
    await waitFor(() => {
      expect(listAppIcons).toHaveBeenCalledTimes(1);
    });

    rerender({ list: nextApps });
    await waitFor(() => {
      expect(listAppIcons).toHaveBeenCalledTimes(2);
    });
    expect(listAppIcons).toHaveBeenLastCalledWith(['wechat']);

    await act(async () => {
      second.resolve({ wechat: 'data:image/png;base64,NEW' });
      await second.promise;
    });
    expect(result.current).toEqual({ wechat: 'data:image/png;base64,NEW' });

    await act(async () => {
      first.resolve({ wechat: 'data:image/png;base64,OLD' });
      await first.promise;
    });
    expect(result.current).toEqual({ wechat: 'data:image/png;base64,NEW' });
  });

  it('api 引用变化时重新加载', async () => {
    const firstApi = makeApi(async () => ({ wechat: 'data:image/png;base64,ONE' }));
    const secondApi = makeApi(async () => ({ wechat: 'data:image/png;base64,TWO' }));
    const { result, rerender } = renderHook(({ current }: { current: SpacelumeApi }) => useAppIcons(current, apps), {
      initialProps: { current: firstApi },
    });
    await waitFor(() => {
      expect(result.current).toEqual({ wechat: 'data:image/png;base64,ONE' });
    });

    rerender({ current: secondApi });
    await waitFor(() => {
      expect(result.current).toEqual({ wechat: 'data:image/png;base64,TWO' });
    });
  });

  it('卸载后完成的请求不再更新状态', async () => {
    const pending = deferred<Record<string, string>>();
    const listAppIcons = vi.fn<(ids: string[]) => Promise<Record<string, string>>>();
    listAppIcons.mockReturnValue(pending.promise);
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const api = makeApi(listAppIcons);
    const { result, unmount } = renderHook(() => useAppIcons(api, apps));
    await waitFor(() => {
      expect(listAppIcons).toHaveBeenCalledTimes(1);
    });

    unmount();
    await act(async () => {
      pending.resolve({ wechat: iconUrl });
      await pending.promise;
    });
    expect(result.current).toEqual({});
    expect(errorSpy).not.toHaveBeenCalled();
    errorSpy.mockRestore();
  });
});
