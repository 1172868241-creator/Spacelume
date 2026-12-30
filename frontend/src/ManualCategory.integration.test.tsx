import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import App from './App';
import { createDemoApi, type SpacelumeApi } from './lib/data';

describe('总览「手动改分类」入口（App 集成）', () => {
  it('卡片头入口打开对话框，加载目录与应用后可关闭', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    expect(screen.queryByRole('dialog', { name: '手动改分类' })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '手动改分类' }));
    const dialog = await screen.findByRole('dialog', { name: '手动改分类' });
    await within(dialog).findByText('G:\\data');
    expect(within(dialog).getByText('F:\\Games')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole('button', { name: '应用（3）' }));
    expect(within(dialog).getByText('Counter-Strike 2')).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '关闭' }));
    expect(screen.queryByRole('dialog', { name: '手动改分类' })).toBeNull();
  });

  it('点击图例中的「其他已用」行也能打开对话框', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    // 分段条与图例都可能有「其他已用」按钮；按图例行特有类名挑出后者。
    const legendRow = screen
      .getAllByRole('button', { name: /^其他已用/ })
      .find((button) => button.classList.contains('cat-clickable'));
    if (legendRow === undefined) throw new Error('未找到图例中的「其他已用」行');
    expect(legendRow.getAttribute('title')).toContain('点击打开手动改分类');

    fireEvent.click(legendRow);
    const dialog = await screen.findByRole('dialog', { name: '手动改分类' });
    await within(dialog).findByText('G:\\data');
    expect(within(dialog).getByText('共 5 个一级目录 · 6 个二级目录 · 3 个应用')).toBeTruthy();
  });

  it('改分类成功后触发总览数据刷新（重新读取 getOverview）', async () => {
    const demo = createDemoApi();
    const getOverview = vi.fn(() => demo.getOverview());
    const api: SpacelumeApi = { ...demo, getOverview };
    render(<App api={api} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    await waitFor(() => expect(getOverview).toHaveBeenCalled());
    const before = getOverview.mock.calls.length;

    fireEvent.click(screen.getByRole('button', { name: '手动改分类' }));
    const dialog = await screen.findByRole('dialog', { name: '手动改分类' });
    const select = await within(dialog).findByRole<HTMLSelectElement>('combobox', {
      name: '目录分类 F:\\Games',
    });
    fireEvent.change(select, { target: { value: 'AI 模型' } });
    await waitFor(() =>
      expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 F:\\Games' }).value).toBe(
        'AI 模型',
      ),
    );

    await waitFor(() => expect(getOverview.mock.calls.length).toBeGreaterThan(before));
    // 刷新后对话框仍保持打开，可继续改标或恢复。
    expect(screen.getByRole('dialog', { name: '手动改分类' })).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '恢复目录 F:\\Games' })).toBeTruthy();
  });
});
