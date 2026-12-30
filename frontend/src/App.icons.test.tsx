import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { createDemoApi, type SpacelumeApi } from './lib/data';

const windowApi = {
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  close: vi.fn(),
  isMaximized: vi.fn(),
  onResized: vi.fn(),
};

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => windowApi }));

const iconUrl = 'data:image/png;base64,iVBORw0KGgo=';

async function renderApp(api: SpacelumeApi) {
  const view = render(<App api={api} />);
  await screen.findByRole('heading', { level: 1, name: '总览' });
  return view;
}

beforeEach(() => {
  window.localStorage.clear();
  vi.clearAllMocks();
  document.documentElement.dataset.theme = 'dark';
  document.documentElement.style.removeProperty('--wall');
  document.documentElement.style.removeProperty('--wall-pos');
});

describe('应用真实图标接入（App → 卡片 / 抽屉）', () => {
  it('总览、应用与游戏列表与抽屉都用 icons 中的图标；缺图应用保持字形兜底', async () => {
    const listAppIcons = vi.fn(async (_ids: string[]): Promise<Record<string, string>> => ({ wechat: iconUrl }));
    const api: SpacelumeApi = { ...createDemoApi(), listAppIcons };
    await renderApp(api);

    // 总览卡片：微信等图标异步出现，其他没有图标的卡片保持字形徽章
    const wechatCard = screen.getByRole('button', { name: '查看 微信 详情' });
    await waitFor(() => {
      expect(wechatCard.querySelector('img.app-icon')?.getAttribute('src')).toBe(iconUrl);
    });
    expect(wechatCard.querySelector('.glyph')).toBeNull();
    const genshinCard = screen.getByRole('button', { name: '查看 原神 详情' });
    expect(genshinCard.querySelector('img')).toBeNull();
    expect(genshinCard.querySelector('span.glyph')?.textContent).toBe('原');
    expect(listAppIcons).toHaveBeenCalledTimes(1);
    expect(listAppIcons).toHaveBeenCalledWith(expect.arrayContaining(['wechat', 'genshin']));

    // 抽屉：有图标的用真实图标（带 44px 尺寸类），链接关闭后打开无图标应用保持 .glyph.d-glyph
    fireEvent.click(wechatCard);
    const dialog = await screen.findByRole('dialog', { name: '微信' });
    expect(dialog.querySelector('img.app-icon.d-glyph')?.getAttribute('src')).toBe(iconUrl);
    expect(dialog.querySelector('.glyph.d-glyph')).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: '关闭详情' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });

    fireEvent.click(genshinCard);
    const genshinDialog = await screen.findByRole('dialog', { name: '原神' });
    expect(genshinDialog.querySelector('img')).toBeNull();
    expect(genshinDialog.querySelector('.glyph.d-glyph')?.textContent).toBe('原');
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });

    // 应用与游戏页（全部列表）：同样透传 icons
    fireEvent.click(screen.getByRole('button', { name: '应用与游戏' }));
    await screen.findByRole('heading', { level: 1, name: '应用与游戏' });
    const listCard = screen.getByRole('button', { name: '查看 微信 详情' });
    expect(listCard.querySelector('img.app-icon')?.getAttribute('src')).toBe(iconUrl);
    const listGenshin = screen.getByRole('button', { name: '查看 原神 详情' });
    expect(listGenshin.querySelector('img')).toBeNull();
    expect(listGenshin.querySelector('.glyph')?.textContent).toBe('原');
  });

  it('图标请求 reject 时主界面正常渲染，卡片与抽屉仍显示字形徽章', async () => {
    const listAppIcons = vi.fn(async (_ids: string[]): Promise<Record<string, string>> => {
      throw new Error('图标读取失败');
    });
    const api: SpacelumeApi = { ...createDemoApi(), listAppIcons };
    await renderApp(api);

    const wechatCard = screen.getByRole('button', { name: '查看 微信 详情' });
    expect(wechatCard.querySelector('img')).toBeNull();
    expect(wechatCard.querySelector('span.glyph')?.textContent).toBe('微');

    fireEvent.click(wechatCard);
    const dialog = await screen.findByRole('dialog', { name: '微信' });
    expect(dialog.querySelector('img')).toBeNull();
    expect(dialog.querySelector('.glyph.d-glyph')?.textContent).toBe('微');
  });
});
