/**
 * 示例数据：分类 / 磁盘 / 应用 / 清理名单。
 * 从 data.ts 拆出；公开的 demo* 函数经 `src/lib/data.ts` 重新导出。
 */
import { GIB } from './format';
import type {
  AppDetail,
  AppKind,
  AppSummary,
  CacheFolder,
  CategoryShare,
  CleanCandidate,
  DiskCategory,
  DiskInfo,
} from './bindings';
export const MIB = 1024 * 1024;

/** GiB → bytes（四舍五入到整数）。示例数据用 GiB 读数构造，展示时换算回 GiB。 */
export function gib(value: number): number {
  return Math.round(value * GIB);
}

/** MiB → bytes。 */
function mib(value: number): number {
  return Math.round(value * MIB);
}

/** 示例数据：13 个固定分类（按大小降序）。 */
const DEMO_CATEGORY_DEFS: readonly { name: string; color: string; gib: number }[] = [
  { name: '视频', color: '#ff7e79', gib: 780.0 },
  { name: '游戏', color: '#ffb86b', gib: 262.8 },
  { name: '项目', color: '#8ee08a', gib: 185.0 },
  { name: '其他已用', color: '#8d99ad', gib: 182.42 },
  { name: '数据文件', color: '#e2e8f0', gib: 150.0 },
  { name: '照片', color: '#7cc4ff', gib: 120.0 },
  { name: '文档', color: '#b9a6ff', gib: 110.9 },
  { name: '应用', color: '#ff7ab8', gib: 64.5 },
  { name: '音乐', color: '#2dd4bf', gib: 61.1 },
  { name: 'AI 模型', color: '#e879f9', gib: 45.0 },
  { name: 'Windows 系统', color: '#6fd8e8', gib: 26.7 },
  { name: '备份与归档', color: '#f7c95c', gib: 17.6 },
  { name: '下载', color: '#9be27a', gib: 2.1 },
];

/** 分类百分比的分母（单位 GiB）。 */
export const DEMO_USED_GIB = 2008.1;
/** 5 盘合计已用：1.96 TiB；剩余 1262.4 GiB（1.23 TiB）；合计 3270.5 GiB（3.19 TiB）；已用占比 61.4%。 */
export const DEMO_FREE_GIB = 1262.4;

export function demoCategories(): CategoryShare[] {
  return DEMO_CATEGORY_DEFS.map((item) => ({
    name: item.name,
    color: item.color,
    bytes: gib(item.gib),
    pct: (item.gib / DEMO_USED_GIB) * 100,
  }));
}

function demoDisk(drive: string, name: string, usedGib: number, totalGib: number): DiskInfo {
  const total = gib(totalGib);
  const used = gib(usedGib);
  return {
    drive,
    name,
    fs: 'NTFS',
    total_bytes: total,
    used_bytes: used,
    free_bytes: total - used,
    pct: (used / total) * 100,
    state: 'online',
  };
}

/**
 * 示例只有 F: / G: 两块盘带明细数据；其余 3 块盘只计入 get_overview 的 5 块盘在线合计。
 * 因此示例 list_disks 返回 F、G 两条，overview.drives_online 仍为 5（与各视图口径一致）。
 */
export function demoDisks(): DiskInfo[] {
  return [demoDisk('F', '新加卷', 497.6, 931.5), demoDisk('G', 'Elements', 666.1, 931.5)];
}

export const DEMO_DISK_CATEGORY_DEFS: Readonly<Record<string, readonly DiskCategory[]>> = {
  F: [
    { name: '视频', color: '#ff7e79', bytes: gib(300.0) },
    { name: '文档', color: '#b9a6ff', bytes: gib(110.2) },
    { name: '照片', color: '#7cc4ff', bytes: gib(42.0) },
    { name: '其他已用', color: '#8d99ad', bytes: gib(25.68) },
    { name: '游戏', color: '#ffb86b', bytes: gib(11.1) },
    { name: '音乐', color: '#2dd4bf', bytes: gib(5.6) },
    { name: '应用', color: '#ff7ab8', bytes: gib(2.3) },
    { name: '备份与归档', color: '#f7c95c', bytes: mib(804.8) },
  ],
  G: [
    { name: '视频', color: '#ff7e79', bytes: gib(480.0) },
    { name: '数据文件', color: '#e2e8f0', bytes: gib(130.0) },
    { name: '照片', color: '#7cc4ff', bytes: gib(20.0) },
    { name: '备份与归档', color: '#f7c95c', bytes: gib(13.3) },
    { name: '其他已用', color: '#8d99ad', bytes: gib(11.69) },
    { name: '音乐', color: '#2dd4bf', bytes: gib(8.4) },
    { name: '下载', color: '#9be27a', bytes: gib(2.1) },
    { name: '文档', color: '#b9a6ff', bytes: mib(590.9) },
  ],
};

interface DemoAppLocationSeed {
  drive: string;
  path: string;
  gib: number;
}

interface DemoAppSeed {
  id: string;
  name: string;
  kind: AppKind;
  folder_name: string;
  glyph: string;
  gib: number;
  locs: DemoAppLocationSeed[];
}

/**
 * 示例应用（12 个，按大小降序）；字形是展示元数据（后端 DTO 不带，由本文件派生）。
 * v1 无本地图标缓存，卡片/抽屉统一用中性极简字形徽章，不再按应用配颜色。
 */
const DEMO_APP_SEEDS: readonly DemoAppSeed[] = [
  {
    id: 'wukong',
    name: '黑神话：悟空',
    kind: '游戏',
    folder_name: 'BlackMythWukong',
    glyph: '黑',
    gib: 118.4,
    locs: [{ drive: 'F', path: 'F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong', gib: 118.4 }],
  },
  {
    id: 'genshin',
    name: '原神',
    kind: '游戏',
    folder_name: 'Genshin Impact',
    glyph: '原',
    gib: 74.6,
    locs: [{ drive: 'G', path: 'G:\\Genshin Impact Game', gib: 74.6 }],
  },
  {
    id: 'steam',
    name: 'Steam 游戏库',
    kind: '游戏',
    folder_name: 'steamapps · common',
    glyph: 'S',
    gib: 69.8,
    locs: [
      { drive: 'F', path: 'F:\\SteamLibrary\\steamapps\\common', gib: 41.2 },
      { drive: 'G', path: 'G:\\SteamLibrary\\steamapps\\common', gib: 28.6 },
    ],
  },
  {
    id: 'wechat',
    name: '微信',
    kind: '应用',
    folder_name: 'WeChat Files · xwechat_files',
    glyph: '微',
    gib: 38.6,
    locs: [
      { drive: 'C', path: 'C:\\Users\\Alice\\Documents\\WeChat Files', gib: 21.3 },
      { drive: 'D', path: 'D:\\WeChat Files', gib: 9.8 },
      { drive: 'E', path: 'E:\\xwechat_files', gib: 7.5 },
    ],
  },
  {
    id: 'jianying',
    name: '剪映专业版',
    kind: '应用',
    folder_name: 'JianyingPro · Drafts',
    glyph: '剪',
    gib: 27.4,
    locs: [
      { drive: 'E', path: 'E:\\JianyingPro Drafts', gib: 16.2 },
      { drive: 'F', path: 'F:\\JianyingPro Drafts', gib: 11.2 },
    ],
  },
  {
    id: 'qq',
    name: 'QQ',
    kind: '应用',
    folder_name: 'Tencent Files',
    glyph: 'Q',
    gib: 24.1,
    locs: [
      { drive: 'C', path: 'C:\\Users\\Alice\\Documents\\Tencent Files', gib: 12.4 },
      { drive: 'F', path: 'F:\\Tencent Files', gib: 11.7 },
    ],
  },
  {
    id: 'baidu',
    name: '百度网盘',
    kind: '应用',
    folder_name: 'BaiduNetdiskDownload',
    glyph: '百',
    gib: 18.7,
    locs: [{ drive: 'D', path: 'D:\\BaiduNetdiskDownload', gib: 18.7 }],
  },
  {
    id: 'vscode',
    name: 'Visual Studio Code',
    kind: '应用',
    folder_name: 'Code · .vscode',
    glyph: 'V',
    gib: 9.3,
    locs: [
      { drive: 'C', path: 'C:\\Users\\Alice\\AppData\\Roaming\\Code', gib: 6.1 },
      { drive: 'E', path: 'E:\\Code', gib: 3.2 },
    ],
  },
  {
    id: 'cloudmusic',
    name: '网易云音乐',
    kind: '应用',
    folder_name: 'CloudMusic',
    glyph: '网',
    gib: 8.6,
    locs: [
      { drive: 'D', path: 'D:\\CloudMusic', gib: 5.4 },
      { drive: 'G', path: 'G:\\CloudMusic', gib: 3.2 },
    ],
  },
  {
    id: 'bilibili',
    name: '哔哩哔哩',
    kind: '应用',
    folder_name: 'BilibiliPlayer',
    glyph: '哔',
    gib: 7.2,
    locs: [{ drive: 'C', path: 'C:\\Users\\Alice\\Videos\\bilibili', gib: 7.2 }],
  },
  {
    id: 'docker',
    name: 'Docker Desktop',
    kind: '应用',
    folder_name: 'Docker',
    glyph: 'D',
    gib: 6.9,
    locs: [{ drive: 'E', path: 'E:\\Docker', gib: 6.9 }],
  },
  {
    id: 'wemeet',
    name: '腾讯会议',
    kind: '应用',
    folder_name: 'wemeetapp',
    glyph: '会',
    gib: 4.1,
    locs: [{ drive: 'C', path: 'C:\\Users\\Alice\\AppData\\Roaming\\wemeetapp', gib: 4.1 }],
  },
];

/** 演示应用的字形（`id` 与中文名双键）；真实后端新增的应用回退到中文名首字符。 */
const APP_GLYPHS: Record<string, string> = {};
for (const seed of DEMO_APP_SEEDS) {
  APP_GLYPHS[seed.id] = seed.glyph;
  APP_GLYPHS[seed.name] = seed.glyph;
}

/** 应用字形徽章的文字：示例应用使用预置的字形；未知应用取中文名首字符。 */
export function appGlyph(app: Pick<AppSummary, 'id' | 'name'>): string {
  const glyph = APP_GLYPHS[app.id] ?? APP_GLYPHS[app.name];
  if (glyph !== undefined) return glyph;
  return Array.from(app.name.trim())[0] ?? '?';
}

export function demoApps(): AppSummary[] {
  return DEMO_APP_SEEDS.map((seed) => ({
    id: seed.id,
    name: seed.name,
    kind: seed.kind,
    folder_name: seed.folder_name,
    bytes: gib(seed.gib),
    locations: seed.locs.map((loc) => ({ drive: loc.drive, bytes: gib(loc.gib), path: loc.path })),
  }));
}

export function demoAppDetails(): AppDetail[] {
  return DEMO_APP_SEEDS.map((seed) => ({
    id: seed.id,
    name: seed.name,
    kind: seed.kind,
    folder_name: seed.folder_name,
    bytes: gib(seed.gib),
    locations: seed.locs.map((loc) => ({ drive: loc.drive, path: loc.path, bytes: gib(loc.gib) })),
  }));
}

/** 示例清理候选（5 行）。 */
export function demoCleanCandidates(): CleanCandidate[] {
  return [
    { path: 'C:\\Windows\\Temp', bytes: gib(2.1), note: '系统临时文件' },
    { path: 'C:\\Users\\Alice\\AppData\\Local\\Temp', bytes: gib(3.8), note: '用户临时文件' },
    { path: 'G:\\Downloads\\旧安装包', bytes: gib(12.4), note: '下载 · 超过 6 个月未修改' },
    { path: 'E:\\Cache\\pip', bytes: gib(1.2), note: '包缓存' },
    { path: 'E:\\Cache\\npm', bytes: gib(0.8), note: '包缓存' },
  ];
}

/** 示例纯缓存文件夹（3 行）。 */
export function demoCacheFolders(): CacheFolder[] {
  return [
    {
      path: 'C:\\Users\\Alice\\AppData\\Local\\Temp',
      bytes: gib(3.8),
      files: 1200,
      kind: '临时目录',
      note: '目录名命中临时目录（Temp）；删除后由程序按需重建，请先关闭占用它的程序',
    },
    {
      path: 'C:\\Users\\Alice\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache',
      bytes: gib(0.9),
      files: 300,
      kind: '浏览器 / WebView 缓存',
      note: '目录名/位置命中浏览器或 WebView 缓存；删除后对应应用会按需重建',
    },
    {
      path: 'D:\\Projects\\app\\.cache',
      bytes: gib(0.4),
      files: 80,
      kind: '应用 / 项目缓存',
      note: '目录名命中缓存目录；仅按名称与位置判断，删除前请确认该目录不含需要保留的数据',
    },
  ];
}
