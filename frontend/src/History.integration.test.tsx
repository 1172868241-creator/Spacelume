import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { createDemoApi, type HistoryDays, type HistoryReport, type SpacelumeApi } from './lib/data';

beforeEach(() => {
  window.localStorage.clear();
  document.documentElement.dataset.theme = 'dark';
});

describe('变化页：侧栏入口与 App 接线', () => {
  it('侧栏第 2 项「变化」带线框图标，可进入变化页并按近 30 天读取示例历史；切维度与时间窗口会重新请求', async () => {
    const demo = createDemoApi();
    const getHistory = vi.fn((days: HistoryDays): Promise<HistoryReport> => demo.getHistory(days));
    const api: SpacelumeApi = { ...demo, getHistory };
    render(<App api={api} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });

    const navItems = Array.from(document.querySelectorAll('.nav .nav-item'));
    expect(navItems.map((item) => item.textContent)).toEqual([
      '总览',
      '变化',
      '应用与游戏12',
      '分类',
      '磁盘5',
      '清理名单',
      '合集',
    ]);
    const nav = screen.getByRole('button', { name: '变化' });
    expect(nav.getAttribute('title')).toBe('变化');
    expect(nav.querySelector('svg')).not.toBeNull();
    expect(nav.getAttribute('aria-current')).toBeNull();
    expect(getHistory).not.toHaveBeenCalled();

    fireEvent.click(nav);
    expect(await screen.findByRole('heading', { level: 1, name: '变化' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '变化' }).getAttribute('aria-current')).toBe('page');
    expect(getHistory).toHaveBeenCalledTimes(1);
    expect(getHistory).toHaveBeenLastCalledWith(30);
    expect(await screen.findByText('已记录 4 份快照')).toBeTruthy();
    expect(screen.getByText('空间随时间的变化 · 对比分类、一级目录与应用的占用增减')).toBeTruthy();
    expect(screen.getByText('历史按记录当时的分类口径保存；之后手动改分类不会回改旧快照。')).toBeTruthy();
    expect(screen.getByRole('button', { name: '近 30 天' }).getAttribute('aria-pressed')).toBe('true');

    // 默认分类维度：示例 30 天最大增长是视频 +18.5 GiB，最大减少是其他已用 -9.6 GiB。
    expect(screen.getByText('视频')).toBeTruthy();
    expect(screen.getByText('+18.5 GiB')).toBeTruthy();
    expect(screen.getByText('其他已用')).toBeTruthy();
    expect(screen.getByText('-9.6 GiB')).toBeTruthy();
    expect(screen.getByRole('region', { name: '增长' }).textContent).toContain('9 项');
    expect(screen.getByRole('region', { name: '减少' }).textContent).toContain('4 项');

    // 一级目录维度：G:\data 增长、G:\电视剧 减少。
    fireEvent.click(screen.getByRole('button', { name: '一级目录' }));
    expect(screen.getByRole('button', { name: '一级目录' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByText('G:\\data')).toBeTruthy();
    expect(screen.getByText('+12 GiB')).toBeTruthy();
    expect(screen.getByText('G:\\电视剧')).toBeTruthy();
    expect(screen.getByText('-5.2 GiB')).toBeTruthy();
    expect(screen.queryByText('视频')).toBeNull();

    // 时间窗口切换：重新请求 7 天并保留一级目录维度。
    fireEvent.click(screen.getByRole('button', { name: '近 7 天' }));
    await waitFor(() => expect(getHistory).toHaveBeenLastCalledWith(7));
    expect(screen.getByRole('button', { name: '近 7 天' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: '一级目录' }).getAttribute('aria-pressed')).toBe('true');
    expect(await screen.findByText('G:\\data')).toBeTruthy();
    expect(screen.getByText('已记录 4 份快照')).toBeTruthy();

    // 应用维度：示例含固定 8 条模式增减（7 天窗口按 7/30 比例缩放，数值不再固定为 30 天读数）。
    fireEvent.click(screen.getByRole('button', { name: '应用' }));
    expect(screen.getByRole('button', { name: '应用' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByText('黑神话：悟空')).toBeTruthy();
    expect(screen.getByText('原神')).toBeTruthy();
    const appGrowth = screen.getByRole('region', { name: '增长' });
    const appRows = appGrowth.querySelectorAll('.hist-row').length;
    expect(appRows).toBeGreaterThan(0);
    expect(appGrowth.querySelectorAll('.hist-row .hist-delta.up').length).toBe(appRows);
    expect(screen.queryByText('G:\\data')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '近 90 天' }));
    await waitFor(() => expect(getHistory).toHaveBeenLastCalledWith(90));
    expect(getHistory.mock.calls.map((call) => call[0])).toEqual([30, 7, 90]);
    expect(screen.getByRole('button', { name: '应用' }).getAttribute('aria-pressed')).toBe('true');
    expect(await screen.findByText('黑神话：悟空')).toBeTruthy();
  });

  it('在变化页使用全局搜索：输入非空自动跳到「应用与游戏」，清空不跳转', async () => {
    const demo = createDemoApi();
    const getHistory = vi.fn((days: HistoryDays): Promise<HistoryReport> => demo.getHistory(days));
    const api: SpacelumeApi = { ...demo, getHistory };
    render(<App api={api} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '变化' }));
    await screen.findByText('已记录 4 份快照');

    const search = screen.getByRole('textbox', { name: '搜索应用或游戏' });
    fireEvent.change(search, { target: { value: '微信' } });
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '应用与游戏' }).getAttribute('aria-current')).toBe('page');
    fireEvent.change(search, { target: { value: '' } });
    expect(screen.getByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
  });
});
