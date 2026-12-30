/**
 * 合集 / 引用文档的示例内存实现（供 `createDemoApi()` 展开）。
 *
 * - 每次调用独立一份状态，测试之间不共享；
 * - 只记录合成候选与成员位置（不复制、不移动任何真实文件）；
 * - 名称校验与后端一致：trim、1..=80 字符、不含控制字符、不区分大小写重名拒绝；
 * - 引用解析只对 `.csproj` / `.vbproj` / `.fsproj` / `.xmp` 返回示例报告，其余返回 null。
 */
import type {
  CollectionCandidate,
  CollectionDetail,
  CollectionMember,
  CollectionSummary,
  ReferenceReport,
} from './bindings';
import type { SpacelumeApi } from './apiTypes';

export type DemoCollectionsApi = Pick<
  SpacelumeApi,
  | 'listCollections'
  | 'getCollection'
  | 'createCollection'
  | 'renameCollection'
  | 'dissolveCollection'
  | 'addCollectionMembers'
  | 'removeCollectionMember'
  | 'searchCollectionCandidates'
  | 'getFileReferences'
>;

interface DemoCollection {
  id: string;
  name: string;
  members: CollectionMember[];
}

const MAX_NAME_CHARS = 80;
const DEFAULT_CANDIDATE_LIMIT = 60;
const MAX_CANDIDATE_LIMIT = 100;

function presentMember(
  volume: string,
  key: string,
  path: string,
  name: string,
  kind: string,
  bytes: number,
  state = 'present',
  stateLabel = '',
  ready = true,
  folder = false,
): CollectionMember {
  return { volume, key, path, name, folder, kind, bytes, state, state_label: stateLabel, ready };
}

function initialCollections(): DemoCollection[] {
  return [
    {
      id: 'demo-projects',
      name: '项目素材',
      members: [
        presentMember('E', 'aurora-csproj', 'E:\\Projects\\Aurora\\Aurora.csproj', 'Aurora.csproj', '项目', 18874),
        presentMember(
          'E',
          'aurora-assets',
          'E:\\Projects\\Aurora\\Assets',
          'Assets',
          '文件夹',
          0,
          'present',
          '',
          true,
          true,
        ),
        presentMember(
          'F',
          'aurora-cover',
          'F:\\Design\\Aurora\\cover.xmp',
          'cover.xmp',
          '照片',
          2048,
          'moved',
          '位置已更新',
        ),
        presentMember(
          'G',
          'aurora-backup',
          'G:\\Archive\\Aurora\\backup.zip',
          'backup.zip',
          '备份与归档',
          0,
          'offline',
          '磁盘离线',
          false,
        ),
        presentMember(
          'E',
          'aurora-readme',
          'E:\\Projects\\Aurora\\docs\\readme.md',
          'readme.md',
          '文档',
          0,
          'unindexed',
          '等待核对磁盘',
          false,
        ),
        presentMember(
          'F',
          'aurora-missing',
          'F:\\Design\\Aurora\\missing.png',
          'missing.png',
          '照片',
          0,
          'missing',
          '未找到原件',
          false,
        ),
      ],
    },
    {
      id: 'demo-travel',
      name: '旅行素材',
      members: [
        presentMember('F', 'travel-bridge', 'F:\\Photos\\2026-西湖\\断桥.jpg', '断桥.jpg', '照片', 3_456_789),
        presentMember('G', 'travel-boat', 'G:\\Videos\\2026-西湖\\游船.mp4', '游船.mp4', '视频', 1_288_490_188),
      ],
    },
    {
      id: 'demo-inbox',
      name: '待整理',
      members: [],
    },
  ];
}

/** 合成候选池（静态、非真实磁盘检索）；与预置合集的成员有交集，便于演示“重复项跳过”。 */
const DEMO_CANDIDATES: readonly CollectionCandidate[] = [
  {
    volume: 'E',
    key: 'aurora-csproj',
    path: 'E:\\Projects\\Aurora\\Aurora.csproj',
    name: 'Aurora.csproj',
    folder: false,
    kind: '项目',
    bytes: 18874,
  },
  {
    volume: 'E',
    key: 'aurora-assets',
    path: 'E:\\Projects\\Aurora\\Assets',
    name: 'Assets',
    folder: true,
    kind: '文件夹',
    bytes: 0,
  },
  {
    volume: 'E',
    key: 'nebula-csproj',
    path: 'E:\\Projects\\Nebula\\Nebula.csproj',
    name: 'Nebula.csproj',
    folder: false,
    kind: '项目',
    bytes: 26890,
  },
  {
    volume: 'F',
    key: 'aurora-cover',
    path: 'F:\\Design\\Aurora\\cover.xmp',
    name: 'cover.xmp',
    folder: false,
    kind: '照片',
    bytes: 2048,
  },
  {
    volume: 'F',
    key: 'travel-bridge',
    path: 'F:\\Photos\\2026-西湖\\断桥.jpg',
    name: '断桥.jpg',
    folder: false,
    kind: '照片',
    bytes: 3_456_789,
  },
  {
    volume: 'G',
    key: 'notes-dir',
    path: 'G:\\Travel\\Notes',
    name: 'Notes',
    folder: true,
    kind: '文件夹',
    bytes: 0,
  },
  {
    volume: 'G',
    key: 'notes-plan',
    path: 'G:\\Travel\\Notes\\行程.md',
    name: '行程.md',
    folder: false,
    kind: '文档',
    bytes: 1460,
  },
  {
    volume: 'G',
    key: 'aurora-backup',
    path: 'G:\\Archive\\Aurora\\backup.zip',
    name: 'backup.zip',
    folder: false,
    kind: '备份与归档',
    bytes: 5_368_709_120,
  },
];

function hasControlCharacter(text: string): boolean {
  for (const ch of text) {
    const code = ch.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true;
  }
  return false;
}

/** 校验合集名称并返回 trim 后的值；不符合后端规则时抛出中文错误。 */
function normalizeName(name: string): string {
  const trimmed = name.trim();
  if (trimmed.length === 0) throw new Error('合集名称不能为空');
  if (Array.from(trimmed).length > MAX_NAME_CHARS) throw new Error('合集名称不能超过 80 个字符');
  if (hasControlCharacter(trimmed)) throw new Error('合集名称不能包含控制字符');
  return trimmed;
}

function memberIdentity(volume: string, key: string): string {
  return `${volume}\u0000${key}`;
}

function cloneMember(member: CollectionMember): CollectionMember {
  return { ...member };
}

function summarize(collection: DemoCollection): CollectionSummary {
  const volumes = new Set(collection.members.map((member) => member.volume));
  return {
    id: collection.id,
    name: collection.name,
    count: collection.members.length,
    volumes: volumes.size,
  };
}

function detailOf(collection: DemoCollection): CollectionDetail {
  return { ...summarize(collection), members: collection.members.map(cloneMember) };
}

function cloneCandidate(candidate: CollectionCandidate): CollectionCandidate {
  return { ...candidate };
}

function csprojReport(): ReferenceReport {
  return {
    format: 'CSPROJ',
    note: '',
    incomplete: false,
    truncated: false,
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
        path: 'E:\\Projects\\Aurora\\Libs\\Newtonsoft.Json.dll',
        document: '',
        instance: '',
        reference_type: '项目依赖',
        field: 'MSBuild · HintPath',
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
    ],
  };
}

function xmpReport(): ReferenceReport {
  return {
    format: 'XMP',
    note: '',
    incomplete: false,
    truncated: false,
    tools: ['Adobe Photoshop', 'Adobe Camera Raw'],
    references: [
      {
        path: 'F:\\Design\\Aurora\\Textures\\paper.png',
        document: '',
        instance: '',
        reference_type: '共同素材',
        field: 'XMP · Ingredients',
        absolute: true,
      },
      {
        path: 'F:\\Design\\Aurora\\Textures\\ink.psd',
        document: '',
        instance: '',
        reference_type: '贴图',
        field: 'XMP · Ingredients',
        absolute: true,
      },
    ],
  };
}

/**
 * 创建一份独立的合集内存状态。所有读方法返回副本，调用方修改返回值不会影响内部状态。
 */
export function createDemoCollections(): DemoCollectionsApi {
  let collections = initialCollections();
  let nextId = 1;

  function findCollection(id: string): DemoCollection {
    const collection = collections.find((item) => item.id === id);
    if (collection === undefined) throw new Error('未找到该合集');
    return collection;
  }

  function ensureUniqueName(name: string, exceptId: string | null): void {
    const folded = name.toLowerCase();
    const clash = collections.some((item) => item.id !== exceptId && item.name.toLowerCase() === folded);
    if (clash) throw new Error('已有同名合集');
  }

  /** 修改后把合集移到最前（与后端“按修改时间倒序”的列表口径一致）。 */
  function touch(collection: DemoCollection): void {
    collections = [collection, ...collections.filter((item) => item.id !== collection.id)];
  }

  return {
    async listCollections(): Promise<CollectionSummary[]> {
      return collections.map(summarize);
    },

    async getCollection(id: string): Promise<CollectionDetail> {
      return detailOf(findCollection(id));
    },

    async createCollection(name: string): Promise<CollectionSummary> {
      const trimmed = normalizeName(name);
      ensureUniqueName(trimmed, null);
      const id = `demo-col-${nextId}`;
      nextId += 1;
      const created: DemoCollection = { id, name: trimmed, members: [] };
      collections = [created, ...collections];
      return summarize(created);
    },

    async renameCollection(id: string, name: string): Promise<CollectionSummary> {
      const collection = findCollection(id);
      const trimmed = normalizeName(name);
      ensureUniqueName(trimmed, id);
      collection.name = trimmed;
      touch(collection);
      return summarize(collection);
    },

    async dissolveCollection(id: string): Promise<void> {
      findCollection(id);
      collections = collections.filter((item) => item.id !== id);
    },

    async addCollectionMembers(id: string, items: CollectionCandidate[]): Promise<number> {
      const collection = findCollection(id);
      const existing = new Set(collection.members.map((member) => memberIdentity(member.volume, member.key)));
      let added = 0;
      for (const item of items) {
        const identity = memberIdentity(item.volume, item.key);
        if (existing.has(identity)) continue;
        existing.add(identity);
        collection.members.push({
          ...cloneCandidate(item),
          state: 'present',
          state_label: '',
          ready: true,
        });
        added += 1;
      }
      if (added > 0) touch(collection);
      return added;
    },

    async removeCollectionMember(id: string, volume: string, key: string): Promise<boolean> {
      const collection = findCollection(id);
      const identity = memberIdentity(volume, key);
      const index = collection.members.findIndex((member) => memberIdentity(member.volume, member.key) === identity);
      if (index < 0) return false;
      collection.members.splice(index, 1);
      touch(collection);
      return true;
    },

    async searchCollectionCandidates(query: string, limit?: number): Promise<CollectionCandidate[]> {
      const normalized = query.trim().toLowerCase();
      if (normalized.length === 0) throw new Error('搜索关键词不能为空');
      const raw = limit === undefined ? DEFAULT_CANDIDATE_LIMIT : Math.trunc(limit);
      const cap = Math.min(Math.max(Number.isFinite(raw) ? raw : DEFAULT_CANDIDATE_LIMIT, 0), MAX_CANDIDATE_LIMIT);
      return DEMO_CANDIDATES.filter(
        (item) => item.name.toLowerCase().includes(normalized) || item.path.toLowerCase().includes(normalized),
      )
        .slice(0, cap)
        .map(cloneCandidate);
    },

    async getFileReferences(path: string): Promise<ReferenceReport | null> {
      const lower = path.toLowerCase();
      if (lower.endsWith('.csproj') || lower.endsWith('.vbproj') || lower.endsWith('.fsproj')) {
        return csprojReport();
      }
      if (lower.endsWith('.xmp')) return xmpReport();
      return null;
    },
  };
}
