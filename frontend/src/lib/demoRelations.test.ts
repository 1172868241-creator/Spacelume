import { describe, expect, it } from 'vitest';
import { createDemoApi } from './data';
import type { RelationGraph, RelationHit, RelationNode, RelationRef } from './data';

function refOf(value: Pick<RelationNode, 'volume' | 'key' | 'path' | 'folder'>): RelationRef {
  return { volume: value.volume, key: value.key, path: value.path, folder: value.folder };
}

function hitNamed(graph: RelationGraph, name: string): RelationHit {
  const hit = [...graph.items, ...graph.hidden].find((item) => item.node.name === name);
  if (hit === undefined) throw new Error(`缺少关联节点：${name}`);
  return hit;
}

const AURORA = { volume: 'E', key: 'aurora-csproj', path: 'E:\\Projects\\Aurora\\Aurora.csproj' };
const NEBULA = { volume: 'E', key: 'nebula-csproj', path: 'E:\\Projects\\Nebula\\Nebula.csproj', folder: false };

async function auroraGraph(api: ReturnType<typeof createDemoApi>): Promise<RelationGraph> {
  return api.getRelations(AURORA.volume, AURORA.key, AURORA.path);
}

describe('示例关联内存实现（createDemoApi）', () => {
  it('自动关系：项目素材中心含不确定与离线节点；旅行素材中心有入/出边；无关系成员返回空图', async () => {
    const api = createDemoApi();
    const graph = await auroraGraph(api);
    expect(graph.center).toMatchObject({
      volume: 'E',
      key: 'aurora-csproj',
      path: 'E:\\Projects\\Aurora\\Aurora.csproj',
      name: 'Aurora.csproj',
      folder: false,
      online: true,
      missing: false,
    });
    expect(graph.items.map((item) => item.node.name)).toEqual([
      'Shared.csproj',
      'Assets',
      'paper.png',
      'ink.psd',
      'backup.zip',
    ]);
    expect(hitNamed(graph, 'Shared.csproj')).toMatchObject({
      relation_type: '项目依赖',
      incoming: true,
      action: 'automatic',
      uncertain: false,
      missing: false,
    });
    expect(hitNamed(graph, 'Shared.csproj').node.online).toBe(true);
    expect(hitNamed(graph, 'paper.png')).toMatchObject({
      relation_type: '贴图',
      incoming: false,
      action: 'automatic',
      uncertain: false,
    });
    expect(hitNamed(graph, 'ink.psd')).toMatchObject({ incoming: false, uncertain: true, missing: false });
    const backup = hitNamed(graph, 'backup.zip');
    expect(backup).toMatchObject({ missing: true, uncertain: false, relation_type: '归档备份' });
    expect(backup.node).toMatchObject({ online: false, missing: true, bytes: 0, volume: 'G' });
    expect(graph.hidden).toEqual([]);
    expect(graph.sources).toBeGreaterThan(0);
    expect(graph.skipped).toBe(0);
    expect(graph.limited).toBe(false);
    expect(graph.missing).toBe(1);
    expect(graph.unmatched).toEqual(['G:\\Archive\\Aurora\\backup.zip']);

    const cover = await api.getRelations('F', 'aurora-cover', 'F:\\Design\\Aurora\\cover.xmp');
    expect(cover.center.name).toBe('cover.xmp');
    expect(cover.items).toEqual([]);
    expect(cover.hidden).toEqual([]);
    expect(cover.missing).toBe(0);

    const bridge = await api.getRelations('F', 'travel-bridge', 'F:\\Photos\\2026-西湖\\断桥.jpg');
    expect(bridge.items.map((item) => item.node.name)).toEqual(['行程.md', '游船.mp4']);
    expect(hitNamed(bridge, '行程.md').incoming).toBe(true);
    expect(hitNamed(bridge, '游船.mp4').incoming).toBe(false);

    const boat = await api.getRelations('G', 'travel-boat', 'G:\\Videos\\2026-西湖\\游船.mp4');
    expect(boat.items.map((item) => item.node.name)).toEqual(['断桥.jpg', '行程.md']);

    // Windows 路径与卷标识大小写不敏感
    await expect(api.getRelations('e', 'AURORA-CSPROJ', 'e:\\projects\\aurora\\aurora.csproj')).resolves.toMatchObject({
      center: { key: 'aurora-csproj', name: 'Aurora.csproj' },
    });
  });

  it('getRelations：中心不存在 / 路径不一致 / 离线或缺失成员均 reject 中文错误，不返回无关图', async () => {
    const api = createDemoApi();
    const message = '该位置已变化或未在索引中，请刷新后重试。';
    await expect(api.getRelations('E', 'no-such', 'E:\\No\\Such.txt')).rejects.toThrow(message);
    await expect(api.getRelations('Q', 'aurora-csproj', AURORA.path)).rejects.toThrow(message);
    await expect(api.getRelations('E', 'aurora-csproj', 'E:\\Projects\\Aurora\\Moved.csproj')).rejects.toThrow(message);
    await expect(api.getRelations('G', 'aurora-backup', 'G:\\Archive\\Aurora\\backup.zip')).rejects.toThrow(message);
    await expect(api.getRelations('F', 'aurora-missing', 'F:\\Design\\Aurora\\missing.png')).rejects.toThrow(message);
    await expect(api.getRelations('', 'aurora-csproj', AURORA.path)).rejects.toThrow(message);
  });

  it('manual：依据必填、对象/引用校验、成功进入 items；每次 createDemoApi 状态独立；读写副本隔离', async () => {
    const api = createDemoApi();
    const otherApi = createDemoApi();
    const graph = await auroraGraph(api);
    const centerRef = refOf(graph.center);

    await expect(api.setRelationLink(centerRef, NEBULA, 'manual', '   ')).rejects.toThrow('请填写关联依据。');
    await expect(api.setRelationLink(centerRef, NEBULA, 'manual', '')).rejects.toThrow('请填写关联依据。');
    await expect(api.setRelationLink(centerRef, centerRef, 'manual', '同一对象')).rejects.toThrow(
      '请选择两个不同的对象。',
    );
    await expect(api.setRelationLink({ ...centerRef, volume: ' ' }, NEBULA, 'manual', '依据')).rejects.toThrow(
      '请选择两个不同且身份明确的对象。',
    );
    await expect(
      api.setRelationLink(centerRef, { ...NEBULA, path: '相对路径\\Nebula.csproj' }, 'manual', '依据'),
    ).rejects.toThrow('请选择两个不同且身份明确的对象。');
    // 不存在的对象无法在当前在线索引核对
    await expect(
      api.setRelationLink(
        centerRef,
        { volume: 'E', key: 'ghost', path: 'E:\\Ghost.txt', folder: false },
        'manual',
        '依据',
      ),
    ).rejects.toThrow('关联对象已变化，请刷新后重试。');
    // 路径或目录位与索引不一致同样视为对象已变化
    await expect(
      api.setRelationLink(centerRef, { ...NEBULA, path: 'E:\\Projects\\Nebula\\Moved.csproj' }, 'manual', '依据'),
    ).rejects.toThrow('关联对象已变化，请刷新后重试。');
    await expect(api.setRelationLink(centerRef, { ...NEBULA, folder: true }, 'manual', '依据')).rejects.toThrow(
      '关联对象已变化，请刷新后重试。',
    );

    const reason = '项目之间共享贴图与构建配置';
    await expect(api.setRelationLink(centerRef, NEBULA, 'manual', `  ${reason}  `)).resolves.toBeUndefined();
    const after = await auroraGraph(api);
    const manual = hitNamed(after, 'Nebula.csproj');
    expect(manual).toMatchObject({
      relation_type: '人工关联',
      reason,
      source: '人工记录',
      action: 'manual',
      incoming: false,
      uncertain: false,
      missing: false,
    });
    expect(manual.node).toMatchObject({ volume: 'E', key: 'nebula-csproj', folder: false, bytes: 26890, online: true });
    expect(after.items).toHaveLength(6);

    // 独立状态：另一份 createDemoApi 看不到这条人工记录
    expect((await auroraGraph(otherApi)).items.some((item) => item.node.key === 'nebula-csproj')).toBe(false);

    // 读副本隔离：改动返回值不污染内部状态
    const shared = hitNamed(after, 'Shared.csproj');
    shared.node.name = '被调用方修改';
    shared.reason = '被调用方修改';
    after.items.push(shared);
    const again = await auroraGraph(api);
    expect(again.items).toHaveLength(6);
    expect(hitNamed(again, 'Shared.csproj').node.name).toBe('Shared.csproj');
    expect(hitNamed(again, 'Shared.csproj').reason).not.toBe('被调用方修改');

    // 依据超长按 180 字符截断
    const notesRef: RelationRef = { volume: 'G', key: 'notes-dir', path: 'G:\\Travel\\Notes', folder: true };
    await api.setRelationLink(centerRef, notesRef, 'manual', '长'.repeat(300));
    const notes = hitNamed(await auroraGraph(api), 'Notes');
    expect(Array.from(notes.reason)).toHaveLength(180);
    expect(notes.node.folder).toBe(true);
  });

  it('confirm：补充依据并清除不确定标记；空依据使用「已核实关联。」；离线节点不可确认/排除', async () => {
    const api = createDemoApi();
    const graph = await auroraGraph(api);
    const centerRef = refOf(graph.center);
    const ink = hitNamed(graph, 'ink.psd');
    await api.setRelationLink(centerRef, refOf(ink.node), 'confirm', '  确认来自同一设计源文件  ');
    const inkAfter = hitNamed(await auroraGraph(api), 'ink.psd');
    expect(inkAfter).toMatchObject({
      action: 'confirm',
      reason: '确认来自同一设计源文件',
      uncertain: false,
      relation_type: '贴图',
      incoming: false,
    });

    const paper = hitNamed(graph, 'paper.png');
    await api.setRelationLink(centerRef, refOf(paper.node), 'confirm', '');
    expect(hitNamed(await auroraGraph(api), 'paper.png')).toMatchObject({
      action: 'confirm',
      reason: '已核实关联。',
    });

    const backup = hitNamed(graph, 'backup.zip');
    await expect(api.setRelationLink(centerRef, refOf(backup.node), 'confirm', '')).rejects.toThrow(
      '关联对象已变化，请刷新后重试。',
    );
    await expect(api.setRelationLink(centerRef, refOf(backup.node), 'hide', '')).rejects.toThrow(
      '关联对象已变化，请刷新后重试。',
    );
    await expect(api.setRelationLink(centerRef, refOf(backup.node), 'manual', '离线')).rejects.toThrow(
      '关联对象已变化，请刷新后重试。',
    );
    // reset 不核对索引：对离线节点的 reset 是成功的幂等操作
    await expect(api.setRelationLink(centerRef, refOf(backup.node), 'reset', '')).resolves.toBeUndefined();
  });

  it('hide：进入 hidden 不再出现在 items；空依据记为「已由你排除。」；reset 恢复自动关系且幂等', async () => {
    const api = createDemoApi();
    const graph = await auroraGraph(api);
    const centerRef = refOf(graph.center);
    const shared = hitNamed(graph, 'Shared.csproj');

    await api.setRelationLink(centerRef, refOf(shared.node), 'hide', '');
    const hiddenGraph = await auroraGraph(api);
    expect(hiddenGraph.items.some((item) => item.node.key === 'aurora-shared')).toBe(false);
    expect(hiddenGraph.items).toHaveLength(4);
    expect(hiddenGraph.hidden).toHaveLength(1);
    expect(hitNamed(hiddenGraph, 'Shared.csproj')).toMatchObject({
      action: 'hide',
      reason: '已由你排除。',
      relation_type: '项目依赖',
      incoming: true,
      source: shared.source,
    });

    await api.setRelationLink(centerRef, refOf(shared.node), 'reset', '');
    await api.setRelationLink(centerRef, refOf(shared.node), 'reset', '');
    const restored = await auroraGraph(api);
    expect(hitNamed(restored, 'Shared.csproj')).toMatchObject({
      action: 'automatic',
      reason: shared.reason,
      incoming: true,
      uncertain: false,
    });
    expect(restored.hidden).toEqual([]);
    expect(restored.items).toHaveLength(5);

    // 自定义排除原因覆盖默认值；对同一对对象再次写规则覆盖旧规则
    await api.setRelationLink(centerRef, refOf(shared.node), 'hide', '重复线索');
    expect(hitNamed(await auroraGraph(api), 'Shared.csproj')).toMatchObject({ action: 'hide', reason: '重复线索' });
  });

  it('reset 删除人工规则后邻居从 items 移除；从对端中心可见同一人工关系；对象变化时写操作 reject', async () => {
    const api = createDemoApi();
    const graph = await auroraGraph(api);
    const centerRef = refOf(graph.center);
    await api.setRelationLink(centerRef, NEBULA, 'manual', '共享素材');

    const nebulaGraph = await api.getRelations(NEBULA.volume, NEBULA.key, NEBULA.path);
    expect(hitNamed(nebulaGraph, 'Aurora.csproj')).toMatchObject({
      action: 'manual',
      relation_type: '人工关联',
      reason: '共享素材',
      incoming: false,
    });

    await api.setRelationLink(centerRef, NEBULA, 'reset', '');
    const after = await auroraGraph(api);
    expect(after.items.some((item) => item.node.key === 'nebula-csproj')).toBe(false);
    expect(after.items).toHaveLength(5);

    // 中心路径已变化（对象核对失败）
    await expect(
      api.setRelationLink({ ...centerRef, path: 'E:\\Projects\\Aurora\\Changed.csproj' }, NEBULA, 'hide', ''),
    ).rejects.toThrow('关联对象已变化，请刷新后重试。');
  });
});
