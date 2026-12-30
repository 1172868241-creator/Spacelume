import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

/** 壁纸调参写入 html 行内样式的变量：每个测试后清掉，避免上一个用例的预览/主题覆盖泄漏到下一个。 */
const TUNING_INLINE_VARS = [
  '--bg-blur',
  '--frost-scale',
  '--saturation-scale',
  '--surface',
  '--side-bg',
  '--drawer-bg',
  '--border',
  '--border-2',
  '--window-border',
];

afterEach(() => {
  cleanup();
  const style = document.documentElement.style;
  for (const name of TUNING_INLINE_VARS) style.removeProperty(name);
  delete document.documentElement.dataset.theme;
});
