/**
 * 数据访问层契约类型（App 只经 `SpacelumeApi` 取数；测试可注入 `createDemoApi()` 加覆盖项）。
 * 从 data.ts 拆出；公开面仍由 `src/lib/data.ts` 统一重新导出。
 */
import type {
  AppDetail,
  AppKind,
  AppSummary,
  CacheFolder,
  CategoryDirRow,
  CategoryShare,
  ManualCategoryTargets,
  CleanCandidate,
  CollectionCandidate,
  CollectionDetail,
  CollectionSummary,
  DiskCategory,
  DiskInfo,
  HistoryReport,
  ImportedWallpaper,
  Overview,
  ReferenceReport,
  RelationGraph,
  RelationRef,
  ScanDoneEvent,
  ScanProgressEvent,
  Settings,
  WallpaperList,
} from './bindings';
export type DataMode = 'demo' | 'tauri';

/** 「变化」页的时间窗口（天）：7、30 或 90。 */
export type HistoryDays = 7 | 30 | 90;

/** 人工关联规则动作：manual 添加 / confirm 确认 / hide 排除 / reset 撤销或恢复。 */
export type RelationLinkAction = 'manual' | 'confirm' | 'hide' | 'reset';

export interface ScanHandlers {
  onProgress(event: ScanProgressEvent): void;
  onDone(event: ScanDoneEvent): void;
}

/**
 * 可注入的数据源。App 的所有数据都经这里取，测试可传 `createDemoApi()` 加覆盖项。
 * `exportCleanList` / `importWallpaper` 包含前端弹窗（save/open）的编排：
 * Tauri 适配器内部拿绝对路径后 invoke 后端；示例适配器用浏览器 Blob 下载 / 返回 null。
 */
export interface SpacelumeApi {
  readonly mode: DataMode;
  getOverview(): Promise<Overview>;
  listDisks(): Promise<DiskInfo[]>;
  listApps(query?: string, kind?: AppKind): Promise<AppSummary[]>;
  /**
   * 批量取应用 / 游戏的本机真实图标（PNG data URL）。
   * key 为 `AppSummary.id`；没有本机图标的 id 不出现在结果里；整体失败会 reject。
   * 可选：示例模式或不提供图标的测试 API 不实现，界面统一回退到字形徽章。
   */
  listAppIcons?(ids: string[]): Promise<Record<string, string>>;
  /**
   * 按单个清理候选路径取本机缩略图/音频封面（PNG data URL）；不支持/失败返回 null。
   * 可选：示例模式或不提供预览的测试 API 不实现，界面保持占位图标。
   */
  getFileThumbnail?(path: string): Promise<string | null>;
  /**
   * 用户点击后打开所在位置（系统文件管理器；Arke 接管时自动进入 Arke）。失败 reject。
   * 可选：示例模式不实现，界面提示不支持。
   */
  openInFileManager?(path: string): Promise<void>;
  /**
   * 首屏就绪后显示并聚焦主窗口（Tauri 主窗口以 `visible: false` 创建；主题应用并完成两帧绘制后
   * 由 App 调用；示例模式或测试 API 不实现时不显示窗口）。
   */
  showMainWindow?(): Promise<void>;
  /**
   * 手动改分类面板的初始目标数据：在线已索引卷的一级/二级目录（含字节、自动分类、手动规则）、
   * 全部目录规则条数与应用（含字节、自动分类、手动规则）。只读。
   */
  listManualCategoryTargets(): Promise<ManualCategoryTargets>;
  /**
   * 按需展开目录树：返回指定目录（盘符根下第 1–4 级）的直接子目录行（第 2–5 级）；
   * 第 5 级目录不可继续展开。只读；未实现时对话框只展示初始一、二级目录。
   */
  listManualCategoryChildren?(path: string): Promise<CategoryDirRow[]>;
  /**
   * 设置或清除一条手动改分类规则：`scope` 为 `'dir'`（第 1–5 级目录路径）或 `'app'`（应用标识）；
   * `category` 为空串 = 删除规则恢复自动分类。只写自有数据库 `category_rules`；
   * 成功后总览/分类/磁盘占比按新分类统计；失败 reject 中文错误。
   */
  setManualCategory(scope: 'dir' | 'app', key: string, category: string): Promise<void>;
  getApp(id: string): Promise<AppDetail>;
  /** 合集列表摘要（按修改时间倒序）；只读。 */
  listCollections(): Promise<CollectionSummary[]>;
  /** 合集详情（成员按当前快照/索引核对）；找不到时 reject 中文错误。 */
  getCollection(id: string): Promise<CollectionDetail>;
  /** 新建合集（名称 trim、1..=80 字符、不区分大小写唯一）；只写自有 DB。 */
  createCollection(name: string): Promise<CollectionSummary>;
  /** 重命名合集（不改成员）；只写自有 DB。 */
  renameCollection(id: string, name: string): Promise<CollectionSummary>;
  /** 解散合集（只删自有 DB 的合集与成员记录，不碰用户文件）。 */
  dissolveCollection(id: string): Promise<void>;
  /** 向合集添加成员（已存在/重复跳过），返回实际新增数量。 */
  addCollectionMembers(id: string, items: CollectionCandidate[]): Promise<number>;
  /** 从合集移出单个成员，返回是否实际删除。 */
  removeCollectionMember(id: string, volume: string, key: string): Promise<boolean>;
  /** 在在线索引里搜索可加入合集的候选（名称/路径，最多 100 项）；只读。 */
  searchCollectionCandidates(query: string, limit?: number): Promise<CollectionCandidate[]>;
  /** 只读解析本地文件的结构化引用；不是可解析的引用文档/不可读时返回 null。 */
  getFileReferences(path: string): Promise<ReferenceReport | null>;
  /** 读取中心的一层关联图；中心必须在当前在线索引内且路径一致，否则 reject 中文错误。 */
  getRelations(volume: string, key: string, path: string): Promise<RelationGraph>;
  /** 写入或撤销人工关联规则（只写自有 DB）；manual 依据必填，confirm/hide 依据可空。 */
  setRelationLink(center: RelationRef, other: RelationRef, action: RelationLinkAction, reason: string): Promise<void>;
  listCategories(): Promise<CategoryShare[]>;
  /**
   * 空间占用的历史变化（只读）：按分类、一级目录、应用返回基线与最新的增减。
   * `days` 为时间窗口（7/30/90，默认近 30 天）；无快照时 `latest`/`baseline` 为 null。
   */
  getHistory(days: HistoryDays): Promise<HistoryReport>;
  getDiskCategories(drive: string): Promise<DiskCategory[]>;
  listCleanCandidates(): Promise<CleanCandidate[]>;
  /** 只读检测纯缓存文件夹（索引快照，不读取/删除用户文件）。 */
  listCacheFolders(): Promise<CacheFolder[]>;
  /** 返回 true 表示已导出，false 表示用户取消保存对话框（不弹成功提示）。 */
  exportCleanList(paths: string[]): Promise<boolean>;
  /** 触发后台刷新（立即返回，进度/完成通过 scan://* 事件）。 */
  rescan(full?: boolean): Promise<void>;
  getSettings(): Promise<Settings>;
  setSettings(settings: Settings): Promise<void>;
  listWallpapers(): Promise<WallpaperList>;
  /** Tauri：未传 sourcePath 时内部 open() 弹选图框，再 invoke('import_wallpaper', { sourcePath })；取消返回 null。 */
  importWallpaper(sourcePath?: string): Promise<ImportedWallpaper | null>;
  /** 仅 Tauri 有真实订阅；示例模式返回空取消函数。 */
  subscribeScan(handlers: ScanHandlers): Promise<() => void>;
}
