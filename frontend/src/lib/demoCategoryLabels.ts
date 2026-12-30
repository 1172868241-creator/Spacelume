/**
 * 浏览器示例模式 / 单测用的手动改分类实现（内存状态，不写存储）。
 * 返回合成的一级/二级目录与应用（更深目录通过 `listManualCategoryChildren` 按需展开）；
 * 只记录本次页面会话的规则；示例总览统计是静态数据，不随之变化。
 */
import type { SpacelumeApi } from './apiTypes';
import type { CategoryAppRow, CategoryDirRow, ManualCategoryTargets } from './bindings';
import { ASSIGNABLE_CATEGORIES, MAX_MANUAL_DIR_DEPTH, manualDirDepth, normalizeDirKey } from './categoryLabels';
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
      {
        path: 'F:\\Games\\Steam',
        name: 'Steam',
        bytes: 6 * GIB,
        files: 80,
        autoCategory: '游戏',
        children: [
          {
            path: 'F:\\Games\\Steam\\steamapps',
            name: 'steamapps',
            bytes: 5500 * MIB,
            files: 70,
            autoCategory: '游戏',
            children: [
              {
                path: 'F:\\Games\\Steam\\steamapps\\common',
                name: 'common',
                bytes: 5300 * MIB,
                files: 68,
                autoCategory: '游戏',
                children: [
                  {
                    path: 'F:\\Games\\Steam\\steamapps\\common\\CS2',
                    name: 'CS2',
                    bytes: 3 * GIB,
                    files: 40,
                    autoCategory: '游戏',
                  },
                  {
                    path: 'F:\\Games\\Steam\\steamapps\\common\\ExtraDemo',
                    name: 'ExtraDemo',
                    bytes: 2.3 * GIB,
                    files: 28,
                    autoCategory: '游戏',
                  },
                ],
              },
            ],
          },
          {
            path: 'F:\\Games\\Steam\\downloading',
            name: 'downloading',
            bytes: 200 * MIB,
            files: 10,
            autoCategory: '游戏',
          },
        ],
      },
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

function isValidDirPath(path: string): boolean {
  const depth = manualDirDepth(path);
  return depth >= 1 && depth <= MAX_MANUAL_DIR_DEPTH;
}

function findSeed(path: string): DemoDirSeed | undefined {
  const key = normalizeDirKey(path);
  const walk = (seeds: readonly DemoDirSeed[]): DemoDirSeed | undefined => {
    for (const seed of seeds) {
      if (normalizeDirKey(seed.path) === key) return seed;
      const found = walk(seed.children ?? []);
      if (found !== undefined) return found;
    }
    return undefined;
  };
  return walk(DEMO_DIRECTORIES);
}

export function createDemoCategoryLabels(): Pick<
  SpacelumeApi,
  'listManualCategoryTargets' | 'listManualCategoryChildren' | 'setManualCategory'
> {
  const rules = new Map<string, string>();
  const dirManual = (path: string): string | undefined => rules.get(`dir:${normalizeDirKey(path)}`);
  // `withChildren` 只用于初始目标的一级行（附带二级行，二级行的 children 为空）；
  // 懒加载直接子目录与更深的层级始终只返回直接子行。
  const dirRow = (seed: DemoDirSeed, withChildren: boolean): CategoryDirRow => {
    const manual = dirManual(seed.path);
    return {
      path: seed.path,
      name: seed.name,
      bytes: seed.bytes,
      files: seed.files,
      auto_category: seed.autoCategory,
      ...(manual === undefined ? {} : { manual }),
      children: withChildren ? (seed.children ?? []).map((child) => dirRow(child, false)) : [],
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
  const dirRuleCount = (): number => [...rules.keys()].filter((key) => key.startsWith('dir:')).length;
  return {
    async listManualCategoryTargets(): Promise<ManualCategoryTargets> {
      return {
        directories: DEMO_DIRECTORIES.map((seed) => dirRow(seed, true)),
        apps: DEMO_APPS.map(appRow),
        manual_dir_count: dirRuleCount(),
      };
    },
    async listManualCategoryChildren(path: string): Promise<CategoryDirRow[]> {
      const key = normalizeDirKey(path);
      const depth = manualDirDepth(key);
      if (depth < 1 || depth >= MAX_MANUAL_DIR_DEPTH) {
        throw new Error('已是第 5 级目录，不能继续展开更深目录。');
      }
      const seed = findSeed(key);
      if (seed === undefined) return [];
      return (seed.children ?? []).map((child) => dirRow(child, false));
    },
    async setManualCategory(scope: 'dir' | 'app', key: string, category: string): Promise<void> {
      const next = category.trim();
      if (next.length > 0 && !(ASSIGNABLE_CATEGORIES as readonly string[]).includes(next)) {
        throw new Error(`不支持的手动分类：${next}。`);
      }
      if (scope === 'dir') {
        if (!isValidDirPath(key)) {
          throw new Error(
            `手动分类最多支持盘符根下第 1 至第 ${MAX_MANUAL_DIR_DEPTH} 级目录（如 G:\\data 或 E:\\SteamLibrary\\steamapps\\common\\游戏）。`,
          );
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
