import { useCallback, useEffect, useState } from 'react';

export interface ToastState {
  text: string;
  seq: number;
  visible: boolean;
}

export interface ToastController {
  toast: ToastState;
  showToast(text: string): void;
}

/** 全局底部提示：同一时刻只显示最后一条，文案递增 seq 触发重新计时。 */
export function useToast(): ToastController {
  const [toast, setToast] = useState<ToastState>({ text: '', seq: 0, visible: false });

  const showToast = useCallback((text: string): void => {
    setToast((prev) => ({ text, seq: prev.seq + 1, visible: true }));
  }, []);

  /** Toast 1.8s 后淡出（文案保留，class 去掉 on）。 */
  useEffect(() => {
    if (!toast.visible) return;
    const timer = window.setTimeout(() => {
      setToast((prev) => ({ ...prev, visible: false }));
    }, 1800);
    return () => window.clearTimeout(timer);
  }, [toast.seq, toast.visible]);

  return { toast, showToast };
}
