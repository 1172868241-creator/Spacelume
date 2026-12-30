import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { DiskInfo } from '../lib/data';
import { GIB } from '../lib/format';
import { DiskRow } from './DiskRow';

function disk(overrides: Partial<DiskInfo>): DiskInfo {
  const used = Math.round(118.1 * GIB);
  const free = Math.round(82.7 * GIB);
  return {
    drive: 'C:',
    name: '系统盘',
    fs: 'NTFS',
    used_bytes: used,
    free_bytes: free,
    total_bytes: used + free,
    pct: (used / (used + free)) * 100,
    state: 'online',
    ...overrides,
  };
}

describe('DiskRow 磁盘小行', () => {
  it('主标签行盘符+卷标融合（整行 title），右侧百分比，次级容量行单独一行', () => {
    const { container } = render(<DiskRow disk={disk({})} />);
    const row = container.querySelector('.disk');
    expect(row).not.toBeNull();
    const title = row?.querySelector('.disk-title');
    expect(title?.textContent).toBe('C:系统盘');
    expect(title?.getAttribute('title')).toBe('C: 系统盘');
    expect(title?.querySelector('.drive')?.textContent).toBe('C:');
    expect(title?.querySelector('.disk-name')?.textContent).toBe('系统盘');

    expect(row?.querySelector('.disk-pct')?.textContent).toBe('58.8%');
    const info = row?.querySelector('.disk-info');
    expect(info?.textContent).toBe('已用 118.1 GiB / 剩余 82.7 GiB');
    expect(info?.getAttribute('title')).toBe('已用 118.1 GiB / 剩余 82.7 GiB');
    // 次级容量行只含一个文本片段，不再拆成两段（已用/总量 + 剩余）
    expect(info?.children).toHaveLength(0);
  });

  it('卷标为空或纯空白时回退「本地磁盘」', () => {
    const empty = render(
      <DiskRow
        disk={disk({ drive: 'D', name: '', used_bytes: 5 * GIB, free_bytes: 5 * GIB, total_bytes: 10 * GIB, pct: 50 })}
      />,
    );
    expect(empty.container.querySelector('.disk-title')?.textContent).toBe('D:本地磁盘');
    expect(empty.container.querySelector('.disk-title')?.getAttribute('title')).toBe('D: 本地磁盘');
    expect(empty.container.querySelector('.disk-info')?.textContent).toBe('已用 5.00 GiB / 剩余 5.00 GiB');
    empty.unmount();

    const spaces = render(<DiskRow disk={disk({ drive: 'E:', name: '   ' })} />);
    expect(spaces.container.querySelector('.disk-title')?.textContent).toBe('E:本地磁盘');
    expect(spaces.container.querySelector('.disk-title')?.getAttribute('title')).toBe('E: 本地磁盘');
  });
});
