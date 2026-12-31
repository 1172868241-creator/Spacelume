import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

type ResizedHandler = () => void;

const mocks = vi.hoisted(() => {
  const minimize = vi.fn<() => Promise<void>>();
  const toggleMaximize = vi.fn<() => Promise<void>>();
  const close = vi.fn<() => Promise<void>>();
  const isMaximized = vi.fn<() => Promise<boolean>>();
  const unlisten = vi.fn<() => void>();
  const onResized = vi.fn<(handler: ResizedHandler) => Promise<() => void>>();
  const getCurrentWindow = vi.fn(() => ({ minimize, toggleMaximize, close, isMaximized, onResized }));
  return { minimize, toggleMaximize, close, isMaximized, unlisten, onResized, getCurrentWindow };
});

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: mocks.getCurrentWindow }));

import { WindowControls } from './WindowControls';

/** 最近一次注册给 onResized 的回调（模拟窗口最大化/还原/拖边后 Tauri 发 WINDOW_RESIZED）。 */
let resizedHandler: ResizedHandler | null = null;

function resetRootDatasets(): void {
  const root = document.documentElement;
  delete root.dataset.tauriRuntime;
  delete root.dataset.windowFocused;
  delete root.dataset.windowMaximized;
}

async function renderInTauri() {
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  const view = render(<WindowControls />);
  await waitFor(() => {
    expect(resizedHandler).not.toBeNull();
  });
  return view;
}

beforeEach(() => {
  resetRootDatasets();
  resizedHandler = null;
  mocks.getCurrentWindow.mockClear();
  mocks.unlisten.mockClear();
  mocks.minimize.mockReset();
  mocks.toggleMaximize.mockReset();
  mocks.close.mockReset();
  mocks.isMaximized.mockReset();
  mocks.onResized.mockReset();
  mocks.minimize.mockResolvedValue(undefined);
  mocks.toggleMaximize.mockResolvedValue(undefined);
  mocks.close.mockResolvedValue(undefined);
  mocks.isMaximized.mockResolvedValue(false);
  mocks.onResized.mockImplementation(async (handler) => {
    resizedHandler = handler;
    return mocks.unlisten;
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('WindowControls（无边框窗口控制）', () => {
  it('纯浏览器（无 __TAURI_INTERNALS__）不渲染任何 DOM，不调用窗口 API，不设根数据集', () => {
    const { container } = render(<WindowControls />);
    expect(container.firstChild).toBeNull();
    expect(screen.queryByRole('group', { name: '窗口控制' })).toBeNull();
    expect(document.querySelectorAll('.win-btn')).toHaveLength(0);
    expect(mocks.getCurrentWindow).not.toHaveBeenCalled();
    expect(document.documentElement.dataset.tauriRuntime).toBeUndefined();
    expect(document.documentElement.dataset.windowFocused).toBeUndefined();
    expect(document.documentElement.dataset.windowMaximized).toBeUndefined();
  });

  it('Tauri 环境：三个 <button type="button">、36×28 的 CSS 类、1.4 线宽内联 SVG、中文 aria-label/title；按钮不带拖拽属性', async () => {
    await renderInTauri();
    const group = await screen.findByRole('group', { name: '窗口控制' });
    expect(group.getAttribute('data-maximized')).toBe('false');
    expect(group.hasAttribute('data-tauri-drag-region')).toBe(false);
    const buttons = within(group).getAllByRole('button');
    expect(buttons).toHaveLength(3);
    expect(buttons.map((button) => button.getAttribute('aria-label'))).toEqual(['最小化', '最大化', '关闭']);
    for (const button of buttons) {
      expect(button.tagName).toBe('BUTTON');
      expect(button.getAttribute('type')).toBe('button');
      expect(button.getAttribute('title')).toBe(button.getAttribute('aria-label'));
      expect(button.hasAttribute('disabled')).toBe(false);
      expect(button.hasAttribute('data-tauri-drag-region')).toBe(false);
      expect(button.className).toContain('win-btn');
      expect(button.querySelector('svg')).not.toBeNull();
      expect(button.querySelectorAll('svg [stroke-width="1.4"]').length).toBeGreaterThan(0);
    }
    expect(buttons[0]?.querySelector('[data-icon]')).toBeNull();
    expect(buttons[1]?.querySelector('[data-icon="maximize"]')).not.toBeNull();
    expect(buttons[2]?.querySelector('[data-icon]')).toBeNull();
    // 图标线框：stroke-width=1.4、圆头线帽，颜色 currentColor（CSS 给 .win-btn 定 var(--text-3)）。
    const shapes = group.querySelectorAll('svg [stroke-width="1.4"]');
    expect(shapes.length).toBeGreaterThanOrEqual(3);
    for (const shape of shapes) {
      expect(shape.getAttribute('stroke')).toBe('currentColor');
      expect(shape.getAttribute('fill')).toBe('none');
    }
    expect(group.querySelector('svg [stroke-linecap="round"]')).not.toBeNull();
    // 整个组件内没有拖拽区属性，按钮不能拖拽。
    expect(group.querySelectorAll('[data-tauri-drag-region]')).toHaveLength(0);

    // 根节点状态：Tauri 运行标记、初始焦点 true、初始最大化 false。
    const root = document.documentElement;
    expect(root.dataset.tauriRuntime).toBe('true');
    expect(root.dataset.windowFocused).toBe('true');
    await waitFor(() => {
      expect(root.dataset.windowMaximized).toBe('false');
    });
    expect(mocks.onResized).toHaveBeenCalledTimes(1);
  });

  it('点击行为：最小化 → minimize()、最大化/还原 → toggleMaximize()、关闭 → close()', async () => {
    await renderInTauri();
    const group = await screen.findByRole('group', { name: '窗口控制' });
    fireEvent.click(within(group).getByRole('button', { name: '最小化' }));
    expect(mocks.minimize).toHaveBeenCalledTimes(1);
    fireEvent.click(within(group).getByRole('button', { name: '最大化' }));
    expect(mocks.toggleMaximize).toHaveBeenCalledTimes(1);
    fireEvent.click(within(group).getByRole('button', { name: '关闭' }));
    expect(mocks.close).toHaveBeenCalledTimes(1);
    // 关闭只走窗口 API，不直接操作页面/进程。
    expect(mocks.getCurrentWindow.mock.calls.length).toBeGreaterThanOrEqual(3);
  });

  it('isMaximized 初始化 + onResized 动态切换：单框 ↔ 两个重叠框、标签/aria-label、根 dataset 与贴边属性', async () => {
    await renderInTauri();
    const group = await screen.findByRole('group', { name: '窗口控制' });
    const root = document.documentElement;

    // 初始非最大化：单个方框。
    expect(screen.getByRole('button', { name: '最大化' }).querySelector('[data-icon="maximize"]')).not.toBeNull();
    expect(group.getAttribute('data-maximized')).toBe('false');
    expect(root.dataset.windowMaximized).toBe('false');

    // 模拟窗口最大化后 Tauri 发 WINDOW_RESIZED：isMaximized 变 true。
    mocks.isMaximized.mockResolvedValueOnce(true);
    act(() => {
      resizedHandler?.();
    });
    const restore = await screen.findByRole('button', { name: '还原' });
    expect(restore.getAttribute('title')).toBe('还原');
    expect(restore.querySelector('[data-icon="restore"]')).not.toBeNull();
    expect(restore.querySelector('[data-icon="maximize"]')).toBeNull();
    // 还原图标 = 前框 rect + 后框 path，共两段线框（两个重叠方框）。
    expect(restore.querySelectorAll('svg [stroke-width="1.4"]')).toHaveLength(2);
    expect(group.getAttribute('data-maximized')).toBe('true');
    await waitFor(() => {
      expect(root.dataset.windowMaximized).toBe('true');
    });

    // 还原后再次 resized：回到单个方框与 6px 边距状态。
    mocks.isMaximized.mockResolvedValueOnce(false);
    act(() => {
      resizedHandler?.();
    });
    const maximizeAgain = await screen.findByRole('button', { name: '最大化' });
    expect(maximizeAgain.querySelector('[data-icon="maximize"]')).not.toBeNull();
    expect(group.getAttribute('data-maximized')).toBe('false');
    await waitFor(() => {
      expect(root.dataset.windowMaximized).toBe('false');
    });
    expect(mocks.isMaximized.mock.calls.length).toBeGreaterThanOrEqual(3);
  });

  it('卸载时调用 onResized 返回的 unlisten，并清理根节点数据集', async () => {
    const view = await renderInTauri();
    await screen.findByRole('group', { name: '窗口控制' });
    view.unmount();
    expect(mocks.unlisten).toHaveBeenCalledTimes(1);
    const root = document.documentElement;
    expect(root.dataset.tauriRuntime).toBeUndefined();
    expect(root.dataset.windowFocused).toBeUndefined();
    expect(root.dataset.windowMaximized).toBeUndefined();
  });

  it('onResized 在卸载后才 resolve：立即反注册，不遗留监听', async () => {
    let resolveListener: ((stop: () => void) => void) | null = null;
    mocks.onResized.mockImplementationOnce(
      () =>
        new Promise<() => void>((resolve) => {
          resolveListener = resolve;
        }),
    );
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    const view = render(<WindowControls />);
    await waitFor(() => {
      expect(resolveListener).not.toBeNull();
    });
    view.unmount();
    const stop = vi.fn<() => void>();
    await act(async () => {
      resolveListener?.(stop);
      await Promise.resolve();
    });
    expect(stop).toHaveBeenCalledTimes(1);
    expect(mocks.unlisten).not.toHaveBeenCalled();
  });

  it('窗口焦点：DOM window blur/focus 切换根 data-window-focused，卸载后移除监听', async () => {
    const view = await renderInTauri();
    const root = document.documentElement;
    expect(root.dataset.windowFocused).toBe('true');
    fireEvent(window, new Event('blur'));
    expect(root.dataset.windowFocused).toBe('false');
    fireEvent(window, new Event('focus'));
    expect(root.dataset.windowFocused).toBe('true');
    view.unmount();
    expect(root.dataset.windowFocused).toBeUndefined();
    fireEvent(window, new Event('blur'));
    expect(root.dataset.windowFocused).toBeUndefined();
  });

  it('窗口 API 失败：显式 catch 并 console.warn，不抛出、不崩溃，组件仍可用', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    mocks.isMaximized.mockRejectedValueOnce(new Error('读取失败'));
    mocks.onResized.mockRejectedValueOnce(new Error('监听失败'));
    mocks.minimize.mockRejectedValueOnce(new Error('最小化失败'));
    mocks.toggleMaximize.mockRejectedValueOnce(new Error('最大化失败'));
    mocks.close.mockRejectedValueOnce(new Error('关闭失败'));
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    render(<WindowControls />);
    const group = await screen.findByRole('group', { name: '窗口控制' });
    await waitFor(() => {
      expect(warn).toHaveBeenCalledTimes(2);
    });
    const messages = warn.mock.calls.map((call) => call[0]);
    expect(messages).toContain('读取窗口最大化状态失败');
    expect(messages).toContain('监听窗口尺寸变化失败');
    fireEvent.click(within(group).getByRole('button', { name: '最小化' }));
    fireEvent.click(within(group).getByRole('button', { name: '最大化' }));
    fireEvent.click(within(group).getByRole('button', { name: '关闭' }));
    await waitFor(() => {
      expect(warn).toHaveBeenCalledTimes(5);
    });
    const allMessages = warn.mock.calls.map((call) => call[0]);
    expect(allMessages).toContain('最小化窗口失败');
    expect(allMessages).toContain('切换窗口最大化失败');
    expect(allMessages).toContain('关闭窗口失败');
    // 失败后仍渲染三按钮，图标/标签不变。
    expect(within(group).getAllByRole('button')).toHaveLength(3);
  });
});
