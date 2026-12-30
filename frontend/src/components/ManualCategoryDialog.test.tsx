import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createDemoApi, type ManualCategoryTargets, type SpacelumeApi } from '../lib/data';
import { ManualCategoryDialog } from './ManualCategoryDialog';

function renderDialog(api: SpacelumeApi) {
  const showToast = vi.fn((_text: string): void => {});
  const onClose = vi.fn((): void => {});
  const onChanged = vi.fn((): void => {});
  render(<ManualCategoryDialog api={api} showToast={showToast} onClose={onClose} onChanged={onChanged} />);
  return { showToast, onClose, onChanged };
}

async function openDialog() {
  const dialog = await screen.findByRole('dialog', { name: '手动改分类' });
  await within(dialog).findByText('G:\\data');
  return dialog;
}

function rowOf(dialog: HTMLElement, path: string): HTMLElement {
  const label = within(dialog).getByText(path);
  const row = label.closest('.manual-cat-row');
  if (!(row instanceof HTMLElement)) throw new Error(`找不到行：${path}`);
  return row;
}

async function demoChildren(demo: SpacelumeApi, path: string) {
  if (demo.listManualCategoryChildren === undefined) throw new Error('演示 API 缺少目录懒加载');
  return demo.listManualCategoryChildren(path);
}

describe('手动改分类对话框', () => {
  it('目录页签展示一级/二级目录与 12 个可选分类，可展开收起与筛选', async () => {
    const { onClose } = renderDialog(createDemoApi());
    const dialog = await openDialog();

    expect(within(dialog).getByRole('heading', { name: /一级目录/ }).textContent).toContain(
      '一级目录（最多下钻到五级目录）',
    );
    for (const path of ['G:\\data', 'F:\\Games', 'E:\\Comfy-Desktop', 'C:\\ProgramData', 'E:\\Photos']) {
      expect(within(dialog).getByText(path)).toBeTruthy();
    }
    expect(within(dialog).getByRole('button', { name: '目录（5）' }).getAttribute('aria-pressed')).toBe('true');
    expect(within(dialog).getByRole('button', { name: '应用（3）' }).getAttribute('aria-pressed')).toBe('false');
    expect(within(dialog).getByText('已手动改分类 0 项')).toBeTruthy();
    expect(within(dialog).getByText('共 5 个一级目录 · 6 个二级目录 · 3 个应用')).toBeTruthy();
    const dataRow = rowOf(dialog, 'G:\\data');
    expect(dataRow.textContent).toContain('自动分类：数据文件');
    expect(dataRow.textContent).toContain('个文件');

    // 默认折叠：二级目录不显示。
    expect(within(dialog).queryByText('G:\\data\\raw')).toBeNull();
    const toggle = within(dialog).getByRole('button', { name: '展开二级目录 G:\\data' });
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(toggle);
    expect(within(dialog).getByText('G:\\data\\raw')).toBeTruthy();
    expect(within(dialog).getByText('G:\\data\\sub')).toBeTruthy();
    const collapse = within(dialog).getByRole('button', { name: '收起二级目录 G:\\data' });
    expect(collapse.getAttribute('aria-expanded')).toBe('true');
    expect(rowOf(dialog, 'G:\\data\\raw').textContent).toContain('自动分类：数据文件');
    expect(rowOf(dialog, 'G:\\data\\sub').textContent).toContain('自动分类：视频');
    fireEvent.click(collapse);
    expect(within(dialog).queryByText('G:\\data\\raw')).toBeNull();

    // 分类下拉：占位 = 自动分类；12 个固定分类，不含「其他已用」。
    const select = within(dialog).getByRole<HTMLSelectElement>('combobox', {
      name: '目录分类 G:\\data',
    });
    expect(select.value).toBe('');
    const options = within(select)
      .getAllByRole<HTMLOptionElement>('option')
      .map((option) => option.textContent);
    expect(options).toEqual([
      '自动分类（数据文件）',
      '照片',
      '视频',
      '音乐',
      '游戏',
      '项目',
      '文档',
      '应用',
      'Windows 系统',
      'AI 模型',
      '数据文件',
      '备份与归档',
      '下载',
    ]);
    expect(options).not.toContain('其他已用');

    // 筛选目录：命中子路径时保留父行与匹配的子行。
    const filter = within(dialog).getByRole('textbox', { name: '筛选目录' });
    fireEvent.change(filter, { target: { value: 'Steam' } });
    await waitFor(() => expect(within(dialog).queryByText('G:\\data')).toBeNull());
    expect(within(dialog).getByText('F:\\Games')).toBeTruthy();
    expect(within(dialog).queryByText('E:\\Comfy-Desktop')).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: '展开二级目录 F:\\Games' }));
    expect(within(dialog).getByText('F:\\Games\\Steam')).toBeTruthy();
    expect(within(dialog).queryByText('F:\\Games\\Other')).toBeNull();

    fireEvent.change(filter, { target: { value: '没有这个目录' } });
    await waitFor(() => expect(within(dialog).getByText('没有匹配的目录')).toBeTruthy());
    expect(within(dialog).queryByText('F:\\Games')).toBeNull();
    // 筛选不影响底部总计。
    expect(within(dialog).getByText('共 5 个一级目录 · 6 个二级目录 · 3 个应用')).toBeTruthy();

    // 应用页签：列表、筛选与空态。
    fireEvent.click(within(dialog).getByRole('button', { name: '应用（3）' }));
    expect(within(dialog).getByRole('heading', { name: '应用（按占用大小）' })).toBeTruthy();
    expect(within(dialog).getByText('Counter-Strike 2')).toBeTruthy();
    expect(within(dialog).getByText('演示剪辑')).toBeTruthy();
    const appFilter = within(dialog).getByRole('textbox', { name: '筛选应用' });
    fireEvent.change(appFilter, { target: { value: 'steam' } });
    expect(within(dialog).getByText('Counter-Strike 2')).toBeTruthy();
    expect(within(dialog).getByText('演示游戏')).toBeTruthy();
    expect(within(dialog).queryByText('演示剪辑')).toBeNull();
    fireEvent.change(appFilter, { target: { value: '不存在的应用' } });
    expect(within(dialog).getByText('没有匹配的应用')).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('目录改分类：二级跟随一级，二级可单独改与恢复，最后恢复一级', async () => {
    const demo = createDemoApi();
    const setManualCategory = vi.fn((scope: 'dir' | 'app', key: string, category: string): Promise<void> =>
      demo.setManualCategory(scope, key, category),
    );
    const api: SpacelumeApi = { ...demo, setManualCategory };
    const { showToast, onChanged } = renderDialog(api);
    const dialog = await openDialog();

    fireEvent.change(within(dialog).getByRole('combobox', { name: '目录分类 G:\\data' }), {
      target: { value: '项目' },
    });
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    expect(setManualCategory).toHaveBeenCalledWith('dir', 'G:\\data', '项目');
    expect(showToast).toHaveBeenCalledWith('已归入「项目」');
    await waitFor(() =>
      expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 G:\\data' }).value).toBe('项目'),
    );
    expect(rowOf(dialog, 'G:\\data').textContent).toContain('已手动改为「项目」');
    expect(within(dialog).getByText('已手动改分类 1 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '恢复目录 G:\\data' })).toBeTruthy();

    // 二级目录未单独设置：显示跟随一级目录手动分类。
    fireEvent.click(within(dialog).getByRole('button', { name: '展开二级目录 G:\\data' }));
    const steamSub = within(dialog).getByRole<HTMLSelectElement>('combobox', {
      name: '目录分类 G:\\data\\sub',
    });
    expect(steamSub.value).toBe('');
    expect(rowOf(dialog, 'G:\\data\\sub').textContent).toContain('跟随一级目录手动分类「项目」');

    // 二级目录单独改标为文档：不改变一级规则。
    fireEvent.change(steamSub, { target: { value: '文档' } });
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(2));
    expect(setManualCategory).toHaveBeenLastCalledWith('dir', 'G:\\data\\sub', '文档');
    await waitFor(() =>
      expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 G:\\data\\sub' }).value).toBe(
        '文档',
      ),
    );
    expect(rowOf(dialog, 'G:\\data\\sub').textContent).toContain('已手动改为「文档」');
    expect(rowOf(dialog, 'G:\\data\\raw').textContent).toContain('跟随一级目录手动分类「项目」');
    expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 G:\\data' }).value).toBe('项目');
    expect(within(dialog).getByText('已手动改分类 2 项')).toBeTruthy();

    // 恢复二级目录：回到跟随一级目录。
    fireEvent.click(within(dialog).getByRole('button', { name: '恢复目录 G:\\data\\sub' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(3));
    expect(setManualCategory).toHaveBeenLastCalledWith('dir', 'G:\\data\\sub', '');
    expect(showToast).toHaveBeenLastCalledWith('已恢复自动分类');
    await waitFor(() =>
      expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 G:\\data\\sub' }).value).toBe(
        '',
      ),
    );
    expect(rowOf(dialog, 'G:\\data\\sub').textContent).toContain('跟随一级目录手动分类「项目」');
    expect(within(dialog).queryByRole('button', { name: '恢复目录 G:\\data\\sub' })).toBeNull();
    expect(within(dialog).getByText('已手动改分类 1 项')).toBeTruthy();

    // 恢复一级目录：两行都回到自动分类。
    fireEvent.click(within(dialog).getByRole('button', { name: '恢复目录 G:\\data' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(4));
    expect(setManualCategory).toHaveBeenLastCalledWith('dir', 'G:\\data', '');
    await waitFor(() =>
      expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 G:\\data' }).value).toBe(''),
    );
    expect(rowOf(dialog, 'G:\\data').textContent).not.toContain('已手动改为');
    expect(rowOf(dialog, 'G:\\data\\sub').textContent).not.toContain('跟随一级目录');
    expect(within(dialog).getByText('已手动改分类 0 项')).toBeTruthy();
    expect(within(dialog).queryByRole('button', { name: '恢复目录 G:\\data' })).toBeNull();
  });

  it('应用改分类与恢复：调用 setManualCategory(app, id, 分类)', async () => {
    const demo = createDemoApi();
    const setManualCategory = vi.fn((scope: 'dir' | 'app', key: string, category: string): Promise<void> =>
      demo.setManualCategory(scope, key, category),
    );
    const api: SpacelumeApi = { ...demo, setManualCategory };
    const { showToast, onChanged } = renderDialog(api);
    const dialog = await openDialog();
    fireEvent.click(within(dialog).getByRole('button', { name: '应用（3）' }));

    const csSelect = within(dialog).getByRole<HTMLSelectElement>('combobox', {
      name: '应用分类 Counter-Strike 2',
    });
    expect(csSelect.value).toBe('');
    expect(optionsOf(csSelect)).toEqual([
      '自动分类（游戏）',
      '照片',
      '视频',
      '音乐',
      '游戏',
      '项目',
      '文档',
      '应用',
      'Windows 系统',
      'AI 模型',
      '数据文件',
      '备份与归档',
      '下载',
    ]);
    fireEvent.change(csSelect, { target: { value: '项目' } });
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    expect(setManualCategory).toHaveBeenCalledWith('app', 'steam:730', '项目');
    expect(showToast).toHaveBeenCalledWith('已归入「项目」');
    await waitFor(() =>
      expect(
        within(dialog).getByRole<HTMLSelectElement>('combobox', {
          name: '应用分类 Counter-Strike 2',
        }).value,
      ).toBe('项目'),
    );
    expect(rowOf(dialog, 'Counter-Strike 2').textContent).toContain('已手动改为「项目」');
    expect(within(dialog).getByText('已手动改分类 1 项')).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '恢复应用 Counter-Strike 2' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(2));
    expect(setManualCategory).toHaveBeenLastCalledWith('app', 'steam:730', '');
    expect(showToast).toHaveBeenLastCalledWith('已恢复自动分类');
    await waitFor(() =>
      expect(
        within(dialog).getByRole<HTMLSelectElement>('combobox', {
          name: '应用分类 Counter-Strike 2',
        }).value,
      ).toBe(''),
    );
    expect(within(dialog).getByText('已手动改分类 0 项')).toBeTruthy();

    // 另一应用改到新增分类 AI 模型。
    fireEvent.change(within(dialog).getByRole('combobox', { name: '应用分类 演示剪辑' }), {
      target: { value: 'AI 模型' },
    });
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(3));
    expect(setManualCategory).toHaveBeenLastCalledWith('app', 'app:demo-editor', 'AI 模型');
    expect(showToast).toHaveBeenLastCalledWith('已归入「AI 模型」');
  });

  it('写入失败：错误留在对话框内，不提示成功也不通知刷新，之后可重试', async () => {
    const demo = createDemoApi();
    let fail = true;
    const setManualCategory = vi.fn(async (scope: 'dir' | 'app', key: string, category: string): Promise<void> => {
      if (fail) throw new Error('写入失败，请重试');
      await demo.setManualCategory(scope, key, category);
    });
    const api: SpacelumeApi = { ...demo, setManualCategory };
    const { showToast, onChanged } = renderDialog(api);
    const dialog = await openDialog();

    fireEvent.change(within(dialog).getByRole('combobox', { name: '目录分类 G:\\data' }), {
      target: { value: '项目' },
    });
    const alert = await within(dialog).findByRole('alert');
    expect(alert.textContent).toContain('写入失败，请重试');
    expect(showToast).not.toHaveBeenCalled();
    expect(onChanged).not.toHaveBeenCalled();
    const select = within(dialog).getByRole<HTMLSelectElement>('combobox', {
      name: '目录分类 G:\\data',
    });
    await waitFor(() => expect(select.disabled).toBe(false));
    expect(select.value).toBe('');
    expect(within(dialog).queryByRole('button', { name: '恢复目录 G:\\data' })).toBeNull();
    expect(rowOf(dialog, 'G:\\data').textContent).not.toContain('已手动改为');

    fail = false;
    fireEvent.change(select, { target: { value: '文档' } });
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    expect(showToast).toHaveBeenCalledWith('已归入「文档」');
    await waitFor(() =>
      expect(within(dialog).getByRole<HTMLSelectElement>('combobox', { name: '目录分类 G:\\data' }).value).toBe('文档'),
    );
    expect(within(dialog).queryByRole('alert')).toBeNull();
  });

  it('读取失败：显示中文错误与重试按钮，重试成功后展示列表', async () => {
    const demo = createDemoApi();
    let calls = 0;
    const listManualCategoryTargets = vi.fn(async (): Promise<ManualCategoryTargets> => {
      calls += 1;
      if (calls === 1) throw new Error('索引暂不可用');
      return demo.listManualCategoryTargets();
    });
    const api: SpacelumeApi = { ...demo, listManualCategoryTargets };
    const { showToast, onChanged } = renderDialog(api);
    const dialog = await screen.findByRole('dialog', { name: '手动改分类' });

    const alert = await within(dialog).findByRole('alert');
    expect(alert.textContent).toContain('读取可改分类列表失败：索引暂不可用');
    expect(within(dialog).queryByText('G:\\data')).toBeNull();
    expect(within(dialog).getByRole('button', { name: '关闭' })).toBeTruthy();
    expect(listManualCategoryTargets).toHaveBeenCalledTimes(1);

    fireEvent.click(within(dialog).getByRole('button', { name: '重试' }));
    await within(dialog).findByText('G:\\data');
    expect(listManualCategoryTargets).toHaveBeenCalledTimes(2);
    expect(within(dialog).queryByRole('alert')).toBeNull();
    expect(within(dialog).getByText('F:\\Games')).toBeTruthy();
    expect(showToast).not.toHaveBeenCalled();
    expect(onChanged).not.toHaveBeenCalled();
  });

  it('深层目录按需展开到第 5 级：懒加载、缓存、规则保存与恢复、跟随最近祖先', async () => {
    const demo = createDemoApi();
    const listManualCategoryChildren = vi.fn((path: string) => demoChildren(demo, path));
    const setManualCategory = vi.fn((scope: 'dir' | 'app', key: string, category: string): Promise<void> =>
      demo.setManualCategory(scope, key, category),
    );
    const api: SpacelumeApi = { ...demo, listManualCategoryChildren, setManualCategory };
    const { showToast, onChanged } = renderDialog(api);
    const dialog = await openDialog();

    fireEvent.click(within(dialog).getByRole('button', { name: '展开二级目录 F:\\Games' }));
    expect(within(dialog).getByText('F:\\Games\\Steam')).toBeTruthy();
    expect(within(dialog).getByText('F:\\Games\\Other')).toBeTruthy();
    // 三级目录初始不加载，未加载前展开按钮先按需显示。
    expect(within(dialog).queryByText('F:\\Games\\Steam\\steamapps')).toBeNull();
    expect(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Other' })).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Steam' }));
    await within(dialog).findByText('F:\\Games\\Steam\\steamapps');
    expect(within(dialog).getByText('F:\\Games\\Steam\\downloading')).toBeTruthy();
    expect(listManualCategoryChildren).toHaveBeenCalledWith('F:\\Games\\Steam');
    expect(listManualCategoryChildren).toHaveBeenCalledTimes(1);
    expect(within(dialog).queryByText('F:\\Games\\Steam\\steamapps\\common')).toBeNull();

    // 收起再展开走缓存，不重复请求。
    fireEvent.click(within(dialog).getByRole('button', { name: '收起三级目录 F:\\Games\\Steam' }));
    expect(within(dialog).queryByText('F:\\Games\\Steam\\steamapps')).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Steam' }));
    expect(within(dialog).getByText('F:\\Games\\Steam\\steamapps')).toBeTruthy();
    expect(listManualCategoryChildren).toHaveBeenCalledTimes(1);

    fireEvent.click(within(dialog).getByRole('button', { name: '展开四级目录 F:\\Games\\Steam\\steamapps' }));
    await within(dialog).findByText('F:\\Games\\Steam\\steamapps\\common');
    fireEvent.click(within(dialog).getByRole('button', { name: '展开五级目录 F:\\Games\\Steam\\steamapps\\common' }));
    await within(dialog).findByText('F:\\Games\\Steam\\steamapps\\common\\CS2');
    expect(within(dialog).getByText('F:\\Games\\Steam\\steamapps\\common\\ExtraDemo')).toBeTruthy();
    // 第 5 级目录不能再往下展开。
    const cs2Row = rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\CS2');
    expect(within(cs2Row).queryByRole('button')).toBeNull();
    expect(within(cs2Row).getByRole('combobox')).toBeTruthy();

    // 第 4 级目录设为「音乐」：第 5 级未单独设置的行显示跟随四级目录。
    fireEvent.change(within(dialog).getByRole('combobox', { name: '目录分类 F:\\Games\\Steam\\steamapps\\common' }), {
      target: { value: '音乐' },
    });
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
    expect(setManualCategory).toHaveBeenLastCalledWith('dir', 'F:\\Games\\Steam\\steamapps\\common', '音乐');
    await waitFor(() =>
      expect(
        within(dialog).getByRole<HTMLSelectElement>('combobox', {
          name: '目录分类 F:\\Games\\Steam\\steamapps\\common',
        }).value,
      ).toBe('音乐'),
    );
    expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\CS2').textContent).toContain(
      '跟随四级目录手动分类「音乐」',
    );
    expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\ExtraDemo').textContent).toContain(
      '跟随四级目录手动分类「音乐」',
    );
    expect(within(dialog).getByText('已手动改分类 1 项')).toBeTruthy();

    // 第 5 级目录单独设为「项目」：后代规则优先，另一游戏仍跟随第 4 级。
    fireEvent.change(
      within(dialog).getByRole('combobox', { name: '目录分类 F:\\Games\\Steam\\steamapps\\common\\CS2' }),
      { target: { value: '项目' } },
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(2));
    expect(setManualCategory).toHaveBeenLastCalledWith('dir', 'F:\\Games\\Steam\\steamapps\\common\\CS2', '项目');
    expect(showToast).toHaveBeenLastCalledWith('已归入「项目」');
    await waitFor(() =>
      expect(
        within(dialog).getByRole<HTMLSelectElement>('combobox', {
          name: '目录分类 F:\\Games\\Steam\\steamapps\\common\\CS2',
        }).value,
      ).toBe('项目'),
    );
    expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\CS2').textContent).toContain('已手动改为「项目」');
    expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\ExtraDemo').textContent).toContain(
      '跟随四级目录手动分类「音乐」',
    );
    expect(within(dialog).getByText('已手动改分类 2 项')).toBeTruthy();

    // 筛选只匹配已加载层级：保留祖先链，隐藏不匹配的兄弟行。
    fireEvent.change(within(dialog).getByRole('textbox', { name: '筛选目录' }), { target: { value: 'CS2' } });
    await waitFor(() => expect(within(dialog).queryByText('G:\\data')).toBeNull());
    expect(within(dialog).getByText('F:\\Games\\Steam\\steamapps\\common\\CS2')).toBeTruthy();
    expect(within(dialog).queryByText('F:\\Games\\Steam\\steamapps\\common\\ExtraDemo')).toBeNull();
    expect(within(dialog).queryByText('F:\\Games\\Steam\\downloading')).toBeNull();
    fireEvent.change(within(dialog).getByRole('textbox', { name: '筛选目录' }), { target: { value: '' } });
    expect(within(dialog).getByText('F:\\Games\\Steam\\downloading')).toBeTruthy();

    // 恢复第 5 级：回到跟随四级目录，再恢复第 4 级：全部回到自动。
    fireEvent.click(within(dialog).getByRole('button', { name: '恢复目录 F:\\Games\\Steam\\steamapps\\common\\CS2' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(3));
    expect(setManualCategory).toHaveBeenLastCalledWith('dir', 'F:\\Games\\Steam\\steamapps\\common\\CS2', '');
    await waitFor(() =>
      expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\CS2').textContent).toContain(
        '跟随四级目录手动分类「音乐」',
      ),
    );
    fireEvent.click(within(dialog).getByRole('button', { name: '恢复目录 F:\\Games\\Steam\\steamapps\\common' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(4));
    await waitFor(() =>
      expect(
        within(dialog).getByRole<HTMLSelectElement>('combobox', {
          name: '目录分类 F:\\Games\\Steam\\steamapps\\common',
        }).value,
      ).toBe(''),
    );
    expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\CS2').textContent).not.toContain('跟随');
    expect(rowOf(dialog, 'F:\\Games\\Steam\\steamapps\\common\\ExtraDemo').textContent).not.toContain('跟随');
    expect(within(dialog).getByText('已手动改分类 0 项')).toBeTruthy();
    // 保存刷新后仍保持展开的深层目录。
    expect(within(dialog).getByText('F:\\Games\\Steam\\steamapps\\common\\CS2')).toBeTruthy();

    // 展开后确认没有子目录：不保留无意义的展开按钮，并提示没有更深目录。
    fireEvent.click(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Other' }));
    await within(dialog).findByText('没有更深目录');
    expect(within(dialog).queryByRole('button', { name: '展开三级目录 F:\\Games\\Other' })).toBeNull();
    expect(within(dialog).queryByRole('button', { name: '收起三级目录 F:\\Games\\Other' })).toBeNull();
  });

  it('懒加载失败：在对话框内提示错误并收起该行，可重试', async () => {
    const demo = createDemoApi();
    let fail = true;
    const listManualCategoryChildren = vi.fn(async (path: string) => {
      if (fail) throw new Error('目录读取失败');
      return demoChildren(demo, path);
    });
    const api: SpacelumeApi = { ...demo, listManualCategoryChildren };
    renderDialog(api);
    const dialog = await openDialog();
    fireEvent.click(within(dialog).getByRole('button', { name: '展开二级目录 F:\\Games' }));
    fireEvent.click(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Steam' }));
    const alert = await within(dialog).findByRole('alert');
    expect(alert.textContent).toContain('目录读取失败');
    expect(within(dialog).queryByText('F:\\Games\\Steam\\steamapps')).toBeNull();
    expect(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Steam' })).toBeTruthy();

    fail = false;
    fireEvent.click(within(dialog).getByRole('button', { name: '展开三级目录 F:\\Games\\Steam' }));
    await within(dialog).findByText('F:\\Games\\Steam\\steamapps');
    expect(listManualCategoryChildren).toHaveBeenCalledTimes(2);
  });

  it('接口未提供懒加载时仍可展开初始二级目录，不显示更深展开按钮', async () => {
    const demo = createDemoApi();
    const api: SpacelumeApi = { ...demo, listManualCategoryChildren: undefined };
    renderDialog(api);
    const dialog = await openDialog();
    fireEvent.click(within(dialog).getByRole('button', { name: '展开二级目录 F:\\Games' }));
    expect(within(dialog).getByText('F:\\Games\\Steam')).toBeTruthy();
    expect(within(dialog).queryByRole('button', { name: '展开三级目录 F:\\Games\\Steam' })).toBeNull();
    expect(within(dialog).getByRole('combobox', { name: '目录分类 F:\\Games\\Steam' })).toBeTruthy();
  });
});

function optionsOf(select: HTMLSelectElement): (string | null)[] {
  return within(select)
    .getAllByRole<HTMLOptionElement>('option')
    .map((option) => option.textContent);
}
