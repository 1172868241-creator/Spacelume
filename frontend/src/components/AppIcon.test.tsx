import { fireEvent, render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { AppIcon } from './AppIcon';

const app = { id: 'wechat', name: '微信' };
const firstIcon = 'data:image/png;base64,AAAA';
const secondIcon = 'data:image/png;base64,BBBB';

describe('AppIcon：真实图标优先，字形徽章兜底', () => {
  it('卡片无 icon 时渲染 34px 字形徽章（.glyph，不带 d-glyph）', () => {
    const { container } = render(<AppIcon app={app} />);
    const glyph = container.querySelector('span.glyph');
    expect(glyph?.textContent).toBe('微');
    expect(glyph?.getAttribute('aria-hidden')).toBe('true');
    expect(glyph?.classList.contains('d-glyph')).toBe(false);
    expect(container.querySelector('img')).toBeNull();
  });

  it('抽屉（sizeClass="d-glyph"）无 icon 时保留 .glyph.d-glyph 字形徽章', () => {
    const { container } = render(<AppIcon app={app} sizeClass="d-glyph" />);
    const glyph = container.querySelector('.glyph.d-glyph');
    expect(glyph?.textContent).toBe('微');
    expect(glyph?.getAttribute('aria-hidden')).toBe('true');
    expect(glyph?.getAttribute('style')).toBeNull();
    expect(container.querySelector('img')).toBeNull();
  });

  it('icon 为空字符串时同样回退字形徽章', () => {
    const { container } = render(<AppIcon app={app} icon="" />);
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('span.glyph')?.textContent).toBe('微');
  });

  it('有 icon 时渲染装饰性 img.app-icon：src 为传入 data URL、alt 为空、不可拖拽', () => {
    const { container } = render(<AppIcon app={app} icon={firstIcon} />);
    const img = container.querySelector('img');
    expect(img).not.toBeNull();
    expect(img?.getAttribute('src')).toBe(firstIcon);
    expect(img?.getAttribute('alt')).toBe('');
    expect(img?.getAttribute('draggable')).toBe('false');
    expect(img?.className).toBe('app-icon');
    expect(container.querySelector('.glyph')).toBeNull();
  });

  it('抽屉有 icon 时 img 同时带 app-icon 与 d-glyph（复用 44px 尺寸类）', () => {
    const { container } = render(<AppIcon app={app} icon={firstIcon} sizeClass="d-glyph" />);
    const img = container.querySelector('img');
    expect(img?.className).toBe('app-icon d-glyph');
    expect(img?.getAttribute('src')).toBe(firstIcon);
    expect(container.querySelector('.glyph')).toBeNull();
  });

  it('卡片图片触发 error 后回退为字形徽章', () => {
    const { container } = render(<AppIcon app={app} icon={firstIcon} />);
    const img = container.querySelector('img');
    if (img === null) throw new Error('缺少图标');
    fireEvent.error(img);
    expect(container.querySelector('img')).toBeNull();
    const glyph = container.querySelector('span.glyph');
    expect(glyph?.textContent).toBe('微');
    expect(glyph?.classList.contains('d-glyph')).toBe(false);
  });

  it('抽屉图片触发 error 后回退为 .glyph.d-glyph', () => {
    const { container } = render(<AppIcon app={app} icon={firstIcon} sizeClass="d-glyph" />);
    const img = container.querySelector('img');
    if (img === null) throw new Error('缺少图标');
    fireEvent.error(img);
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('.glyph.d-glyph')?.textContent).toBe('微');
  });

  it('失败后 icon 换成新 URL 可重新显示新图片', () => {
    const { container, rerender } = render(<AppIcon app={app} icon={firstIcon} />);
    const failed = container.querySelector('img');
    if (failed === null) throw new Error('缺少图标');
    fireEvent.error(failed);
    expect(container.querySelector('.glyph')).not.toBeNull();

    rerender(<AppIcon app={app} icon={secondIcon} />);
    const next = container.querySelector('img');
    expect(next?.getAttribute('src')).toBe(secondIcon);
    expect(container.querySelector('.glyph')).toBeNull();
  });
});
