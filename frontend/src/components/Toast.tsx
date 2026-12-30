export interface ToastProps {
  text: string;
  visible: boolean;
}

/** 底部提示条（1.8s 自动消失由 App 计时）：淡入淡出保留最后一条文案。 */
export function Toast({ text, visible }: ToastProps) {
  return (
    <div className={visible ? 'toast on' : 'toast'} role="status" aria-live="polite">
      {text}
    </div>
  );
}
