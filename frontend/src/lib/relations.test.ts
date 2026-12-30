import { describe, expect, it } from 'vitest';
import type { RelationHit, RelationNode } from './bindings';
import {
  abbreviatePath,
  isHitDashed,
  isHitReady,
  isNodeReady,
  parentDirLabel,
  relationCardStateLabel,
  relationDirectionLabel,
  relationIdentity,
  relationRefOf,
  relationStatusOf,
  sameDisplayPath,
} from './relations';

function node(overrides: Partial<RelationNode> = {}): RelationNode {
  return {
    volume: 'E',
    key: 'k1',
    path: 'E:\\Projects\\Aurora\\Aurora.csproj',
    name: 'Aurora.csproj',
    folder: false,
    kind: '项目',
    bytes: 18874,
    online: true,
    missing: false,
    ...overrides,
  };
}

function hit(overrides: Partial<RelationHit> = {}): RelationHit {
  return {
    node: node(),
    relation_type: '程序归属',
    reason: '示例理由',
    source: 'E:\\Projects\\Aurora\\Aurora.csproj',
    incoming: false,
    action: 'automatic',
    uncertain: false,
    missing: false,
    ...overrides,
  };
}

describe('relations：路径展示辅助', () => {
  it('sameDisplayPath 忽略大小写、首尾空白与末尾斜杠', () => {
    expect(
      sameDisplayPath(
        'E:\\SteamLibrary\\steamapps\\shadercache\\730',
        'e:\\steamlibrary\\steamapps\\shadercache\\730\\',
      ),
    ).toBe(true);
    expect(
      sameDisplayPath('E:\\SteamLibrary\\steamapps\\shadercache\\730', 'E:\\SteamLibrary\\steamapps\\shadercache\\730'),
    ).toBe(true);
    expect(
      sameDisplayPath(
        'E:\\SteamLibrary\\steamapps\\shadercache\\730',
        'E:\\SteamLibrary\\steamapps\\workshop\\content\\730',
      ),
    ).toBe(false);
    expect(sameDisplayPath('E:\\A', 'F:\\A')).toBe(false);
  });

  it('parentDirLabel 取最后一段的上一段目录名；只有盘符/根或没有父目录段时返回空串', () => {
    expect(parentDirLabel('E:\\SteamLibrary\\steamapps\\shadercache\\730')).toBe('shadercache');
    expect(parentDirLabel('E:\\SteamLibrary\\steamapps\\workshop\\content\\730\\')).toBe('content');
    expect(parentDirLabel('F:\\Design\\Aurora\\Textures\\paper.png')).toBe('Textures');
    expect(parentDirLabel('C:\\folder')).toBe('');
    expect(parentDirLabel('E:\\')).toBe('');
    expect(parentDirLabel('')).toBe('');
  });

  it('abbreviatePath 中间省略并保留盘符与末尾完整目录段', () => {
    expect(abbreviatePath('E:\\SteamLibrary\\steamapps\\shadercache\\730')).toBe('E:\\…\\shadercache\\730');
    expect(abbreviatePath('E:\\SteamLibrary\\steamapps\\workshop\\content\\730')).toBe('E:\\…\\workshop\\content\\730');
    expect(abbreviatePath('E:\\Projects\\Aurora\\Shared\\Shared.csproj')).toBe('E:\\…\\Shared\\Shared.csproj');
    expect(abbreviatePath('E:\\Projects\\Aurora\\Aurora.csproj')).toBe('E:\\…\\Aurora\\Aurora.csproj');
    // 省略结果不超过给定上限，且保留末尾目录段。
    expect(abbreviatePath('E:\\SteamLibrary\\steamapps\\shadercache\\730', 24)).toBe('E:\\…\\shadercache\\730');
    expect(abbreviatePath('E:\\SteamLibrary\\steamapps\\shadercache\\730').length).toBeLessThanOrEqual(30);
  });

  it('abbreviatePath 对短路径、≤2 段路径、过小上限与容不下的末段保持安全', () => {
    // 本身不超长 → 原样返回。
    expect(abbreviatePath('E:\\Projects\\Aurora')).toBe('E:\\Projects\\Aurora');
    // ≤2 段没有可省略的中间目录 → 原样返回。
    expect(abbreviatePath('E:\\VeryLongDirectoryNameThatExceedsThirtyCharacters')).toBe(
      'E:\\VeryLongDirectoryNameThatExceedsThirtyCharacters',
    );
    const shortDir = 'E:\\OnlyOneLongDirectoryNameHere';
    expect(abbreviatePath(shortDir)).toBe(shortDir);
    // 上限过小（<12）→ 原样返回。
    const longPath = 'E:\\SteamLibrary\\steamapps\\shadercache\\730';
    expect(abbreviatePath(longPath, 8)).toBe(longPath);
    // 预算容不下完整末段 → 末尾截取并带省略号，结果仍不超过上限。
    const squeezed = abbreviatePath('E:\\a\\b\\verylongname', 13);
    expect(squeezed).toBe('E:\\…\\longname');
    expect(squeezed.length).toBeLessThanOrEqual(13);
  });
});

describe('relations：节点/命中判定与展示口径', () => {
  it('节点与命中的就绪判定：离线/缺失不可操作', () => {
    expect(isNodeReady(node())).toBe(true);
    expect(isNodeReady(node({ online: false }))).toBe(false);
    expect(isNodeReady(node({ missing: true }))).toBe(false);
    expect(isHitReady(hit())).toBe(true);
    expect(isHitReady(hit({ missing: true }))).toBe(false);
    expect(isHitReady(hit({ node: node({ online: false }) }))).toBe(false);
  });

  it('连线方向文案与状态徽章口径', () => {
    expect(relationDirectionLabel('程序归属', false)).toBe('程序归属 →');
    expect(relationDirectionLabel('项目依赖', true)).toBe('← 项目依赖');
    expect(relationDirectionLabel('   ', false)).toBe('关联 →');
    expect(relationStatusOf(hit())).toEqual({ label: '有记录', tone: 'automatic' });
    expect(relationStatusOf(hit({ action: 'manual' })).label).toBe('人工添加');
    expect(relationStatusOf(hit({ action: 'confirm' }))).toEqual({ label: '已确认', tone: 'confirmed' });
    // 状态优先级：待核实高于人工确认（仍有不确定字段时先提示待核实）。
    expect(relationStatusOf(hit({ action: 'confirm', uncertain: true }))).toEqual({
      label: '待核实',
      tone: 'uncertain',
    });
    expect(relationCardStateLabel(hit({ uncertain: true }))).toBe('待核实');
    expect(relationCardStateLabel(hit({ missing: true }))).toBe('未找到');
    expect(relationCardStateLabel(hit({ node: node({ online: false }) }))).toBe('磁盘离线');
    expect(relationCardStateLabel(hit())).toBeNull();
    expect(isHitDashed(hit())).toBe(false);
    expect(isHitDashed(hit({ uncertain: true }))).toBe(true);
    expect(isHitDashed(hit({ missing: true }))).toBe(true);
  });

  it('relationIdentity 由 volume + key 组成，relationRefOf 保留路径与目录标记', () => {
    expect(relationIdentity(node())).toBe('E\u0000k1');
    expect(relationIdentity(node({ volume: 'F', key: 'k1' }))).not.toBe(relationIdentity(node()));
    expect(relationRefOf(node({ folder: true, path: 'E:\\Projects\\Aurora' }))).toEqual({
      volume: 'E',
      key: 'k1',
      path: 'E:\\Projects\\Aurora',
      folder: true,
    });
  });
});
