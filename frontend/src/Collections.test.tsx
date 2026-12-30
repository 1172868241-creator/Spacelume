import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import {
  createDemoApi,
  type CollectionCandidate,
  type CollectionDetail,
  type CollectionMember,
  type CollectionSummary,
  type ReferenceReport,
  type SpacelumeApi,
} from './lib/data';
import { formatBytes } from './lib/format';
import { CollectionsView } from './views/Collections';

/* ------------------------------------------------------------------ 测试辅助 */

function member(
  overrides: Partial<CollectionMember> & Pick<CollectionMember, 'key' | 'path' | 'name'>,
): CollectionMember {
  return {
    volume: overrides.volume ?? 'E',
    key: overrides.key,
    path: overrides.path,
    name: overrides.name,
    folder: overrides.folder ?? false,
    kind: overrides.kind ?? '项目',
    bytes: overrides.bytes ?? 1024,
    state: overrides.state ?? 'present',
    state_label: overrides.state_label ?? '',
    ready: overrides.ready ?? true,
  };
}

const baseMembers: CollectionMember[] = [
  member({
    volume: 'E',
    key: 'k-csproj',
    path: 'E:\\Projects\\Aurora\\Aurora.csproj',
    name: 'Aurora.csproj',
    kind: '项目',
    bytes: 18874,
  }),
  member({
    volume: 'E',
    key: 'k-assets',
    path: 'E:\\Projects\\Aurora\\Assets',
    name: 'Assets',
    folder: true,
    kind: '文件夹',
    bytes: 0,
  }),
  member({
    volume: 'F',
    key: 'k-cover',
    path: 'F:\\Design\\Aurora\\cover.xmp',
    name: 'cover.xmp',
    kind: '照片',
    bytes: 2048,
    state: 'moved',
    state_label: '位置已更新',
    ready: true,
  }),
  member({
    volume: 'G',
    key: 'k-backup',
    path: 'G:\\Archive\\Aurora\\backup.zip',
    name: 'backup.zip',
    kind: '备份与归档',
    bytes: 0,
    state: 'offline',
    state_label: '磁盘离线',
    ready: false,
  }),
  member({
    volume: 'F',
    key: 'k-missing',
    path: 'F:\\Design\\Aurora\\missing.png',
    name: 'missing.png',
    kind: '照片',
    bytes: 0,
    state: 'missing',
    state_label: '未找到原件',
    ready: false,
  }),
];

const candidateAurora: CollectionCandidate = {
  volume: 'E',
  key: 'cand-aurora',
  path: 'E:\\Projects\\Aurora\\Aurora.csproj',
  name: 'Aurora.csproj',
  folder: false,
  kind: '项目',
  bytes: 18874,
};

const candidateCover: CollectionCandidate = {
  volume: 'F',
  key: 'cand-cover',
  path: 'F:\\Design\\Aurora\\cover.xmp',
  name: 'cover.xmp',
  folder: false,
  kind: '照片',
  bytes: 2048,
};

const candidateNebula: CollectionCandidate = {
  volume: 'E',
  key: 'cand-nebula',
  path: 'E:\\Projects\\Nebula\\Nebula.csproj',
  name: 'Nebula.csproj',
  folder: false,
  kind: '项目',
  bytes: 26890,
};

const candidateNotes: CollectionCandidate = {
  volume: 'G',
  key: 'cand-notes',
  path: 'G:\\Travel\\Notes',
  name: 'Notes',
  folder: true,
  kind: '文件夹',
  bytes: 0,
};

interface CollectionRecord {
  id: string;
  name: string;
  members: CollectionMember[];
}

/** 内存假后端：与真实 API 同形状，方法均为 vi.fn 便于断言调用与注入失败。 */
function makeBackend(initial: CollectionRecord[]) {
  const state: { collections: CollectionRecord[] } = {
    collections: initial.map((item) => ({
      id: item.id,
      name: item.name,
      members: item.members.map((entry) => ({ ...entry })),
    })),
  };
  let nextId = 1;

  const detailOf = (record: CollectionRecord): CollectionDetail => ({
    id: record.id,
    name: record.name,
    count: record.members.length,
    volumes: new Set(record.members.map((entry) => entry.volume)).size,
    members: record.members.map((entry) => ({ ...entry })),
  });
  const summaryOf = (record: CollectionRecord): CollectionSummary => {
    const detail = detailOf(record);
    return { id: detail.id, name: detail.name, count: detail.count, volumes: detail.volumes };
  };
  const find = (id: string): CollectionRecord => {
    const record = state.collections.find((item) => item.id === id);
    if (record === undefined) throw new Error('未找到该合集');
    return record;
  };

  const pool: CollectionCandidate[] = [candidateAurora, candidateNebula, candidateCover, candidateNotes];
  const api = {
    ...createDemoApi(),
    listCollections: vi.fn(async (): Promise<CollectionSummary[]> => state.collections.map(summaryOf)),
    getCollection: vi.fn(async (id: string): Promise<CollectionDetail> => detailOf(find(id))),
    createCollection: vi.fn(async (name: string): Promise<CollectionSummary> => {
      const record: CollectionRecord = { id: `col-${nextId}`, name, members: [] };
      nextId += 1;
      state.collections = [record, ...state.collections];
      return summaryOf(record);
    }),
    renameCollection: vi.fn(async (id: string, name: string): Promise<CollectionSummary> => {
      const record = find(id);
      record.name = name;
      return summaryOf(record);
    }),
    dissolveCollection: vi.fn(async (id: string): Promise<void> => {
      find(id);
      state.collections = state.collections.filter((item) => item.id !== id);
    }),
    addCollectionMembers: vi.fn(async (id: string, items: CollectionCandidate[]): Promise<number> => {
      const record = find(id);
      let added = 0;
      for (const item of items) {
        if (record.members.some((entry) => entry.volume === item.volume && entry.key === item.key)) continue;
        record.members.push({ ...item, state: 'present', state_label: '', ready: true });
        added += 1;
      }
      return added;
    }),
    removeCollectionMember: vi.fn(async (id: string, volume: string, key: string): Promise<boolean> => {
      const record = find(id);
      const before = record.members.length;
      record.members = record.members.filter((entry) => !(entry.volume === volume && entry.key === key));
      return record.members.length < before;
    }),
    searchCollectionCandidates: vi.fn(async (query: string): Promise<CollectionCandidate[]> => {
      const normalized = query.trim().toLowerCase();
      if (normalized.length === 0) throw new Error('搜索关键词不能为空');
      return pool
        .filter((item) => item.name.toLowerCase().includes(normalized) || item.path.toLowerCase().includes(normalized))
        .map((item) => ({ ...item }));
    }),
    getFileReferences: vi.fn(async (_path: string): Promise<ReferenceReport | null> => null),
  };
  return { api, state };
}

function renderCollections(
  api: SpacelumeApi,
  options: { onOpenLocation?: (path: string) => void; showToast?: (text: string) => void } = {},
) {
  const onOpenLocation = options.onOpenLocation ?? vi.fn<(path: string) => void>();
  const showToast = options.showToast ?? vi.fn<(text: string) => void>();
  const view = render(<CollectionsView api={api} onOpenLocation={onOpenLocation} showToast={showToast} />);
  return { view, onOpenLocation, showToast };
}

function firstButton(name: string): HTMLElement {
  const button = screen.getAllByRole('button', { name })[0];
  if (button === undefined) throw new Error(`缺少按钮：${name}`);
  return button;
}

function memberRowByText(text: string): HTMLElement {
  const rows = Array.from(document.querySelectorAll('.member-row'));
  const row = rows.find((item) => item.textContent?.includes(text));
  if (!(row instanceof HTMLElement)) throw new Error(`缺少成员行：${text}`);
  return row;
}

function inputValue(element: HTMLElement): string {
  if (!(element instanceof HTMLInputElement)) throw new Error('不是输入框');
  return element.value;
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve(value: T): void;
  reject(reason: unknown): void;
}

function deferred<T>(): Deferred<T> {
  const control: { resolve: ((value: T) => void) | null; reject: ((reason: unknown) => void) | null } = {
    resolve: null,
    reject: null,
  };
  const promise = new Promise<T>((resolve, reject) => {
    control.resolve = resolve;
    control.reject = reject;
  });
  return {
    promise,
    resolve(value: T): void {
      if (control.resolve !== null) control.resolve(value);
    },
    reject(reason: unknown): void {
      if (control.reject !== null) control.reject(reason);
    },
  };
}

const sampleReport: ReferenceReport = {
  format: 'CSPROJ',
  note: '部分属性无法解析',
  incomplete: true,
  truncated: true,
  tools: ['Visual Studio', 'MSBuild'],
  references: [
    {
      path: 'E:\\Projects\\Aurora\\Shared\\Shared.csproj',
      document: '',
      instance: '',
      reference_type: '项目依赖',
      field: 'MSBuild · ProjectReference',
      absolute: true,
    },
    {
      path: '',
      document: 'Aurora.Core',
      instance: 'Core',
      reference_type: '工程引用',
      field: 'MSBuild · ProjectReference',
      absolute: false,
    },
    {
      path: 'relative\\notes.txt',
      document: '',
      instance: '',
      reference_type: '共同素材',
      field: 'XMP · Ingredients',
      absolute: false,
    },
    {
      path: '',
      document: '',
      instance: '',
      reference_type: '贴图',
      field: 'XMP · Ingredients',
      absolute: false,
    },
  ],
};

beforeEach(() => {
  window.localStorage.clear();
  document.documentElement.dataset.theme = 'dark';
  document.documentElement.style.removeProperty('--wall');
  document.documentElement.style.removeProperty('--wall-pos');
});

/* ------------------------------------------------------------------ 侧栏与 App 接线 */

describe('合集：侧栏入口与 App 接线', () => {
  it('侧栏第 7 项「合集」带线框图标，可进入合集页；空合集时显示「还没有合集」与「新建合集」按钮', async () => {
    const demo = createDemoApi();
    const listCollections = vi.fn(async (): Promise<CollectionSummary[]> => []);
    const api: SpacelumeApi = { ...demo, listCollections };
    render(<App api={api} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });

    const nav = screen.getByRole('button', { name: '合集' });
    expect(nav.getAttribute('title')).toBe('合集');
    expect(nav.querySelector('svg')).not.toBeNull();
    const navItems = Array.from(document.querySelectorAll('.nav .nav-item'));
    expect(navItems).toHaveLength(7);
    expect(navItems.map((item) => item.textContent)).toEqual([
      '总览',
      '变化',
      '应用与游戏12',
      '分类',
      '磁盘5',
      '清理名单',
      '合集',
    ]);
    expect(navItems.some((item) => item.textContent === '合集')).toBe(true);

    fireEvent.click(nav);
    expect(await screen.findByRole('heading', { level: 1, name: '合集' })).toBeTruthy();
    expect(
      screen.getByText('把分散在不同磁盘的文件和目录收进同一个清单——只记录位置，不复制、不移动原文件'),
    ).toBeTruthy();
    expect(screen.getByRole('button', { name: '合集' }).getAttribute('aria-current')).toBe('page');
    expect(await screen.findByText('还没有合集')).toBeTruthy();
    expect(screen.getAllByRole('button', { name: '新建合集' }).length).toBeGreaterThanOrEqual(1);
    expect(listCollections).toHaveBeenCalledTimes(1);
    expect(screen.getByText('还没有合集，新建一个合集开始整理分散在磁盘上的文件。')).toBeTruthy();
  });

  it('在合集页使用全局搜索：输入非空自动跳到「应用与游戏」，清空不跳转', async () => {
    const demo = createDemoApi();
    const api: SpacelumeApi = { ...demo, listCollections: vi.fn(async () => []) };
    render(<App api={api} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });

    const search = screen.getByRole('textbox', { name: '搜索应用或游戏' });
    fireEvent.change(search, { target: { value: '微信' } });
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '应用与游戏' }).getAttribute('aria-current')).toBe('page');
    expect(screen.getByRole('button', { name: '全部' }).getAttribute('aria-pressed')).toBe('true');

    fireEvent.change(search, { target: { value: '' } });
    expect(screen.getByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    fireEvent.change(search, { target: { value: '' } });
    expect(screen.getByRole('heading', { level: 1, name: '合集' })).toBeTruthy();
  });

  it('合集页「打开所在位置」经 App 调用 openInFileManager(member.path)', async () => {
    const demo = createDemoApi();
    const openInFileManager = vi.fn(async (_path: string): Promise<void> => {});
    const api: SpacelumeApi = { ...demo, openInFileManager };
    render(<App api={api} />);
    await screen.findByRole('heading', { level: 1, name: '总览' });
    fireEvent.click(screen.getByRole('button', { name: '合集' }));
    await screen.findByRole('heading', { level: 1, name: '合集' });
    await screen.findByText('Aurora.csproj');

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '打开所在位置' }));
    await waitFor(() => expect(openInFileManager).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Aurora.csproj'));
  });
});

/* ------------------------------------------------------------------ 列表、选中、成员 */

describe('合集列表、选中与成员详情', () => {
  it('自动选中第一个合集：摘要/名称/路径/状态/大小/待核对数；空合集显示「空合集」；按钮可用性正确', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      {
        id: 'c2',
        name: '旅行素材',
        members: [
          member({ volume: 'F', key: 'k-photo', path: 'F:\\Photos\\断桥.jpg', name: '断桥.jpg', bytes: 3_456_789 }),
        ],
      },
      { id: 'c3', name: '待整理', members: [] },
    ]);
    const { onOpenLocation } = renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');
    expect(backend.api.getCollection).toHaveBeenCalledWith('c1');

    const items = Array.from(document.querySelectorAll('.collection-item'));
    expect(items).toHaveLength(3);
    expect(items[0]?.getAttribute('aria-current')).toBe('true');
    expect(items[0]?.getAttribute('title')).toBe('项目素材');
    expect(items[0]?.textContent).toContain('项目素材');
    expect(items[0]?.textContent).toContain('5 项 · 3 块磁盘');
    expect(items[1]?.textContent).toContain('旅行素材');
    expect(items[1]?.textContent).toContain('1 项 · 1 块磁盘');
    expect(items[2]?.textContent).toContain('待整理');
    expect(items[2]?.textContent).toContain('空合集');

    expect(screen.getByRole('heading', { level: 2, name: '项目素材' })).toBeTruthy();
    expect(screen.getAllByText('5 项 · 3 块磁盘')).toHaveLength(2);
    expect(screen.getByText('2 项待核对')).toBeTruthy();
    expect(screen.getByRole('button', { name: '添加成员' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '重命名' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '解散' })).toBeTruthy();

    expect(document.querySelectorAll('.member-row')).toHaveLength(5);
    for (const name of ['Aurora.csproj', 'Assets', 'cover.xmp', 'backup.zip', 'missing.png']) {
      expect(screen.getByText(name)).toBeTruthy();
    }
    expect(screen.getByText('E:\\Projects\\Aurora\\Aurora.csproj')).toBeTruthy();
    expect(screen.getByText('位置已更新')).toBeTruthy();
    expect(screen.getByText('磁盘离线')).toBeTruthy();
    expect(screen.getByText('未找到原件')).toBeTruthy();
    expect(screen.getByText(formatBytes(18874))).toBeTruthy();
    expect(screen.getByText(formatBytes(2048))).toBeTruthy();
    // 非 ready / 0 字节不显示大小：唯一的大小文本为 Aurora.csproj 与 cover.xmp。
    expect(document.querySelectorAll('.member-size')).toHaveLength(2);

    const csprojRow = memberRowByText('Aurora.csproj');
    expect(within(csprojRow).getByRole('button', { name: '引用' }).hasAttribute('disabled')).toBe(false);
    expect(within(csprojRow).getByRole('button', { name: '打开所在位置' }).hasAttribute('disabled')).toBe(false);
    expect(within(csprojRow).getByRole('button', { name: '移出' }).hasAttribute('disabled')).toBe(false);

    const assetsRow = memberRowByText('Assets');
    expect(within(assetsRow).getByRole('button', { name: '引用' }).hasAttribute('disabled')).toBe(true);
    expect(within(assetsRow).getByRole('button', { name: '打开所在位置' }).hasAttribute('disabled')).toBe(false);
    expect(assetsRow.querySelector('.collection-member-icon')).not.toBeNull();
    expect(assetsRow.querySelector('.collection-member-icon svg')).not.toBeNull();

    const movedRow = memberRowByText('cover.xmp');
    expect(within(movedRow).getByText('位置已更新')).toBeTruthy();
    expect(within(movedRow).getByRole('button', { name: '引用' }).hasAttribute('disabled')).toBe(false);
    expect(within(movedRow).getByRole('button', { name: '打开所在位置' }).hasAttribute('disabled')).toBe(false);

    const backupRow = memberRowByText('backup.zip');
    expect(within(backupRow).getByRole('button', { name: '引用' }).hasAttribute('disabled')).toBe(true);
    expect(within(backupRow).getByRole('button', { name: '打开所在位置' }).hasAttribute('disabled')).toBe(true);
    expect(within(backupRow).getByRole('button', { name: '移出' }).hasAttribute('disabled')).toBe(false);
    expect(backupRow.querySelector('.collection-member-icon')).not.toBeNull();

    // 非 ready 成员点击禁用的打开按钮不会触发外部打开。
    fireEvent.click(within(backupRow).getByRole('button', { name: '打开所在位置' }));
    expect(onOpenLocation).not.toHaveBeenCalled();
  });

  it('点击列表项切换当前合集并加载详情（清空成员筛选）；成员筛选按名称或路径本地过滤；空成员提示', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      {
        id: 'c2',
        name: '旅行素材',
        members: [member({ volume: 'F', key: 'k-photo', path: 'F:\\Photos\\断桥.jpg', name: '断桥.jpg', bytes: 300 })],
      },
      { id: 'c3', name: '待整理', members: [] },
    ]);
    renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');

    fireEvent.click(screen.getByRole('button', { name: /旅行素材/ }));
    await waitFor(() => expect(backend.api.getCollection).toHaveBeenLastCalledWith('c2'));
    await screen.findByText('断桥.jpg');
    expect(document.querySelectorAll('.member-row')).toHaveLength(1);
    expect(screen.getAllByText('1 项 · 1 块磁盘')).toHaveLength(2);
    expect(screen.queryByText('Aurora.csproj')).toBeNull();
    expect(document.querySelector('.collection-item.active')?.textContent).toContain('旅行素材');

    fireEvent.click(screen.getByRole('button', { name: /项目素材/ }));
    await screen.findByText('Aurora.csproj');
    const filter = screen.getByRole('textbox', { name: '搜索成员名称或路径' });

    fireEvent.change(filter, { target: { value: 'cover' } });
    expect(document.querySelectorAll('.member-row')).toHaveLength(1);
    expect(memberRowByText('cover.xmp')).toBeTruthy();

    // 路径片段过滤：Design 命中 cover.xmp 与 missing.png。
    fireEvent.change(filter, { target: { value: 'Design' } });
    expect(document.querySelectorAll('.member-row')).toHaveLength(2);
    expect(memberRowByText('cover.xmp')).toBeTruthy();
    expect(memberRowByText('missing.png')).toBeTruthy();

    fireEvent.change(filter, { target: { value: '没有这个成员' } });
    expect(screen.getByText('没有匹配的成员')).toBeTruthy();
    expect(document.querySelectorAll('.member-row')).toHaveLength(0);

    fireEvent.change(filter, { target: { value: '' } });
    expect(document.querySelectorAll('.member-row')).toHaveLength(5);

    // 带筛选时切换合集：成员筛选清空；空成员合集显示「还没有成员」与引导。
    fireEvent.change(filter, { target: { value: 'cover' } });
    fireEvent.click(screen.getByRole('button', { name: /待整理/ }));
    expect(await screen.findByText('还没有成员')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 2, name: '待整理' })).toBeTruthy();
    expect(screen.getByText('0 项 · 0 块磁盘')).toBeTruthy();
    expect(screen.getByText(/点击「添加成员」从已索引的文件和目录里挑选/)).toBeTruthy();
    expect(inputValue(screen.getByRole('textbox', { name: '搜索成员名称或路径' }))).toBe('');
  });

  it('左卡搜索合集按名称本地过滤；无结果提示「没有匹配的合集」；不影响右卡当前详情', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      { id: 'c2', name: '旅行素材', members: [] },
      { id: 'c3', name: '待整理', members: [] },
    ]);
    renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');
    const search = screen.getByRole('textbox', { name: '搜索合集' });

    fireEvent.change(search, { target: { value: '旅行' } });
    expect(document.querySelectorAll('.collection-item')).toHaveLength(1);
    expect(document.querySelector('.collection-item')?.textContent).toContain('旅行素材');
    expect(screen.getByText('Aurora.csproj')).toBeTruthy();

    fireEvent.change(search, { target: { value: 'zzz' } });
    expect(screen.getByText('没有匹配的合集')).toBeTruthy();
    expect(document.querySelectorAll('.collection-item')).toHaveLength(0);

    fireEvent.change(search, { target: { value: '' } });
    expect(document.querySelectorAll('.collection-item')).toHaveLength(3);
  });

  it('列表加载失败显示中文错误与「重试」；重试成功后渲染列表与详情', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: [] }]);
    const listCollections = vi.fn<() => Promise<CollectionSummary[]>>();
    listCollections
      .mockRejectedValueOnce(new Error('无法读取合集列表'))
      .mockResolvedValueOnce([{ id: 'c1', name: '项目素材', count: 0, volumes: 0 }]);
    renderCollections({ ...backend.api, listCollections });

    expect(await screen.findByText('无法读取合集列表')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(await screen.findByRole('button', { name: /项目素材/ })).toBeTruthy();
    await screen.findByText('还没有成员');
    expect(listCollections).toHaveBeenCalledTimes(2);
  });

  it('详情加载失败显示中文错误与「重试」；左卡列表保持可用；重试成功后显示成员', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const detail: CollectionDetail = {
      id: 'c1',
      name: '项目素材',
      count: baseMembers.length,
      volumes: 3,
      members: baseMembers,
    };
    const getCollection = vi.fn<(id: string) => Promise<CollectionDetail>>();
    getCollection.mockRejectedValueOnce(new Error('无法读取合集详情')).mockResolvedValue(detail);
    renderCollections({ ...backend.api, getCollection });

    expect(await screen.findByText('无法读取合集详情')).toBeTruthy();
    expect(screen.getByRole('button', { name: /项目素材/ })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(await screen.findByText('Aurora.csproj')).toBeTruthy();
    expect(getCollection).toHaveBeenCalledTimes(2);
  });

  it('快速切换合集：先发后到的旧详情被丢弃，不覆盖当前合集', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      {
        id: 'c2',
        name: '旅行素材',
        members: [member({ volume: 'F', key: 'k-trip', path: 'F:\\Photos\\断桥.jpg', name: '断桥.jpg', bytes: 100 })],
      },
    ]);
    const d1 = deferred<CollectionDetail>();
    const d2 = deferred<CollectionDetail>();
    const getCollection = vi.fn(async (id: string): Promise<CollectionDetail> =>
      id === 'c1' ? d1.promise : d2.promise,
    );
    renderCollections({ ...backend.api, getCollection });
    await waitFor(() => expect(getCollection).toHaveBeenCalledWith('c1'));

    fireEvent.click(screen.getByRole('button', { name: /旅行素材/ }));
    await waitFor(() => expect(getCollection).toHaveBeenCalledWith('c2'));

    await act(async () => {
      d2.resolve({
        id: 'c2',
        name: '旅行素材',
        count: 1,
        volumes: 1,
        members: [member({ volume: 'F', key: 'k-trip', path: 'F:\\Photos\\断桥.jpg', name: '断桥.jpg', bytes: 100 })],
      });
    });
    expect(await screen.findByText('断桥.jpg')).toBeTruthy();

    await act(async () => {
      d1.resolve({ id: 'c1', name: '项目素材', count: baseMembers.length, volumes: 3, members: baseMembers });
    });
    expect(screen.queryByText('Aurora.csproj')).toBeNull();
    expect(screen.getByText('断桥.jpg')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 2, name: '旅行素材' })).toBeTruthy();
  });
});

/* ------------------------------------------------------------------ 新建 / 重命名 / 解散 */

describe('合集命名与解散对话框', () => {
  it('新建合集：空名不调用 API；输入名称回车提交，调用 createCollection 并选中新合集', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');

    fireEvent.click(firstButton('新建合集'));
    const dialog = screen.getByRole('dialog', { name: '新建合集' });
    expect(dialog.getAttribute('aria-modal')).toBe('true');
    expect(dialog.getAttribute('aria-labelledby')).not.toBeNull();
    const input = within(dialog).getByRole('textbox', { name: '合集名称' });
    expect(document.activeElement).toBe(input);
    expect(input.getAttribute('maxlength')).toBe('80');

    fireEvent.change(input, { target: { value: '   ' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '创建空合集' }));
    expect(backend.api.createCollection).not.toHaveBeenCalled();
    expect(within(dialog).getByRole('alert').textContent).toBe('请输入合集名称');
    expect(screen.getByRole('dialog', { name: '新建合集' })).toBeTruthy();

    fireEvent.change(input, { target: { value: '新合集' } });
    expect(within(dialog).queryByRole('alert')).toBeNull();
    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(backend.api.createCollection).toHaveBeenCalledWith('新合集'));
    expect(backend.api.createCollection).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByRole('heading', { level: 2, name: '新合集' })).toBeTruthy();
    expect(await screen.findByText('还没有成员')).toBeTruthy();
    expect(backend.api.getCollection).toHaveBeenLastCalledWith('col-1');
    expect(document.querySelector('.collection-item.active')?.textContent).toContain('新合集');
  });

  it('对话框 Esc / 遮罩空白 / 取消均可关闭且不提交；提交中禁用输入与按钮、Esc 不关闭、重复点击只提交一次', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const pending = deferred<CollectionSummary>();
    const createCollection = vi.fn(async (_name: string): Promise<CollectionSummary> => pending.promise);
    renderCollections({ ...backend.api, createCollection });
    await screen.findByText('Aurora.csproj');

    fireEvent.click(firstButton('新建合集'));
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(createCollection).not.toHaveBeenCalled();

    fireEvent.click(firstButton('新建合集'));
    const scrim = document.querySelector('.dialog-scrim');
    if (!(scrim instanceof HTMLElement)) throw new Error('缺少对话框遮罩');
    fireEvent.mouseDown(scrim);
    expect(screen.queryByRole('dialog')).toBeNull();

    fireEvent.click(firstButton('新建合集'));
    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(createCollection).not.toHaveBeenCalled();

    fireEvent.click(firstButton('新建合集'));
    const dialog = screen.getByRole('dialog', { name: '新建合集' });
    const input = within(dialog).getByRole('textbox', { name: '合集名称' });
    fireEvent.change(input, { target: { value: '慢合集' } });
    const submit = within(dialog).getByRole('button', { name: '创建空合集' });
    fireEvent.click(submit);
    fireEvent.click(submit);
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(createCollection).toHaveBeenCalledTimes(1);
    expect(createCollection).toHaveBeenCalledWith('慢合集');
    expect(submit.hasAttribute('disabled')).toBe(true);
    expect(input.hasAttribute('disabled')).toBe(true);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.getByRole('dialog', { name: '新建合集' })).toBeTruthy();

    await act(async () => {
      pending.resolve({ id: 'col-1', name: '慢合集', count: 0, volumes: 0 });
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('重命名：提交调用 renameCollection(id, name)，成功后关闭并刷新名称与成员；重名错误留在对话框', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      { id: 'c2', name: '旅行素材', members: [] },
    ]);
    renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');
    fireEvent.click(screen.getByRole('button', { name: '重命名' }));
    const dialog = screen.getByRole('dialog', { name: '重命名合集' });
    const input = within(dialog).getByRole('textbox', { name: '合集名称' });
    expect(inputValue(input)).toBe('项目素材');
    expect(document.activeElement).toBe(input);

    backend.api.renameCollection.mockRejectedValueOnce(new Error('已有同名合集'));
    fireEvent.change(input, { target: { value: '旅行素材' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '保存名称' }));
    expect((await within(dialog).findByRole('alert')).textContent).toBe('已有同名合集');
    expect(screen.getByRole('dialog', { name: '重命名合集' })).toBeTruthy();
    expect(backend.api.renameCollection).toHaveBeenCalledWith('c1', '旅行素材');
    expect(screen.getByRole('heading', { level: 2, name: '项目素材' })).toBeTruthy();
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: '保存名称' }).hasAttribute('disabled')).toBe(false),
    );

    fireEvent.change(input, { target: { value: '  核心项目  ' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '保存名称' }));
    await waitFor(() => expect(backend.api.renameCollection).toHaveBeenLastCalledWith('c1', '核心项目'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByRole('heading', { level: 2, name: '核心项目' })).toBeTruthy();
    expect(document.querySelector('.collection-item.active')?.textContent).toContain('核心项目');
    expect(screen.getByText('Aurora.csproj')).toBeTruthy();
    expect(backend.api.listCollections.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(backend.api.getCollection).toHaveBeenLastCalledWith('c1');
  });

  it('解散合集：确认后调用 dissolveCollection，选中相邻合集并刷新详情；最后一个解散后回到空态', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      {
        id: 'c2',
        name: '旅行素材',
        members: [member({ volume: 'F', key: 'k-trip', path: 'F:\\Photos\\断桥.jpg', name: '断桥.jpg', bytes: 100 })],
      },
    ]);
    renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');
    fireEvent.click(screen.getByRole('button', { name: '解散' }));
    const dialog = screen.getByRole('dialog', { name: '解散合集' });
    expect(dialog.textContent).toContain('原文件留在原位置');
    expect(dialog.textContent).toContain('不影响其他合集与磁盘统计');
    expect(dialog.textContent).toContain('项目素材');
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '解散合集' }));
    await waitFor(() => expect(backend.api.dissolveCollection).toHaveBeenCalledWith('c1'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByText('断桥.jpg')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 2, name: '旅行素材' })).toBeTruthy();
    expect(document.querySelector('.collection-item.active')?.textContent).toContain('旅行素材');
    expect(screen.queryByRole('button', { name: /项目素材/ })).toBeNull();
    expect(backend.api.getCollection).toHaveBeenLastCalledWith('c2');

    // 解散最后一个合集 → 空态，不再为已删除合集请求详情。
    fireEvent.click(screen.getByRole('button', { name: '解散' }));
    const secondDialog = screen.getByRole('dialog', { name: '解散合集' });
    fireEvent.click(within(secondDialog).getByRole('button', { name: '解散合集' }));
    await waitFor(() => expect(backend.api.dissolveCollection).toHaveBeenLastCalledWith('c2'));
    expect(await screen.findByText('还没有合集')).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 2, name: '旅行素材' })).toBeNull();
    expect(backend.api.getCollection).toHaveBeenCalledTimes(2);
    expect(screen.getByText('还没有合集，新建一个合集开始整理分散在磁盘上的文件。')).toBeTruthy();
  });
});

/* ------------------------------------------------------------------ 添加成员 */

describe('添加成员对话框', () => {
  it('防抖搜索、结果多选/取消、空选禁用；提交调用 addCollectionMembers(items)、toast 并刷新详情与列表', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: [] }]);
    const { showToast } = renderCollections(backend.api);
    await screen.findByText('还没有成员');

    fireEvent.click(screen.getByRole('button', { name: '添加成员' }));
    const dialog = screen.getByRole('dialog', { name: '添加到“项目素材”' });
    expect(dialog.getAttribute('aria-modal')).toBe('true');
    const search = within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' });
    expect(document.activeElement).toBe(search);
    expect(within(dialog).getByText('输入名称或路径搜索已索引的文件和目录')).toBeTruthy();
    expect(within(dialog).getByText('已选 0 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '加入合集 · 0' }).hasAttribute('disabled')).toBe(true);
    expect(backend.api.searchCollectionCandidates).not.toHaveBeenCalled();

    fireEvent.change(search, { target: { value: 'Aurora' } });
    expect(within(dialog).getByText('正在搜索…')).toBeTruthy();
    expect(backend.api.searchCollectionCandidates).not.toHaveBeenCalled();

    const auroraRow = await within(dialog).findByRole('button', { name: /Aurora\.csproj/ }, { timeout: 4000 });
    expect(backend.api.searchCollectionCandidates).toHaveBeenCalledWith('Aurora');
    expect(backend.api.searchCollectionCandidates).toHaveBeenCalledTimes(1);
    const coverRow = within(dialog).getByRole('button', { name: /cover\.xmp/ });

    // 选择 → 取消选择 → 再选：底部计数与按钮禁用态随选择变化。
    fireEvent.click(auroraRow);
    expect(auroraRow.getAttribute('aria-pressed')).toBe('true');
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '加入合集 · 1' }).hasAttribute('disabled')).toBe(false);
    fireEvent.click(auroraRow);
    expect(within(dialog).getByText('已选 0 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '加入合集 · 0' }).hasAttribute('disabled')).toBe(true);

    fireEvent.click(auroraRow);
    fireEvent.click(coverRow);
    expect(auroraRow.getAttribute('aria-pressed')).toBe('true');
    expect(coverRow.getAttribute('aria-pressed')).toBe('true');
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    const submitTwo = within(dialog).getByRole('button', { name: '加入合集 · 2' });
    expect(submitTwo.hasAttribute('disabled')).toBe(false);
    fireEvent.click(submitTwo);

    await waitFor(() =>
      expect(backend.api.addCollectionMembers).toHaveBeenCalledWith('c1', [candidateAurora, candidateCover]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(showToast).toHaveBeenCalledWith('已添加 2 项，原文件留在原位置');
    await waitFor(() => expect(document.querySelectorAll('.member-row')).toHaveLength(2));
    expect(screen.getByText('Aurora.csproj')).toBeTruthy();
    expect(screen.getByText('cover.xmp')).toBeTruthy();
    expect(screen.getAllByText('2 项 · 2 块磁盘')).toHaveLength(2);
    expect(backend.api.listCollections.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(backend.api.getCollection.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it('重复新增返回 0 时 toast「所选内容都已在这个合集中」并刷新', async () => {
    const backend = makeBackend([
      {
        id: 'c1',
        name: '项目素材',
        members: [
          member({
            volume: candidateAurora.volume,
            key: candidateAurora.key,
            path: candidateAurora.path,
            name: candidateAurora.name,
            bytes: candidateAurora.bytes,
          }),
          member({
            volume: candidateCover.volume,
            key: candidateCover.key,
            path: candidateCover.path,
            name: candidateCover.name,
            bytes: candidateCover.bytes,
          }),
        ],
      },
    ]);
    const { showToast } = renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');
    fireEvent.click(screen.getByRole('button', { name: '添加成员' }));
    const dialog = screen.getByRole('dialog', { name: '添加到“项目素材”' });
    const search = within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' });
    fireEvent.change(search, { target: { value: 'Aurora' } });
    const auroraRow = await within(dialog).findByRole('button', { name: /Aurora\.csproj/ }, { timeout: 4000 });
    fireEvent.click(auroraRow);
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();

    // 换一次搜索：结果列表不再包含 Aurora.csproj，但跨搜索已选保留。
    fireEvent.change(search, { target: { value: 'cover.xmp' } });
    expect(within(dialog).getByText('正在搜索…')).toBeTruthy();
    const coverRow = await within(dialog).findByRole('button', { name: /cover\.xmp/ }, { timeout: 4000 });
    expect(within(dialog).queryByRole('button', { name: /Aurora\.csproj/ })).toBeNull();
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    fireEvent.click(coverRow);
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集 · 2' }));

    await waitFor(() => expect(showToast).toHaveBeenCalledWith('所选内容都已在这个合集中'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(backend.api.addCollectionMembers).toHaveBeenCalledTimes(1);
    expect(backend.api.getCollection.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it('全选/取消全选只作用于当前搜索结果：保留跨搜索已选、可逐行取消、提交选中的全部项', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: [] }]);
    renderCollections(backend.api);
    await screen.findByText('还没有成员');
    fireEvent.click(screen.getByRole('button', { name: '添加成员' }));
    const dialog = screen.getByRole('dialog', { name: '添加到“项目素材”' });
    const search = within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' });

    fireEvent.change(search, { target: { value: 'Aurora' } });
    const auroraRow = await within(dialog).findByRole('button', { name: /Aurora\.csproj/ }, { timeout: 4000 });
    const coverRow = within(dialog).getByRole('button', { name: /cover\.xmp/ });
    expect(within(dialog).getByText('共 2 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '全选' })).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '全选' }));
    expect(auroraRow.getAttribute('aria-pressed')).toBe('true');
    expect(coverRow.getAttribute('aria-pressed')).toBe('true');
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '取消全选' })).toBeTruthy();

    // 换查询到 Nebula：当前结果只有 1 项（未选），全选后保留前一次查询的 2 项。
    fireEvent.change(search, { target: { value: 'Nebula' } });
    const nebulaRow = await within(dialog).findByRole('button', { name: /Nebula\.csproj/ }, { timeout: 4000 });
    expect(within(dialog).getByText('共 1 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '全选' })).toBeTruthy();
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole('button', { name: '全选' }));
    expect(nebulaRow.getAttribute('aria-pressed')).toBe('true');
    expect(within(dialog).getByText('已选 3 项')).toBeTruthy();

    // 取消全选只移除当前结果（Nebula），此前已选的 Aurora/cover 保留。
    fireEvent.click(within(dialog).getByRole('button', { name: '取消全选' }));
    expect(nebulaRow.getAttribute('aria-pressed')).toBe('false');
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '全选' })).toBeTruthy();

    // 回到 Aurora 查询：两项均已选，按钮显示取消全选；取消其中一项后按钮回到全选。
    fireEvent.change(search, { target: { value: 'Aurora' } });
    const auroraAgain = await within(dialog).findByRole('button', { name: /Aurora\.csproj/ }, { timeout: 4000 });
    const coverAgain = within(dialog).getByRole('button', { name: /cover\.xmp/ });
    expect(within(dialog).getByRole('button', { name: '取消全选' })).toBeTruthy();
    expect(auroraAgain.getAttribute('aria-pressed')).toBe('true');
    expect(coverAgain.getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(coverAgain);
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '全选' })).toBeTruthy();
    expect(within(dialog).queryByRole('button', { name: '取消全选' })).toBeNull();

    fireEvent.click(within(dialog).getByRole('button', { name: '全选' }));
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集 · 2' }));
    await waitFor(() =>
      expect(backend.api.addCollectionMembers).toHaveBeenCalledWith('c1', [candidateAurora, candidateCover]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('搜索防抖只发最新查询；旧查询后返回不覆盖新结果；搜索失败/清空不清空已选', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: [] }]);
    const first = deferred<CollectionCandidate[]>();
    const second = deferred<CollectionCandidate[]>();
    const searchCollectionCandidates = vi.fn(async (query: string): Promise<CollectionCandidate[]> => {
      if (query === 'first') return first.promise;
      if (query === 'second') return second.promise;
      throw new Error('搜索服务不可用');
    });
    renderCollections({ ...backend.api, searchCollectionCandidates });
    await screen.findByText('还没有成员');
    fireEvent.click(screen.getByRole('button', { name: '添加成员' }));
    const dialog = screen.getByRole('dialog', { name: '添加到“项目素材”' });
    const search = within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' });

    fireEvent.change(search, { target: { value: 'first' } });
    await waitFor(() => expect(searchCollectionCandidates).toHaveBeenCalledWith('first'), { timeout: 4000 });
    fireEvent.change(search, { target: { value: 'second' } });
    await waitFor(() => expect(searchCollectionCandidates).toHaveBeenCalledWith('second'), { timeout: 4000 });
    expect(searchCollectionCandidates).toHaveBeenCalledTimes(2);

    await act(async () => {
      second.resolve([candidateAurora]);
    });
    expect(await within(dialog).findByRole('button', { name: /Aurora\.csproj/ })).toBeTruthy();

    await act(async () => {
      first.resolve([candidateNebula]);
    });
    expect(within(dialog).queryByRole('button', { name: /Nebula\.csproj/ })).toBeNull();
    expect(within(dialog).getByRole('button', { name: /Aurora\.csproj/ })).toBeTruthy();

    // 选择一项后改查询为报错：错误中文显示、已选保留。
    fireEvent.click(within(dialog).getByRole('button', { name: /Aurora\.csproj/ }));
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    fireEvent.change(search, { target: { value: 'broken' } });
    expect(within(dialog).getByText('正在搜索…')).toBeTruthy();
    expect(await within(dialog).findByText('搜索服务不可用', {}, { timeout: 4000 })).toBeTruthy();
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '加入合集 · 1' }).hasAttribute('disabled')).toBe(false);

    // 清空查询：回到初始提示，已选仍保留。
    fireEvent.change(search, { target: { value: '' } });
    expect(within(dialog).getByText('输入名称或路径搜索已索引的文件和目录')).toBeTruthy();
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '加入合集 · 1' }).hasAttribute('disabled')).toBe(false);
  });

  it('搜索无结果显示「没有匹配的文件或目录」；提交失败错误留在对话框且已选保留，可再次提交成功', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: [] }]);
    backend.api.addCollectionMembers.mockRejectedValueOnce(new Error('索引已刷新，请重试'));
    renderCollections(backend.api);
    await screen.findByText('还没有成员');
    fireEvent.click(screen.getByRole('button', { name: '添加成员' }));
    const dialog = screen.getByRole('dialog', { name: '添加到“项目素材”' });
    const search = within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' });

    fireEvent.change(search, { target: { value: 'zzzz' } });
    expect(await within(dialog).findByText('没有匹配的文件或目录', {}, { timeout: 4000 })).toBeTruthy();

    fireEvent.change(search, { target: { value: 'Aurora' } });
    const auroraRow = await within(dialog).findByRole('button', { name: /Aurora\.csproj/ }, { timeout: 4000 });
    fireEvent.click(auroraRow);
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集 · 1' }));
    expect((await within(dialog).findByRole('alert')).textContent).toBe('索引已刷新，请重试');
    expect(screen.getByRole('dialog', { name: '添加到“项目素材”' })).toBeTruthy();
    expect(within(dialog).getByText('已选 1 项')).toBeTruthy();
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: '加入合集 · 1' }).hasAttribute('disabled')).toBe(false),
    );

    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集 · 1' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(backend.api.addCollectionMembers).toHaveBeenCalledTimes(2);
    expect(await screen.findByText('Aurora.csproj')).toBeTruthy();
    expect(backend.api.addCollectionMembers).toHaveBeenLastCalledWith('c1', [candidateAurora]);
  });
});

/* ------------------------------------------------------------------ 移出成员 */

describe('移出合集成员', () => {
  it('确认对话框说明保留原文件；确认后调用 removeCollectionMember(id, volume, key) 并刷新详情与列表', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const { showToast } = renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '移出' }));
    const dialog = screen.getByRole('dialog', { name: '移出成员' });
    expect(dialog.textContent).toContain('Aurora.csproj');
    expect(dialog.textContent).toContain('原文件留在原位置');
    expect(dialog.textContent).toContain('不影响其他合集与磁盘统计');
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '移出' }));
    await waitFor(() => expect(backend.api.removeCollectionMember).toHaveBeenCalledWith('c1', 'E', 'k-csproj'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(screen.queryByText('Aurora.csproj')).toBeNull());
    expect(showToast).toHaveBeenCalledWith('已移出合集成员');
    expect(document.querySelectorAll('.member-row')).toHaveLength(4);
    expect(screen.getAllByText('4 项 · 3 块磁盘')).toHaveLength(2);
    expect(backend.api.listCollections.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(backend.api.getCollection.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it('移出失败：对话框内中文错误红字并 toast，成员保持原样不刷新', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    backend.api.removeCollectionMember.mockRejectedValueOnce(new Error('无法移出成员'));
    const { showToast } = renderCollections(backend.api);
    await screen.findByText('Aurora.csproj');
    const before = backend.api.getCollection.mock.calls.length;

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '移出' }));
    const dialog = screen.getByRole('dialog', { name: '移出成员' });
    fireEvent.click(within(dialog).getByRole('button', { name: '移出' }));
    expect((await within(dialog).findByRole('alert')).textContent).toBe('无法移出成员');
    expect(showToast).toHaveBeenCalledWith('移出失败：无法移出成员');
    expect(screen.getByRole('dialog', { name: '移出成员' })).toBeTruthy();
    expect(screen.getByText('Aurora.csproj')).toBeTruthy();
    expect(backend.api.getCollection.mock.calls.length).toBe(before);
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: '移出' }).hasAttribute('disabled')).toBe(false),
    );
  });
});

/* ------------------------------------------------------------------ 打开位置与缩略图 */

describe('打开所在位置与成员缩略图', () => {
  it('ready 成员「打开所在位置」调用 onOpenLocation(path)（含 moved 与目录）；非 ready 禁用不触发', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const onOpenLocation = vi.fn<(path: string) => void>();
    renderCollections(backend.api, { onOpenLocation });
    await screen.findByText('Aurora.csproj');

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '打开所在位置' }));
    expect(onOpenLocation).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Aurora.csproj');
    fireEvent.click(within(memberRowByText('cover.xmp')).getByRole('button', { name: '打开所在位置' }));
    expect(onOpenLocation).toHaveBeenLastCalledWith('F:\\Design\\Aurora\\cover.xmp');
    fireEvent.click(within(memberRowByText('Assets')).getByRole('button', { name: '打开所在位置' }));
    expect(onOpenLocation).toHaveBeenLastCalledWith('E:\\Projects\\Aurora\\Assets');
    expect(onOpenLocation).toHaveBeenCalledTimes(3);

    const missingOpen = within(memberRowByText('missing.png')).getByRole('button', { name: '打开所在位置' });
    expect(missingOpen.hasAttribute('disabled')).toBe(true);
    fireEvent.click(missingOpen);
    expect(onOpenLocation).toHaveBeenCalledTimes(3);
  });

  it('缩略图：只请求 ready 且非目录的当前成员；目录/非 ready 用占位图标；切换合集清理旧预览，切回复用时重新请求', async () => {
    const thumbUrl = 'data:image/png;base64,AAAA';
    const getFileThumbnail = vi.fn(async (path: string): Promise<string | null> =>
      path === 'E:\\Projects\\Aurora\\Aurora.csproj' ? thumbUrl : null,
    );
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      {
        id: 'c2',
        name: '旅行素材',
        members: [
          member({ volume: 'F', key: 'k-trip', path: 'F:\\Photos\\bridge.jpg', name: 'bridge.jpg', bytes: 100 }),
        ],
      },
    ]);
    renderCollections({ ...backend.api, getFileThumbnail });

    await waitFor(() => expect(getFileThumbnail).toHaveBeenCalledTimes(2));
    expect(new Set(getFileThumbnail.mock.calls.map((call) => call[0]))).toEqual(
      new Set(['E:\\Projects\\Aurora\\Aurora.csproj', 'F:\\Design\\Aurora\\cover.xmp']),
    );
    await waitFor(() => expect(document.querySelectorAll('img.file-thumb')).toHaveLength(1));
    expect(document.querySelector('img.file-thumb')?.getAttribute('src')).toBe(thumbUrl);
    // 只有无图的 ready 文件（cover.xmp）用 span.file-thumb 占位；目录与非 ready 成员用 .collection-member-icon。
    expect(document.querySelectorAll('span.file-thumb')).toHaveLength(1);
    expect(document.querySelectorAll('.collection-member-icon')).toHaveLength(3);
    expect(within(memberRowByText('Assets')).getByRole('button', { name: '打开所在位置' })).toBeTruthy();
    expect(memberRowByText('Assets').querySelector('.collection-member-icon svg')).not.toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /旅行素材/ }));
    await screen.findByText('bridge.jpg');
    await waitFor(() => expect(getFileThumbnail).toHaveBeenCalledTimes(3));
    expect(getFileThumbnail).toHaveBeenLastCalledWith('F:\\Photos\\bridge.jpg');
    expect(document.querySelectorAll('img.file-thumb')).toHaveLength(0);
    expect(document.querySelectorAll('.member-row')).toHaveLength(1);

    fireEvent.click(screen.getByRole('button', { name: /项目素材/ }));
    await screen.findByText('Aurora.csproj');
    // 旧路径的预览已随切换清理，切回后重新请求当前成员（2 项），不请求目录/非 ready。
    await waitFor(() => expect(getFileThumbnail).toHaveBeenCalledTimes(5));
    await waitFor(() => expect(document.querySelectorAll('img.file-thumb')).toHaveLength(1));
  });
});

/* ------------------------------------------------------------------ 引用面板 */

describe('引用文档面板', () => {
  it('按需调用 getFileReferences(path)；显示成员/格式/note/flags/tools/线索；绝对路径线索可打开；再点同一成员收起', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const request = deferred<ReferenceReport | null>();
    const getFileReferences = vi.fn(async (_path: string): Promise<ReferenceReport | null> => request.promise);
    const onOpenLocation = vi.fn<(path: string) => void>();
    renderCollections({ ...backend.api, getFileReferences }, { onOpenLocation });
    await screen.findByText('Aurora.csproj');
    const csprojRow = memberRowByText('Aurora.csproj');

    fireEvent.click(within(csprojRow).getByRole('button', { name: '引用' }));
    await waitFor(() => expect(getFileReferences).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Aurora.csproj'));
    expect(getFileReferences).toHaveBeenCalledTimes(1);
    expect(screen.getByText('正在读取引用文档…')).toBeTruthy();
    const panel = screen.getByRole('region', { name: '引用文档' });
    expect(within(panel).getByText('Aurora.csproj')).toBeTruthy();
    expect(within(panel).getByText('E:\\Projects\\Aurora\\Aurora.csproj')).toBeTruthy();
    expect(within(csprojRow).getByRole('button', { name: '引用' }).getAttribute('aria-pressed')).toBe('true');

    await act(async () => {
      request.resolve(sampleReport);
    });
    expect(await within(panel).findByText('CSPROJ')).toBeTruthy();
    expect(within(panel).getByText('部分属性无法解析')).toBeTruthy();
    expect(within(panel).getByText('记录不完整')).toBeTruthy();
    expect(within(panel).getByText('仅解析了部分记录')).toBeTruthy();
    expect(within(panel).getByText('Visual Studio')).toBeTruthy();
    expect(within(panel).getByText('MSBuild')).toBeTruthy();
    expect(within(panel).getByText('项目依赖')).toBeTruthy();
    expect(within(panel).getByText('工程引用')).toBeTruthy();
    expect(within(panel).getByText('共同素材')).toBeTruthy();
    expect(within(panel).getByText('贴图')).toBeTruthy();
    expect(within(panel).getAllByText('MSBuild · ProjectReference')).toHaveLength(2);
    expect(within(panel).getAllByText('XMP · Ingredients')).toHaveLength(2);
    expect(within(panel).getByText('E:\\Projects\\Aurora\\Shared\\Shared.csproj')).toBeTruthy();
    expect(within(panel).getByText('Aurora.Core · Core')).toBeTruthy();
    expect(within(panel).getByText('relative\\notes.txt')).toBeTruthy();
    expect(within(panel).getByText('未定位到本机路径')).toBeTruthy();
    expect(within(panel).queryByText('没有发现结构化引用线索')).toBeNull();

    // 只有盘符绝对路径的线索渲染打开按钮；相对路径 / 不可解析的路径不显示。
    const openButtons = within(panel).getAllByRole('button', { name: '打开线索位置' });
    expect(openButtons).toHaveLength(1);
    const shadow = openButtons[0];
    if (shadow === undefined) throw new Error('缺少线索打开按钮');
    fireEvent.click(shadow);
    expect(onOpenLocation).toHaveBeenCalledTimes(1);
    expect(onOpenLocation).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Shared\\Shared.csproj');

    // 再点同一成员的「引用」收起，不再发起请求。
    fireEvent.click(within(csprojRow).getByRole('button', { name: '引用' }));
    expect(screen.queryByRole('region', { name: '引用文档' })).toBeNull();
    expect(getFileReferences).toHaveBeenCalledTimes(1);
  });

  it('返回 null 显示「该文件不是可解析的引用文档」；reject 显示中文错误并可重试成功', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const getFileReferences = vi
      .fn<(path: string) => Promise<ReferenceReport | null>>()
      .mockResolvedValueOnce(null)
      .mockRejectedValueOnce(new Error('读取引用文档失败'))
      .mockResolvedValueOnce({
        format: 'XMP',
        note: '未读到可用的内嵌 XMP',
        incomplete: false,
        truncated: false,
        tools: [],
        references: [],
      });
    renderCollections({ ...backend.api, getFileReferences });
    await screen.findByText('Aurora.csproj');

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '引用' }));
    expect(await screen.findByText('该文件不是可解析的引用文档')).toBeTruthy();
    expect(getFileReferences).toHaveBeenLastCalledWith('E:\\Projects\\Aurora\\Aurora.csproj');

    fireEvent.click(within(memberRowByText('cover.xmp')).getByRole('button', { name: '引用' }));
    expect(await screen.findByText('读取引用文档失败')).toBeTruthy();
    expect(getFileReferences).toHaveBeenLastCalledWith('F:\\Design\\Aurora\\cover.xmp');
    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(await screen.findByText('XMP')).toBeTruthy();
    expect(screen.getByText('未读到可用的内嵌 XMP')).toBeTruthy();
    // 空引用但有 note：显示 note，不显示「没有发现结构化引用线索」；tools 为空不渲染工具区。
    expect(screen.queryByText('没有发现结构化引用线索')).toBeNull();
    expect(document.querySelector('.reference-tools')).toBeNull();
    expect(screen.queryByText('记录不完整')).toBeNull();
    expect(screen.queryByText('仅解析了部分记录')).toBeNull();
    expect(getFileReferences).toHaveBeenCalledTimes(3);
  });

  it('空引用且无 note 显示「没有发现结构化引用线索」；tools 为空不渲染 chips', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const getFileReferences = vi.fn(async (_path: string): Promise<ReferenceReport | null> => ({
      format: 'XMP',
      note: '',
      incomplete: false,
      truncated: false,
      tools: [],
      references: [],
    }));
    renderCollections({ ...backend.api, getFileReferences });
    await screen.findByText('Aurora.csproj');
    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '引用' }));
    expect(await screen.findByText('没有发现结构化引用线索')).toBeTruthy();
    expect(screen.getByText('XMP')).toBeTruthy();
    expect(document.querySelector('.reference-tools')).toBeNull();
  });

  it('切换成员竞态：先点的成员后返回被丢弃，只显示当前成员的结果', async () => {
    const backend = makeBackend([{ id: 'c1', name: '项目素材', members: baseMembers }]);
    const first = deferred<ReferenceReport | null>();
    const second = deferred<ReferenceReport | null>();
    const getFileReferences = vi.fn(async (path: string): Promise<ReferenceReport | null> =>
      path.endsWith('.csproj') ? first.promise : second.promise,
    );
    renderCollections({ ...backend.api, getFileReferences });
    await screen.findByText('Aurora.csproj');

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '引用' }));
    await waitFor(() => expect(getFileReferences).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Aurora.csproj'));
    expect(screen.getByText('正在读取引用文档…')).toBeTruthy();
    fireEvent.click(within(memberRowByText('cover.xmp')).getByRole('button', { name: '引用' }));
    await waitFor(() => expect(getFileReferences).toHaveBeenCalledWith('F:\\Design\\Aurora\\cover.xmp'));

    await act(async () => {
      second.resolve({
        format: 'XMP',
        note: '',
        incomplete: false,
        truncated: false,
        tools: ['Camera Raw'],
        references: [
          {
            path: 'F:\\Design\\Aurora\\Textures\\paper.png',
            document: '',
            instance: '',
            reference_type: '共同素材',
            field: 'XMP · Ingredients',
            absolute: true,
          },
        ],
      });
    });
    expect(await screen.findByText('XMP')).toBeTruthy();
    expect(screen.getByText('Camera Raw')).toBeTruthy();

    await act(async () => {
      first.resolve({
        format: 'CSPROJ',
        note: '',
        incomplete: false,
        truncated: false,
        tools: ['MSBuild'],
        references: [],
      });
    });
    // 过期结果不得覆盖当前面板。
    expect(screen.getByText('XMP')).toBeTruthy();
    expect(screen.queryByText('CSPROJ')).toBeNull();
    expect(screen.getByText('Camera Raw')).toBeTruthy();
    expect(screen.queryByText('MSBuild')).toBeNull();
  });

  it('切换合集收起引用面板并丢弃在途结果；同一成员再次点「引用」收起', async () => {
    const backend = makeBackend([
      { id: 'c1', name: '项目素材', members: baseMembers },
      {
        id: 'c2',
        name: '旅行素材',
        members: [
          member({ volume: 'F', key: 'k-trip', path: 'F:\\Photos\\bridge.jpg', name: 'bridge.jpg', bytes: 100 }),
        ],
      },
    ]);
    const stale = deferred<ReferenceReport | null>();
    const getFileReferences = vi.fn(async (): Promise<ReferenceReport | null> => stale.promise);
    renderCollections({ ...backend.api, getFileReferences });
    await screen.findByText('Aurora.csproj');

    fireEvent.click(within(memberRowByText('Aurora.csproj')).getByRole('button', { name: '引用' }));
    await waitFor(() => expect(getFileReferences).toHaveBeenCalledTimes(1));
    expect(screen.getByText('正在读取引用文档…')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /旅行素材/ }));
    await screen.findByText('bridge.jpg');
    expect(screen.queryByText('正在读取引用文档…')).toBeNull();
    expect(screen.queryByText('引用文档')).toBeNull();

    await act(async () => {
      stale.resolve({
        format: 'CSPROJ',
        note: '',
        incomplete: false,
        truncated: false,
        tools: ['MSBuild'],
        references: [],
      });
    });
    expect(screen.queryByText('CSPROJ')).toBeNull();
    expect(screen.queryByText('引用文档')).toBeNull();

    // 新合集里的成员：新请求可正常显示；再点同一成员收起。
    getFileReferences.mockResolvedValue({
      format: 'XMP',
      note: '',
      incomplete: false,
      truncated: false,
      tools: [],
      references: [],
    });
    const bridgeRow = memberRowByText('bridge.jpg');
    fireEvent.click(within(bridgeRow).getByRole('button', { name: '引用' }));
    expect(await screen.findByText('XMP')).toBeTruthy();
    expect(getFileReferences).toHaveBeenCalledTimes(2);
    fireEvent.click(within(bridgeRow).getByRole('button', { name: '引用' }));
    expect(screen.queryByText('XMP')).toBeNull();
    expect(screen.queryByRole('region', { name: '引用文档' })).toBeNull();
  });
});
