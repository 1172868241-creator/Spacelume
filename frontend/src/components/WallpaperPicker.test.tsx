import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { demoWallpapers, type WallpaperTuning } from '../lib/data';
import { WallpaperPicker, type WallpaperPickerProps } from './WallpaperPicker';

const tuning: WallpaperTuning = {
  background_blur: 5,
  frost: 80,
  glass_transparency: 10,
  saturation: 120,
  edge_highlight: 90,
};

function makeProps(overrides: Partial<WallpaperPickerProps> = {}): WallpaperPickerProps {
  return {
    open: true,
    items: demoWallpapers(),
    currentId: 'builtin:star-city.jpg',
    tuning,
    mode: 'demo',
    importing: false,
    applying: false,
    onToggle: vi.fn(),
    onSelect: vi.fn(),
    onImport: vi.fn(),
    onPickLocalFile: vi.fn(),
    onTuningChange: vi.fn(),
    onApply: vi.fn(),
    onCancel: vi.fn(),
    onReset: vi.fn(),
    ...overrides,
  };
}

describe('WallpaperPicker（壁纸设置面板）', () => {
  it('关闭时只渲染壁纸按钮；打开时 dialog 名称为「壁纸设置」，有标题/关闭按钮/壁纸网格与选择本地图片', () => {
    const closed = makeProps({ open: false });
    const first = render(<WallpaperPicker {...closed} />);
    const toggle = screen.getByRole('button', { name: '壁纸' });
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(toggle);
    expect(closed.onToggle).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog', { name: '壁纸设置' })).toBeNull();
    first.unmount();

    const props = makeProps();
    render(<WallpaperPicker {...props} />);
    const panel = screen.getByRole('dialog', { name: '壁纸设置' });
    expect(within(panel).getByText('壁纸设置')).toBeTruthy();
    expect(within(panel).getByRole('button', { name: '关闭壁纸设置' })).toBeTruthy();
    expect(within(panel).getByText('当前壁纸：星空之城 4K')).toBeTruthy();
    expect(within(panel).getByRole('button', { name: '星空之城 4K' }).getAttribute('aria-pressed')).toBe('true');
    expect(within(panel).getByRole('button', { name: '纯色背景' }).getAttribute('aria-pressed')).toBe('false');
    expect(within(panel).getByRole('button', { name: '选择本地图片…' })).toBeTruthy();
    for (const name of ['恢复默认', '取消', '应用']) {
      expect(within(panel).getByRole('button', { name })).toBeTruthy();
    }
    // 当前预览壁纸变化时名称同步可见（纯色背景项）。
    const solid = render(<WallpaperPicker {...makeProps({ currentId: 'solid' })} />);
    expect(within(solid.container).getByText('当前壁纸：纯色背景')).toBeTruthy();
  });

  it('五行滑块的名称/顺序/min/max/step=1 与可见数值文本（背景模糊带 px、其余 %）', () => {
    render(<WallpaperPicker {...makeProps()} />);
    const panel = screen.getByRole('dialog', { name: '壁纸设置' });
    const expected = [
      ['背景模糊', '0', '24', '5 px'],
      ['磨砂强度', '0', '100', '80%'],
      ['玻璃透明度', '0', '100', '10%'],
      ['色彩浓度', '50', '150', '120%'],
      ['边缘高光', '0', '100', '90%'],
    ] as const;
    const sliders = within(panel).getAllByRole('slider');
    expect(sliders).toHaveLength(5);
    expected.forEach(([name, min, max, valueText], index) => {
      const slider = within(panel).getByRole('slider', { name });
      expect(sliders[index]).toBe(slider);
      expect(slider.getAttribute('min')).toBe(min);
      expect(slider.getAttribute('max')).toBe(max);
      expect(slider.getAttribute('step')).toBe('1');
      expect(within(panel).getByText(valueText)).toBeTruthy();
    });
  });

  it('滑块调整回调携带对应字段新值并保留其它四项；壁纸点选/关闭/取消/恢复默认/应用回调正确', () => {
    const props = makeProps();
    render(<WallpaperPicker {...props} />);
    const panel = screen.getByRole('dialog', { name: '壁纸设置' });
    const changes = [
      ['背景模糊', 12, { ...tuning, background_blur: 12 }],
      ['磨砂强度', 40, { ...tuning, frost: 40 }],
      ['玻璃透明度', 100, { ...tuning, glass_transparency: 100 }],
      ['色彩浓度', 150, { ...tuning, saturation: 150 }],
      ['边缘高光', 0, { ...tuning, edge_highlight: 0 }],
    ] as const;
    for (const [name, value, expected] of changes) {
      const slider = within(panel).getByRole('slider', { name });
      fireEvent.change(slider, { target: { value: String(value) } });
      expect(props.onTuningChange).toHaveBeenLastCalledWith(expected);
    }
    expect(props.onTuningChange).toHaveBeenCalledTimes(5);

    fireEvent.click(within(panel).getByRole('button', { name: '你的名字' }));
    expect(props.onSelect).toHaveBeenCalledTimes(1);

    fireEvent.click(within(panel).getByRole('button', { name: '关闭壁纸设置' }));
    fireEvent.click(within(panel).getByRole('button', { name: '取消' }));
    expect(props.onCancel).toHaveBeenCalledTimes(2);
    fireEvent.click(within(panel).getByRole('button', { name: '恢复默认' }));
    expect(props.onReset).toHaveBeenCalledTimes(1);
    fireEvent.click(within(panel).getByRole('button', { name: '应用' }));
    expect(props.onApply).toHaveBeenCalledTimes(1);
  });

  it('点选壁纸传入完整项；Tauri 点击导入调用 onImport，示例模式文件输入调用 onPickLocalFile', () => {
    const props = makeProps();
    const view = render(<WallpaperPicker {...props} />);
    const panel = screen.getByRole('dialog', { name: '壁纸设置' });
    const items = demoWallpapers();
    fireEvent.click(within(panel).getByRole('button', { name: '你的名字' }));
    const picked = items.find((item) => item.name === '你的名字');
    expect(picked).toBeDefined();
    expect(props.onSelect).toHaveBeenCalledWith(picked);

    fireEvent.click(within(panel).getByRole('button', { name: '选择本地图片…' }));
    expect(props.onImport).not.toHaveBeenCalled();
    const input = within(panel).getByLabelText('选择本地壁纸图片');
    if (!(input instanceof HTMLInputElement)) throw new Error('本地选图应是 input');
    const file = new File(['x'], '壁纸.png', { type: 'image/png' });
    fireEvent.change(input, { target: { files: [file] } });
    expect(props.onPickLocalFile).toHaveBeenCalledTimes(1);
    expect(props.onPickLocalFile).toHaveBeenCalledWith(file);
    view.unmount();

    const tauriImport = vi.fn();
    const tauriView = render(<WallpaperPicker {...makeProps({ mode: 'tauri', onImport: tauriImport })} />);
    const tauriPanel = screen.getByRole('dialog', { name: '壁纸设置' });
    fireEvent.click(within(tauriPanel).getByRole('button', { name: '选择本地图片…' }));
    expect(tauriImport).toHaveBeenCalledTimes(1);
    expect(within(tauriPanel).queryByLabelText('选择本地壁纸图片')).toBeNull();
    tauriView.unmount();
  });

  it('应用保存中：关闭/取消/恢复默认/应用/滑块/壁纸项/导入均禁用', () => {
    render(<WallpaperPicker {...makeProps({ applying: true })} />);
    const panel = screen.getByRole('dialog', { name: '壁纸设置' });
    for (const name of ['关闭壁纸设置', '恢复默认', '取消', '应用', '选择本地图片…']) {
      const button = within(panel).getByRole('button', { name });
      expect(button.hasAttribute('disabled'), `${name} 应禁用`).toBe(true);
    }
    for (const slider of within(panel).getAllByRole('slider')) {
      expect(slider.hasAttribute('disabled')).toBe(true);
    }
    expect(within(panel).getByRole('button', { name: '你的名字' }).hasAttribute('disabled')).toBe(true);
  });
});
