import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useAppData } from './app/useAppData';
import { useCacheFolders } from './app/useCacheFolders';
import { useAppDrawer } from './app/useAppDrawer';
import { useAppIcons } from './app/useAppIcons';
import { useCleanSelection } from './app/useCleanSelection';
import { useFilePreviews } from './app/useFilePreviews';
import { useScanController } from './app/useScanController';
import { useSettingsController } from './app/useSettingsController';
import { useToast } from './app/useToast';
import { useWallpaperController } from './app/useWallpaperController';
import { AppDrawer } from './components/AppDrawer';
import { GlobalTopbar } from './components/GlobalTopbar';
import { ScanProgressPanel } from './components/ScanProgressPanel';
import type { AppKindFilter } from './components/Segmented';
import { Sidebar, type ViewId } from './components/Sidebar';
import { Toast } from './components/Toast';
import { WallpaperPicker } from './components/WallpaperPicker';
import { WindowControls } from './components/WindowControls';
import { createSpacelumeApi, errorMessage, isDiskAvailable, matchesAppQuery, type SpacelumeApi } from './lib/data';
import { AppsView } from './views/Apps';
import { CategoriesView } from './views/Categories';
import { CleanListView } from './views/CleanList';
import { CollectionsView } from './views/Collections';
import { DisksView } from './views/Disks';
import { HistoryView } from './views/History';
import { OverviewView } from './views/Overview';

export interface AppProps {
  /** 可注入数据源；缺省按运行环境选择（Tauri → invoke，浏览器 → 示例数据）。 */
  api?: SpacelumeApi;
}

/** 等两帧绘制完成再回调（rAF 不可用时退回 32ms 定时器），用于让加载屏先按当前主题完成首帧再显示窗口。 */
function afterTwoFrames(callback: () => void): void {
  if (typeof window.requestAnimationFrame === 'function') {
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(callback);
    });
  } else {
    window.setTimeout(callback, 32);
  }
}

/**
 * Spacelume 主界面（单页，React state 切页，不引路由库）：
 * 侧栏 7 视图（总览 / 变化 / 应用与游戏 / 分类 / 磁盘 / 清理名单 / 合集）+ 全局顶栏（全局搜索、状态徽章、
 * 重新扫描、主题、壁纸）、应用卡右侧详情抽屉、清理名单勾选/全选/CSV 导出、合集与引用文档面板、
 * 壁纸设置面板（内置 + 用户目录 + 纯色 + 本地选图 + 五项参数；打开快照、只预览、应用才写回）。
 * 各领域状态与副作用拆在 ./app/ 下的自定义 hook；本组件保留启动编排（boot effect）、派生数据与渲染。
 */
export default function App({ api: providedApi }: AppProps = {}) {
  const [api] = useState<SpacelumeApi>(() => providedApi ?? createSpacelumeApi());
  const [view, setView] = useState<ViewId>('overview');
  const [query, setQuery] = useState('');
  const [kind, setKind] = useState<AppKindFilter>('全部');
  const mainRef = useRef<HTMLDivElement>(null);

  const { toast, showToast } = useToast();
  const { theme, tuning, persistSettings, handleToggleTheme, applyBootSettings } = useSettingsController({
    api,
    showToast,
  });
  const {
    phase,
    loadError,
    overview,
    disks,
    apps,
    categories,
    diskCategories,
    cleanCandidates,
    cleanCandidatesLoaded,
    applySnapshot,
    applyCleanCandidates,
    markCleanCandidatesSettled,
    loadDiskCategories,
    markReady,
    markError,
    clearLoadError,
  } = useAppData(api);
  // 真实图标只是增强显示：异步加载，未到/失败/无图标时卡片与抽屉继续显示字形徽章。
  const icons = useAppIcons(api, apps);
  // 清理名单缩略图/音频封面：无条件调用，仅进入清理名单且候选行接近视口时才按需请求。
  const cleanCandidatePaths = useMemo(() => cleanCandidates.map((item) => item.path), [cleanCandidates]);
  const { previews, request: requestPreview } = useFilePreviews(api, cleanCandidatePaths);
  const { selectedPaths, exporting, toggleSelected, toggleAllClean, handleExportClean, pruneSelection } =
    useCleanSelection({ api, cleanCandidates, showToast });
  const {
    folders: cacheFolders,
    loading: cacheFoldersLoading,
    error: cacheFoldersError,
    reload: reloadCacheFolders,
  } = useCacheFolders(api, phase === 'ready' && view === 'list', overview?.scanned_at ?? '');
  const {
    wallpapers,
    currentWallpaperId,
    tuning: previewTuning,
    wallOpen,
    importingWallpaper,
    applyingSettings,
    wallWrapRef,
    toggleWallpaperPanel,
    handleSelectWallpaper,
    handleImportWallpaper,
    handleLocalWallpaperFile,
    handleTuningChange,
    handleResetWallpaperSettings,
    handleApplyWallpaperSettings,
    closeWallpaperPanel,
    initializeWallpaper,
  } = useWallpaperController({ api, persistSettings, savedTuning: tuning, showToast });

  const cleanRequestRef = useRef(0);

  /** 清理名单异步加载：不阻塞首屏；并发请求只采纳最后一次发起的结果。 */
  const loadCleanCandidates = useCallback((): void => {
    cleanRequestRef.current += 1;
    const requestId = cleanRequestRef.current;
    void api.listCleanCandidates().then(
      (list) => {
        if (cleanRequestRef.current !== requestId) return;
        applyCleanCandidates(list);
        pruneSelection(list);
      },
      (error: unknown) => {
        if (cleanRequestRef.current !== requestId) return;
        markCleanCandidatesSettled();
        showToast(`读取清理名单失败：${errorMessage(error)}`);
      },
    );
  }, [api, applyCleanCandidates, markCleanCandidatesSettled, pruneSelection, showToast]);

  /** 扫描完成后的数据刷新：保留当前视图与搜索词；剪掉已不存在的清理名单勾选。 */
  const refreshData = useCallback(async (): Promise<void> => {
    const [ov, diskList, appList, categoryList] = await Promise.all([
      api.getOverview(),
      api.listDisks(),
      api.listApps(),
      api.listCategories(),
    ]);
    applySnapshot({
      overview: ov,
      disks: diskList,
      apps: appList,
      categories: categoryList,
    });
    await loadDiskCategories(diskList);
    markReady();
    clearLoadError();
    loadCleanCandidates();
  }, [api, applySnapshot, clearLoadError, loadDiskCategories, loadCleanCandidates, markReady]);

  /** 「其他已用」手动归类变化后刷新总览/分类/磁盘占比（后台执行，不阻塞对话框）。 */
  const handleCategoriesChanged = useCallback((): void => {
    void refreshData().catch((error: unknown) => {
      showToast(`刷新分类统计失败：${errorMessage(error)}`);
    });
  }, [refreshData, showToast]);

  /**
   * 启动：并行取核心数据 + 设置（非致命）+ 壁纸列表（非致命）；壁纸初始化只认 list.current。
   * 设置单独提前应用：主题不等数据查询完成；应用主题并完成两帧绘制后请求显示主窗口
   * （主窗口以 `visible: false` 创建，避免 WebView 首帧前露出纯色底；Rust 另有 3 秒兜底）。
   */
  useEffect(() => {
    let cancelled = false;
    const boot = async (): Promise<void> => {
      const settingsPromise = api.getSettings().then(
        (settings) => ({ ok: true as const, settings }),
        () => ({ ok: false as const }),
      );
      // 主题与已保存的壁纸参数先于数据到达即应用，避免浅色主题下加载屏先以深色显示。
      const settingsApplied = settingsPromise.then((settingsResult) => {
        if (cancelled) return;
        applyBootSettings(settingsResult);
        afterTwoFrames(() => {
          if (cancelled) return;
          void api.showMainWindow?.().catch(() => undefined);
        });
      });
      // 清理名单读取较慢且首屏不依赖它：启动即并行请求，完成后再更新列表与勾选状态。
      loadCleanCandidates();
      try {
        const [ov, diskList, appList, categoryList, wallpaperResult] = await Promise.all([
          api.getOverview(),
          api.listDisks(),
          api.listApps(),
          api.listCategories(),
          api.listWallpapers().then(
            (list) => ({ ok: true as const, list }),
            () => ({ ok: false as const }),
          ),
        ]);
        // 等主题 + 已保存的壁纸参数应用完成，再放行壁纸初始化与首屏就绪（参数在壁纸就绪时已生效）。
        await settingsApplied;
        if (cancelled) return;

        applySnapshot({
          overview: ov,
          disks: diskList,
          apps: appList,
          categories: categoryList,
        });
        await loadDiskCategories(diskList);
        if (cancelled) return;

        // 初始化当前壁纸：只以 list_wallpapers().current 为准；调用失败/列表为空时退回内置兜底列表。
        // 内部按原顺序 setWallpapers → currentWallpaperRef → setCurrentWallpaperId → onReady（setPhase('ready')）。
        await initializeWallpaper(wallpaperResult, () => cancelled, markReady);
      } catch (error) {
        if (cancelled) return;
        markError(errorMessage(error));
      }
    };
    void boot();
    return () => {
      cancelled = true;
    };
  }, [
    api,
    applyBootSettings,
    applySnapshot,
    initializeWallpaper,
    loadCleanCandidates,
    loadDiskCategories,
    markError,
    markReady,
  ]);

  const { scanning, scanProgress, handleRescan } = useScanController({ api, refreshData, showToast });
  const { drawerOpen, drawerApp, drawerLoading, drawerError, openApp, closeDrawer } = useAppDrawer(api);

  /**
   * 在系统文件管理器中打开所在位置（清理行 / 抽屉位置共用）：只调用外部打开接口，
   * 不执行文件、不写用户文件；失败只提示中文原因，不把路径写进日志。
   */
  const handleOpenLocation = useCallback(
    (path: string): void => {
      const open = api.openInFileManager;
      if (typeof open !== 'function') {
        showToast('示例模式不支持打开文件管理器');
        return;
      }
      void open(path).catch((error: unknown) => {
        showToast(`打开位置失败：${errorMessage(error)}`);
      });
    },
    [api, showToast],
  );

  /** Esc：先关抽屉；没有打开的抽屉时再关壁纸面板。 */
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent): void => {
      if (event.key !== 'Escape') return;
      if (drawerOpen) closeDrawer();
      else if (wallOpen) closeWallpaperPanel();
    };
    document.addEventListener('keydown', handleKeyDown);
    return () => document.removeEventListener('keydown', handleKeyDown);
  }, [closeDrawer, closeWallpaperPanel, drawerOpen, wallOpen]);

  /** 切页：React state，不写 hash、不引路由库；顺手关闭壁纸面板并回到主区顶部。 */
  const navigate = useCallback(
    (next: ViewId): void => {
      setView(next);
      closeWallpaperPanel();
      if (mainRef.current !== null) mainRef.current.scrollTop = 0;
    },
    [closeWallpaperPanel],
  );

  /**
   * 全局搜索：词由 App 统一持有（跨页保留）。
   * - 总览：过滤 top6；应用与游戏：过滤全部（并可叠加类型分段）；
   * - 其它页面（分类 / 磁盘 / 清理名单 / 合集）输入非空搜索词：自动切到「应用与游戏」并把
   *   类型分段重置为「全部」，保证看得到结果；
   * - 清空（或只剩空白）不改视图、不跳转。
   */
  const handleQueryChange = useCallback(
    (next: string): void => {
      setQuery(next);
      if (next.trim().length === 0) return;
      if (view !== 'overview' && view !== 'apps') {
        setKind('全部');
        setView('apps');
        closeWallpaperPanel();
        if (mainRef.current !== null) mainRef.current.scrollTop = 0;
      }
    },
    [closeWallpaperPanel, view],
  );

  /* ------------------------------ 派生数据 ------------------------------ */

  const sortedApps = useMemo(() => [...apps].sort((a, b) => b.bytes - a.bytes), [apps]);
  const normalizedQuery = query.trim().toLowerCase();
  const overviewApps = useMemo(
    () => sortedApps.filter((app) => matchesAppQuery(app, normalizedQuery)).slice(0, 6),
    [normalizedQuery, sortedApps],
  );
  const filteredApps = useMemo(
    () => sortedApps.filter((app) => (kind === '全部' || app.kind === kind) && matchesAppQuery(app, normalizedQuery)),
    [kind, normalizedQuery, sortedApps],
  );
  const sortedCategories = useMemo(() => [...categories].sort((a, b) => b.bytes - a.bytes), [categories]);
  const availableDisks = useMemo(() => disks.filter(isDiskAvailable), [disks]);
  const overviewDisks = useMemo(() => availableDisks.slice(0, 2), [availableDisks]);
  const minFreeBytes = useMemo(
    () =>
      availableDisks.reduce<number | null>(
        (min, disk) => (min === null || disk.free_bytes < min ? disk.free_bytes : min),
        null,
      ),
    [availableDisks],
  );

  /* ------------------------------ 渲染 ------------------------------ */

  if (phase === 'loading') {
    return (
      <>
        <div className="bg" aria-hidden="true" />
        <div className="state-screen" role="status">
          <div className="card state-card">
            <div className="state-title">正在读取分析结果…</div>
          </div>
        </div>
        <WindowControls />
        <div className="window-frame" aria-hidden="true" />
      </>
    );
  }

  if (phase === 'error' || overview === null) {
    return (
      <>
        <div className="bg" aria-hidden="true" />
        <div className="state-screen">
          <div className="card state-card">
            <div className="state-title">{scanning ? '正在扫描磁盘…' : '暂时无法读取分析结果'}</div>
            {scanning ? (
              <ScanProgressPanel progress={scanProgress} />
            ) : (
              <>
                <p className="state-detail">{loadError ?? '没有可用的分析数据'}</p>
                <button type="button" className="btn primary" onClick={handleRescan}>
                  重新扫描
                </button>
              </>
            )}
          </div>
        </div>
        <WindowControls />
        <div className="window-frame" aria-hidden="true" />
      </>
    );
  }

  const wallpaperPickerNode = (
    <div className="wall-wrap" ref={wallWrapRef}>
      <WallpaperPicker
        open={wallOpen}
        items={wallpapers}
        currentId={currentWallpaperId}
        tuning={previewTuning}
        mode={api.mode}
        importing={importingWallpaper}
        applying={applyingSettings}
        onToggle={toggleWallpaperPanel}
        onSelect={handleSelectWallpaper}
        onImport={handleImportWallpaper}
        onPickLocalFile={handleLocalWallpaperFile}
        onTuningChange={handleTuningChange}
        onApply={() => {
          void handleApplyWallpaperSettings();
        }}
        onCancel={closeWallpaperPanel}
        onReset={handleResetWallpaperSettings}
      />
    </div>
  );

  return (
    <>
      <div className="bg" aria-hidden="true" />
      <div className="app">
        <Sidebar
          view={view}
          onNavigate={navigate}
          appsCount={overview.apps_count}
          drivesOnline={overview.drives_online}
          usedBytes={overview.used_bytes}
          totalBytes={overview.total_bytes}
          freeBytes={overview.free_bytes}
        />
        {/* 主区顶部 24px 留白由独立的、不滚动的 .main-top-drag 承接拖拽；真正滚动的是 .main-scroll。
            不能把 data-tauri-drag-region 放在滚动容器上：在右侧滚动条上按下时事件 target 是滚动容器，
            Tauri drag.js 会把它当标题栏而抢走拖动，导致滑块无法拖动、窗口反而跟着走。 */}
        <main className="main" id="main">
          <div className="main-top-drag" data-tauri-drag-region aria-hidden="true" />
          <div className="main-scroll" ref={mainRef}>
            <GlobalTopbar
              query={query}
              onQueryChange={handleQueryChange}
              scanning={scanning}
              scanProgress={scanProgress}
              scannedAt={overview.scanned_at}
              onRescan={handleRescan}
              theme={theme}
              onToggleTheme={handleToggleTheme}
              wallpaperPicker={wallpaperPickerNode}
            />
            {view === 'overview' ? (
              <OverviewView
                overview={overview}
                categories={sortedCategories}
                apps={overviewApps}
                icons={icons}
                disks={overviewDisks}
                minFreeBytes={minFreeBytes}
                api={api}
                showToast={showToast}
                onCategoriesChanged={handleCategoriesChanged}
                onNavigate={navigate}
                onOpenApp={openApp}
              />
            ) : null}
            {view === 'history' ? <HistoryView api={api} refreshKey={overview.scanned_at ?? ''} /> : null}
            {view === 'apps' ? (
              <AppsView apps={filteredApps} icons={icons} kind={kind} onKindChange={setKind} onOpenApp={openApp} />
            ) : null}
            {view === 'categories' ? (
              <CategoriesView categories={sortedCategories} usedBytes={overview.used_bytes} />
            ) : null}
            {view === 'disks' ? (
              <DisksView
                drivesOnline={overview.drives_online}
                totalBytes={overview.total_bytes}
                disks={disks}
                categoriesByDrive={diskCategories}
                rescanning={scanning}
                onRetry={handleRescan}
              />
            ) : null}
            {view === 'list' ? (
              <CleanListView
                candidates={cleanCandidates}
                loading={!cleanCandidatesLoaded}
                selectedPaths={selectedPaths}
                exporting={exporting}
                previews={previews}
                onPreviewRequest={requestPreview}
                onOpenLocation={handleOpenLocation}
                onToggle={toggleSelected}
                onToggleAll={toggleAllClean}
                onExport={handleExportClean}
                cacheFolders={cacheFolders}
                cacheLoading={cacheFoldersLoading}
                cacheError={cacheFoldersError}
                onReloadCacheFolders={reloadCacheFolders}
              />
            ) : null}
            {view === 'collections' ? (
              <CollectionsView api={api} onOpenLocation={handleOpenLocation} showToast={showToast} />
            ) : null}
          </div>
        </main>
        <WindowControls />
      </div>
      <div className={drawerOpen ? 'scrim on' : 'scrim'} aria-hidden="true" onClick={closeDrawer} />
      <AppDrawer
        open={drawerOpen}
        app={drawerApp}
        icon={drawerApp !== null ? icons[drawerApp.id] : undefined}
        loading={drawerLoading}
        error={drawerError}
        onClose={closeDrawer}
        onOpenLocation={handleOpenLocation}
      />
      <Toast text={toast.text} visible={toast.visible} />
      <div className="window-frame" aria-hidden="true" />
    </>
  );
}
