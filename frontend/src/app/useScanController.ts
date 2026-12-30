import { useCallback, useEffect, useState } from 'react';
import { errorMessage, type ScanProgressEvent, type SpacelumeApi } from '../lib/data';

export interface ScanControllerArgs {
  api: SpacelumeApi;
  showToast(text: string): void;
  refreshData(): Promise<void>;
}

export interface ScanController {
  scanning: boolean;
  scanProgress: Readonly<Record<string, ScanProgressEvent>>;
  handleRescan(): void;
}

/** 后台扫描：Tauri 模式订阅 scan://progress 与 scan://done，并在订阅成功后触发首次 rescan(false)。 */
export function useScanController({ api, showToast, refreshData }: ScanControllerArgs): ScanController {
  const [scanning, setScanning] = useState(false);
  const [scanProgress, setScanProgress] = useState<Record<string, ScanProgressEvent>>({});

  /** 仅 Tauri：订阅 scan://progress 与 scan://done（M6 后端发事件）；示例模式不订阅。 */
  useEffect(() => {
    if (api.mode !== 'tauri') return;
    let disposed = false;
    let unsubscribe: (() => void) | null = null;
    void api
      .subscribeScan({
        onProgress: (event) => {
          setScanProgress((prev) => ({ ...prev, [event.drive]: event }));
        },
        onDone: (event) => {
          setScanning(false);
          setScanProgress({});
          void refreshData().then(
            () => {
              if (disposed) return;
              showToast(event.failed.length > 0 ? `扫描完成，${event.failed.length} 块磁盘读取失败` : '扫描完成');
            },
            (error: unknown) => {
              if (disposed) return;
              showToast(`刷新分析结果失败：${errorMessage(error)}`);
            },
          );
        },
      })
      .then(
        (fn) => {
          if (disposed) {
            fn();
            return;
          }
          unsubscribe = fn;
          // 首次启动的后台刷新在监听注册成功之后才触发：Tauri emit 不排队，若后端在 setup 里
          // 直接开扫，首轮 scan://done 可能在监听完成前发出而丢失（首启会停在「尚未扫描」）。
          // 首次无索引时 rescan(false) 由引擎内部转全量发现，已有索引则走增量。
          setScanning(true);
          setScanProgress({});
          void api.rescan(false).catch((error: unknown) => {
            if (disposed) return;
            setScanning(false);
            showToast(errorMessage(error));
          });
        },
        () => {
          // 事件订阅失败不阻塞界面；重新扫描按钮的错误仍会 toast
        },
      );
    return () => {
      disposed = true;
      if (unsubscribe !== null) unsubscribe();
    };
  }, [api, refreshData, showToast]);

  /** 重新扫描：示例模式提示不扫描；Tauri 调 rescan(false)，进度/完成由事件驱动。 */
  const handleRescan = useCallback((): void => {
    if (api.mode === 'demo') {
      showToast('示例模式：不执行真实磁盘扫描');
      return;
    }
    if (scanning) return;
    setScanning(true);
    setScanProgress({});
    void api.rescan(false).catch((error: unknown) => {
      setScanning(false);
      showToast(errorMessage(error));
    });
  }, [api, scanning, showToast]);

  return { scanning, scanProgress, handleRescan };
}
