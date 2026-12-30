import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { createDemoApi } from './lib/data';
import { CollectionsView } from './views/Collections';

beforeEach(() => {
  window.localStorage.clear();
  document.documentElement.dataset.theme = 'dark';
  document.documentElement.style.removeProperty('--wall');
  document.documentElement.style.removeProperty('--wall-pos');
});

function memberRow(name: string): HTMLElement {
  const rows = Array.from(document.querySelectorAll('.member-row'));
  const row = rows.find((item) => item.querySelector('.member-name')?.textContent === name);
  if (!(row instanceof HTMLElement)) throw new Error(`缺少成员行：${name}`);
  return row;
}

describe('合集入口：「查看关联」按钮与画板切换', () => {
  it('成员行提供「查看关联」（带图标与中文 title）：仅 ready 成员可用（含位置已更新的 ready 成员），非 ready 成员禁用', async () => {
    const api = createDemoApi();
    render(
      <CollectionsView
        api={api}
        onOpenLocation={vi.fn<(path: string) => void>()}
        showToast={vi.fn<(text: string) => void>()}
      />,
    );
    await screen.findByText('Aurora.csproj');
    const expectations: Array<[string, boolean]> = [
      ['Aurora.csproj', false],
      ['Assets', false],
      ['cover.xmp', false],
      ['backup.zip', true],
      ['readme.md', true],
      ['missing.png', true],
    ];
    for (const [name, disabled] of expectations) {
      const button = within(memberRow(name)).getByRole('button', { name: '查看关联' });
      expect(button.hasAttribute('disabled')).toBe(disabled);
      expect(button.getAttribute('title')).toBe('查看关联');
      expect(button.querySelector('svg')).not.toBeNull();
      expect(button.textContent).toContain('关联');
    }
  });

  it('点击「查看关联」进入画板替换合集主区（侧栏保留）；「返回合集」回到原合集并保留选中与成员', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    fireEvent.click(await screen.findByRole('button', { name: /旅行素材/ }));
    await screen.findByText('断桥.jpg');
    fireEvent.click(within(memberRow('断桥.jpg')).getByRole('button', { name: '查看关联' }));

    expect(await screen.findByRole('heading', { level: 1, name: '关联画板' })).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 1, name: '合集' })).toBeNull();
    expect(screen.getByText('断桥.jpg · 2 项关联 · 2 项跨盘')).toBeTruthy();
    // 画板在主区内：侧栏保留，合集布局已替换
    expect(document.querySelector('.side')).not.toBeNull();
    expect(document.querySelector('.collections-layout')).toBeNull();
    expect(screen.getByRole('heading', { level: 1, name: '关联画板' }).closest('.main-scroll')).not.toBeNull();
    expect(screen.getByText('← 行程引用')).toBeTruthy();
    expect(screen.getByText('同行程素材 →')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '返回合集' }));
    expect(await screen.findByRole('heading', { level: 1, name: '合集' })).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 1, name: '关联画板' })).toBeNull();
    const current = document.querySelector('.collection-item[aria-current="true"]');
    expect(current?.textContent).toContain('旅行素材');
    expect(memberRow('断桥.jpg')).toBeTruthy();
    expect(memberRow('游船.mp4')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 2, name: '旅行素材' })).toBeTruthy();
  });

  it('画板中设为中心后返回合集再重新进入：回到入口成员对应的初始中心', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    await screen.findByText('Aurora.csproj');
    fireEvent.click(within(memberRow('Aurora.csproj')).getByRole('button', { name: '查看关联' }));
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /Assets/ }));
    fireEvent.click(
      within(screen.getByRole('complementary', { name: '关联依据' })).getByRole('button', { name: '设为中心' }),
    );
    expect(await screen.findByText('Assets · 1 项关联')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '返回合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    fireEvent.click(within(memberRow('Aurora.csproj')).getByRole('button', { name: '查看关联' }));
    expect(await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();
    expect(screen.queryByRole('button', { name: '上一个中心' })).toBeNull();
  });

  it('侧栏切到其它视图自动退出画板：切回合集显示合集页而不是旧画板', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    await screen.findByText('Aurora.csproj');
    fireEvent.click(within(memberRow('Aurora.csproj')).getByRole('button', { name: '查看关联' }));
    expect(await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '总览' }));
    await screen.findByRole('heading', { level: 1, name: '总览' });
    expect(screen.queryByRole('heading', { level: 1, name: '关联画板' })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    expect(await screen.findByRole('heading', { level: 1, name: '合集' })).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 1, name: '关联画板' })).toBeNull();
    expect(await screen.findByText('Aurora.csproj')).toBeTruthy();
    expect(document.querySelector('.collection-item[aria-current="true"]')?.textContent).toContain('项目素材');
  });

  it('在画板使用全局搜索：跳到「应用与游戏」；清空后回合集为合集页而非旧画板', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    await screen.findByText('Aurora.csproj');
    fireEvent.click(within(memberRow('Aurora.csproj')).getByRole('button', { name: '查看关联' }));
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');

    const search = screen.getByRole('textbox', { name: '搜索应用或游戏' });
    fireEvent.change(search, { target: { value: '微信' } });
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 1, name: '关联画板' })).toBeNull();

    fireEvent.change(search, { target: { value: '' } });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    expect(await screen.findByRole('heading', { level: 1, name: '合集' })).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 1, name: '关联画板' })).toBeNull();
    expect(await screen.findByText('Aurora.csproj')).toBeTruthy();
    expect(document.querySelector('.collection-item[aria-current="true"]')?.textContent).toContain('项目素材');
  });

  it('画板「集中整理」新建合集后返回合集页：列表已刷新、原选中保留，新合集可打开并看到成员', async () => {
    render(<App api={createDemoApi()} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    await screen.findByText('Aurora.csproj');
    fireEvent.click(within(memberRow('Aurora.csproj')).getByRole('button', { name: '查看关联' }));
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');

    fireEvent.click(screen.getByRole('checkbox', { name: '勾选 paper.png' }));
    fireEvent.click(screen.getByRole('button', { name: '集中整理' }));
    const dialog = await screen.findByRole('dialog');
    await within(dialog).findByRole('combobox', { name: '选择已有合集' });
    fireEvent.change(within(dialog).getByRole('textbox', { name: '新建合集名称' }), {
      target: { value: '画板收集' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByText('已添加 1 项，原文件留在原位置')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '返回合集' }));
    expect(await screen.findByRole('heading', { level: 1, name: '合集' })).toBeTruthy();
    // 父级 onCollectionsChanged 刷新列表：新合集出现，原选中仍为项目素材
    const createdButton = await screen.findByRole('button', { name: /画板收集/ });
    expect(createdButton.textContent).toContain('1 项 · 1 块磁盘');
    expect(document.querySelector('.collection-item[aria-current="true"]')?.textContent).toContain('项目素材');

    fireEvent.click(createdButton);
    expect(await screen.findByText('paper.png')).toBeTruthy();
    expect(memberRow('paper.png')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 2, name: '画板收集' })).toBeTruthy();
  });
});
