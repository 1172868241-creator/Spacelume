import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { createDemoApi, type SpacelumeApi } from './lib/data';

const THUMB_URL = 'data:image/png;base64,iVBORw0KGgo=';

async function renderApp(api: SpacelumeApi) {
  const view = render(<App api={api} />);
  await screen.findByRole('heading', { level: 1, name: '总览' });
  return view;
}

async function openCleanList(): Promise<void> {
  fireEvent.click(screen.getByRole('button', { name: '清理名单' }));
  await screen.findByRole('heading', { level: 1, name: '清理名单' });
}

function firstButton(name: string): HTMLElement {
  const button = screen.getAllByRole('button', { name })[0];
  if (button === undefined) throw new Error(`缺少按钮：${name}`);
  return button;
}

beforeEach(() => {
  window.localStorage.clear();
  vi.clearAllMocks();
  document.documentElement.dataset.theme = 'dark';
  document.documentElement.style.removeProperty('--wall');
  document.documentElement.style.removeProperty('--wall-pos');
});

describe('清理名单缩略图/音频封面接入（App → useFilePreviews → CleanRow）', () => {
  it('进入清理名单才请求缩略图：成功显示图片、null 保持占位；离开再回来命中缓存不重复请求', async () => {
    const demo = createDemoApi();
    const candidatePaths = (await demo.listCleanCandidates()).map((item) => item.path);
    const firstPath = candidatePaths[0];
    if (firstPath === undefined) throw new Error('缺少示例候选');
    const getFileThumbnail = vi.fn(async (path: string): Promise<string | null> =>
      path === firstPath ? THUMB_URL : null,
    );
    const api: SpacelumeApi = { ...demo, getFileThumbnail };
    await renderApp(api);

    // 总览、应用与游戏页都不加载清理行缩略图。
    expect(getFileThumbnail).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: '应用与游戏' }));
    await screen.findByRole('heading', { level: 1, name: '应用与游戏' });
    expect(getFileThumbnail).not.toHaveBeenCalled();

    await openCleanList();
    await waitFor(() => {
      expect(getFileThumbnail).toHaveBeenCalledTimes(candidatePaths.length);
    });
    expect(new Set(getFileThumbnail.mock.calls.map((call) => call[0]))).toEqual(new Set(candidatePaths));

    await waitFor(() => {
      expect(document.querySelectorAll('img.file-thumb')).toHaveLength(1);
    });
    const img = document.querySelector('img.file-thumb');
    expect(img?.getAttribute('src')).toBe(THUMB_URL);
    expect(img?.getAttribute('alt')).toBe('');
    // 返回 null 的候选保持同尺寸占位；每行都有独立的外部打开按钮。
    expect(document.querySelectorAll('span.file-thumb')).toHaveLength(candidatePaths.length - 1);
    expect(document.querySelectorAll('.clean-row')).toHaveLength(candidatePaths.length);
    expect(document.querySelectorAll('.clean-open')).toHaveLength(candidatePaths.length);

    // 离开清理名单再回来：缓存仍在（img 直接显示），不重复请求。
    fireEvent.click(screen.getByRole('button', { name: '总览' }));
    await screen.findByRole('heading', { level: 1, name: '总览' });
    await openCleanList();
    expect(document.querySelectorAll('img.file-thumb')).toHaveLength(1);
    expect(document.querySelector('img.file-thumb')?.getAttribute('src')).toBe(THUMB_URL);
    expect(getFileThumbnail).toHaveBeenCalledTimes(candidatePaths.length);
  });

  it('点击清理行尾「在文件管理器中打开所在位置」调用 openInFileManager(candidate.path)，不改变勾选与已选合计', async () => {
    const demo = createDemoApi();
    const candidates = await demo.listCleanCandidates();
    const first = candidates[0];
    if (first === undefined) throw new Error('缺少示例候选');
    const openInFileManager = vi.fn(async (_path: string): Promise<void> => {});
    const api: SpacelumeApi = { ...demo, openInFileManager };
    await renderApp(api);
    await openCleanList();

    const firstRow = document.querySelector('.clean-row');
    if (!(firstRow instanceof HTMLElement)) throw new Error('缺少清理行');
    const checkbox = firstRow.querySelector('.clean-item');
    expect(checkbox?.getAttribute('aria-checked')).toBe('false');
    // 打开按钮与勾选按钮是兄弟节点，不嵌套在 checkbox 按钮里。
    const openButton = within(firstRow).getByRole('button', { name: '在文件管理器中打开所在位置' });
    expect(openButton.classList.contains('clean-open')).toBe(true);
    expect(checkbox?.contains(openButton)).toBe(false);
    expect(openButton.getAttribute('title')).toBe('在文件管理器中打开所在位置');

    fireEvent.click(openButton);
    await waitFor(() => {
      expect(openInFileManager).toHaveBeenCalledTimes(1);
    });
    expect(openInFileManager).toHaveBeenCalledWith(first.path);
    // 不触发勾选：aria-checked 与已选合计保持原样。
    expect(firstRow.querySelector('.clean-item')?.getAttribute('aria-checked')).toBe('false');
    expect(document.querySelector('.clean-foot .sel')?.textContent).toBe('已选 0 项 · 0.00 GiB');
  });

  it('应用详情抽屉位置行尾「在文件管理器中打开位置」调用 openInFileManager(loc.path)，抽屉保持打开', async () => {
    const demo = createDemoApi();
    const detail = await demo.getApp('wechat');
    const firstLocation = detail.locations[0];
    if (firstLocation === undefined) throw new Error('缺少示例位置');
    const openInFileManager = vi.fn(async (_path: string): Promise<void> => {});
    const api: SpacelumeApi = { ...demo, openInFileManager };
    await renderApp(api);

    fireEvent.click(screen.getByRole('button', { name: '查看 微信 详情' }));
    const dialog = await screen.findByRole('dialog', { name: '微信' });
    const locationButtons = within(dialog).getAllByRole('button', { name: '在文件管理器中打开位置' });
    expect(locationButtons).toHaveLength(detail.locations.length);
    expect(locationButtons.every((button) => button.classList.contains('loc-open'))).toBe(true);
    expect(locationButtons[0]?.getAttribute('title')).toBe('在文件管理器中打开位置');

    const firstLocationButton = locationButtons[0];
    if (firstLocationButton === undefined) throw new Error('缺少位置打开按钮');
    fireEvent.click(firstLocationButton);
    await waitFor(() => {
      expect(openInFileManager).toHaveBeenCalledTimes(1);
    });
    expect(openInFileManager).toHaveBeenCalledWith(firstLocation.path);
    // 点击不关闭抽屉，位置按钮仍在。
    expect(document.querySelector('.drawer')?.classList.contains('on')).toBe(true);
    expect(within(dialog).getAllByRole('button', { name: '在文件管理器中打开位置' })).toHaveLength(
      detail.locations.length,
    );
  });
});

describe('外部打开失败的提示', () => {
  it('openInFileManager reject 时显示中文 toast「打开位置失败：原因」', async () => {
    const demo = createDemoApi();
    const candidates = await demo.listCleanCandidates();
    const first = candidates[0];
    if (first === undefined) throw new Error('缺少示例候选');
    const openInFileManager = vi.fn(async (_path: string): Promise<void> => {
      throw new Error('文件管理器不可用');
    });
    const api: SpacelumeApi = { ...demo, openInFileManager };
    await renderApp(api);
    await openCleanList();

    fireEvent.click(firstButton('在文件管理器中打开所在位置'));
    expect(await screen.findByText('打开位置失败：文件管理器不可用')).toBeTruthy();
    expect(openInFileManager).toHaveBeenCalledWith(first.path);
  });

  it('示例模式（未实现 getFileThumbnail / openInFileManager）：保持占位，点击提示「示例模式不支持打开文件管理器」', async () => {
    const api = createDemoApi();
    const candidates = await api.listCleanCandidates();
    await renderApp(api);
    await openCleanList();

    expect(document.querySelectorAll('img.file-thumb')).toHaveLength(0);
    expect(document.querySelectorAll('span.file-thumb')).toHaveLength(candidates.length);

    fireEvent.click(firstButton('在文件管理器中打开所在位置'));
    expect(await screen.findByText('示例模式不支持打开文件管理器')).toBeTruthy();
  });
});
