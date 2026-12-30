import { fireEvent, render } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { demoCategories, type CategoryShare } from '../lib/data';
import { buildSpaceSegments } from '../lib/space';
import { SpaceStack } from './SpaceStack';

describe('SpaceStack 分段条', () => {
  it('demo 数据渲染 button.stack-seg（11 段，长尾合并为末尾「其他」），无 span 子段', () => {
    const categories = demoCategories();
    const segments = buildSpaceSegments(categories);
    const onSelect = vi.fn();
    const { container } = render(<SpaceStack categories={categories} onSelect={onSelect} />);
    const stack = container.querySelector('.stack');
    expect(stack).not.toBeNull();
    expect(stack?.querySelectorAll('span')).toHaveLength(0);

    const buttons = Array.from(container.querySelectorAll<HTMLButtonElement>('button.stack-seg'));
    expect(buttons).toHaveLength(11);
    expect(buttons).toHaveLength(segments.length);

    buttons.forEach((button, index) => {
      const segment = segments[index];
      if (segment === undefined) throw new Error('缺少预期的分段');
      expect(button.getAttribute('type')).toBe('button');
      expect(button.style.minWidth).toBe('6px');
      // React/jsdom 会把无单位 0 规范成 0px；语义等价于 flex-basis: 0（CSS 规则里也写了 flex-basis: 0）
      expect(['0', '0px']).toContain(button.style.flexBasis);
      // jsdom 序列化超大 CSS 数值（GiB 级字节数）会截断低位；按相对误差 1e-5 校验 flex-grow == bytes
      const grow = Number(button.style.flexGrow);
      expect(Number.isFinite(grow)).toBe(true);
      expect(Math.abs(grow - segment.bytes) / segment.bytes).toBeLessThan(1e-5);
      expect(button.getAttribute('title')).toBe(segment.label);
      expect(button.getAttribute('aria-label')).toBe(segment.label);
    });

    // 末尾是「其他」：样式走 var(--cat-tail) token，tooltip 保留被合并类明细
    const last = buttons[buttons.length - 1];
    expect(last?.getAttribute('title')).toBe(
      '其他：Windows 系统 26.7 GiB (1.3%) · 备份与归档 17.6 GiB (0.9%) · 下载 2.1 GiB (0.1%)',
    );
    expect(last?.getAttribute('style')).toContain('var(--cat-tail)');
    expect(buttons[0]?.getAttribute('style')).toContain('rgb(255, 126, 121)');

    // 点击任一分段都调用 onSelect
    if (buttons[0] === undefined || last === undefined) throw new Error('缺少分段按钮');
    fireEvent.click(buttons[0]);
    fireEvent.click(last);
    expect(onSelect).toHaveBeenCalledTimes(2);
  });

  it('没有小类时不生成「其他」；未传 onSelect 时点击不抛错', () => {
    const categories: CategoryShare[] = [
      { name: '大', bytes: 80, pct: 80, color: '#7cc4ff' },
      { name: '小', bytes: 20, pct: 20, color: '#ffb86b' },
    ];
    const { container } = render(<SpaceStack categories={categories} />);
    const buttons = Array.from(container.querySelectorAll<HTMLButtonElement>('button.stack-seg'));
    expect(buttons).toHaveLength(2);
    expect(buttons.map((button) => button.getAttribute('title'))).toEqual(['大 80 B (80.0%)', '小 20 B (20.0%)']);
    const first = buttons[0];
    if (first === undefined) throw new Error('缺少分段按钮');
    expect(() => fireEvent.click(first)).not.toThrow();
  });
});
