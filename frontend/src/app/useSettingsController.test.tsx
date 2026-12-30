import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createDemoApi, type Settings, type SpacelumeApi } from '../lib/data';
import { DEFAULT_WALLPAPER_TUNING } from '../lib/wallpaper';
import { useSettingsController } from './useSettingsController';

const bootTuning = {
  background_blur: 10,
  frost: 80,
  glass_transparency: 20,
  saturation: 120,
  edge_highlight: 60,
};

const bootSettings: Settings = {
  theme: 'light',
  wallpaper: 'builtin:star-city.jpg',
  wallpaper_tuning: bootTuning,
  window: { width: 1500, height: 940 },
};

describe('useSettingsController', () => {
  it('applyBootSettings：应用浅色主题与已保存参数（按浅色基准写 CSS 变量），并更新当前 tuning', () => {
    const api: SpacelumeApi = { ...createDemoApi(), setSettings: vi.fn(async () => {}) };
    const showToast = vi.fn();
    const { result } = renderHook(() => useSettingsController({ api, showToast }));
    expect(result.current.theme).toBe('dark');
    expect(result.current.tuning).toEqual(DEFAULT_WALLPAPER_TUNING);

    act(() => {
      result.current.applyBootSettings({ ok: true, settings: bootSettings });
    });
    expect(result.current.theme).toBe('light');
    expect(result.current.tuning).toEqual(bootTuning);
    const root = document.documentElement;
    expect(root.dataset.theme).toBe('light');
    expect(root.style.getPropertyValue('--bg-blur')).toBe('10px');
    expect(root.style.getPropertyValue('--frost-scale')).toBe('0.8');
    expect(root.style.getPropertyValue('--saturation-scale')).toBe('1.2');
    // 浅色基准：surface 0.66 × (1 - 20/200) = 0.594；border 0.1 × 0.6 = 0.06。
    expect(root.style.getPropertyValue('--surface')).toBe('rgba(255, 255, 255, 0.594)');
    expect(root.style.getPropertyValue('--border')).toBe('rgba(15, 23, 42, 0.06)');
  });

  it('applyBootSettings 失败：回退深色主题与默认参数并立即应用默认变量', () => {
    const api: SpacelumeApi = { ...createDemoApi(), setSettings: vi.fn(async () => {}) };
    const { result } = renderHook(() => useSettingsController({ api, showToast: vi.fn() }));
    act(() => {
      result.current.applyBootSettings({ ok: true, settings: bootSettings });
    });
    act(() => {
      result.current.applyBootSettings({ ok: false });
    });
    expect(result.current.theme).toBe('dark');
    expect(result.current.tuning).toEqual(DEFAULT_WALLPAPER_TUNING);
    const root = document.documentElement;
    expect(root.dataset.theme).toBe('dark');
    expect(root.style.getPropertyValue('--bg-blur')).toBe('0px');
    expect(root.style.getPropertyValue('--frost-scale')).toBe('1');
    expect(root.style.getPropertyValue('--saturation-scale')).toBe('1');
    expect(root.style.getPropertyValue('--surface')).toBe('rgba(11, 15, 24, 0.58)');
    expect(root.style.getPropertyValue('--border')).toBe('rgba(255, 255, 255, 0.09)');
  });

  it('persistSettings：成功后返回 true 并更新已保存 tuning；失败返回 false、中文 toast 且不污染后续保存', async () => {
    const setSettings = vi.fn(async (_settings: Settings): Promise<void> => {});
    const api: SpacelumeApi = { ...createDemoApi(), setSettings };
    const showToast = vi.fn();
    const { result } = renderHook(() => useSettingsController({ api, showToast }));
    act(() => {
      result.current.applyBootSettings({ ok: true, settings: bootSettings });
    });

    const nextTuning = {
      background_blur: 5,
      frost: 70,
      glass_transparency: 10,
      saturation: 110,
      edge_highlight: 90,
    };
    let firstOk = false;
    await act(async () => {
      firstOk = await result.current.persistSettings({
        wallpaper: 'solid',
        wallpaper_tuning: nextTuning,
      });
    });
    expect(firstOk).toBe(true);
    expect(setSettings).toHaveBeenCalledTimes(1);
    expect(setSettings).toHaveBeenLastCalledWith({
      ...bootSettings,
      wallpaper: 'solid',
      wallpaper_tuning: nextTuning,
    });
    expect(result.current.tuning).toEqual(nextTuning);

    setSettings.mockRejectedValueOnce(new Error('磁盘只读'));
    let secondOk = true;
    await act(async () => {
      secondOk = await result.current.persistSettings({
        wallpaper: 'builtin:your-name.jpg',
        wallpaper_tuning: { ...DEFAULT_WALLPAPER_TUNING },
      });
    });
    expect(secondOk).toBe(false);
    expect(showToast).toHaveBeenLastCalledWith('设置保存失败：磁盘只读');
    expect(result.current.tuning).toEqual(nextTuning);

    // 失败后再保存其它字段：仍基于上次成功的 settings（不混入失败时提交的暂存壁纸/参数）。
    let thirdOk = false;
    await act(async () => {
      thirdOk = await result.current.persistSettings({ theme: 'dark' });
    });
    expect(thirdOk).toBe(true);
    expect(setSettings).toHaveBeenLastCalledWith({
      ...bootSettings,
      theme: 'dark',
      wallpaper: 'solid',
      wallpaper_tuning: nextTuning,
    });
  });

  it('persistSettings 会把传入 tuning 归一化（负数回退默认、越界 clamp）后再写回', async () => {
    const setSettings = vi.fn(async (_settings: Settings): Promise<void> => {});
    const api: SpacelumeApi = { ...createDemoApi(), setSettings };
    const { result } = renderHook(() => useSettingsController({ api, showToast: vi.fn() }));
    act(() => {
      result.current.applyBootSettings({ ok: true, settings: bootSettings });
    });
    let ok = false;
    await act(async () => {
      ok = await result.current.persistSettings({
        wallpaper_tuning: {
          background_blur: 999,
          frost: -1,
          glass_transparency: 101,
          saturation: 20,
          edge_highlight: 150,
        },
      });
    });
    expect(ok).toBe(true);
    const expected = {
      background_blur: 24,
      frost: 100,
      glass_transparency: 100,
      saturation: 50,
      edge_highlight: 100,
    };
    expect(setSettings).toHaveBeenLastCalledWith({ ...bootSettings, wallpaper_tuning: expected });
    expect(result.current.tuning).toEqual(expected);
  });

  it('handleToggleTheme：应用新主题并按新主题基准重算参数（不叠加旧主题），同时保存 theme', async () => {
    const setSettings = vi.fn(async (_settings: Settings): Promise<void> => {});
    const api: SpacelumeApi = { ...createDemoApi(), setSettings };
    const showToast = vi.fn();
    const { result } = renderHook(() => useSettingsController({ api, showToast }));
    act(() => {
      result.current.applyBootSettings({ ok: true, settings: bootSettings });
    });
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--surface')).toBe('rgba(255, 255, 255, 0.594)');

    act(() => {
      result.current.handleToggleTheme();
    });
    expect(result.current.theme).toBe('dark');
    expect(root.dataset.theme).toBe('dark');
    // 深色基准：surface 0.58 × 0.9 = 0.522；border 0.09 × 0.6 = 0.054。
    expect(root.style.getPropertyValue('--surface')).toBe('rgba(11, 15, 24, 0.522)');
    expect(root.style.getPropertyValue('--border')).toBe('rgba(255, 255, 255, 0.054)');
    expect(root.style.getPropertyValue('--bg-blur')).toBe('10px');
    expect(root.style.getPropertyValue('--frost-scale')).toBe('0.8');
    expect(root.style.getPropertyValue('--saturation-scale')).toBe('1.2');
    expect(showToast).toHaveBeenCalledWith('已切换为深色');
    await act(async () => {
      await Promise.resolve();
    });
    expect(setSettings).toHaveBeenCalledTimes(1);
    expect(setSettings).toHaveBeenLastCalledWith({ ...bootSettings, theme: 'dark' });

    // 切回浅色：按浅色基准恢复。
    act(() => {
      result.current.handleToggleTheme();
    });
    expect(result.current.theme).toBe('light');
    expect(root.style.getPropertyValue('--surface')).toBe('rgba(255, 255, 255, 0.594)');
    expect(root.style.getPropertyValue('--border')).toBe('rgba(15, 23, 42, 0.06)');
  });

  it('主题保存失败：界面保持新主题，后续成功保存仍以当前界面主题为准', async () => {
    const setSettings = vi.fn(async (_settings: Settings): Promise<void> => {});
    const api: SpacelumeApi = { ...createDemoApi(), setSettings };
    const showToast = vi.fn();
    const { result } = renderHook(() => useSettingsController({ api, showToast }));
    act(() => {
      result.current.applyBootSettings({ ok: true, settings: bootSettings });
    });
    setSettings.mockRejectedValueOnce(new Error('磁盘只读'));
    act(() => {
      result.current.handleToggleTheme();
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.theme).toBe('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(showToast).toHaveBeenLastCalledWith('设置保存失败：磁盘只读');
    expect(result.current.tuning).toEqual(bootTuning);

    setSettings.mockResolvedValueOnce(undefined);
    let ok = false;
    const nextTuning = { ...DEFAULT_WALLPAPER_TUNING, frost: 60 };
    await act(async () => {
      ok = await result.current.persistSettings({ wallpaper: 'solid', wallpaper_tuning: nextTuning });
    });
    expect(ok).toBe(true);
    // 界面主题 dark 未保存成功，但后续保存应以当前界面主题为准，并只写成功提交的壁纸/参数。
    expect(setSettings).toHaveBeenLastCalledWith({
      ...bootSettings,
      theme: 'dark',
      wallpaper: 'solid',
      wallpaper_tuning: nextTuning,
    });
  });
});
