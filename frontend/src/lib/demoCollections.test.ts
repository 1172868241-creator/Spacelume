import { describe, expect, it } from 'vitest';
import { createDemoApi, type CollectionCandidate } from './data';

function first<T>(items: readonly T[], what: string): T {
  const item = items[0];
  if (item === undefined) throw new Error(`缺少 ${what}`);
  return item;
}

describe('示例合集 / 引用文档内存实现（createDemoApi）', () => {
  it('初始合集：项目素材 / 旅行素材 / 待整理；含多种成员状态；每次新建 demo API 状态独立', async () => {
    const a = createDemoApi();
    const b = createDemoApi();

    const list = await a.listCollections();
    expect(list.map((item) => item.name)).toEqual(['项目素材', '旅行素材', '待整理']);
    const projects = first(list, '项目素材');
    expect(projects).toMatchObject({ id: 'demo-projects', count: 6, volumes: 3 });
    expect(list[1]).toMatchObject({ name: '旅行素材', count: 2, volumes: 2 });
    expect(list[2]).toMatchObject({ name: '待整理', count: 0, volumes: 0 });

    const detail = await a.getCollection('demo-projects');
    expect(detail.members.map((item) => item.name)).toEqual([
      'Aurora.csproj',
      'Assets',
      'cover.xmp',
      'backup.zip',
      'readme.md',
      'missing.png',
    ]);
    expect(new Set(detail.members.map((item) => item.state))).toEqual(
      new Set(['present', 'moved', 'offline', 'unindexed', 'missing']),
    );
    const moved = detail.members.find((item) => item.state === 'moved');
    expect(moved).toMatchObject({ state_label: '位置已更新', ready: true });
    const offline = detail.members.find((item) => item.state === 'offline');
    expect(offline).toMatchObject({ state_label: '磁盘离线', ready: false });
    const folder = detail.members.find((item) => item.folder);
    expect(folder).toMatchObject({ name: 'Assets', ready: true, bytes: 0 });

    // A 新建/解散不影响 B；B 仍保留初始三份合集。
    await a.createCollection('只在 A');
    await a.dissolveCollection('demo-inbox');
    expect((await b.listCollections()).map((item) => item.name)).toEqual(['项目素材', '旅行素材', '待整理']);
    expect((await a.listCollections()).some((item) => item.name === '只在 A')).toBe(true);

    // 读方法返回副本：改动返回值不会污染内存状态。
    detail.members.push({ ...first(detail.members, '成员'), path: 'E:\\改动' });
    expect((await a.getCollection('demo-projects')).members).toHaveLength(6);
    await expect(a.getCollection('missing')).rejects.toThrow('未找到该合集');
  });

  it('createCollection / renameCollection：trim、唯一性（不区分大小写）、1..80 字符与控制字符校验', async () => {
    const api = createDemoApi();
    const created = await api.createCollection('  新合集  ');
    expect(created).toMatchObject({ name: '新合集', count: 0, volumes: 0 });
    expect((await api.listCollections())[0]?.id).toBe(created.id);

    await expect(api.createCollection('新合集')).rejects.toThrow('已有同名合集');
    const alpha = await api.createCollection('Alpha');
    await expect(api.createCollection('alpha')).rejects.toThrow('已有同名合集');
    await expect(api.createCollection('   ')).rejects.toThrow('合集名称不能为空');
    await expect(api.createCollection('a'.repeat(81))).rejects.toThrow('合集名称不能超过 80 个字符');
    await expect(api.createCollection('坏\u0001名字')).rejects.toThrow('合集名称不能包含控制字符');
    expect((await api.createCollection('a'.repeat(80))).name).toHaveLength(80);

    const renamed = await api.renameCollection(created.id, '改名后');
    expect(renamed).toMatchObject({ id: created.id, name: '改名后' });
    await expect(api.renameCollection(created.id, 'alpha')).rejects.toThrow('已有同名合集');
    await expect(api.renameCollection('missing', '名字')).rejects.toThrow('未找到该合集');
    await expect(api.renameCollection(alpha.id, '')).rejects.toThrow('合集名称不能为空');
    await expect(api.renameCollection(alpha.id, 'ALPHA')).resolves.toMatchObject({ name: 'ALPHA' });

    const before = await api.getCollection('demo-travel');
    await api.renameCollection('demo-travel', '旅行合集');
    const after = await api.getCollection('demo-travel');
    expect(after.name).toBe('旅行合集');
    expect(after.members).toEqual(before.members);
  });

  it('addCollectionMembers 跳过重复并返回新增数；removeCollectionMember 返回是否删除；dissolve 只删记录', async () => {
    const api = createDemoApi();
    const aurora = await api.searchCollectionCandidates('Aurora');
    expect(aurora.map((item) => item.name)).toEqual(['Aurora.csproj', 'Assets', 'cover.xmp', 'backup.zip']);
    const csproj = first(aurora, 'Aurora.csproj');
    const assets = first(aurora.slice(1), 'Assets');
    const nebula = first(await api.searchCollectionCandidates('Nebula'), 'Nebula');

    // 同一批里重复项只计一次；再次添加返回 0。
    expect(await api.addCollectionMembers('demo-inbox', [csproj, assets, csproj])).toBe(2);
    const inbox = await api.getCollection('demo-inbox');
    expect(inbox).toMatchObject({ count: 2, volumes: 1 });
    expect(inbox.members.every((item) => item.ready && item.state === 'present')).toBe(true);
    expect(inbox.members.map((item) => item.name)).toEqual(['Aurora.csproj', 'Assets']);
    expect(await api.addCollectionMembers('demo-inbox', [csproj, assets])).toBe(0);

    // 预置项目素材已包含 Aurora.csproj 与 Assets：重复项跳过，新项计入 1。
    expect(await api.addCollectionMembers('demo-projects', [csproj, assets])).toBe(0);
    expect(await api.addCollectionMembers('demo-projects', [nebula, csproj])).toBe(1);
    expect((await api.getCollection('demo-projects')).count).toBe(7);

    expect(await api.removeCollectionMember('demo-inbox', 'E', 'aurora-csproj')).toBe(true);
    expect(await api.removeCollectionMember('demo-inbox', 'E', 'aurora-csproj')).toBe(false);
    expect((await api.getCollection('demo-inbox')).members.map((item) => item.name)).toEqual(['Assets']);

    await expect(api.addCollectionMembers('missing', [csproj])).rejects.toThrow('未找到该合集');
    await expect(api.removeCollectionMember('missing', 'E', 'x')).rejects.toThrow('未找到该合集');

    await api.dissolveCollection('demo-travel');
    await expect(api.getCollection('demo-travel')).rejects.toThrow('未找到该合集');
    await expect(api.dissolveCollection('demo-travel')).rejects.toThrow('未找到该合集');
    expect((await api.listCollections()).map((item) => item.name)).not.toContain('旅行素材');
  });

  it('searchCollectionCandidates：按名称/路径过滤、不区分大小写、limit 截断与空查询校验；返回副本', async () => {
    const api = createDemoApi();
    const all = await api.searchCollectionCandidates('Aurora');
    expect(all.map((item) => item.name)).toEqual(['Aurora.csproj', 'Assets', 'cover.xmp', 'backup.zip']);
    expect(first(all, '候选')).toEqual({
      volume: 'E',
      key: 'aurora-csproj',
      path: 'E:\\Projects\\Aurora\\Aurora.csproj',
      name: 'Aurora.csproj',
      folder: false,
      kind: '项目',
      bytes: 18874,
    });

    const byPath = await api.searchCollectionCandidates('Travel\\Notes');
    expect(byPath.map((item) => item.name)).toEqual(['Notes', '行程.md']);
    expect(byPath[0]).toMatchObject({ folder: true, bytes: 0, kind: '文件夹' });
    expect((await api.searchCollectionCandidates('  行程 ')).map((item) => item.name)).toEqual(['行程.md']);
    expect(await api.searchCollectionCandidates('AURORA')).toHaveLength(4);
    expect(await api.searchCollectionCandidates('Aurora', 2)).toHaveLength(2);
    expect(await api.searchCollectionCandidates('Aurora', 0)).toEqual([]);
    expect(await api.searchCollectionCandidates('不存在的关键词')).toEqual([]);
    await expect(api.searchCollectionCandidates('   ')).rejects.toThrow('搜索关键词不能为空');

    const firstResult: CollectionCandidate = first(all, '候选');
    firstResult.name = '被调用方修改';
    expect((await api.searchCollectionCandidates('Aurora'))[0]?.name).toBe('Aurora.csproj');
  });

  it('getFileReferences：.csproj/.vbproj/.fsproj/.xmp 返回示例报告（副本），其余返回 null', async () => {
    const api = createDemoApi();
    const csproj = await api.getFileReferences('E:\\Projects\\Aurora\\Aurora.csproj');
    if (csproj === null) throw new Error('缺少 CSPROJ 示例报告');
    expect(csproj.format).toBe('CSPROJ');
    expect(csproj.tools).toEqual(['Visual Studio', 'MSBuild']);
    expect(csproj.references.length).toBeGreaterThan(0);
    expect(csproj.references.every((item) => item.field.length > 0 && item.reference_type.length > 0)).toBe(true);
    expect(csproj.references.some((item) => item.path.startsWith('E:\\') && item.absolute)).toBe(true);
    expect(csproj.references.some((item) => item.path === '' && item.document.length > 0)).toBe(true);

    csproj.tools.push('改动');
    expect((await api.getFileReferences('E:\\Projects\\Aurora\\Aurora.csproj'))?.tools).toEqual([
      'Visual Studio',
      'MSBuild',
    ]);

    const xmp = await api.getFileReferences('F:\\Design\\Aurora\\cover.xmp');
    expect(xmp?.format).toBe('XMP');
    expect(xmp?.references.length).toBeGreaterThan(0);
    expect((await api.getFileReferences('E:\\Projects\\Aurora\\UPPER.CSPROJ'))?.format).toBe('CSPROJ');
    expect((await api.getFileReferences('E:\\Projects\\Aurora\\Legacy.vbproj'))?.format).toBe('CSPROJ');
    expect(await api.getFileReferences('E:\\Projects\\Aurora\\readme.md')).toBeNull();
    expect(await api.getFileReferences('E:\\Projects\\Aurora\\NoExt')).toBeNull();
  });
});
