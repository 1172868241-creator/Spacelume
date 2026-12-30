/**
 * 关联画板的示例内存实现（供 `createDemoApi()` 展开）。
 *
 * - 每次调用独立一份状态；读方法返回深拷贝，调用方改动不会污染内部状态；
 * - 中心必须是示例在线节点（volume + key 对应且路径一致），否则 reject 中文错误；
 * - 自动关系来自合成种子：含一个不确定依据（ink.psd）与一个离线/缺失节点（backup.zip）；
 * - `manual` / `confirm` / `hide` 写规则，`reset` 删除规则后回落到自动关系或移除；
 * - 校验口径与后端 `relations.rs` 对齐：manual 依据必填、同一对对象一行规则、非 reset 需在线索引核对。
 */
import type { RelationGraph, RelationHit, RelationNode, RelationRef } from './bindings';
import type { RelationLinkAction, SpacelumeApi } from './apiTypes';

export type DemoRelationsApi = Pick<SpacelumeApi, 'getRelations' | 'setRelationLink'>;

const CHANGED_CENTER = '该位置已变化或未在索引中，请刷新后重试。';
const CHANGED_LINK = '关联对象已变化，请刷新后重试。';
const MAX_REASON_CHARS = 180;
const DEFAULT_CONFIRM_REASON = '已核实关联。';
const DEFAULT_HIDE_REASON = '已由你排除。';
const MANUAL_RELATION_TYPE = '人工关联';
const DRIVE_PATH = /^[A-Za-z]:[\\/]/;

interface AutoSeed {
  otherVolume: string;
  otherKey: string;
  relationType: string;
  reason: string;
  source: string;
  incoming: boolean;
  uncertain: boolean;
}

interface LinkRule {
  action: 'manual' | 'confirm' | 'hide';
  reason: string;
  fromId: string;
  toId: string;
}

interface StoredLink {
  rule: LinkRule;
  seq: number;
}

function makeNode(
  volume: string,
  key: string,
  path: string,
  name: string,
  folder: boolean,
  kind: string,
  bytes: number,
  online = true,
  missing = false,
): RelationNode {
  return { volume, key, path, name, folder, kind, bytes, online, missing };
}

const DEMO_NODES: readonly RelationNode[] = [
  makeNode('E', 'aurora-csproj', 'E:\\Projects\\Aurora\\Aurora.csproj', 'Aurora.csproj', false, '项目', 18874),
  makeNode('E', 'aurora-assets', 'E:\\Projects\\Aurora\\Assets', 'Assets', true, '文件夹', 0),
  makeNode('E', 'aurora-shared', 'E:\\Projects\\Aurora\\Shared\\Shared.csproj', 'Shared.csproj', false, '项目', 4096),
  makeNode('F', 'aurora-cover', 'F:\\Design\\Aurora\\cover.xmp', 'cover.xmp', false, '照片', 2048),
  makeNode('F', 'aurora-paper', 'F:\\Design\\Aurora\\Textures\\paper.png', 'paper.png', false, '照片', 2_097_152),
  makeNode('F', 'aurora-ink', 'F:\\Design\\Aurora\\Textures\\ink.psd', 'ink.psd', false, '照片', 8_388_608),
  makeNode('G', 'aurora-backup', 'G:\\Archive\\Aurora\\backup.zip', 'backup.zip', false, '备份与归档', 0, false, true),
  makeNode('F', 'travel-bridge', 'F:\\Photos\\2026-西湖\\断桥.jpg', '断桥.jpg', false, '照片', 3_456_789),
  makeNode('G', 'travel-boat', 'G:\\Videos\\2026-西湖\\游船.mp4', '游船.mp4', false, '视频', 1_288_490_188),
  makeNode('G', 'notes-plan', 'G:\\Travel\\Notes\\行程.md', '行程.md', false, '文档', 1460),
  makeNode('G', 'notes-dir', 'G:\\Travel\\Notes', 'Notes', true, '文件夹', 0),
  makeNode('E', 'nebula-csproj', 'E:\\Projects\\Nebula\\Nebula.csproj', 'Nebula.csproj', false, '项目', 26890),
];

function seed(
  otherVolume: string,
  otherKey: string,
  relationType: string,
  reason: string,
  source: string,
  incoming: boolean,
  uncertain = false,
): AutoSeed {
  return { otherVolume, otherKey, relationType, reason, source, incoming, uncertain };
}

const DEMO_AUTO_LINKS: Readonly<Record<string, readonly AutoSeed[]>> = {
  'E\u0000aurora-csproj': [
    seed(
      'E',
      'aurora-shared',
      '项目依赖',
      'Aurora.csproj 通过 ProjectReference 引用 Shared.csproj。',
      'E:\\Projects\\Aurora\\Aurora.csproj',
      true,
    ),
    seed(
      'E',
      'aurora-assets',
      '资源目录',
      'Assets 位于项目目录下，存放贴图与构建资源。',
      'E:\\Projects\\Aurora\\Aurora.csproj',
      false,
    ),
    seed('F', 'aurora-paper', '贴图', '项目素材清单记录了这张贴图。', 'F:\\Design\\Aurora\\cover.xmp', false),
    seed(
      'F',
      'aurora-ink',
      '贴图',
      'XMP Ingredients 提到 ink.psd，但字段不完整，依据不确定。',
      'F:\\Design\\Aurora\\cover.xmp',
      false,
      true,
    ),
    seed(
      'G',
      'aurora-backup',
      '归档备份',
      '上次记录的归档备份位置，当前磁盘离线。',
      'G:\\Archive\\Aurora\\backup.zip',
      false,
    ),
  ],
  'E\u0000aurora-assets': [
    seed(
      'E',
      'aurora-csproj',
      '资源目录',
      'Assets 是 Aurora.csproj 所在项目的资源目录。',
      'E:\\Projects\\Aurora\\Assets',
      true,
    ),
  ],
  'E\u0000aurora-shared': [
    seed(
      'E',
      'aurora-csproj',
      '项目依赖',
      'Aurora.csproj 通过 ProjectReference 引用了 Shared.csproj。',
      'E:\\Projects\\Aurora\\Shared\\Shared.csproj',
      true,
    ),
  ],
  'F\u0000travel-bridge': [
    seed('G', 'notes-plan', '行程引用', '行程.md 在行程清单里引用了这张照片。', 'G:\\Travel\\Notes\\行程.md', true),
    seed(
      'G',
      'travel-boat',
      '同行程素材',
      '两张素材来自同一次西湖行程的相册。',
      'F:\\Photos\\2026-西湖\\断桥.jpg',
      false,
    ),
  ],
  'G\u0000travel-boat': [
    seed(
      'F',
      'travel-bridge',
      '同行程素材',
      '两段素材来自同一次西湖行程的记录。',
      'G:\\Videos\\2026-西湖\\游船.mp4',
      false,
    ),
    seed('G', 'notes-plan', '行程引用', '行程.md 在行程清单里引用了这段视频。', 'G:\\Travel\\Notes\\行程.md', true),
  ],
  'G\u0000notes-plan': [
    seed('F', 'travel-bridge', '行程引用', '行程.md 引用了断桥照片。', 'G:\\Travel\\Notes\\行程.md', false),
    seed('G', 'travel-boat', '行程引用', '行程.md 引用了游船视频。', 'G:\\Travel\\Notes\\行程.md', false),
  ],
};

function identity(volume: string, key: string): string {
  return `${volume}\u0000${key}`;
}

function pairKey(first: string, second: string): string {
  return first <= second ? `${first}\u0001${second}` : `${second}\u0001${first}`;
}

function sameText(a: string, b: string): boolean {
  return a.toLowerCase() === b.toLowerCase();
}

function sameRef(a: RelationRef, b: RelationRef): boolean {
  return (
    (sameText(a.volume, b.volume) && sameText(a.key, b.key)) ||
    sameText(a.path.replace(/\//g, '\\'), b.path.replace(/\//g, '\\'))
  );
}

function validRef(ref: RelationRef): boolean {
  return ref.volume.trim().length > 0 && ref.key.trim().length > 0 && DRIVE_PATH.test(ref.path);
}

function cleanReason(reason: string): string {
  let cleaned = '';
  for (const ch of reason) {
    const code = ch.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) continue;
    cleaned += ch;
  }
  return Array.from(cleaned.trim()).slice(0, MAX_REASON_CHARS).join('');
}

function cloneNode(node: RelationNode): RelationNode {
  return { ...node };
}

/**
 * 创建一份独立的关联示例内存状态。读方法返回的图、节点与命中均为副本。
 */
export function createDemoRelations(): DemoRelationsApi {
  const nodes: RelationNode[] = DEMO_NODES.map(cloneNode);
  const rules = new Map<string, StoredLink>();
  let ruleSeq = 0;

  function findNode(volume: string, key: string): RelationNode | undefined {
    return nodes.find((item) => sameText(item.volume, volume) && sameText(item.key, key));
  }

  function findNodeById(id: string): RelationNode | undefined {
    return nodes.find((item) => identity(item.volume, item.key) === id);
  }

  function onlineRefMatches(node: RelationNode, ref: RelationRef): boolean {
    return (
      node.online &&
      !node.missing &&
      node.folder === ref.folder &&
      sameText(node.path.replace(/\//g, '\\'), ref.path.replace(/\//g, '\\'))
    );
  }

  function buildGraph(volume: string, key: string, path: string): RelationGraph {
    const center = findNode(volume, key);
    if (
      center === undefined ||
      !center.online ||
      center.missing ||
      !sameText(center.path.replace(/\//g, '\\'), path.replace(/\//g, '\\'))
    ) {
      throw new Error(CHANGED_CENTER);
    }
    const centerId = identity(center.volume, center.key);
    const seeds = DEMO_AUTO_LINKS[centerId] ?? [];
    const visible: RelationHit[] = [];
    const hidden: RelationHit[] = [];
    const handled = new Set<string>();
    let sources = 0;
    let missingCount = 0;
    const unmatched: string[] = [];

    for (const item of seeds) {
      const other = findNode(item.otherVolume, item.otherKey);
      if (other === undefined) continue;
      const otherId = identity(other.volume, other.key);
      handled.add(otherId);
      if (item.source.length > 0) sources += 1;
      const stored = rules.get(pairKey(centerId, otherId));
      const base = {
        node: cloneNode(other),
        relation_type: item.relationType,
        source: item.source,
        incoming: item.incoming,
        missing: other.missing,
      };
      if (stored !== undefined && stored.rule.action === 'hide') {
        hidden.push({
          ...base,
          reason: stored.rule.reason,
          action: 'hide',
          uncertain: item.uncertain,
        });
        continue;
      }
      if (other.missing) {
        missingCount += 1;
        unmatched.push(other.path);
      }
      if (stored !== undefined && stored.rule.action === 'confirm') {
        visible.push({
          ...base,
          reason: stored.rule.reason,
          action: 'confirm',
          uncertain: false,
        });
      } else {
        visible.push({
          ...base,
          reason: item.reason,
          action: 'automatic',
          uncertain: item.uncertain,
        });
      }
    }

    const extraRules = [...rules.values()]
      .filter((stored) => stored.rule.fromId === centerId || stored.rule.toId === centerId)
      .sort((a, b) => a.seq - b.seq);
    for (const stored of extraRules) {
      const otherId = stored.rule.fromId === centerId ? stored.rule.toId : stored.rule.fromId;
      if (handled.has(otherId)) continue;
      const other = findNodeById(otherId);
      if (other === undefined) continue;
      if (stored.rule.action === 'manual') {
        visible.push({
          node: cloneNode(other),
          relation_type: MANUAL_RELATION_TYPE,
          reason: stored.rule.reason,
          source: '人工记录',
          incoming: false,
          action: 'manual',
          uncertain: false,
          missing: other.missing,
        });
      } else if (stored.rule.action === 'hide') {
        hidden.push({
          node: cloneNode(other),
          relation_type: '人工排除',
          reason: stored.rule.reason,
          source: '人工记录',
          incoming: false,
          action: 'hide',
          uncertain: false,
          missing: other.missing,
        });
      }
    }

    return {
      center: cloneNode(center),
      items: visible,
      hidden,
      sources,
      skipped: 0,
      limited: false,
      missing: missingCount,
      unmatched,
    };
  }

  return {
    async getRelations(volume: string, key: string, path: string): Promise<RelationGraph> {
      return buildGraph(volume, key, path);
    },

    async setRelationLink(
      center: RelationRef,
      other: RelationRef,
      action: RelationLinkAction,
      reason: string,
    ): Promise<void> {
      if (action !== 'manual' && action !== 'confirm' && action !== 'hide' && action !== 'reset') {
        throw new Error('不支持的关联操作。');
      }
      if (!validRef(center) || !validRef(other)) {
        throw new Error('请选择两个不同且身份明确的对象。');
      }
      if (sameRef(center, other)) {
        throw new Error('请选择两个不同的对象。');
      }
      const centerId = identity(center.volume, center.key);
      const otherId = identity(other.volume, other.key);
      const key = pairKey(centerId, otherId);
      if (action === 'reset') {
        rules.delete(key);
        return;
      }
      const cleaned = cleanReason(reason);
      let storedReason: string;
      if (action === 'manual') {
        if (cleaned.length === 0) throw new Error('请填写关联依据。');
        storedReason = cleaned;
      } else if (action === 'confirm') {
        storedReason = cleaned.length === 0 ? DEFAULT_CONFIRM_REASON : cleaned;
      } else {
        storedReason = cleaned.length === 0 ? DEFAULT_HIDE_REASON : cleaned;
      }
      const centerNode = findNode(center.volume, center.key);
      const otherNode = findNode(other.volume, other.key);
      if (
        centerNode === undefined ||
        otherNode === undefined ||
        !onlineRefMatches(centerNode, center) ||
        !onlineRefMatches(otherNode, other)
      ) {
        throw new Error(CHANGED_LINK);
      }
      ruleSeq += 1;
      // 同一对对象只保留一行规则（覆盖旧规则，但刷新顺序号让它排到后面）。
      rules.set(key, {
        seq: ruleSeq,
        rule: { action, reason: storedReason, fromId: centerId, toId: otherId },
      });
    },
  };
}
