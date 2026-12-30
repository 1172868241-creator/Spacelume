import { useCallback, useEffect, useState } from 'react';
import { errorMessage, type AppDetail, type SpacelumeApi } from '../lib/data';

export interface AppDrawerController {
  drawerOpen: boolean;
  drawerApp: AppDetail | null;
  drawerLoading: boolean;
  drawerError: string | null;
  openApp(id: string): void;
  closeDrawer(): void;
}

/** 应用详情抽屉：打开时清空旧详情并拉 getApp；已取消/已切换的请求结果不写入。 */
export function useAppDrawer(api: SpacelumeApi): AppDrawerController {
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [drawerId, setDrawerId] = useState<string | null>(null);
  const [drawerApp, setDrawerApp] = useState<AppDetail | null>(null);
  const [drawerLoading, setDrawerLoading] = useState(false);
  const [drawerError, setDrawerError] = useState<string | null>(null);

  const openApp = useCallback((id: string): void => {
    setDrawerApp(null);
    setDrawerError(null);
    setDrawerLoading(true);
    setDrawerId(id);
    setDrawerOpen(true);
  }, []);

  const closeDrawer = useCallback((): void => {
    setDrawerOpen(false);
  }, []);

  useEffect(() => {
    if (!drawerOpen || drawerId === null) return;
    let cancelled = false;
    api.getApp(drawerId).then(
      (detail) => {
        if (cancelled) return;
        setDrawerApp(detail);
        setDrawerLoading(false);
      },
      (error: unknown) => {
        if (cancelled) return;
        setDrawerLoading(false);
        setDrawerError(errorMessage(error));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, drawerId, drawerOpen]);

  return { drawerOpen, drawerApp, drawerLoading, drawerError, openApp, closeDrawer };
}
