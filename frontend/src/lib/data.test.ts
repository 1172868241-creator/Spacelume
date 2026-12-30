import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  buildCleanCsv,
  CLEAN_CSV_HEADER,
  createDemoApi,
  createSpacelumeApi,
  downloadCleanCsvInBrowser,
  errorMessage,
  isDiskAvailable,
  isTauriRuntime,
  matchesAppQuery,
  type CleanCandidate,
} from './data';
import { formatBytes, formatGibValue, formatPercent, GIB, percentOf } from './format';

function must<T>(value: T | undefined, what: string): T {
  if (value === undefined) throw new Error(`缺少 ${what}`);
  return value;
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
  window.localStorage.clear();
});

describe('示例数据与查询辅助', () => {
  it('get_overview：5 盘合计 1.96 / 3.19 / 1.23 TiB、61.4%、12 个应用、24 处位置', async () => {
    const api = createDemoApi();
    const ov = await api.getOverview();
    expect(ov.drives_online).toBe(5);
    expect(ov.apps_count).toBe(12);
    expect(ov.locations_count).toBe(24);
    expect(formatBytes(ov.used_bytes)).toBe('1.96 TiB');
    expect(formatBytes(ov.total_bytes)).toBe('3.19 TiB');
    expect(formatBytes(ov.free_bytes)).toBe('1.23 TiB');
    expect(ov.used_bytes + ov.free_bytes).toBe(ov.total_bytes);
    expect(formatPercent(percentOf(ov.used_bytes, ov.total_bytes))).toBe('61.4%');
  });

  it('分类 13 行：名称、固定色板、大小与百分比与示例数据一致', async () => {
    const api = createDemoApi();
    const ov = await api.getOverview();
    expect(ov.categories.map((item) => item.name)).toEqual([
      '视频',
      '游戏',
      '项目',
      '其他已用',
      '数据文件',
      '照片',
      '文档',
      '应用',
      '音乐',
      'AI 模型',
      'Windows 系统',
      '备份与归档',
      '下载',
    ]);
    expect(ov.categories.map((item) => item.color)).toEqual([
      '#ff7e79',
      '#ffb86b',
      '#8ee08a',
      '#8d99ad',
      '#e2e8f0',
      '#7cc4ff',
      '#b9a6ff',
      '#ff7ab8',
      '#2dd4bf',
      '#e879f9',
      '#6fd8e8',
      '#f7c95c',
      '#9be27a',
    ]);
    expect(ov.categories.map((item) => formatBytes(item.bytes))).toEqual([
      '780 GiB',
      '262.8 GiB',
      '185 GiB',
      '182.42 GiB',
      '150 GiB',
      '120 GiB',
      '110.9 GiB',
      '64.5 GiB',
      '61.1 GiB',
      '45 GiB',
      '26.7 GiB',
      '17.6 GiB',
      '2.1 GiB',
    ]);
    expect(ov.categories.map((item) => formatPercent(item.pct))).toEqual([
      '38.8%',
      '13.1%',
      '9.2%',
      '9.1%',
      '7.5%',
      '6.0%',
      '5.5%',
      '3.2%',
      '3.0%',
      '2.2%',
      '1.3%',
      '0.9%',
      '0.1%',
    ]);
    const listed = await api.listCategories();
    expect(listed.map((item) => item.name)).toEqual(ov.categories.map((item) => item.name));
  });

  it('磁盘 F:/G: 大卡读数与各盘主要分类', async () => {
    const api = createDemoApi();
    const disks = await api.listDisks();
    expect(disks.map((disk) => `${disk.drive}:${disk.name}`)).toEqual(['F:新加卷', 'G:Elements']);
    const f = must(disks[0], 'F 盘');
    const g = must(disks[1], 'G 盘');

    expect(formatGibValue(f.used_bytes)).toBe('497.6');
    expect(formatGibValue(f.total_bytes)).toBe('931.5');
    expect(formatGibValue(f.free_bytes)).toBe('433.9');
    expect(formatPercent(f.pct)).toBe('53.4%');
    expect(formatGibValue(g.used_bytes)).toBe('666.1');
    expect(formatGibValue(g.total_bytes)).toBe('931.5');
    expect(formatGibValue(g.free_bytes)).toBe('265.4');
    expect(formatPercent(g.pct)).toBe('71.5%');
    expect(isDiskAvailable(f)).toBe(true);

    expect((await api.getDiskCategories('F')).map((cat) => formatBytes(cat.bytes))).toEqual([
      '300 GiB',
      '110.2 GiB',
      '42 GiB',
      '25.68 GiB',
      '11.1 GiB',
      '5.6 GiB',
      '2.3 GiB',
      '804.8 MiB',
    ]);
    // 后端盘符可能带冒号，适配层按去掉冒号后的字母匹配
    expect((await api.getDiskCategories('G:')).map((cat) => formatBytes(cat.bytes))).toEqual([
      '480 GiB',
      '130 GiB',
      '20 GiB',
      '13.3 GiB',
      '11.69 GiB',
      '8.4 GiB',
      '2.1 GiB',
      '590.9 MiB',
    ]);
    expect(await api.getDiskCategories('Z')).toEqual([]);

    expect(isDiskAvailable({ ...f, state: 'offline' })).toBe(false);
    expect(isDiskAvailable({ ...f, state: 'unavailable' })).toBe(false);
    expect(isDiskAvailable({ ...f, state: 'FAILED' })).toBe(false);
  });

  it('应用 12 个：大小、文件夹名、类型与位置 chips 数据', async () => {
    const api = createDemoApi();
    const apps = await api.listApps();
    expect(apps).toHaveLength(12);
    expect(apps.map((app) => app.name)).toEqual([
      '黑神话：悟空',
      '原神',
      'Steam 游戏库',
      '微信',
      '剪映专业版',
      'QQ',
      '百度网盘',
      'Visual Studio Code',
      '网易云音乐',
      '哔哩哔哩',
      'Docker Desktop',
      '腾讯会议',
    ]);
    expect(apps.map((app) => formatGibValue(app.bytes))).toEqual([
      '118.4',
      '74.6',
      '69.8',
      '38.6',
      '27.4',
      '24.1',
      '18.7',
      '9.30',
      '8.60',
      '7.20',
      '6.90',
      '4.10',
    ]);
    expect(apps.map((app) => app.folder_name)).toEqual([
      'BlackMythWukong',
      'Genshin Impact',
      'steamapps · common',
      'WeChat Files · xwechat_files',
      'JianyingPro · Drafts',
      'Tencent Files',
      'BaiduNetdiskDownload',
      'Code · .vscode',
      'CloudMusic',
      'BilibiliPlayer',
      'Docker',
      'wemeetapp',
    ]);
    expect(apps.filter((app) => app.kind === '游戏').map((app) => app.name)).toEqual([
      '黑神话：悟空',
      '原神',
      'Steam 游戏库',
    ]);

    const wechat = must(
      apps.find((app) => app.id === 'wechat'),
      '微信',
    );
    expect(wechat.locations.map((loc) => loc.drive)).toEqual(['C', 'D', 'E']);
    expect(wechat.locations.map((loc) => formatGibValue(loc.bytes))).toEqual(['21.3', '9.80', '7.50']);

    const steam = must(
      apps.find((app) => app.id === 'steam'),
      'Steam 游戏库',
    );
    expect(steam.locations.map((loc) => `${loc.drive}:${formatGibValue(loc.bytes)}`)).toEqual(['F:41.2', 'G:28.6']);
  });

  it('get_app 返回合并明细：微信 3 个位置、路径与每位置大小', async () => {
    const api = createDemoApi();
    const wechat = await api.getApp('wechat');
    expect(wechat.name).toBe('微信');
    expect(wechat.kind).toBe('应用');
    expect(formatGibValue(wechat.bytes)).toBe('38.6');
    expect(wechat.locations).toEqual([
      {
        drive: 'C',
        path: 'C:\\Users\\Alice\\Documents\\WeChat Files',
        bytes: Math.round(21.3 * GIB),
      },
      { drive: 'D', path: 'D:\\WeChat Files', bytes: Math.round(9.8 * GIB) },
      { drive: 'E', path: 'E:\\xwechat_files', bytes: Math.round(7.5 * GIB) },
    ]);
    await expect(api.getApp('missing')).rejects.toThrow('未找到该应用');
  });

  it('搜索只过滤应用/游戏：中文名、英文文件夹名、位置路径与盘符', async () => {
    const api = createDemoApi();
    expect((await api.listApps('微信')).map((app) => app.id)).toEqual(['wechat']);
    expect((await api.listApps('cloudmusic')).map((app) => app.id)).toEqual(['cloudmusic']);
    expect((await api.listApps('BilibiliPlayer')).map((app) => app.id)).toEqual(['bilibili']);
    expect((await api.listApps('Users\\Alice\\Videos\\bilibili')).map((app) => app.id)).toEqual(['bilibili']);
    expect((await api.listApps('bilibilifiles')).length).toBe(0);
    expect((await api.listApps('腾讯', '应用')).map((app) => app.id)).toEqual(['wemeet']);
    expect((await api.listApps('腾讯', '游戏')).length).toBe(0);
    expect((await api.listApps('')).length).toBe(12);

    const apps = await api.listApps();
    const wechat = must(
      apps.find((app) => app.id === 'wechat'),
      '微信',
    );
    expect(matchesAppQuery(wechat, 'd:\\wechat files')).toBe(true);
    expect(matchesAppQuery(wechat, 'xwechat')).toBe(true);
    expect(matchesAppQuery(wechat, '')).toBe(true);
  });

  it('清理名单 5 行大小按旧稿格式', async () => {
    const api = createDemoApi();
    const clean = await api.listCleanCandidates();
    expect(clean.map((item) => item.path)).toEqual([
      'C:\\Windows\\Temp',
      'C:\\Users\\Alice\\AppData\\Local\\Temp',
      'G:\\Downloads\\旧安装包',
      'E:\\Cache\\pip',
      'E:\\Cache\\npm',
    ]);
    expect(clean.map((item) => `${formatGibValue(item.bytes)} GiB`)).toEqual([
      '2.10 GiB',
      '3.80 GiB',
      '12.4 GiB',
      '1.20 GiB',
      '0.80 GiB',
    ]);
  });

  it('示例壁纸列表：内置 4 张 + 纯色；current 默认星空之城 4K', async () => {
    window.localStorage.clear();
    const api = createDemoApi();
    const list = await api.listWallpapers();
    expect(list.items.map((item) => item.id)).toEqual([
      'builtin:star-city.jpg',
      'builtin:sunset-cityscape.jpg',
      'builtin:your-name.jpg',
      'builtin:walk-in-rain.jpg',
      'solid',
    ]);
    expect(list.items.map((item) => item.name)).toEqual([
      '星空之城 4K',
      'Sunset Cityscape',
      '你的名字',
      'Walk in the rain',
      '纯色背景',
    ]);
    expect(list.current).toBe('builtin:star-city.jpg');
  });
});

describe('CSV 构建与浏览器下载', () => {
  it('buildCleanCsv：UTF-8 BOM、表头「路径,大小(GiB),说明」、2 位小数、引号转义', () => {
    const items: CleanCandidate[] = [
      { path: 'C:\\A,B\\file.bin', bytes: Math.round(2.1 * GIB), note: '说明"引号"' },
      { path: 'D:\\cache', bytes: Math.round(0.8 * GIB), note: '缓存' },
    ];
    const csv = buildCleanCsv(items);
    expect(CLEAN_CSV_HEADER).toBe('路径,大小(GiB),说明');
    expect(csv.charCodeAt(0)).toBe(0xfeff);
    expect(csv).toBe('\ufeff路径,大小(GiB),说明\r\n"C:\\A,B\\file.bin",2.10,"说明""引号"""\r\n"D:\\cache",0.80,"缓存"');
    expect(buildCleanCsv([])).toBe('\ufeff路径,大小(GiB),说明');
  });

  it('downloadCleanCsvInBrowser：Blob 下载、锚点点击并延时释放对象 URL', () => {
    vi.useFakeTimers();
    const createObjectURL = vi.fn((_blob: Blob): string => 'blob:spacelume');
    const revokeObjectURL = vi.fn((_url: string): void => {});
    vi.stubGlobal('URL', { createObjectURL, revokeObjectURL });
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});

    downloadCleanCsvInBrowser([{ path: 'C:\\Windows\\Temp', bytes: Math.round(2.1 * GIB), note: '系统临时文件' }]);

    expect(createObjectURL).toHaveBeenCalledTimes(1);
    const blob = createObjectURL.mock.calls[0]?.[0];
    expect(blob).toBeInstanceOf(Blob);
    expect(click).toHaveBeenCalledTimes(1);
    expect(document.querySelectorAll('a')).toHaveLength(0);
    vi.advanceTimersByTime(2000);
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:spacelume');
  });
});

describe('运行环境检测', () => {
  it('默认浏览器为示例模式；window.__TAURI_INTERNALS__ 存在时走 Tauri 适配器', () => {
    expect(isTauriRuntime()).toBe(false);
    expect(createSpacelumeApi().mode).toBe('demo');
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    expect(isTauriRuntime()).toBe(true);
    expect(createSpacelumeApi().mode).toBe('tauri');
  });

  it('demo 数据源的 getSettings/setSettings 只在浏览器侧记忆（localStorage）', async () => {
    const api = createDemoApi();
    const tuning = {
      background_blur: 10,
      frost: 70,
      glass_transparency: 30,
      saturation: 120,
      edge_highlight: 80,
    };
    await api.setSettings({
      theme: 'light',
      wallpaper: 'builtin:your-name.jpg',
      wallpaper_tuning: tuning,
      window: { width: 1500, height: 940 },
    });
    const settings = await api.getSettings();
    expect(settings.theme).toBe('light');
    expect(settings.wallpaper).toBe('builtin:your-name.jpg');
    expect(settings.wallpaper_tuning).toEqual(tuning);
    expect(JSON.parse(window.localStorage.getItem('spacelume.wallpaper_tuning') ?? 'null')).toEqual(tuning);
    const list = await api.listWallpapers();
    expect(list.current).toBe('builtin:your-name.jpg');
    window.localStorage.setItem('spacelume.wallpaper', 'user:deleted.png');
    expect((await api.listWallpapers()).current).toBe('builtin:star-city.jpg');
  });

  it('demo 壁纸参数：默认值、localStorage 坏数据/缺字段/越界容错与 setSettings clamp', async () => {
    const api = createDemoApi();
    const defaults = {
      background_blur: 0,
      frost: 100,
      glass_transparency: 0,
      saturation: 100,
      edge_highlight: 100,
    };
    expect((await api.getSettings()).wallpaper_tuning).toEqual(defaults);
    expect(window.localStorage.getItem('spacelume.wallpaper_tuning')).toBeNull();

    // 坏 JSON / 非对象 → 全部默认（不抛错阻塞启动）。
    for (const raw of ['{not json', '', '[]', '"text"', '123', 'null', 'true']) {
      window.localStorage.setItem('spacelume.wallpaper_tuning', raw);
      expect((await api.getSettings()).wallpaper_tuning, `raw=${raw}`).toEqual(defaults);
    }

    // 缺字段逐字段取默认；非整数/负数回退默认；非负整数越界 clamp。
    window.localStorage.setItem(
      'spacelume.wallpaper_tuning',
      JSON.stringify({
        background_blur: 999,
        frost: -5,
        glass_transparency: 12.5,
        saturation: 0,
        edge_highlight: '60',
      }),
    );
    expect((await api.getSettings()).wallpaper_tuning).toEqual({
      background_blur: 24,
      frost: 100,
      glass_transparency: 0,
      saturation: 50,
      edge_highlight: 100,
    });
    window.localStorage.setItem('spacelume.wallpaper_tuning', JSON.stringify({ frost: 40 }));
    expect((await api.getSettings()).wallpaper_tuning).toEqual({ ...defaults, frost: 40 });

    // setSettings 同样归一化后写入（theme/wallpaper/tuning 一次整体写）。
    await api.setSettings({
      theme: 'light',
      wallpaper: 'solid',
      wallpaper_tuning: {
        background_blur: 999,
        frost: -5,
        glass_transparency: 101,
        saturation: 10,
        edge_highlight: 150,
      },
      window: { width: 1500, height: 940 },
    });
    const clamped = {
      background_blur: 24,
      frost: 100,
      glass_transparency: 100,
      saturation: 50,
      edge_highlight: 100,
    };
    expect(JSON.parse(window.localStorage.getItem('spacelume.wallpaper_tuning') ?? 'null')).toEqual(clamped);
    expect((await api.getSettings()).wallpaper_tuning).toEqual(clamped);
    expect(window.localStorage.getItem('spacelume.theme')).toBe('light');
    expect(window.localStorage.getItem('spacelume.wallpaper')).toBe('solid');
  });

  it('errorMessage 统一 Error / 字符串 / unknown 为中文可展示文案', () => {
    expect(errorMessage(new Error('尚未扫描'))).toBe('尚未扫描');
    expect(errorMessage('正在扫描中')).toBe('正在扫描中');
    expect(errorMessage(new Error(''))).toBe('发生未知错误');
    expect(errorMessage(null)).toBe('发生未知错误');
    expect(errorMessage({ message: '不是 Error 实例' })).toBe('发生未知错误');
  });
});
