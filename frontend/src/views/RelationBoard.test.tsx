import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { HiddenRelationsDialog, RelationReasonDialog } from '../components/RelationDialogs';
import { computeBoardLayout } from '../lib/boardLayout';
import {
  createDemoApi,
  type CollectionCandidate,
  type RelationGraph,
  type RelationHit,
  type RelationLinkAction,
  type RelationNode,
  type RelationRef,
  type SpacelumeApi,
} from '../lib/data';
import { RelationBoard } from './RelationBoard';
import type { RelationBoardTarget } from './RelationBoard';

/* ------------------------------------------------------------------ 测试辅助 */

const AURORA: RelationBoardTarget = {
  volume: 'E',
  key: 'aurora-csproj',
  path: 'E:\\Projects\\Aurora\\Aurora.csproj',
  name: 'Aurora.csproj',
};
const COVER: RelationBoardTarget = {
  volume: 'F',
  key: 'aurora-cover',
  path: 'F:\\Design\\Aurora\\cover.xmp',
  name: 'cover.xmp',
};
const AURORA_CENTER: RelationRef = {
  volume: 'E',
  key: 'aurora-csproj',
  path: 'E:\\Projects\\Aurora\\Aurora.csproj',
  folder: false,
};
const PAPER_REF: RelationRef = {
  volume: 'F',
  key: 'aurora-paper',
  path: 'F:\\Design\\Aurora\\Textures\\paper.png',
  folder: false,
};
const INK_REF: RelationRef = {
  volume: 'F',
  key: 'aurora-ink',
  path: 'F:\\Design\\Aurora\\Textures\\ink.psd',
  folder: false,
};
const NEBULA_REF: RelationRef = {
  volume: 'E',
  key: 'nebula-csproj',
  path: 'E:\\Projects\\Nebula\\Nebula.csproj',
  folder: false,
};

function renderBoard(
  api: SpacelumeApi,
  target: RelationBoardTarget = AURORA,
  options: { showToast?: (text: string) => void; onBack?: () => void; onOpenLocation?: (path: string) => void } = {},
) {
  const onBack = options.onBack ?? vi.fn<() => void>();
  const onOpenLocation = options.onOpenLocation ?? vi.fn<(path: string) => void>();
  const showToast = options.showToast ?? vi.fn<(text: string) => void>();
  const view = render(
    <RelationBoard api={api} target={target} onBack={onBack} onOpenLocation={onOpenLocation} showToast={showToast} />,
  );
  return { view, onBack, onOpenLocation, showToast };
}

function inputElement(element: HTMLElement): HTMLInputElement {
  if (!(element instanceof HTMLInputElement)) throw new Error('不是单行输入框');
  return element;
}

function textareaElement(element: HTMLElement): HTMLTextAreaElement {
  if (!(element instanceof HTMLTextAreaElement)) throw new Error('不是多行输入框');
  return element;
}

function selectElement(element: HTMLElement): HTMLSelectElement {
  if (!(element instanceof HTMLSelectElement)) throw new Error('不是下拉选择框');
  return element;
}

function panel(): HTMLElement {
  return screen.getByRole('complementary', { name: '关联依据' });
}

function canvas(): HTMLElement {
  return screen.getByRole('region', { name: '关联画布' });
}

function edges(container: HTMLElement): Element[] {
  return Array.from(container.querySelectorAll('svg.relation-edges path.relation-edge'));
}

function makeNode(
  overrides: Partial<RelationNode> & Pick<RelationNode, 'volume' | 'key' | 'path' | 'name'>,
): RelationNode {
  return {
    folder: false,
    kind: '项目',
    bytes: 1024,
    online: true,
    missing: false,
    ...overrides,
  };
}

function makeHit(node: RelationNode, overrides: Partial<RelationHit> = {}): RelationHit {
  return {
    node,
    relation_type: '贴图',
    reason: '示例理由',
    source: 'E:\\source.xmp',
    incoming: false,
    action: 'automatic',
    uncertain: false,
    missing: false,
    ...overrides,
  };
}

function makeGraph(center: RelationNode, items: RelationHit[], overrides: Partial<RelationGraph> = {}): RelationGraph {
  return {
    center,
    items,
    hidden: [],
    sources: 1,
    skipped: 0,
    limited: false,
    missing: 0,
    unmatched: [],
    ...overrides,
  };
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve(value: T): void;
  reject(reason: unknown): void;
}

function deferred<T>(): Deferred<T> {
  const control: { resolve: ((value: T) => void) | null; reject: ((reason: unknown) => void) | null } = {
    resolve: null,
    reject: null,
  };
  const promise = new Promise<T>((resolve, reject) => {
    control.resolve = resolve;
    control.reject = reject;
  });
  return {
    promise,
    resolve(value: T): void {
      if (control.resolve !== null) control.resolve(value);
    },
    reject(reason: unknown): void {
      if (control.reject !== null) control.reject(reason);
    },
  };
}

/* ------------------------------------------------------------------ 加载 / 错误 / 空态 / 画布渲染 */

describe('RelationBoard：加载 / 错误 / 空态与画布渲染', () => {
  it('加载中显示「正在核对关联…」并禁用写入口；加载完成渲染副标题、中心卡片、邻居卡片、SVG 连线与方向胶囊', async () => {
    const demo = createDemoApi();
    const pendingGraph = deferred<RelationGraph>();
    const getRelations = vi.fn(() => pendingGraph.promise);
    const api: SpacelumeApi = { ...demo, getRelations };
    const { view } = renderBoard(api);
    const container = view.container;

    expect(screen.getByRole('heading', { level: 1, name: '关联画板' })).toBeTruthy();
    expect(screen.getByText('正在核对关联…')).toBeTruthy();
    expect(screen.getByText(/仅展示与本项直接相关的本地线索/)).toBeTruthy();
    expect(screen.getByRole('button', { name: '重新核对' }).hasAttribute('disabled')).toBe(true);
    expect(screen.getByRole('button', { name: '添加关联' }).hasAttribute('disabled')).toBe(true);
    expect(screen.getByRole('button', { name: '集中整理' }).hasAttribute('disabled')).toBe(true);
    expect(screen.queryByRole('button', { name: /已排除/ })).toBeNull();
    expect(getRelations).toHaveBeenCalledTimes(1);
    expect(getRelations).toHaveBeenCalledWith('E', 'aurora-csproj', 'E:\\Projects\\Aurora\\Aurora.csproj');

    pendingGraph.resolve(await demo.getRelations(AURORA.volume, AURORA.key, AURORA.path));
    expect(await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();
    expect(screen.queryByText('正在核对关联…')).toBeNull();
    expect(screen.getByRole('button', { name: '重新核对' }).hasAttribute('disabled')).toBe(false);
    expect(screen.getByRole('button', { name: '添加关联' }).hasAttribute('disabled')).toBe(false);
    expect(screen.getByRole('button', { name: '集中整理' }).hasAttribute('disabled')).toBe(true);

    // 中心卡片带「当前中心」标记；邻居卡片显示类型/名称/大小或状态
    const centerCard = screen.getByRole('button', { name: /当前中心/ });
    expect(centerCard.textContent).toContain('Aurora.csproj');
    expect(centerCard.getAttribute('aria-pressed')).toBe('false');
    const sharedCard = screen.getByRole('button', { name: /Shared\.csproj/ });
    expect(sharedCard.textContent).toContain('项目');
    expect(sharedCard.textContent).toContain('4 KiB');
    const inkCard = screen.getByRole('button', { name: /ink\.psd/ });
    expect(inkCard.textContent).toContain('待核实');
    expect(inkCard.classList.contains('dashed')).toBe(true);
    const backupCard = screen.getByRole('button', { name: /backup\.zip/ });
    expect(backupCard.textContent).toContain('磁盘离线');
    expect(backupCard.classList.contains('dashed')).toBe(true);
    expect(sharedCard.classList.contains('dashed')).toBe(false);

    // SVG 连线：5 条三次贝塞尔曲线，方向/虚线 class 与 marker 对应
    const allEdges = edges(container);
    expect(allEdges).toHaveLength(5);
    for (const edge of allEdges) {
      expect(edge.getAttribute('d')).toMatch(/^M [\d.-]+ [\d.-]+ C /);
      expect(edge.getAttribute('d')).not.toContain('NaN');
    }
    const incoming = allEdges.filter((edge) => edge.getAttribute('data-direction') === 'incoming');
    const outgoing = allEdges.filter((edge) => edge.getAttribute('data-direction') === 'outgoing');
    expect(incoming).toHaveLength(1);
    expect(outgoing).toHaveLength(4);
    expect(incoming[0]?.hasAttribute('marker-start')).toBe(true);
    expect(incoming[0]?.hasAttribute('marker-end')).toBe(false);
    expect(outgoing.every((edge) => edge.hasAttribute('marker-end') && !edge.hasAttribute('marker-start'))).toBe(true);
    expect(outgoing[0]?.getAttribute('marker-end')).toMatch(/^url\(#relation-arrow-/);
    expect(container.querySelector('marker')?.getAttribute('orient')).toBe('auto-start-reverse');
    expect(allEdges.filter((edge) => edge.classList.contains('dashed'))).toHaveLength(2);

    // 胶囊方向文字：入边 ← 类型，出边 类型 →
    expect(screen.getByText('← 项目依赖')).toBeTruthy();
    expect(screen.getAllByText('贴图 →')).toHaveLength(2);
    expect(screen.getByText('归档备份 →')).toBeTruthy();
    expect(container.querySelectorAll('.relation-pill')).toHaveLength(5);
    expect(container.querySelectorAll('.relation-pill.dashed')).toHaveLength(2);

    // 勾选框：就绪节点可用，缺失/离线节点禁用
    expect(screen.getByRole('checkbox', { name: '勾选 Shared.csproj' }).hasAttribute('disabled')).toBe(false);
    expect(screen.getByRole('checkbox', { name: '勾选 ink.psd' }).hasAttribute('disabled')).toBe(false);
    expect(screen.getByRole('checkbox', { name: '勾选 backup.zip' }).hasAttribute('disabled')).toBe(true);
    expect(screen.queryByRole('checkbox', { name: /勾选 Aurora\.csproj/ })).toBeNull();
  });

  it('加载失败显示「暂时无法核对此位置」与原因；点「重试」重新请求并成功渲染', async () => {
    const demo = createDemoApi();
    let attempts = 0;
    const getRelations = vi.fn(async (volume: string, key: string, path: string): Promise<RelationGraph> => {
      attempts += 1;
      if (attempts === 1) throw new Error('该位置已变化或未在索引中，请刷新后重试。');
      return demo.getRelations(volume, key, path);
    });
    const api: SpacelumeApi = { ...demo, getRelations };
    renderBoard(api);

    expect(await screen.findByText('暂时无法核对此位置')).toBeTruthy();
    expect(screen.getByText('该位置已变化或未在索引中，请刷新后重试。')).toBeTruthy();
    expect(getRelations).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: '添加关联' }).hasAttribute('disabled')).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();
    expect(getRelations).toHaveBeenCalledTimes(2);
    expect(screen.queryByText('暂时无法核对此位置')).toBeNull();
  });

  it('空关联（cover.xmp）显示「暂无关联」与提示，仍可添加关联；无「已排除」按钮', async () => {
    renderBoard(createDemoApi(), COVER);
    expect(await screen.findByText('暂无关联')).toBeTruthy();
    expect(screen.getByText('cover.xmp · 0 项关联')).toBeTruthy();
    expect(screen.getByText(/没有发现同一应用位置或结构化引用线索/)).toBeTruthy();
    expect(screen.getByRole('button', { name: /当前中心/ }).textContent).toContain('cover.xmp');
    expect(screen.getByRole('button', { name: '添加关联' }).hasAttribute('disabled')).toBe(false);
    expect(screen.getByRole('button', { name: '集中整理' }).hasAttribute('disabled')).toBe(true);
    expect(screen.queryByRole('button', { name: /已排除/ })).toBeNull();
    expect(edges(canvas())).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: '添加关联' }));
    expect(await screen.findByRole('dialog')).toBeTruthy();
  });

  it('limited 提示范围不完整；missing/unmatched 以小字折叠列出未定位线索', async () => {
    const demo = createDemoApi();
    const base = await demo.getRelations(AURORA.volume, AURORA.key, AURORA.path);
    const limited: RelationGraph = {
      ...base,
      limited: true,
      missing: 2,
      unmatched: ['Z:\\Missing\\one.png', 'Z:\\Missing\\two.png'],
    };
    const api: SpacelumeApi = { ...demo, getRelations: vi.fn(async () => limited) };
    renderBoard(api);
    // 超出核对范围的提示收纳为头部紧凑徽标：可见文案「部分结果」，完整文案在 title/aria-label，不再占用画布上方整行。
    const limitedChip = await screen.findByRole('status', { name: '部分文档超出核对范围，结果可能不完整。' });
    expect(limitedChip.textContent).toContain('部分结果');
    expect(limitedChip.getAttribute('title')).toBe('部分文档超出核对范围，结果可能不完整。');
    expect(document.querySelector('.relation-notice')).toBeNull();
    expect(screen.getByText('未定位线索 2 条')).toBeTruthy();
    expect(screen.getByText('Z:\\Missing\\one.png')).toBeTruthy();
    expect(screen.getByText('Z:\\Missing\\two.png')).toBeTruthy();

    // 未返回具体线索时也给出折叠摘要
    const apiNoList: SpacelumeApi = {
      ...demo,
      getRelations: vi.fn(async () => ({ ...base, missing: 1, unmatched: [] })),
    };
    renderBoard(apiNoList);
    expect(await screen.findByText('未定位线索 1 条')).toBeTruthy();
    expect(screen.getByText('没有返回具体的未定位线索。')).toBeTruthy();
  });
});

/* ------------------------------------------------------------------ 依据面板 */

describe('RelationBoard：依据面板与操作可用性', () => {
  it('未选中时显示提示；点击邻居卡片打开依据面板：名称/路径/类型/大小/关系类型/状态/理由/来源与按钮', async () => {
    const onOpenLocation = vi.fn<(path: string) => void>();
    renderBoard(createDemoApi(), AURORA, { onOpenLocation });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    expect(within(panel()).getByText(/点击画布中的卡片/)).toBeTruthy();
    expect(onOpenLocation).not.toHaveBeenCalled();

    const sharedCard = screen.getByRole('button', { name: /Shared\.csproj/ });
    fireEvent.click(sharedCard);
    expect(sharedCard.getAttribute('aria-pressed')).toBe('true');
    expect(sharedCard.classList.contains('selected')).toBe(true);
    const inspector = panel();
    expect(within(inspector).getByText('Shared.csproj')).toBeTruthy();
    // 过长的路径按中间省略显示（保留盘符与末尾目录段），点击可展开完整路径；完整路径始终在 title 中。
    const nodePath = within(inspector).getByTitle('E:\\Projects\\Aurora\\Shared\\Shared.csproj');
    expect(nodePath.tagName).toBe('BUTTON');
    expect(nodePath.getAttribute('aria-expanded')).toBe('false');
    expect(nodePath.getAttribute('aria-label')).toBe('展开完整路径');
    expect(nodePath.textContent).toContain('E:\\…\\Shared\\Shared.csproj');
    expect(within(inspector).queryByText('E:\\Projects\\Aurora\\Shared\\Shared.csproj')).toBeNull();
    fireEvent.click(nodePath);
    expect(nodePath.getAttribute('aria-expanded')).toBe('true');
    expect(within(inspector).getByText('E:\\Projects\\Aurora\\Shared\\Shared.csproj')).toBeTruthy();
    fireEvent.click(nodePath);
    expect(nodePath.getAttribute('aria-expanded')).toBe('false');
    expect(within(inspector).getByText('项目')).toBeTruthy();
    expect(within(inspector).getByText('4 KiB')).toBeTruthy();
    expect(within(inspector).getByText('← 项目依赖')).toBeTruthy();
    expect(within(inspector).getByText('有记录')).toBeTruthy();
    expect(within(inspector).getByText(/ProjectReference 引用 Shared\.csproj/)).toBeTruthy();
    // 依据来源与节点路径不同 → 仍显示完整来源路径。
    expect(within(inspector).getByText('E:\\Projects\\Aurora\\Aurora.csproj')).toBeTruthy();

    expect(within(inspector).getByRole('button', { name: '设为中心' }).hasAttribute('disabled')).toBe(false);
    fireEvent.click(within(inspector).getByRole('button', { name: '打开所在位置' }));
    expect(onOpenLocation).toHaveBeenCalledTimes(1);
    expect(onOpenLocation).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Shared\\Shared.csproj');
    expect(within(inspector).getByRole('button', { name: '确认或补充依据' })).toBeTruthy();
    expect(within(inspector).getByRole('button', { name: '排除这条关联' })).toBeTruthy();
    expect(within(inspector).queryByRole('button', { name: '撤销人工记录' })).toBeNull();
  });

  it('点击中心卡片显示中心面板：当前中心徽章、可打开位置，不显示设为中心/确认/排除/撤销', async () => {
    const onOpenLocation = vi.fn<(path: string) => void>();
    renderBoard(createDemoApi(), AURORA, { onOpenLocation });
    const centerCard = await screen.findByRole('button', { name: /当前中心/ });
    fireEvent.click(centerCard);
    expect(centerCard.getAttribute('aria-pressed')).toBe('true');
    const inspector = panel();
    expect(within(inspector).getByText('当前中心')).toBeTruthy();
    expect(within(inspector).getByText('Aurora.csproj')).toBeTruthy();
    const centerPath = within(inspector).getByTitle('E:\\Projects\\Aurora\\Aurora.csproj');
    expect(centerPath.tagName).toBe('BUTTON');
    expect(centerPath.textContent).toContain('E:\\…\\Aurora\\Aurora.csproj');
    expect(within(inspector).getByText('18.4 KiB')).toBeTruthy();
    expect(within(inspector).getByText(/这是当前中心/)).toBeTruthy();
    expect(within(inspector).queryByRole('button', { name: '设为中心' })).toBeNull();
    expect(within(inspector).queryByRole('button', { name: '确认或补充依据' })).toBeNull();
    expect(within(inspector).queryByRole('button', { name: '排除这条关联' })).toBeNull();
    expect(within(inspector).queryByRole('button', { name: '撤销人工记录' })).toBeNull();
    fireEvent.click(within(inspector).getByRole('button', { name: '打开所在位置' }));
    expect(onOpenLocation).toHaveBeenCalledWith('E:\\Projects\\Aurora\\Aurora.csproj');
  });

  it('bytes 为 0 显示「未统计」；同名节点显示父目录小字；依据来源与节点路径相同则不重复展示', async () => {
    const zeroNode = makeNode({
      volume: 'E',
      key: 'cs-shadercache',
      path: 'E:\\SteamLibrary\\steamapps\\shadercache\\730',
      name: '730',
      folder: true,
      kind: '文件夹',
      bytes: 0,
    });
    const otherNode = makeNode({
      volume: 'E',
      key: 'cs-workshop',
      path: 'E:\\SteamLibrary\\steamapps\\workshop\\content\\730',
      name: '730',
      folder: true,
      kind: '文件夹',
      bytes: 31_326_208,
    });
    const center = makeNode({
      volume: 'E',
      key: 'cs-root',
      path: 'E:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive',
      name: 'Counter-Strike Global Offensive',
      folder: true,
      kind: '文件夹',
      bytes: 0,
    });
    const graph = makeGraph(center, [
      makeHit(zeroNode, {
        relation_type: '程序归属',
        reason: '同一应用“Counter-Strike 2”的位置',
        source: zeroNode.path,
      }),
      makeHit(otherNode, {
        relation_type: '程序归属',
        reason: '同一应用“Counter-Strike 2”的位置',
        source: zeroNode.path,
      }),
    ]);
    const api: SpacelumeApi = { ...createDemoApi(), getRelations: vi.fn(async () => graph) };
    renderBoard(api, { volume: 'E', key: 'cs-root', path: center.path, name: center.name });
    await screen.findByText('Counter-Strike Global Offensive · 2 项关联');

    // 中心卡片：文件夹且 bytes=0 → 未统计；父目录小字 …\common。
    const centerCard = screen.getByRole('button', { name: /当前中心/ });
    expect(centerCard.querySelector('.relation-node-meta')?.textContent).toBe('未统计');
    expect(centerCard.querySelector('.relation-node-parent')?.textContent).toBe('…\\common');

    // 两个同名 730 节点靠父目录小字区分；有大小的一方正常显示。
    const cards = Array.from(canvas().querySelectorAll<HTMLElement>('.relation-neighbor-card'));
    expect(cards).toHaveLength(2);
    const zeroCard = cards[0];
    const otherCard = cards[1];
    expect(zeroCard?.querySelector('.relation-node-parent')?.textContent).toBe('…\\shadercache');
    expect(zeroCard?.querySelector('.relation-node-meta')?.textContent).toBe('未统计');
    expect(otherCard?.querySelector('.relation-node-parent')?.textContent).toBe('…\\content');
    expect(otherCard?.querySelector('.relation-node-meta')?.textContent).toBe('29.88 MiB');

    if (zeroCard === undefined || otherCard === undefined) throw new Error('缺少邻居卡片');
    fireEvent.click(zeroCard);
    const inspector = panel();
    expect(within(inspector).getByText('730')).toBeTruthy();
    const facts = Array.from(inspector.querySelectorAll('.relation-facts dd')).map((node) => node.textContent);
    expect(facts).toEqual(['文件夹', '未统计']);
    // 路径被中间省略（保留 shadercache\730）；点击展开后完整显示，再点收起。
    const pathToggle = within(inspector).getByTitle(zeroNode.path);
    expect(pathToggle.tagName).toBe('BUTTON');
    expect(pathToggle.textContent).toContain('E:\\…\\shadercache\\730');
    expect(within(inspector).queryByText(zeroNode.path)).toBeNull();
    fireEvent.click(pathToggle);
    expect(within(inspector).getByText(zeroNode.path)).toBeTruthy();
    fireEvent.click(pathToggle);
    expect(within(inspector).queryByText(zeroNode.path)).toBeNull();
    // 依据来源与节点路径相同 → 不重复展示「依据来源」。
    expect(within(inspector).getByText('程序归属 →')).toBeTruthy();
    expect(within(inspector).getByText('关联理由')).toBeTruthy();
    expect(within(inspector).queryByText('依据来源')).toBeNull();

    // 切到另一节点：来源与节点路径不同 → 显示「依据来源」；展开状态随节点重置。
    fireEvent.click(otherCard);
    const otherInspector = panel();
    expect(within(otherInspector).getByText('依据来源')).toBeTruthy();
    expect(within(otherInspector).getByText(zeroNode.path)).toBeTruthy();
    expect(within(otherInspector).getByText('29.88 MiB')).toBeTruthy();
    const otherPath = within(otherInspector).getByTitle(otherNode.path);
    expect(otherPath.getAttribute('aria-expanded')).toBe('false');
    expect(otherPath.textContent).toContain('E:\\…\\workshop\\content\\730');
  });

  it('uncertain 节点虚线且可操作；离线/缺失节点虚线、禁用设为中心/打开位置/勾选且只提供撤销人工记录（若有规则）', async () => {
    const onOpenLocation = vi.fn<(path: string) => void>();
    renderBoard(createDemoApi(), AURORA, { onOpenLocation });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');

    const inkCard = screen.getByRole('button', { name: /ink\.psd/ });
    expect(inkCard.classList.contains('dashed')).toBe(true);
    expect(inkCard.textContent).toContain('待核实');
    fireEvent.click(inkCard);
    let inspector = panel();
    expect(within(inspector).getByText('待核实')).toBeTruthy();
    expect(within(inspector).getByText('贴图 →')).toBeTruthy();
    expect(within(inspector).getByText(/字段不完整，依据不确定/)).toBeTruthy();
    expect(within(inspector).getByRole('button', { name: '设为中心' }).hasAttribute('disabled')).toBe(false);
    expect(within(inspector).getByRole('button', { name: '确认或补充依据' })).toBeTruthy();
    expect(within(inspector).getByRole('button', { name: '排除这条关联' })).toBeTruthy();

    const backupCard = screen.getByRole('button', { name: /backup\.zip/ });
    expect(backupCard.classList.contains('dashed')).toBe(true);
    expect(backupCard.textContent).toContain('磁盘离线');
    fireEvent.click(backupCard);
    inspector = panel();
    expect(within(inspector).getByText('磁盘离线')).toBeTruthy();
    expect(within(inspector).getByRole('button', { name: '设为中心' }).hasAttribute('disabled')).toBe(true);
    expect(within(inspector).getByRole('button', { name: '打开所在位置' }).hasAttribute('disabled')).toBe(true);
    expect(within(inspector).queryByRole('button', { name: '确认或补充依据' })).toBeNull();
    expect(within(inspector).queryByRole('button', { name: '排除这条关联' })).toBeNull();
    expect(within(inspector).queryByRole('button', { name: '撤销人工记录' })).toBeNull();
    fireEvent.click(within(inspector).getByRole('button', { name: '打开所在位置' }));
    fireEvent.click(within(inspector).getByRole('button', { name: '设为中心' }));
    expect(onOpenLocation).not.toHaveBeenCalled();
    // 仍停留在原中心（设为中心被禁用）
    expect(screen.getByRole('button', { name: /当前中心/ }).textContent).toContain('Aurora.csproj');
    // 缺失/离线节点不可勾选
    const backupCheck = screen.getByRole('checkbox', { name: '勾选 backup.zip' });
    expect(backupCheck.hasAttribute('disabled')).toBe(true);
    fireEvent.click(backupCheck);
    expect(screen.getByRole('button', { name: '集中整理' }).hasAttribute('disabled')).toBe(true);
  });

  it('自定义图：未找到（missing 且在线）节点状态徽章为「未找到」且只读；automatic 缺失节点不可确认/排除', async () => {
    const demo = createDemoApi();
    const center = makeNode({
      volume: 'E',
      key: 'origin',
      path: 'E:\\Origin\\base.bin',
      name: 'base.bin',
      bytes: 2048,
    });
    const missingOnline = makeNode({
      volume: 'F',
      key: 'gone',
      path: 'F:\\Gone\\lost.txt',
      name: 'lost.txt',
      kind: '文档',
      bytes: 0,
      missing: true,
      online: true,
    });
    const offline = makeNode({
      volume: 'G',
      key: 'off',
      path: 'G:\\Off\\far.bin',
      name: 'far.bin',
      bytes: 0,
      online: false,
      missing: true,
    });
    const graph = makeGraph(
      center,
      [
        makeHit(missingOnline, { relation_type: '引用线索', missing: true }),
        makeHit(offline, { relation_type: '归档备份', missing: true }),
      ],
      { missing: 2, unmatched: [] },
    );
    const api: SpacelumeApi = { ...demo, getRelations: vi.fn(async () => graph) };
    renderBoard(api, { volume: 'E', key: 'origin', path: 'E:\\Origin\\base.bin', name: 'base.bin' });
    expect(await screen.findByText('base.bin · 2 项关联 · 2 项跨盘')).toBeTruthy();
    expect(screen.getByRole('button', { name: /lost\.txt/ }).textContent).toContain('未找到');
    expect(screen.getByRole('checkbox', { name: '勾选 lost.txt' }).hasAttribute('disabled')).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: /lost\.txt/ }));
    const inspector = panel();
    expect(within(inspector).getByText('未找到')).toBeTruthy();
    expect(within(inspector).getByRole('button', { name: '设为中心' }).hasAttribute('disabled')).toBe(true);
    expect(within(inspector).queryByRole('button', { name: '确认或补充依据' })).toBeNull();
    expect(within(inspector).queryByRole('button', { name: '排除这条关联' })).toBeNull();

    const farCard = screen.getByRole('button', { name: /far\.bin/ });
    expect(farCard.textContent).toContain('磁盘离线');
    fireEvent.click(farCard);
    expect(within(panel()).getByText('磁盘离线')).toBeTruthy();
  });
});

/* ------------------------------------------------------------------ 设为中心 / 历史 / 重新核对 */

describe('RelationBoard：设为中心、历史回退与重新核对', () => {
  it('设为中心把当前中心压入历史并加载新图，清空选中与勾选；「上一个中心」回到原图并从历史移除', async () => {
    const demo = createDemoApi();
    const getRelations = vi.fn(demo.getRelations);
    const api: SpacelumeApi = { ...demo, getRelations };
    renderBoard(api);
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    expect(screen.queryByRole('button', { name: '上一个中心' })).toBeNull();

    fireEvent.click(screen.getByRole('checkbox', { name: '勾选 Shared.csproj' }));
    expect(screen.getByText('已选 1 项')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /Shared\.csproj/ }));
    expect(within(panel()).getByText('Shared.csproj')).toBeTruthy();
    fireEvent.click(within(panel()).getByRole('button', { name: '设为中心' }));

    // 加载新中心：Shared.csproj 的自动关系只有 Aurora.csproj（入边）
    expect(await screen.findByText('Shared.csproj · 1 项关联')).toBeTruthy();
    expect(getRelations).toHaveBeenLastCalledWith('E', 'aurora-shared', 'E:\\Projects\\Aurora\\Shared\\Shared.csproj');
    expect(screen.getByRole('button', { name: '上一个中心' })).toBeTruthy();
    expect(screen.getByRole('button', { name: /当前中心/ }).textContent).toContain('Shared.csproj');
    expect(screen.getByText('← 项目依赖')).toBeTruthy();
    // 选中/勾选/弹窗状态被清空
    expect(within(panel()).getByText(/点击画布中的卡片/)).toBeTruthy();
    expect(screen.queryByText(/已选 \d+ 项/)).toBeNull();
    expect(screen.queryByRole('checkbox', { name: '勾选 Aurora.csproj' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '集中整理' }).hasAttribute('disabled')).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: '上一个中心' }));
    expect(await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();
    expect(getRelations).toHaveBeenLastCalledWith('E', 'aurora-csproj', 'E:\\Projects\\Aurora\\Aurora.csproj');
    expect(screen.queryByRole('button', { name: '上一个中心' })).toBeNull();
    // 回到原中心后勾选已清空
    expect(screen.queryByText(/已选 \d+ 项/)).toBeNull();
  });

  it('重新核对：加载中「重新核对」禁用并显示加载态，完成后刷新图且保留仍就绪的勾选', async () => {
    const demo = createDemoApi();
    const pendingRecheck = deferred<RelationGraph>();
    let calls = 0;
    const getRelations = vi.fn((volume: string, key: string, path: string): Promise<RelationGraph> => {
      calls += 1;
      if (calls === 2) return pendingRecheck.promise;
      return demo.getRelations(volume, key, path);
    });
    const api: SpacelumeApi = { ...demo, getRelations };
    renderBoard(api);
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('checkbox', { name: '勾选 paper.png' }));
    expect(screen.getByText('已选 1 项')).toBeTruthy();

    const recheck = screen.getByRole('button', { name: '重新核对' });
    fireEvent.click(recheck);
    expect(screen.getByText('正在核对关联…')).toBeTruthy();
    expect(recheck.hasAttribute('disabled')).toBe(true);
    expect(screen.queryByRole('region', { name: '关联画布' })).toBeNull();
    expect(getRelations).toHaveBeenCalledTimes(2);

    pendingRecheck.resolve(await demo.getRelations(AURORA.volume, AURORA.key, AURORA.path));
    expect(await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();
    expect(recheck.hasAttribute('disabled')).toBe(false);
    expect(inputElement(screen.getByRole('checkbox', { name: '勾选 paper.png' })).checked).toBe(true);
    expect(screen.getByText('已选 1 项')).toBeTruthy();
  });
});

/* ------------------------------------------------------------------ 确认 / 排除 / 恢复 / 撤销 */

describe('RelationBoard：确认 / 排除 / 恢复 / 撤销人工记录', () => {
  it('确认或补充依据：空依据提交调用 confirm（空串），成功后 toast、刷新并显示「已确认」与「撤销人工记录」', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(demo.setRelationLink);
    const getRelations = vi.fn(demo.getRelations);
    const api: SpacelumeApi = { ...demo, setRelationLink, getRelations };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /paper\.png/ }));
    fireEvent.click(within(panel()).getByRole('button', { name: '确认或补充依据' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('确认或补充依据')).toBeTruthy();
    expect(within(dialog).getByText(/paper\.png/)).toBeTruthy();
    const textarea = textareaElement(within(dialog).getByRole('textbox', { name: '补充依据（可选）' }));
    expect(document.activeElement).toBe(textarea);
    expect(textarea.maxLength).toBe(180);
    expect(textarea.placeholder).toBe('可填写补充依据，留空则记为已核实');

    fireEvent.click(within(dialog).getByRole('button', { name: '确认关联' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已确认关联'));
    expect(setRelationLink).toHaveBeenCalledWith(AURORA_CENTER, PAPER_REF, 'confirm', '');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(getRelations.mock.calls.length).toBeGreaterThanOrEqual(2));
    await waitFor(() => expect(within(panel()).getByText('已确认')).toBeTruthy());
    // 后端对空依据使用默认「已核实关联。」
    expect(within(panel()).getByText('已核实关联。')).toBeTruthy();
    expect(within(panel()).queryByRole('button', { name: '确认或补充依据' })).toBeNull();
    expect(within(panel()).queryByRole('button', { name: '排除这条关联' })).toBeNull();
    expect(within(panel()).getByRole('button', { name: '撤销人工记录' })).toBeTruthy();
  });

  it('确认或补充依据：填写补充依据后调用 confirm，刷新后理由更新且不确定标记消失', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(demo.setRelationLink);
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /ink\.psd/ }));
    expect(within(panel()).getByText('待核实')).toBeTruthy();
    fireEvent.click(within(panel()).getByRole('button', { name: '确认或补充依据' }));
    const dialog = await screen.findByRole('dialog');
    const textarea = textareaElement(within(dialog).getByRole('textbox', { name: '补充依据（可选）' }));
    fireEvent.change(textarea, { target: { value: '  来自同一设计源文件  ' } });
    expect(within(dialog).getByText('已填写 9 / 180 个字符')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole('button', { name: '确认关联' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已确认关联'));
    expect(setRelationLink).toHaveBeenCalledWith(AURORA_CENTER, INK_REF, 'confirm', '来自同一设计源文件');
    await waitFor(() => expect(within(panel()).getByText('已确认')).toBeTruthy());
    expect(within(panel()).getByText('来自同一设计源文件')).toBeTruthy();
    expect(within(panel()).queryByText('待核实')).toBeNull();
    expect(screen.getByRole('button', { name: /ink\.psd/ }).classList.contains('dashed')).toBe(false);
  });

  it('确认失败：中文错误红字留在对话框内，保留输入与对话框；修复后可重试成功', async () => {
    const demo = createDemoApi();
    let fail = true;
    const setRelationLink = vi.fn(
      async (center: RelationRef, other: RelationRef, action: RelationLinkAction, reason: string): Promise<void> => {
        if (fail) throw new Error('确认失败，请重试');
        return demo.setRelationLink(center, other, action, reason);
      },
    );
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /paper\.png/ }));
    fireEvent.click(within(panel()).getByRole('button', { name: '确认或补充依据' }));
    const dialog = await screen.findByRole('dialog');
    const textarea = textareaElement(within(dialog).getByRole('textbox', { name: '补充依据（可选）' }));
    fireEvent.change(textarea, { target: { value: '补充说明' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '确认关联' }));
    expect(await within(dialog).findByText('确认失败，请重试')).toBeTruthy();
    expect(within(dialog).getByRole('alert').textContent).toBe('确认失败，请重试');
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(textarea.value).toBe('补充说明');
    expect(showToast).not.toHaveBeenCalled();

    fail = false;
    fireEvent.click(within(dialog).getByRole('button', { name: '确认关联' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已确认关联'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('排除这条关联：可填原因，成功后进入 hidden，卡片消失、选中清空、头部显示「已排除 1」', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(demo.setRelationLink);
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /paper\.png/ }));
    fireEvent.click(within(panel()).getByRole('button', { name: '排除这条关联' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('排除这条关联')).toBeTruthy();
    expect(within(dialog).getByText(/paper\.png/)).toBeTruthy();
    const textarea = textareaElement(within(dialog).getByRole('textbox', { name: '排除原因（可选）' }));
    expect(document.activeElement).toBe(textarea);
    expect(textarea.placeholder).toBe('可填写排除原因，留空则记为已由你排除');
    fireEvent.change(textarea, { target: { value: '不是同一批素材' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '排除关联' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已排除这条关联'));
    expect(setRelationLink).toHaveBeenCalledWith(AURORA_CENTER, PAPER_REF, 'hide', '不是同一批素材');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(screen.queryByRole('button', { name: /paper\.png/ })).toBeNull());
    expect(screen.getByText('Aurora.csproj · 4 项关联 · 2 项跨盘')).toBeTruthy();
    expect(within(panel()).getByText(/点击画布中的卡片/)).toBeTruthy();
    expect(screen.getByRole('button', { name: '已排除 1' })).toBeTruthy();
  });

  it('已排除对话框：列出 hidden 的名称/路径/类型/理由，点「恢复」调用 reset 并刷新回画布与自动关系', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(demo.setRelationLink);
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /paper\.png/ }));
    fireEvent.click(within(panel()).getByRole('button', { name: '排除这条关联' }));
    let dialog = await screen.findByRole('dialog');
    const textarea = textareaElement(within(dialog).getByRole('textbox', { name: '排除原因（可选）' }));
    fireEvent.change(textarea, { target: { value: '不是同一批素材' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '排除关联' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(screen.queryByRole('button', { name: /paper\.png/ })).toBeNull());

    fireEvent.click(screen.getByRole('button', { name: '已排除 1' }));
    dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('已排除的关联')).toBeTruthy();
    expect(within(dialog).getByText('paper.png')).toBeTruthy();
    expect(within(dialog).getByText('F:\\Design\\Aurora\\Textures\\paper.png')).toBeTruthy();
    expect(within(dialog).getByText('贴图 →')).toBeTruthy();
    expect(within(dialog).getByText('不是同一批素材')).toBeTruthy();
    expect(within(dialog).getByText('已排除 1 项')).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '恢复' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已恢复这条关联'));
    expect(setRelationLink).toHaveBeenLastCalledWith(AURORA_CENTER, PAPER_REF, 'reset', '');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(screen.getByRole('button', { name: /paper\.png/ })).toBeTruthy());
    expect(screen.getByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();
    expect(screen.queryByRole('button', { name: /已排除/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /paper\.png/ }));
    expect(within(panel()).getByText('有记录')).toBeTruthy();
    expect(within(panel()).getByText('贴图 →')).toBeTruthy();
    expect(screen.getByRole('button', { name: /paper\.png/ }).classList.contains('dashed')).toBe(false);
  });

  it('已排除恢复失败：中文错误红字留在对话框内，可重试；成功后关闭并 toast', async () => {
    const demo = createDemoApi();
    let failReset = true;
    const setRelationLink = vi.fn(
      async (center: RelationRef, other: RelationRef, action: RelationLinkAction, reason: string): Promise<void> => {
        if (action === 'reset' && failReset) throw new Error('恢复失败，请稍后再试');
        return demo.setRelationLink(center, other, action, reason);
      },
    );
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    await demo.setRelationLink(AURORA_CENTER, PAPER_REF, 'hide', '排除');
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 4 项关联 · 2 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: '已排除 1' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: '恢复' }));
    expect(await within(dialog).findByText('恢复失败，请稍后再试')).toBeTruthy();
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(showToast).not.toHaveBeenCalled();
    failReset = false;
    fireEvent.click(within(dialog).getByRole('button', { name: '恢复' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已恢复这条关联'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByRole('button', { name: /paper\.png/ })).toBeTruthy();
  });

  it('撤销人工记录：manual 项 reset 后从画布移除；confirm 项 reset 后回到自动「有记录」；失败 toast 中文错误', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(demo.setRelationLink);
    const getRelations = vi.fn(demo.getRelations);
    const api: SpacelumeApi = { ...demo, setRelationLink, getRelations };
    const showToast = vi.fn<(text: string) => void>();
    await demo.setRelationLink(AURORA_CENTER, NEBULA_REF, 'manual', '共享贴图');
    await demo.setRelationLink(AURORA_CENTER, PAPER_REF, 'confirm', '');
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 6 项关联 · 3 项跨盘');

    fireEvent.click(screen.getByRole('button', { name: /Nebula\.csproj/ }));
    expect(within(panel()).getByText('人工添加')).toBeTruthy();
    expect(within(panel()).getByText('人工关联 →')).toBeTruthy();
    expect(within(panel()).getByText('共享贴图')).toBeTruthy();
    expect(within(panel()).getByText('人工记录')).toBeTruthy();
    fireEvent.click(within(panel()).getByRole('button', { name: '撤销人工记录' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已撤销人工记录'));
    expect(setRelationLink).toHaveBeenLastCalledWith(AURORA_CENTER, NEBULA_REF, 'reset', '');
    await waitFor(() => expect(screen.queryByRole('button', { name: /Nebula\.csproj/ })).toBeNull());
    expect(within(panel()).getByText(/点击画布中的卡片/)).toBeTruthy();
    expect(screen.getByText('Aurora.csproj · 5 项关联 · 3 项跨盘')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /paper\.png/ }));
    expect(within(panel()).getByText('已确认')).toBeTruthy();
    expect(within(panel()).getByText('已核实关联。')).toBeTruthy();
    fireEvent.click(within(panel()).getByRole('button', { name: '撤销人工记录' }));
    await waitFor(() => expect(setRelationLink).toHaveBeenLastCalledWith(AURORA_CENTER, PAPER_REF, 'reset', ''));
    await waitFor(() => expect(within(panel()).getByText('有记录')).toBeTruthy());
    expect(within(panel()).queryByRole('button', { name: '撤销人工记录' })).toBeNull();
    expect(within(panel()).getByText('项目素材清单记录了这张贴图。')).toBeTruthy();
  });

  it('撤销人工记录失败：toast 显示中文错误原因，界面不误改', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(
      async (
        _center: RelationRef,
        _other: RelationRef,
        _action: RelationLinkAction,
        _reason: string,
      ): Promise<void> => {
        throw new Error('数据库忙，请稍后再试');
      },
    );
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    await demo.setRelationLink(AURORA_CENTER, NEBULA_REF, 'manual', '共享贴图');
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 6 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: /Nebula\.csproj/ }));
    fireEvent.click(within(panel()).getByRole('button', { name: '撤销人工记录' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('撤销失败：数据库忙，请稍后再试'));
    expect(within(panel()).getByText('人工添加')).toBeTruthy();
    expect(within(panel()).getByRole('button', { name: '撤销人工记录' }).hasAttribute('disabled')).toBe(false);
  });
});

/* ------------------------------------------------------------------ 添加关联 */

describe('RelationBoard：添加关联对话框', () => {
  async function openAddDialog(api: SpacelumeApi) {
    renderBoard(api);
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: '添加关联' }));
    const dialog = await screen.findByRole('dialog');
    return dialog;
  }

  it('搜索 250ms 防抖、只发最新查询；结果排除中心；无结果提示；取消/Esc 关闭', async () => {
    const demo = createDemoApi();
    const searchCollectionCandidates = vi.fn(demo.searchCollectionCandidates);
    const api: SpacelumeApi = { ...demo, searchCollectionCandidates };
    const dialog = await openAddDialog(api);
    expect(within(dialog).getByRole('heading', { name: '添加关联' })).toBeTruthy();
    const searchInput = inputElement(
      within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' }),
    );
    expect(document.activeElement).toBe(searchInput);
    expect(searchInput.placeholder).toBe('按名称或路径搜索已索引的文件或目录');
    expect(within(dialog).getByText('输入名称或路径搜索已索引的文件和目录')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '添加关联' }).hasAttribute('disabled')).toBe(true);
    expect(within(dialog).queryByRole('textbox', { name: '关联依据' })).toBeNull();

    fireEvent.change(searchInput, { target: { value: 'A' } });
    fireEvent.change(searchInput, { target: { value: 'Au' } });
    fireEvent.change(searchInput, { target: { value: 'Aurora' } });
    expect(searchCollectionCandidates).not.toHaveBeenCalled();
    expect(within(dialog).getByText('正在搜索…')).toBeTruthy();
    expect(await within(dialog).findByRole('radio', { name: /Assets/ }, { timeout: 4000 })).toBeTruthy();
    expect(searchCollectionCandidates).toHaveBeenCalledTimes(1);
    expect(searchCollectionCandidates).toHaveBeenCalledWith('Aurora');
    const radios = within(dialog).getAllByRole('radio');
    // Aurora 候选池 4 项，其中当前中心 Aurora.csproj（E/aurora-csproj）被排除
    expect(radios.map((item) => item.textContent)).toHaveLength(3);
    expect(radios.some((item) => item.textContent?.includes('Aurora.csproj'))).toBe(false);
    expect(radios.some((item) => item.textContent?.includes('cover.xmp'))).toBe(true);

    fireEvent.change(searchInput, { target: { value: '不存在的关键词' } });
    expect(await within(dialog).findByText('没有匹配的文件或目录', undefined, { timeout: 4000 })).toBeTruthy();

    fireEvent.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByRole('heading', { level: 1, name: '关联画板' })).toBeTruthy();
  });

  it('只认最新查询序号：慢查询晚到不覆盖新查询结果', async () => {
    const demo = createDemoApi();
    const slow = deferred<CollectionCandidate[]>();
    const slowCandidate: CollectionCandidate = {
      volume: 'E',
      key: 'slow-item',
      path: 'E:\\Slow\\旧结果.txt',
      name: '旧结果.txt',
      folder: false,
      kind: '文档',
      bytes: 10,
    };
    const searchCollectionCandidates = vi.fn((query: string): Promise<CollectionCandidate[]> => {
      if (query === '慢') return slow.promise;
      return demo.searchCollectionCandidates(query);
    });
    const api: SpacelumeApi = { ...demo, searchCollectionCandidates };
    const dialog = await openAddDialog(api);
    const searchInput = inputElement(
      within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' }),
    );
    fireEvent.change(searchInput, { target: { value: '慢' } });
    await waitFor(() => expect(searchCollectionCandidates).toHaveBeenCalledWith('慢'), { timeout: 4000 });
    fireEvent.change(searchInput, { target: { value: 'Nebula' } });
    expect(await within(dialog).findByRole('radio', { name: /Nebula\.csproj/ }, { timeout: 4000 })).toBeTruthy();
    await act(async () => {
      slow.resolve([slowCandidate]);
      await Promise.resolve();
    });
    expect(within(dialog).queryByRole('radio', { name: /旧结果\.txt/ })).toBeNull();
    expect(
      within(dialog)
        .getByRole('radio', { name: /Nebula\.csproj/ })
        .getAttribute('aria-checked'),
    ).toBe('false');

    // 关闭对话框后，在途慢查询再返回也不报错不写状态
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('搜索失败显示中文错误；Esc 与输入法组合态的 Esc 处理正确', async () => {
    const demo = createDemoApi();
    const searchCollectionCandidates = vi.fn(async (): Promise<CollectionCandidate[]> => {
      throw new Error('搜索暂不可用');
    });
    const api: SpacelumeApi = { ...demo, searchCollectionCandidates };
    const dialog = await openAddDialog(api);
    const searchInput = inputElement(
      within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' }),
    );
    fireEvent.change(searchInput, { target: { value: 'Nebula' } });
    expect(await within(dialog).findByText('搜索暂不可用', undefined, { timeout: 4000 })).toBeTruthy();
    // 输入法组合中的 Esc 不关闭
    fireEvent.keyDown(document, { key: 'Escape', isComposing: true });
    expect(screen.getByRole('dialog')).toBeTruthy();
    // 提交时空依据提示不会误发请求
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('单选切换与取消：点另一项切换、再点已选项取消并隐藏依据输入；空依据禁用提交并提示必填', async () => {
    const demo = createDemoApi();
    const api: SpacelumeApi = { ...demo };
    const dialog = await openAddDialog(api);
    const searchInput = inputElement(
      within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' }),
    );
    fireEvent.change(searchInput, { target: { value: 'Travel' } });
    const notesOption = await within(dialog).findByRole('radio', { name: /^Notes/ }, { timeout: 4000 });
    const planOption = within(dialog).getByRole('radio', { name: /^行程\.md/ });
    fireEvent.click(notesOption);
    expect(notesOption.getAttribute('aria-checked')).toBe('true');
    expect(planOption.getAttribute('aria-checked')).toBe('false');
    expect(within(dialog).getByText('已选关联对象')).toBeTruthy();
    const selected = dialog.querySelector('.relation-selected-target');
    if (!(selected instanceof HTMLElement)) throw new Error('缺少已选对象摘要');
    expect(within(selected).getByText('Notes')).toBeTruthy();
    expect(within(selected).getByText('G:\\Travel\\Notes')).toBeTruthy();

    // 单选：点另一个切换
    fireEvent.click(planOption);
    expect(notesOption.getAttribute('aria-checked')).toBe('false');
    expect(planOption.getAttribute('aria-checked')).toBe('true');
    expect(within(selected).getByText('行程.md')).toBeTruthy();
    expect(within(selected).getByText('G:\\Travel\\Notes\\行程.md')).toBeTruthy();

    const reasonInput = inputElement(within(dialog).getByRole('textbox', { name: '关联依据' }));
    expect(reasonInput.maxLength).toBe(180);
    expect(reasonInput.placeholder).toBe('说明它们为什么有关联');
    expect(within(dialog).getByText('关联依据为必填项，填写后才能添加关联。')).toBeTruthy();
    const submit = within(dialog).getByRole('button', { name: '添加关联' });

    // 纯空格依据仍不可提交
    fireEvent.change(reasonInput, { target: { value: '   ' } });
    expect(submit.hasAttribute('disabled')).toBe(true);
    fireEvent.change(reasonInput, { target: { value: '  行程清单提到它  ' } });
    expect(submit.hasAttribute('disabled')).toBe(false);
    expect(within(dialog).getByText(/还可输入 \d+ 个字符/)).toBeTruthy();

    // 点已选项取消选择：依据输入隐藏，提交按钮禁用
    fireEvent.click(planOption);
    expect(planOption.getAttribute('aria-checked')).toBe('false');
    expect(within(dialog).queryByRole('textbox', { name: '关联依据' })).toBeNull();
    expect(submit.hasAttribute('disabled')).toBe(true);
  });

  it('提交成功：manual + trim 后依据，成功后 toast「已添加关联」、关闭并刷新图选中新节点（人工添加）', async () => {
    const demo = createDemoApi();
    const setRelationLink = vi.fn(demo.setRelationLink);
    const getRelations = vi.fn(demo.getRelations);
    const api: SpacelumeApi = { ...demo, setRelationLink, getRelations };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: '添加关联' }));
    const dialog = await screen.findByRole('dialog');
    const searchInput = inputElement(
      within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' }),
    );
    fireEvent.change(searchInput, { target: { value: 'Nebula' } });
    const option = await within(dialog).findByRole('radio', { name: /Nebula\.csproj/ }, { timeout: 4000 });
    fireEvent.click(option);
    expect(option.getAttribute('aria-checked')).toBe('true');
    const reasonInput = inputElement(within(dialog).getByRole('textbox', { name: '关联依据' }));
    fireEvent.change(reasonInput, { target: { value: '  共享贴图与构建配置  ' } });
    const callsBefore = getRelations.mock.calls.length;
    fireEvent.click(within(dialog).getByRole('button', { name: '添加关联' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加关联'));
    expect(setRelationLink).toHaveBeenCalledWith(AURORA_CENTER, NEBULA_REF, 'manual', '共享贴图与构建配置');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByText('Aurora.csproj · 6 项关联 · 3 项跨盘')).toBeTruthy();
    expect(getRelations.mock.calls.length).toBeGreaterThan(callsBefore);
    const newCard = screen.getByRole('button', { name: /Nebula\.csproj/ });
    expect(newCard.getAttribute('aria-pressed')).toBe('true');
    expect(within(panel()).getByText('人工添加')).toBeTruthy();
    expect(within(panel()).getByText('人工关联 →')).toBeTruthy();
    expect(within(panel()).getByText('共享贴图与构建配置')).toBeTruthy();
    expect(within(panel()).getByText('人工记录')).toBeTruthy();
    // 集中整理可用（未勾选仍禁用）
    expect(screen.getByRole('button', { name: '集中整理' }).hasAttribute('disabled')).toBe(true);
  });

  it('提交失败：红字留在对话框内并保留已选与输入，可重试成功；提交中禁用且 Esc/遮罩不关闭', async () => {
    const demo = createDemoApi();
    let fail = true;
    const saveGate = deferred<void>();
    const setRelationLink = vi.fn(
      async (center: RelationRef, other: RelationRef, action: RelationLinkAction, reason: string): Promise<void> => {
        if (fail) throw new Error('关联对象已变化，请刷新后重试。');
        await saveGate.promise;
        return demo.setRelationLink(center, other, action, reason);
      },
    );
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const showToast = vi.fn<(text: string) => void>();
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    fireEvent.click(screen.getByRole('button', { name: '添加关联' }));
    const dialog = await screen.findByRole('dialog');
    const searchInput = inputElement(
      within(dialog).getByRole('textbox', { name: '按名称或路径搜索已索引的文件或目录' }),
    );
    fireEvent.change(searchInput, { target: { value: 'Nebula' } });
    const option = await within(dialog).findByRole('radio', { name: /Nebula\.csproj/ }, { timeout: 4000 });
    fireEvent.click(option);
    const reasonInput = inputElement(within(dialog).getByRole('textbox', { name: '关联依据' }));
    fireEvent.change(reasonInput, { target: { value: '共享贴图与构建配置' } });

    // 第一次提交失败（当前 fail=true 立即 reject，不走 saveGate）
    fireEvent.click(within(dialog).getByRole('button', { name: '添加关联' }));
    expect(await within(dialog).findByText('关联对象已变化，请刷新后重试。')).toBeTruthy();
    expect(within(dialog).getByRole('alert').textContent).toBe('关联对象已变化，请刷新后重试。');
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(reasonInput.value).toBe('共享贴图与构建配置');
    expect(
      within(dialog)
        .getByRole('radio', { name: /Nebula\.csproj/ })
        .getAttribute('aria-checked'),
    ).toBe('true');
    expect(showToast).not.toHaveBeenCalled();

    // 重试：进入提交中（挂起），按钮禁用、Esc 与遮罩点击不关闭
    fail = false;
    fireEvent.click(within(dialog).getByRole('button', { name: '添加关联' }));
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: '添加关联' }).hasAttribute('disabled')).toBe(true),
    );
    expect(within(dialog).getByRole('button', { name: '取消' }).hasAttribute('disabled')).toBe(true);
    expect(reasonInput.hasAttribute('disabled')).toBe(true);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.getByRole('dialog')).toBeTruthy();
    const scrim = dialog.parentElement;
    if (!(scrim instanceof HTMLElement)) throw new Error('缺少遮罩层');
    fireEvent.mouseDown(scrim);
    expect(screen.getByRole('dialog')).toBeTruthy();

    await act(async () => {
      saveGate.resolve();
      await Promise.resolve();
    });
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加关联'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByText('Aurora.csproj · 6 项关联 · 3 项跨盘')).toBeTruthy();
    expect(setRelationLink).toHaveBeenLastCalledWith(AURORA_CENTER, NEBULA_REF, 'manual', '共享贴图与构建配置');
  });
});

/* ------------------------------------------------------------------ 集中整理 */

describe('RelationBoard：集中整理', () => {
  async function setupTidy(api: SpacelumeApi, checked: string[], showToast: (text: string) => void) {
    renderBoard(api, AURORA, { showToast });
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    const tidy = screen.getByRole('button', { name: '集中整理' });
    expect(tidy.hasAttribute('disabled')).toBe(true);
    for (const name of checked) fireEvent.click(screen.getByRole('checkbox', { name: `勾选 ${name}` }));
    expect(tidy.hasAttribute('disabled')).toBe(false);
    return tidy;
  }

  it('勾选就绪节点后可用并显示已选数；新建合集：createCollection 后 addCollectionMembers，toast 已添加 N 项，清空勾选', async () => {
    const demo = createDemoApi();
    const createCollection = vi.fn(demo.createCollection);
    const addCollectionMembers = vi.fn(demo.addCollectionMembers);
    const api: SpacelumeApi = { ...demo, createCollection, addCollectionMembers };
    const showToast = vi.fn<(text: string) => void>();
    const tidy = await setupTidy(api, ['Shared.csproj', 'paper.png'], showToast);
    expect(screen.getByText('已选 2 项')).toBeTruthy();
    fireEvent.click(tidy);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('集中整理')).toBeTruthy();
    expect(within(dialog).getByText('Shared.csproj')).toBeTruthy();
    expect(within(dialog).getByText('paper.png')).toBeTruthy();
    expect(within(dialog).getByText('已选 2 项')).toBeTruthy();
    const select = selectElement(await within(dialog).findByRole('combobox', { name: '选择已有合集' }));
    expect(select.value).toBe('demo-projects');
    expect(document.activeElement).toBe(select);

    const nameInput = inputElement(within(dialog).getByRole('textbox', { name: '新建合集名称' }));
    expect(nameInput.maxLength).toBe(80);
    fireEvent.change(nameInput, { target: { value: '  整理出的合集  ' } });
    expect(within(dialog).getByText('将新建合集并加入所选节点（忽略上方已选合集）。')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加 2 项，原文件留在原位置'));
    expect(createCollection).toHaveBeenCalledTimes(1);
    expect(createCollection).toHaveBeenCalledWith('整理出的合集');
    expect(addCollectionMembers).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(createCollection.mock.invocationCallOrder[0]).toBeLessThan(
      addCollectionMembers.mock.invocationCallOrder[0] ?? 0,
    );
    const created = (await demo.listCollections()).find((item) => item.name === '整理出的合集');
    if (created === undefined) throw new Error('新建合集未落地');
    expect(addCollectionMembers).toHaveBeenCalledWith(created.id, [
      {
        volume: 'E',
        key: 'aurora-shared',
        path: 'E:\\Projects\\Aurora\\Shared\\Shared.csproj',
        name: 'Shared.csproj',
        folder: false,
        kind: '项目',
        bytes: 4096,
      },
      {
        volume: 'F',
        key: 'aurora-paper',
        path: 'F:\\Design\\Aurora\\Textures\\paper.png',
        name: 'paper.png',
        folder: false,
        kind: '照片',
        bytes: 2_097_152,
      },
    ]);
    expect(created.count).toBe(2);
    expect(screen.queryByText(/已选 \d+ 项/)).toBeNull();
    expect(inputElement(screen.getByRole('checkbox', { name: '勾选 Shared.csproj' })).checked).toBe(false);
    expect(inputElement(screen.getByRole('checkbox', { name: '勾选 paper.png' })).checked).toBe(false);
  });

  it('选择已有合集加入成功 toast「已添加 N 项，原文件留在原位置」；重复提交 0 新增 toast 重复提示', async () => {
    const demo = createDemoApi();
    const showToast = vi.fn<(text: string) => void>();
    const api: SpacelumeApi = { ...demo };
    const tidy = await setupTidy(api, ['Shared.csproj'], showToast);
    fireEvent.click(tidy);
    let dialog = await screen.findByRole('dialog');
    const select = selectElement(await within(dialog).findByRole('combobox', { name: '选择已有合集' }));
    fireEvent.change(select, { target: { value: 'demo-inbox' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加 1 项，原文件留在原位置'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect((await demo.getCollection('demo-inbox')).members.map((item) => item.key)).toEqual(['aurora-shared']);
    // 集中整理不改变画布上的关联；Shared.csproj 卡片仍在
    expect(screen.getByRole('button', { name: /Shared\.csproj/ })).toBeTruthy();

    // 再次勾选同一项并加入同一合集：0 新增
    fireEvent.click(screen.getByRole('checkbox', { name: '勾选 Shared.csproj' }));
    fireEvent.click(screen.getByRole('button', { name: '集中整理' }));
    dialog = await screen.findByRole('dialog');
    const selectAgain = selectElement(await within(dialog).findByRole('combobox', { name: '选择已有合集' }));
    fireEvent.change(selectAgain, { target: { value: 'demo-inbox' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('所选内容都已在这个合集中'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect((await demo.getCollection('demo-inbox')).count).toBe(1);
    expect(inputElement(screen.getByRole('checkbox', { name: '勾选 Shared.csproj' })).checked).toBe(false);
  });

  it('合集列表加载失败显示错误与重试，重试成功后可选已有合集', async () => {
    const demo = createDemoApi();
    let attempts = 0;
    const listCollections = vi.fn(async () => {
      attempts += 1;
      if (attempts === 1) throw new Error('读取合集失败');
      return demo.listCollections();
    });
    const api: SpacelumeApi = { ...demo, listCollections };
    const showToast = vi.fn<(text: string) => void>();
    const tidy = await setupTidy(api, ['paper.png'], showToast);
    fireEvent.click(tidy);
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('读取合集失败')).toBeTruthy();
    expect(within(dialog).getByRole('button', { name: '加入合集' }).hasAttribute('disabled')).toBe(true);
    expect(within(dialog).queryByRole('combobox', { name: '选择已有合集' })).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: '重试' }));
    expect(await within(dialog).findByRole('combobox', { name: '选择已有合集' })).toBeTruthy();
    expect(listCollections).toHaveBeenCalledTimes(2);
    // 重试后可正常提交
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加 1 项，原文件留在原位置'));
  });

  it('没有已有合集时提示并可直接新建；重名错误红字留框、保留输入；改名后可重试成功', async () => {
    const demo = createDemoApi();
    const api: SpacelumeApi = { ...demo, listCollections: vi.fn(async () => []) };
    const showToast = vi.fn<(text: string) => void>();
    const tidy = await setupTidy(api, ['Shared.csproj'], showToast);
    fireEvent.click(tidy);
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('还没有合集，可在下方填写名称新建一个。')).toBeTruthy();
    expect(within(dialog).queryByRole('combobox', { name: '选择已有合集' })).toBeNull();
    const nameInput = inputElement(within(dialog).getByRole('textbox', { name: '新建合集名称' }));
    expect(document.activeElement).toBe(nameInput);
    fireEvent.change(nameInput, { target: { value: '项目素材' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    expect(await within(dialog).findByText('已有同名合集')).toBeTruthy();
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(nameInput.value).toBe('项目素材');

    fireEvent.change(nameInput, { target: { value: '新整理合集' } });
    expect(within(dialog).queryByText('已有同名合集')).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加 1 项，原文件留在原位置'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect((await demo.listCollections()).some((item) => item.name === '新整理合集' && item.count === 1)).toBe(true);
  });

  it('新建后加成员失败：红字留框并可重试；重试复用已创建合集，不重复 createCollection', async () => {
    const demo = createDemoApi();
    const createCollection = vi.fn(demo.createCollection);
    let addCalls = 0;
    const addCollectionMembers = vi.fn(async (id: string, items: CollectionCandidate[]): Promise<number> => {
      addCalls += 1;
      if (addCalls === 1) throw new Error('写入合集失败');
      return demo.addCollectionMembers(id, items);
    });
    const api: SpacelumeApi = { ...demo, createCollection, addCollectionMembers };
    const showToast = vi.fn<(text: string) => void>();
    const tidy = await setupTidy(api, ['ink.psd'], showToast);
    fireEvent.click(tidy);
    const dialog = await screen.findByRole('dialog');
    await within(dialog).findByRole('combobox', { name: '选择已有合集' });
    const nameInput = inputElement(within(dialog).getByRole('textbox', { name: '新建合集名称' }));
    fireEvent.change(nameInput, { target: { value: '重试合集' } });
    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    expect(await within(dialog).findByText('写入合集失败')).toBeTruthy();
    expect(screen.getByRole('dialog')).toBeTruthy();
    expect(nameInput.value).toBe('重试合集');
    expect(showToast).not.toHaveBeenCalled();
    expect(createCollection).toHaveBeenCalledTimes(1);

    fireEvent.click(within(dialog).getByRole('button', { name: '加入合集' }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith('已添加 1 项，原文件留在原位置'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(createCollection).toHaveBeenCalledTimes(1);
    expect(addCollectionMembers).toHaveBeenCalledTimes(2);
    const list = await demo.listCollections();
    expect(list.filter((item) => item.name === '重试合集')).toHaveLength(1);
    expect(list.find((item) => item.name === '重试合集')?.count).toBe(1);
  });

  it('取消关闭对话框：Esc 关闭且不写合集；未填新名称时提交到所选已有合集', async () => {
    const demo = createDemoApi();
    const addCollectionMembers = vi.fn(demo.addCollectionMembers);
    const api: SpacelumeApi = { ...demo, addCollectionMembers };
    const showToast = vi.fn<(text: string) => void>();
    const tidy = await setupTidy(api, ['paper.png'], showToast);
    fireEvent.click(tidy);
    const dialog = await screen.findByRole('dialog');
    await within(dialog).findByRole('combobox', { name: '选择已有合集' });
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(addCollectionMembers).not.toHaveBeenCalled();
    // 勾选仍在
    expect(inputElement(screen.getByRole('checkbox', { name: '勾选 paper.png' })).checked).toBe(true);
  });
});

/* ------------------------------------------------------------------ 缩放 */

describe('RelationBoard：缩放工具条', () => {
  it('「−」「＋」按 10% 步进并夹在 50–150，「100%」重置；stage transform 与尺寸随缩放更新', async () => {
    renderBoard(createDemoApi());
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    const layoutWidth = computeBoardLayout(5).width;
    const zoomValue = screen.getByRole('button', { name: '当前缩放 100%，点击重置为 100%' });
    expect(zoomValue.textContent).toBe('100%');
    const zoomOut = screen.getByRole('button', { name: '缩小' });
    const zoomIn = screen.getByRole('button', { name: '放大' });
    expect(zoomOut.hasAttribute('disabled')).toBe(false);
    expect(zoomIn.hasAttribute('disabled')).toBe(false);
    const stage = canvas().querySelector('.relation-stage');
    if (!(stage instanceof HTMLElement)) throw new Error('缺少画布舞台');
    expect(stage.style.width).toBe(`${layoutWidth}px`);
    expect(stage.style.transform).toBe('scale(1)');
    const wrap = canvas().querySelector('.relation-stage-wrap');
    if (!(wrap instanceof HTMLElement)) throw new Error('缺少舞台外层');
    expect(wrap.style.width).toBe(`${layoutWidth}px`);

    fireEvent.click(zoomIn);
    expect(screen.getByText('110%')).toBeTruthy();
    expect(stage.style.transform).toBe('scale(1.1)');
    expect(Number.parseFloat(wrap.style.width)).toBeCloseTo(layoutWidth * 1.1, 3);
    fireEvent.click(zoomOut);
    expect(screen.getByText('100%')).toBeTruthy();

    // 连续缩小到下限 50%：缩小按钮禁用，继续点击不越界
    for (let step = 0; step < 8; step += 1) fireEvent.click(zoomOut);
    expect(screen.getByText('50%')).toBeTruthy();
    expect(zoomOut.hasAttribute('disabled')).toBe(true);
    expect(stage.style.transform).toBe('scale(0.5)');
    expect(Number.parseFloat(wrap.style.width)).toBeCloseTo(layoutWidth * 0.5, 3);

    // 连续放大到上限 150%：放大按钮禁用
    for (let step = 0; step < 12; step += 1) fireEvent.click(zoomIn);
    expect(screen.getByText('150%')).toBeTruthy();
    expect(zoomIn.hasAttribute('disabled')).toBe(true);
    expect(stage.style.transform).toBe('scale(1.5)');

    // 点击百分比按钮重置为 100%
    fireEvent.click(screen.getByRole('button', { name: '当前缩放 150%，点击重置为 100%' }));
    expect(zoomValue.textContent).toBe('100%');
    expect(stage.style.transform).toBe('scale(1)');
    expect(zoomOut.hasAttribute('disabled')).toBe(false);
    expect(zoomIn.hasAttribute('disabled')).toBe(false);

    // 选中节点不因缩放丢失
    fireEvent.click(screen.getByRole('button', { name: /Shared\.csproj/ }));
    expect(within(panel()).getByText('Shared.csproj')).toBeTruthy();
  });

  it('「适应窗口」按容器宽度 / 画布宽度计算百分比并夹在 50–150；容器宽度不可用时回退 100%', async () => {
    renderBoard(createDemoApi());
    await screen.findByText('Aurora.csproj · 5 项关联 · 3 项跨盘');
    const layoutWidth = computeBoardLayout(5).width;
    const viewport = canvas();
    const fit = screen.getByRole('button', { name: '适应窗口' });
    // 先放大到 120%，便于观察适应窗口的变化
    fireEvent.click(screen.getByRole('button', { name: '放大' }));
    fireEvent.click(screen.getByRole('button', { name: '放大' }));
    expect(screen.getByText('120%')).toBeTruthy();
    fireEvent.click(fit);
    // jsdom 未布局：clientWidth 为 0 → 回退 100%
    expect(screen.getByText('100%')).toBeTruthy();

    Object.defineProperty(viewport, 'clientWidth', { configurable: true, value: Math.round(layoutWidth * 0.6) });
    fireEvent.click(fit);
    expect(screen.getByText('60%')).toBeTruthy();

    Object.defineProperty(viewport, 'clientWidth', { configurable: true, value: layoutWidth * 0.2 });
    fireEvent.click(fit);
    expect(screen.getByText('50%')).toBeTruthy();

    Object.defineProperty(viewport, 'clientWidth', { configurable: true, value: layoutWidth * 6 });
    fireEvent.click(fit);
    expect(screen.getByText('150%')).toBeTruthy();

    Object.defineProperty(viewport, 'clientWidth', { configurable: true, value: layoutWidth });
    fireEvent.click(fit);
    expect(screen.getByText('100%')).toBeTruthy();
  });
});

/* ------------------------------------------------------------------ 对话框组件级用例 */

describe('RelationDialogs：已排除空态与确认失败兜底', () => {
  it('已排除对话框空列表显示「没有已排除的关联」，Esc 与「关闭」均可关闭', () => {
    const onCancel = vi.fn<() => void>();
    render(
      <HiddenRelationsDialog
        api={createDemoApi()}
        center={AURORA_CENTER}
        hidden={[]}
        onCancel={onCancel}
        onRestored={vi.fn()}
      />,
    );
    expect(screen.getByText('没有已排除的关联')).toBeTruthy();
    expect(screen.getByText('已排除 0 项')).toBeTruthy();
    expect(screen.queryByRole('button', { name: '恢复' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: '关闭' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onCancel).toHaveBeenCalledTimes(2);
    // 输入法组合态的 Esc 不触发关闭
    fireEvent.keyDown(document, { key: 'Escape', isComposing: true });
    expect(onCancel).toHaveBeenCalledTimes(2);
  });

  it('确认对话框提交失败红字留框；点击取消关闭不提交；提交成功后调用 onDone', async () => {
    const demo = createDemoApi();
    const base = await demo.getRelations(AURORA.volume, AURORA.key, AURORA.path);
    const paper = base.items.find((hit) => hit.node.key === 'aurora-paper');
    if (paper === undefined) throw new Error('缺少 paper 命中');
    let fail = true;
    const setRelationLink = vi.fn(
      async (center: RelationRef, other: RelationRef, action: RelationLinkAction, reason: string): Promise<void> => {
        if (fail) throw new Error('保存失败');
        return demo.setRelationLink(center, other, action, reason);
      },
    );
    const api: SpacelumeApi = { ...demo, setRelationLink };
    const onDone = vi.fn<() => void>();
    const onCancel = vi.fn<() => void>();
    render(
      <RelationReasonDialog
        api={api}
        mode="confirm"
        center={AURORA_CENTER}
        hit={paper}
        onDone={onDone}
        onCancel={onCancel}
      />,
    );
    const textarea = textareaElement(screen.getByRole('textbox', { name: '补充依据（可选）' }));
    fireEvent.change(textarea, { target: { value: '补充' } });
    fireEvent.click(screen.getByRole('button', { name: '确认关联' }));
    expect(await screen.findByText('保存失败')).toBeTruthy();
    expect(screen.getByText('保存失败').getAttribute('role')).toBe('alert');
    expect(onDone).not.toHaveBeenCalled();
    fail = false;
    fireEvent.click(screen.getByRole('button', { name: '确认关联' }));
    await waitFor(() => expect(onDone).toHaveBeenCalledTimes(1));
    expect(setRelationLink).toHaveBeenLastCalledWith(AURORA_CENTER, PAPER_REF, 'confirm', '补充');
    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});
