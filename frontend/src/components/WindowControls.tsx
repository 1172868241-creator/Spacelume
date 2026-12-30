import { useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauriRuntime } from '../lib/data';

/** 线框图标几何：12×12 viewBox、1.4 线宽、圆头线帽/圆角连接（docs/design.md §6）。 */
const ICON_STROKE = 1.4;

function MinimizeIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
      <path d="M2 6h8" fill="none" stroke="currentColor" strokeWidth={ICON_STROKE} strokeLinecap="round" />
    </svg>
  );
}

function MaximizeIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" data-icon="maximize" aria-hidden="true" focusable="false">
      <rect
        x="2.2"
        y="2.2"
        width="7.6"
        height="7.6"
        rx="1"
        fill="none"
        stroke="currentColor"
        strokeWidth={ICON_STROKE}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function RestoreIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" data-icon="restore" aria-hidden="true" focusable="false">
      <rect
        x="2"
        y="4.2"
        width="6.2"
        height="5.8"
        rx="1"
        fill="none"
        stroke="currentColor"
        strokeWidth={ICON_STROKE}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M4.2 4.2V3a1 1 0 0 1 1-1h3.8a1 1 0 0 1 1 1v3.8a1 1 0 0 1-1 1H8.2"
        fill="none"
        stroke="currentColor"
        strokeWidth={ICON_STROKE}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function CloseIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
      <path
        d="M2.6 2.6 9.4 9.4M9.4 2.6 2.6 9.4"
        fill="none"
        stroke="currentColor"
        strokeWidth={ICON_STROKE}
        strokeLinecap="round"
      />
    </svg>
  );
}

/**
 * 内层组件：只有 Tauri 运行时才会挂载，所有 hooks 都在这里，外层条件返回不违反 hooks 规则。
 *
 * - 根节点 dataset：`data-tauri-runtime`（顶栏右侧避让）、`data-window-maximized`
 *   （`.window-frame` 去描边、按钮组贴边）、`data-window-focused`（失焦降透明度；DOM window
 *   的 focus/blur 驱动，不需要 Tauri 权限）；卸载时清掉自己设置的值。
 * - 最大化状态：`isMaximized()` 初始化 + `onResized` 监听同步；异步失败显式 catch 并 warn。
 * - 三个按钮调 `minimize()` / `toggleMaximize()` / `close()`；关闭走 Tauri 关闭窗口 →
 *   `RunEvent::Exit` → 后端 `shutdown()`，不直接 `process::exit`。
 */
function WindowControlsHost() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.tauriRuntime = 'true';
    root.dataset.windowFocused = 'true';
    return () => {
      delete root.dataset.tauriRuntime;
      delete root.dataset.windowFocused;
      delete root.dataset.windowMaximized;
    };
  }, []);

  useEffect(() => {
    document.documentElement.dataset.windowMaximized = maximized ? 'true' : 'false';
  }, [maximized]);

  useEffect(() => {
    const root = document.documentElement;
    const handleFocus = (): void => {
      root.dataset.windowFocused = 'true';
    };
    const handleBlur = (): void => {
      root.dataset.windowFocused = 'false';
    };
    window.addEventListener('focus', handleFocus);
    window.addEventListener('blur', handleBlur);
    return () => {
      window.removeEventListener('focus', handleFocus);
      window.removeEventListener('blur', handleBlur);
    };
  }, []);

  useEffect(() => {
    const appWindow = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | null = null;

    const syncMaximized = async (): Promise<void> => {
      try {
        const value = await appWindow.isMaximized();
        if (!disposed) setMaximized(value);
      } catch (error: unknown) {
        console.warn('读取窗口最大化状态失败', error);
      }
    };

    void syncMaximized();
    void appWindow
      .onResized(() => {
        void syncMaximized();
      })
      .then(
        (stop) => {
          if (disposed) {
            // 监听注册晚于卸载：立即反注册，避免遗留监听。
            stop();
            return;
          }
          unlisten = stop;
        },
        (error: unknown) => {
          console.warn('监听窗口尺寸变化失败', error);
        },
      );

    return () => {
      disposed = true;
      if (unlisten !== null) {
        unlisten();
        unlisten = null;
      }
    };
  }, []);

  const handleMinimize = (): void => {
    void getCurrentWindow()
      .minimize()
      .catch((error: unknown) => {
        console.warn('最小化窗口失败', error);
      });
  };

  const handleToggleMaximize = (): void => {
    void getCurrentWindow()
      .toggleMaximize()
      .catch((error: unknown) => {
        console.warn('切换窗口最大化失败', error);
      });
  };

  const handleClose = (): void => {
    void getCurrentWindow()
      .close()
      .catch((error: unknown) => {
        console.warn('关闭窗口失败', error);
      });
  };

  const maximizeLabel = maximized ? '还原' : '最大化';

  return (
    <div className="window-controls" data-maximized={maximized ? 'true' : 'false'} role="group" aria-label="窗口控制">
      <button type="button" className="win-btn win-min" title="最小化" aria-label="最小化" onClick={handleMinimize}>
        <MinimizeIcon />
      </button>
      <button
        type="button"
        className="win-btn win-max"
        title={maximizeLabel}
        aria-label={maximizeLabel}
        onClick={handleToggleMaximize}
      >
        {maximized ? <RestoreIcon /> : <MaximizeIcon />}
      </button>
      <button type="button" className="win-btn win-close" title="关闭" aria-label="关闭" onClick={handleClose}>
        <CloseIcon />
      </button>
    </div>
  );
}

/**
 * 无边框窗口控制按钮组（docs/design.md §3.0 / §6）：只在 Tauri 运行时渲染；
 * 纯浏览器 dev / jsdom 无 `window.__TAURI_INTERNALS__` 时不渲染任何 DOM、不占位。
 */
export function WindowControls() {
  if (!isTauriRuntime()) return null;
  return <WindowControlsHost />;
}
