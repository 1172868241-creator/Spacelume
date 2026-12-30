import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => {
  const invoke = vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>();
  const convertFileSrc = vi.fn<(filePath: string, protocol?: string) => string>(
    (filePath) => `asset://localhost/${encodeURIComponent(filePath)}`,
  );
  const listen = vi.fn<(event: string, handler: (event: { payload: unknown }) => void) => Promise<() => void>>();
  const open = vi.fn<(options?: Record<string, unknown>) => Promise<string | string[] | null>>();
  const save = vi.fn<(options?: Record<string, unknown>) => Promise<string | null>>();
  return { invoke, convertFileSrc, listen, open, save };
});

vi.mock('@tauri-apps/api/core', () => ({
  invoke: mocks.invoke,
  convertFileSrc: mocks.convertFileSrc,
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: mocks.open, save: mocks.save }));

import {
  createTauriApi,
  type CollectionCandidate,
  type ReferenceReport,
  type RelationGraph,
  type RelationRef,
  type ScanHandlers,
  type Settings,
  type WallpaperList,
} from './data';

beforeEach(() => {
  vi.clearAllMocks();
});

describe('合集与引用文档：Tauri invoke 命令名 / camelCase 参数 / 返回值', () => {
  const sampleCandidate: CollectionCandidate = {
    volume: 'E',
    key: 'k1',
    path: 'E:\\Projects\\Aurora\\Aurora.csproj',
    name: 'Aurora.csproj',
    folder: false,
    kind: '项目',
    bytes: 18874,
  };

  it('list / get / create / rename / dissolve：参数形状正确，返回值原样透传，错误向上传播', async () => {
    const api = createTauriApi();
    const summary = { id: 'c1', name: '项目素材', count: 0, volumes: 0 };

    mocks.invoke.mockResolvedValueOnce([summary]);
    await expect(api.listCollections()).resolves.toEqual([summary]);
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_collections');

    const detail = { ...summary, members: [] };
    mocks.invoke.mockResolvedValueOnce(detail);
    await expect(api.getCollection('c1')).resolves.toEqual(detail);
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_collection', { id: 'c1' });

    mocks.invoke.mockResolvedValueOnce(summary);
    await expect(api.createCollection('项目素材')).resolves.toEqual(summary);
    expect(mocks.invoke).toHaveBeenLastCalledWith('create_collection', { name: '项目素材' });

    mocks.invoke.mockResolvedValueOnce(summary);
    await expect(api.renameCollection('c1', '新名字')).resolves.toEqual(summary);
    expect(mocks.invoke).toHaveBeenLastCalledWith('rename_collection', { id: 'c1', name: '新名字' });

    mocks.invoke.mockResolvedValueOnce(undefined);
    await expect(api.dissolveCollection('c1')).resolves.toBeUndefined();
    expect(mocks.invoke).toHaveBeenLastCalledWith('dissolve_collection', { id: 'c1' });

    mocks.invoke.mockRejectedValueOnce('未找到该合集');
    await expect(api.getCollection('missing')).rejects.toBe('未找到该合集');
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_collection', { id: 'missing' });
  });

  it('add / remove / search：items 原样传对象，remove 带 volume+key，搜索缺省 limit 传 null、显式值原样透传', async () => {
    const api = createTauriApi();
    mocks.invoke.mockResolvedValueOnce(2);
    await expect(api.addCollectionMembers('c1', [sampleCandidate])).resolves.toBe(2);
    expect(mocks.invoke).toHaveBeenLastCalledWith('add_collection_members', {
      id: 'c1',
      items: [sampleCandidate],
    });

    mocks.invoke.mockResolvedValueOnce(true);
    await expect(api.removeCollectionMember('c1', 'E', 'k1')).resolves.toBe(true);
    expect(mocks.invoke).toHaveBeenLastCalledWith('remove_collection_member', {
      id: 'c1',
      volume: 'E',
      key: 'k1',
    });

    mocks.invoke.mockResolvedValueOnce([sampleCandidate]);
    await expect(api.searchCollectionCandidates('Aurora')).resolves.toEqual([sampleCandidate]);
    expect(mocks.invoke).toHaveBeenLastCalledWith('search_collection_candidates', {
      query: 'Aurora',
      limit: null,
    });

    mocks.invoke.mockResolvedValueOnce([]);
    await expect(api.searchCollectionCandidates('Aurora', 10)).resolves.toEqual([]);
    expect(mocks.invoke).toHaveBeenLastCalledWith('search_collection_candidates', {
      query: 'Aurora',
      limit: 10,
    });

    mocks.invoke.mockRejectedValueOnce(new Error('搜索失败'));
    await expect(api.searchCollectionCandidates('Aurora')).rejects.toThrow('搜索失败');
  });

  it('getFileReferences：invoke get_file_references({ path })，返回报告或 null', async () => {
    const api = createTauriApi();
    const report: ReferenceReport = {
      format: 'CSPROJ',
      note: '',
      incomplete: false,
      truncated: false,
      tools: ['MSBuild'],
      references: [],
    };
    mocks.invoke.mockResolvedValueOnce(report);
    await expect(api.getFileReferences('E:\\Projects\\Aurora\\Aurora.csproj')).resolves.toEqual(report);
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_file_references', {
      path: 'E:\\Projects\\Aurora\\Aurora.csproj',
    });

    mocks.invoke.mockResolvedValueOnce(null);
    await expect(api.getFileReferences('E:\\readme.md')).resolves.toBeNull();
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_file_references', { path: 'E:\\readme.md' });
  });
});

describe('Tauri 数据源（M6 联调边界）', () => {
  it('只读查询：invoke 命令名、参数名与 architecture §7 / query.rs 对齐', async () => {
    const api = createTauriApi();
    expect(api.mode).toBe('tauri');

    mocks.invoke.mockResolvedValueOnce({});
    await api.getOverview();
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_overview');

    mocks.invoke.mockResolvedValueOnce([]);
    await api.listDisks();
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_disks');

    mocks.invoke.mockResolvedValueOnce([]);
    await api.listApps('微信', '应用');
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_apps', { query: '微信', kind: '应用' });

    mocks.invoke.mockResolvedValueOnce([]);
    await api.listApps();
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_apps', { query: null, kind: null });

    mocks.invoke.mockResolvedValueOnce({});
    await api.getApp('wechat');
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_app', { id: 'wechat' });

    mocks.invoke.mockResolvedValueOnce([]);
    await api.listCategories();
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_categories');

    // 盘符原样透传：与 list_disks 返回的 disk.drive 一致（是否带冒号由后端决定）
    mocks.invoke.mockResolvedValueOnce([]);
    await api.getDiskCategories('F:');
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_disk_categories', { drive: 'F:' });

    mocks.invoke.mockResolvedValueOnce([]);
    await api.listCleanCandidates();
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_clean_candidates');

    mocks.invoke.mockResolvedValueOnce([]);
    await api.listCacheFolders();
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_cache_folders');
  });

  it('rescan / settings：full 布尔与 settings 对象整体覆盖', async () => {
    const api = createTauriApi();
    mocks.invoke.mockResolvedValueOnce(undefined);
    await api.rescan(true);
    expect(mocks.invoke).toHaveBeenLastCalledWith('rescan', { full: true });

    mocks.invoke.mockResolvedValueOnce(undefined);
    await api.rescan();
    expect(mocks.invoke).toHaveBeenLastCalledWith('rescan', { full: false });

    const settings: Settings = {
      theme: 'light',
      wallpaper: 'builtin:your-name.jpg',
      wallpaper_tuning: {
        background_blur: 8,
        frost: 60,
        glass_transparency: 20,
        saturation: 130,
        edge_highlight: 75,
      },
      window: { width: 1500, height: 940 },
    };
    mocks.invoke.mockResolvedValueOnce(undefined);
    await api.setSettings(settings);
    expect(mocks.invoke).toHaveBeenLastCalledWith('set_settings', { settings });

    mocks.invoke.mockResolvedValueOnce(settings);
    await expect(api.getSettings()).resolves.toEqual(settings);
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_settings');
  });

  it('exportCleanList：前端 save() 弹保存框 → invoke export_clean_list(paths, save_path)；取消不写', async () => {
    const api = createTauriApi();
    mocks.save.mockResolvedValueOnce('C:\\Users\\Alice\\Documents\\clean.csv');
    mocks.invoke.mockResolvedValueOnce(undefined);
    await expect(api.exportCleanList(['C:\\Windows\\Temp', 'E:\\Cache\\npm'])).resolves.toBe(true);
    expect(mocks.save).toHaveBeenCalledWith(
      expect.objectContaining({
        defaultPath: 'spacelume-cleanup-list.csv',
        filters: [{ name: 'CSV 文件', extensions: ['csv'] }],
      }),
    );
    // Tauri v2：snake_case 的 save_path 在 JS 侧用 camelCase 的 savePath
    expect(mocks.invoke).toHaveBeenCalledWith('export_clean_list', {
      paths: ['C:\\Windows\\Temp', 'E:\\Cache\\npm'],
      savePath: 'C:\\Users\\Alice\\Documents\\clean.csv',
    });

    mocks.invoke.mockClear();
    mocks.save.mockResolvedValueOnce(null);
    await expect(api.exportCleanList(['C:\\Windows\\Temp'])).resolves.toBe(false);
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it('importWallpaper：前端 open() 选图 → invoke import_wallpaper(source_path)；取消返回 null', async () => {
    const api = createTauriApi();
    const imported = { id: 'user:0123456789abcdef.png', name: '0123456789abcdef', path: 'C:\\w\\0123456789abcdef.png' };
    mocks.open.mockResolvedValueOnce('C:\\Pictures\\wall.png');
    mocks.invoke.mockResolvedValueOnce(imported);
    await expect(api.importWallpaper()).resolves.toEqual(imported);
    expect(mocks.open).toHaveBeenCalledWith(
      expect.objectContaining({
        multiple: false,
        directory: false,
        filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'bmp', 'gif'] }],
      }),
    );
    // Tauri v2：snake_case 的 source_path 在 JS 侧用 camelCase 的 sourcePath
    expect(mocks.invoke).toHaveBeenCalledWith('import_wallpaper', { sourcePath: 'C:\\Pictures\\wall.png' });

    // 直接给 sourcePath 时不弹选图框
    mocks.invoke.mockResolvedValueOnce(imported);
    await api.importWallpaper('D:\\already.png');
    expect(mocks.open).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).toHaveBeenLastCalledWith('import_wallpaper', { sourcePath: 'D:\\already.png' });

    mocks.invoke.mockClear();
    mocks.open.mockResolvedValueOnce(null);
    await expect(api.importWallpaper()).resolves.toBeNull();
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it('listWallpapers：用户图 path 经 convertFileSrc(path) 补成 asset url；current 原样返回', async () => {
    const api = createTauriApi();
    const userPath = 'C:\\Users\\Alice\\AppData\\Local\\Spacelume\\wallpapers\\abc.png';
    const raw: WallpaperList = {
      items: [
        {
          id: 'builtin:star-city.jpg',
          name: '星空之城 4K',
          kind: 'builtin',
          url: '/wallpapers/star-city.jpg',
        },
        { id: 'user:abc.png', name: 'abc', kind: 'user', path: userPath },
        { id: 'solid', name: '纯色背景', kind: 'solid' },
      ],
      current: 'user:abc.png',
    };
    mocks.invoke.mockResolvedValueOnce(raw);
    const list = await api.listWallpapers();
    expect(mocks.invoke).toHaveBeenCalledWith('list_wallpapers');
    expect(mocks.convertFileSrc).toHaveBeenCalledWith(userPath);
    expect(list.items[0]?.url).toBe('/wallpapers/star-city.jpg');
    expect(list.items[1]?.url).toBe(`asset://localhost/${encodeURIComponent(userPath)}`);
    expect(list.items[1]?.path).toBe(userPath);
    expect(list.items[2]?.url).toBeUndefined();
    expect(list.current).toBe('user:abc.png');
  });

  it('subscribeScan：listen scan://progress 与 scan://done，并返回同时注销两者的函数', async () => {
    const api = createTauriApi();
    const unlistenProgress = vi.fn();
    const unlistenDone = vi.fn();
    mocks.listen.mockResolvedValueOnce(unlistenProgress).mockResolvedValueOnce(unlistenDone);
    const handlers: ScanHandlers = { onProgress: vi.fn(), onDone: vi.fn() };

    const unsubscribe = await api.subscribeScan(handlers);
    expect(mocks.listen).toHaveBeenNthCalledWith(1, 'scan://progress', expect.any(Function));
    expect(mocks.listen).toHaveBeenNthCalledWith(2, 'scan://done', expect.any(Function));

    const progressEvent = { drive: 'F:', state: 'scanning', files_seen: 12, bytes_seen: 4096 };
    const progressHandler = mocks.listen.mock.calls[0]?.[1];
    if (progressHandler === undefined) throw new Error('缺少 progress 监听回调');
    progressHandler({ payload: progressEvent });
    expect(handlers.onProgress).toHaveBeenCalledWith(progressEvent);

    const doneEvent = { elapsed_ms: 120, scanned: 5, failed: [{ drive: 'D:', error: '读取失败' }] };
    const doneHandler = mocks.listen.mock.calls[1]?.[1];
    if (doneHandler === undefined) throw new Error('缺少 done 监听回调');
    doneHandler({ payload: doneEvent });
    expect(handlers.onDone).toHaveBeenCalledWith(doneEvent);

    unsubscribe();
    expect(unlistenProgress).toHaveBeenCalledTimes(1);
    expect(unlistenDone).toHaveBeenCalledTimes(1);
  });

  it('listAppIcons：invoke list_app_icons，透传 ids 并返回图标 map', async () => {
    const api = createTauriApi();
    const icons = { wechat: 'data:image/png;base64,AAAA' };
    mocks.invoke.mockResolvedValueOnce(icons);
    const listAppIcons = api.listAppIcons;
    if (listAppIcons === undefined) throw new Error('缺少 listAppIcons');
    await expect(listAppIcons(['wechat', 'qq'])).resolves.toEqual(icons);
    expect(mocks.invoke).toHaveBeenLastCalledWith('list_app_icons', { ids: ['wechat', 'qq'] });
  });

  it('getFileThumbnail：invoke get_file_thumbnail，透传 path 并返回 data URL 或 null', async () => {
    const api = createTauriApi();
    const getFileThumbnail = api.getFileThumbnail;
    if (getFileThumbnail === undefined) throw new Error('缺少 getFileThumbnail');
    const dataUrl = 'data:image/png;base64,iVBORw0KGgo=';
    const photoPath = 'C:\\Users\\Alice\\Downloads\\photo.png';

    mocks.invoke.mockResolvedValueOnce(dataUrl);
    await expect(getFileThumbnail(photoPath)).resolves.toBe(dataUrl);
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_file_thumbnail', { path: photoPath });

    mocks.invoke.mockResolvedValueOnce(null);
    await expect(getFileThumbnail('C:\\Users\\Alice\\Downloads\\doc.pdf')).resolves.toBeNull();
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_file_thumbnail', {
      path: 'C:\\Users\\Alice\\Downloads\\doc.pdf',
    });
  });

  it('openInFileManager：invoke open_in_file_manager，透传 path 并向上传递失败', async () => {
    const api = createTauriApi();
    const openInFileManager = api.openInFileManager;
    if (openInFileManager === undefined) throw new Error('缺少 openInFileManager');
    const target = 'C:\\Users\\Alice\\Downloads\\photo.png';

    mocks.invoke.mockResolvedValueOnce(undefined);
    await expect(openInFileManager(target)).resolves.toBeUndefined();
    expect(mocks.invoke).toHaveBeenLastCalledWith('open_in_file_manager', { path: target });

    mocks.invoke.mockRejectedValueOnce(new Error('无法打开文件管理器'));
    await expect(openInFileManager('C:\\Users\\Alice\\Downloads')).rejects.toThrow('无法打开文件管理器');
    expect(mocks.invoke).toHaveBeenLastCalledWith('open_in_file_manager', { path: 'C:\\Users\\Alice\\Downloads' });
  });

  it('getRelations：invoke get_relations，透传 volume/key/path 并原样返回 RelationGraph；失败向上传播', async () => {
    const api = createTauriApi();
    const graph: RelationGraph = {
      center: {
        volume: 'E',
        key: 'aurora-csproj',
        path: 'E:\\Projects\\Aurora\\Aurora.csproj',
        name: 'Aurora.csproj',
        folder: false,
        kind: '项目',
        bytes: 18874,
        online: true,
        missing: false,
      },
      items: [],
      hidden: [],
      sources: 0,
      skipped: 0,
      limited: false,
      missing: 0,
      unmatched: [],
    };
    mocks.invoke.mockResolvedValueOnce(graph);
    await expect(api.getRelations('E', 'aurora-csproj', 'E:\\Projects\\Aurora\\Aurora.csproj')).resolves.toEqual(graph);
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_relations', {
      volume: 'E',
      key: 'aurora-csproj',
      path: 'E:\\Projects\\Aurora\\Aurora.csproj',
    });

    mocks.invoke.mockRejectedValueOnce('该位置已变化或未在索引中，请刷新后重试。');
    await expect(api.getRelations('E', 'gone', 'E:\\Gone.txt')).rejects.toBe(
      '该位置已变化或未在索引中，请刷新后重试。',
    );
    expect(mocks.invoke).toHaveBeenLastCalledWith('get_relations', {
      volume: 'E',
      key: 'gone',
      path: 'E:\\Gone.txt',
    });
  });

  it('setRelationLink：invoke set_relation_link，center/other/action/reason 原样透传；失败向上传播', async () => {
    const api = createTauriApi();
    const center: RelationRef = {
      volume: 'E',
      key: 'aurora-csproj',
      path: 'E:\\Projects\\Aurora\\Aurora.csproj',
      folder: false,
    };
    const other: RelationRef = {
      volume: 'E',
      key: 'nebula-csproj',
      path: 'E:\\Projects\\Nebula\\Nebula.csproj',
      folder: false,
    };

    mocks.invoke.mockResolvedValueOnce(undefined);
    await expect(api.setRelationLink(center, other, 'manual', '两个项目共享贴图')).resolves.toBeUndefined();
    expect(mocks.invoke).toHaveBeenLastCalledWith('set_relation_link', {
      center,
      other,
      action: 'manual',
      reason: '两个项目共享贴图',
    });

    mocks.invoke.mockResolvedValueOnce(undefined);
    await expect(api.setRelationLink(center, other, 'reset', '')).resolves.toBeUndefined();
    expect(mocks.invoke).toHaveBeenLastCalledWith('set_relation_link', {
      center,
      other,
      action: 'reset',
      reason: '',
    });

    mocks.invoke.mockResolvedValueOnce(undefined);
    await expect(api.setRelationLink(center, other, 'hide', '')).resolves.toBeUndefined();
    expect(mocks.invoke).toHaveBeenLastCalledWith('set_relation_link', {
      center,
      other,
      action: 'hide',
      reason: '',
    });

    mocks.invoke.mockRejectedValueOnce('关联对象已变化，请刷新后重试。');
    await expect(api.setRelationLink(center, other, 'confirm', '已核实')).rejects.toBe(
      '关联对象已变化，请刷新后重试。',
    );
    expect(mocks.invoke).toHaveBeenLastCalledWith('set_relation_link', {
      center,
      other,
      action: 'confirm',
      reason: '已核实',
    });
  });
});
