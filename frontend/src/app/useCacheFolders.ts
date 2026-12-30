import { useCallback, useEffect, useState } from 'react';
import { errorMessage, type CacheFolder, type SpacelumeApi } from '../lib/data';

export interface CacheFoldersController {
  folders: CacheFolder[];
  loading: boolean;
  error: string | null;
  reload(): void;
}

interface CacheFoldersState {
  /** 最近一次成功加载对应的扫描时间键。 */
  loadedKey: string | null;
  folders: CacheFolder[];
  failedKey: string | null;
  error: string | null;
}

const INITIAL_STATE: CacheFoldersState = {
  loadedKey: null,
  folders: [],
  failedKey: null,
  error: null,
};

/**
 * 纯缓存文件夹懒加载：仅在进入清理名单页（active）时按当前扫描时间键读取；
 * 同一扫描结果只读取一次，扫描刷新后按新键重读；失败保留错误并可重试。
 */
export function useCacheFolders(api: SpacelumeApi, active: boolean, scanKey: string): CacheFoldersController {
  const [state, setState] = useState<CacheFoldersState>(INITIAL_STATE);
  const loading = active && state.loadedKey !== scanKey && !(state.failedKey === scanKey && state.error !== null);

  useEffect(() => {
    if (!active || state.loadedKey === scanKey) return;
    if (state.failedKey === scanKey && state.error !== null) return;
    let cancelled = false;
    void api.listCacheFolders().then(
      (folders) => {
        if (cancelled) return;
        setState({ loadedKey: scanKey, folders, failedKey: null, error: null });
      },
      (error: unknown) => {
        if (cancelled) return;
        setState((prev) => ({ ...prev, failedKey: scanKey, error: errorMessage(error) }));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [active, api, scanKey, state.error, state.failedKey, state.loadedKey]);

  const reload = useCallback((): void => {
    setState({ loadedKey: null, folders: [], failedKey: null, error: null });
  }, []);

  return { folders: state.folders, loading, error: state.error, reload };
}
