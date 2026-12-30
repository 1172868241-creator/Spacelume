/**
 * 浏览器示例模式 / 单测用的手动改分类实现（内存状态，不写存储）。
 * 返回合成的一级/二级目录与应用；只记录本次页面会话的规则；示例总览统计是静态数据，不随之变化。
 */
import type { SpacelumeApi } from './apiTypes';
import type { CategoryAppRow, CategoryDirRow, ManualCategoryTargets } from './bindings';
import { ASSIGNABLE_CATEGORIES } from './categoryLabels';
import { GIB, MIB } from './format';

interface DemoDirSeed {
  path: string;
  name: string;
  bytes: number;
  files: number;
  autoCategory: string;
  children?: DemoDirSeed[];
}

interface DemoAppSeed {
  id: string;
  name: string;
  bytes: number;
  autoCategory: string;
}

const DEMO_DIRECTORIES: readonly DemoDirSeed[] = [
  {
    path: 'G:\\data',
    name: 'data',
    bytes: 12 * GIB,
    files: 1480,
    autoCategory: '数据文件',
    children: [
      { path: 'G:\\data\\raw', name: 'raw', bytes: 9 * GIB, files: 900, autoCategory: '数据文件' },
      { path: 'G:\\data\\sub', name: 'sub', bytes: 3 * GIB, files: 580, autoCategory: '视频' },
    ],
  },
  {
    path: 'F:\\Games',
    name: 'Games',
    bytes: 8 * GIB,
    files: 120,
    autoCategory: '游戏',
    children: [
      { path: 'F:\\Games\\Steam', name: 'Steam', bytes: 6 * GIB, files: 80, autoCategory: '游戏' },
      { path: 'F:\\Games\\Other', name: 'Other', bytes: 2 * GIB, files: 40, autoCategory: '游戏' },
    ],
  },
  {
    path: 'E:\\Comfy-Desktop',
    name: 'Comfy-Desktop',
    bytes: 5 * GIB,
    files: 320,
    autoCategory: 'AI 模型',
    children: [
      {
        path: 'E:\\Comfy-Desktop\\models',
        name: 'models',
        bytes: 4 * GIB,
        files: 40,
        autoCategory: 'AI 模型',
      },
      {
        path: 'E:\\Comfy-Desktop\\output',
        name: 'output',
        bytes: GIB,
        files: 280,
        autoCategory: '照片',
      },
    ],
  },
  { path: 'C:\\ProgramData', name: 'ProgramData', bytes: GIB, files: 820, autoCategory: '其他已用' },
  { path: 'E:\\Photos', name: 'Photos', bytes: 700 * MIB, files: 60, autoCategory: '照片' },
];

const DEMO_APPS: readonly DemoAppSeed[] = [
  { id: 'steam:730', name: 'Counter-Strike 2', bytes: 60 * GIB, autoCategory: '游戏' },
  { id: 'app:demo-editor', name: '演示剪辑', bytes: 4 * GIB, autoCategory: '应用' },
  { id: 'steam:999', name: '演示游戏', bytes: 2 * GIB, autoCategory: '游戏' },
];

function normalizeDirKey(path: string): string {
  return path.trim().replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
}

function isValidDirPath(path: string): boolean {
  const unified = path.trim().replace(/\//g, '\\');
  if (!/^[A-Za-z]:\\/.test(unified)) return false;
  const trimmed = unified.replace(/\\+$/, '');
  const segments = trimmed.slice(3).split('\\');
  return (
    segments.length >= 1 &&
    segments.length <= 2 &&
    segments.every((segment) => segment.length > 0 && segment !== '.' && segment !== '..')
  );
}

export function createDemoCategoryLabels(): Pick<SpacelumeApi, 'listManualCategoryTargets' | 'setManualCategory'> {
  const rules = new Map<string, string>();
  const dirManual = (path: string): string | undefined => rules.get(`dir:${normalizeDirKey(path)}`);
  const dirRow = (seed: DemoDirSeed): CategoryDirRow => {
    const manual = dirManual(seed.path);
    return {
      path: seed.path,
      name: seed.name,
      bytes: seed.bytes,
      files: seed.files,
      auto_category: seed.autoCategory,
      ...(manual === undefined ? {} : { manual }),
      children: (seed.children ?? []).map(dirRow),
    };
  };
  const appRow = (seed: DemoAppSeed): CategoryAppRow => {
    const manual = rules.get(`app:${seed.id.toLowerCase()}`);
    return {
      id: seed.id,
      name: seed.name,
      bytes: seed.bytes,
      auto_category: seed.autoCategory,
      ...(manual === undefined ? {} : { manual }),
    };
  };
  return {
    async listManualCategoryTargets(): Promise<ManualCategoryTargets> {
      return {
        directories: DEMO_DIRECTORIES.map(dirRow),
        apps: DEMO_APPS.map(appRow),
      };
    },
    async setManualCategory(scope: 'dir' | 'app', key: string, category: string): Promise<void> {
      const next = category.trim();
      if (next.length > 0 && !(ASSIGNABLE_CATEGORIES as readonly string[]).includes(next)) {
        throw new Error(`不支持的手动分类：${next}。`);
      }
      if (scope === 'dir') {
        if (!isValidDirPath(key)) {
          throw new Error('手动分类只支持一级或二级目录（如 G:\\data 或 G:\\data\\sub）。');
        }
        const ruleKey = `dir:${normalizeDirKey(key)}`;
        if (next.length === 0) rules.delete(ruleKey);
        else rules.set(ruleKey, next);
        return;
      }
      if (scope === 'app') {
        const trimmed = key.trim();
        if (trimmed.length === 0) throw new Error('应用标识不能为空。');
        const ruleKey = `app:${trimmed.toLowerCase()}`;
        if (next.length === 0) rules.delete(ruleKey);
        else rules.set(ruleKey, next);
        return;
      }
      throw new Error('不支持的手动分类范围。');
    },
  };
}
