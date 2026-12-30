import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_WALLPAPER_ID, demoWallpapers, type WallpaperItem, type WallpaperList } from './data';
import {
  applyWallpaperTuning,
  applyWallpaperVars,
  DEFAULT_WALLPAPER_TUNING,
  fallbackWallpaper,
  fallbackWallpaperList,
  isSupportedWallpaperFileName,
  normalizeWallpaperTuning,
  preloadImage,
  prepareWallpaper,
  resolveCurrentWallpaper,
  WALLPAPER_TUNING_FIELDS,
  wallpaperDisplayNameFromFile,
  wallpaperPosition,
  wallpaperSource,
} from './wallpaper';

class StubImage {
  static instances: StubImage[] = [];
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  private source = '';
  get src(): string {
    return this.source;
  }
  set src(value: string) {
    this.source = value;
    StubImage.instances.push(this);
  }
}

function must<T>(value: T | undefined, what: string): T {
  if (value === undefined) throw new Error(`缺少 ${what}`);
  return value;
}

afterEach(() => {
  vi.unstubAllGlobals();
  StubImage.instances = [];
  document.documentElement.removeAttribute('style');
  delete document.documentElement.dataset.theme;
});

describe('壁纸元数据：内置顺序、名称、位置与来源', () => {
  const items = demoWallpapers();
  const find = (id: string): WallpaperItem =>
    must(
      items.find((item) => item.id === id),
      id,
    );

  it('内置 4 张 + 纯色：名称与顺序按 docs/design.md §2.7', () => {
    expect(items.map((item) => item.name)).toEqual([
      '星空之城 4K',
      'Sunset Cityscape',
      '你的名字',
      'Walk in the rain',
      '纯色背景',
    ]);
    expect(items.map((item) => item.id)).toEqual([
      'builtin:star-city.jpg',
      'builtin:sunset-cityscape.jpg',
      'builtin:your-name.jpg',
      'builtin:walk-in-rain.jpg',
      'solid',
    ]);
  });

  it('background-position：星空之城 4K 50% 42%、Sunset Cityscape 32% 50%、你的名字 50% 35%、Walk in the rain 50% 55%、纯色 50% 50%', () => {
    expect(wallpaperPosition(find('builtin:star-city.jpg'))).toBe('50% 42%');
    expect(wallpaperPosition(find('builtin:sunset-cityscape.jpg'))).toBe('32% 50%');
    expect(wallpaperPosition(find('builtin:your-name.jpg'))).toBe('50% 35%');
    expect(wallpaperPosition(find('builtin:walk-in-rain.jpg'))).toBe('50% 55%');
    expect(wallpaperPosition(find('solid'))).toBe('50% 50%');
    expect(wallpaperPosition({ id: 'user:abc.png', name: 'abc', kind: 'user', url: 'asset://localhost/abc.png' })).toBe(
      '50% 50%',
    );
  });

  it('wallpaperSource：内置走 /wallpapers/<file>，用户图用已转换的 url，纯色为 null', () => {
    expect(wallpaperSource(find('builtin:star-city.jpg'))).toBe('/wallpapers/star-city.jpg');
    expect(wallpaperSource(find('solid'))).toBeNull();
    expect(wallpaperSource({ id: 'user:abc.png', name: 'abc', kind: 'user', path: 'C:\\w\\abc.png' })).toBeNull();
    expect(
      wallpaperSource({
        id: 'user:abc.png',
        name: 'abc',
        kind: 'user',
        path: 'C:\\w\\abc.png',
        url: 'asset://localhost/abc.png',
      }),
    ).toBe('asset://localhost/abc.png');
    expect(wallpaperSource({ id: 'builtin:other.jpg', name: 'x', kind: 'builtin' })).toBe('/wallpapers/other.jpg');
  });
});

describe('当前壁纸解析与失效回退', () => {
  const items = demoWallpapers();

  it('初始化以 list_wallpapers().current 为准', () => {
    const list: WallpaperList = { items, current: 'builtin:your-name.jpg' };
    const resolved = resolveCurrentWallpaper(list);
    expect(resolved.item.id).toBe('builtin:your-name.jpg');
    expect(resolved.fellBack).toBe(false);
  });

  it('current 不在列表里 → 静默回退 builtin:star-city.jpg', () => {
    const resolved = resolveCurrentWallpaper({ items, current: 'user:deleted.png' });
    expect(resolved.item.id).toBe(DEFAULT_WALLPAPER_ID);
    expect(resolved.item.name).toBe('星空之城 4K');
    expect(resolved.fellBack).toBe(true);
  });

  it('列表里缺少默认壁纸时仍能构造内置默认回退项', () => {
    const fallback = fallbackWallpaper([{ id: 'solid', name: '纯色背景', kind: 'solid' }]);
    expect(fallback.id).toBe(DEFAULT_WALLPAPER_ID);
    expect(fallback.kind).toBe('builtin');
    expect(fallback.url).toBe('/wallpapers/star-city.jpg');
    expect(wallpaperSource(fallback)).toBe('/wallpapers/star-city.jpg');
    expect(wallpaperPosition(fallback)).toBe('50% 42%');
    expect(fallbackWallpaperList().current).toBe(DEFAULT_WALLPAPER_ID);
    expect(fallbackWallpaperList().items).toHaveLength(5);
  });
});

describe('大图预加载与 CSS 变量', () => {
  it('preloadImage：onload 解析为 true，onerror 解析为 false', async () => {
    vi.stubGlobal('Image', StubImage);
    const okPromise = preloadImage('/wallpapers/your-name.jpg');
    const okImage = must(StubImage.instances[0], '第一张预加载图片');
    expect(okImage.src).toBe('/wallpapers/your-name.jpg');
    okImage.onload?.();
    await expect(okPromise).resolves.toBe(true);

    const failPromise = preloadImage('/wallpapers/broken.jpg');
    const failImage = must(StubImage.instances[1], '第二张预加载图片');
    expect(failImage.src).toBe('/wallpapers/broken.jpg');
    failImage.onerror?.();
    await expect(failPromise).resolves.toBe(false);
  });

  it('prepareWallpaper：纯色不需要 Image；缺 url 的用户图直接失败；图片走 onload', async () => {
    vi.stubGlobal('Image', StubImage);
    await expect(prepareWallpaper({ id: 'solid', name: '纯色背景', kind: 'solid' })).resolves.toBe(true);
    expect(StubImage.instances).toHaveLength(0);

    await expect(
      prepareWallpaper({ id: 'user:x.png', name: 'x', kind: 'user', path: 'C:\\missing.png' }),
    ).resolves.toBe(false);
    expect(StubImage.instances).toHaveLength(0);

    const pending = prepareWallpaper({
      id: 'user:ok.png',
      name: 'ok',
      kind: 'user',
      url: 'asset://localhost/ok.png',
    });
    const image = must(StubImage.instances[0], '用户图预加载');
    expect(image.src).toBe('asset://localhost/ok.png');
    image.onload?.();
    await expect(pending).resolves.toBe(true);
  });

  it('applyWallpaperVars 写入 --wall / --wall-pos；纯色为 none + 50% 50%', () => {
    const root = document.documentElement;
    const yourName = must(
      demoWallpapers().find((item) => item.id === 'builtin:your-name.jpg'),
      '你的名字',
    );
    applyWallpaperVars(yourName);
    expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/your-name.jpg');
    expect(root.style.getPropertyValue('--wall-pos')).toBe('50% 35%');

    const sunset = must(
      demoWallpapers().find((item) => item.id === 'builtin:sunset-cityscape.jpg'),
      'Sunset Cityscape',
    );
    applyWallpaperVars(sunset);
    expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/sunset-cityscape.jpg');
    expect(root.style.getPropertyValue('--wall-pos')).toBe('32% 50%');

    applyWallpaperVars({ id: 'solid', name: '纯色背景', kind: 'solid' });
    expect(root.style.getPropertyValue('--wall')).toBe('none');
    expect(root.style.getPropertyValue('--wall-pos')).toBe('50% 50%');
  });

  it('浏览器本地选图：扩展名校验（v1 仅 jpg/jpeg/png/webp/bmp/gif，不接受 avif）与展示名', () => {
    expect(isSupportedWallpaperFileName('photo.JPG')).toBe(true);
    expect(isSupportedWallpaperFileName('photo.jpeg')).toBe(true);
    expect(isSupportedWallpaperFileName('photo.png')).toBe(true);
    expect(isSupportedWallpaperFileName('photo.WebP')).toBe(true);
    expect(isSupportedWallpaperFileName('photo.bmp')).toBe(true);
    expect(isSupportedWallpaperFileName('photo.gif')).toBe(true);
    expect(isSupportedWallpaperFileName('photo.avif')).toBe(false);
    expect(isSupportedWallpaperFileName('photo')).toBe(false);
    expect(isSupportedWallpaperFileName('.png')).toBe(true);
    expect(wallpaperDisplayNameFromFile('my.wallpaper.png')).toBe('my.wallpaper');
  });
});

describe('壁纸五项参数：默认值、解析/夹取与主题感知的 CSS 变量', () => {
  it('默认值与五行滑块的范围/单位/顺序严格按 docs/scope.md §4.14', () => {
    expect(DEFAULT_WALLPAPER_TUNING).toEqual({
      background_blur: 0,
      frost: 100,
      glass_transparency: 0,
      saturation: 100,
      edge_highlight: 100,
    });
    expect(WALLPAPER_TUNING_FIELDS.map((field) => [field.key, field.label, field.min, field.max, field.unit])).toEqual([
      ['background_blur', '背景模糊', 0, 24, 'px'],
      ['frost', '磨砂强度', 0, 100, '%'],
      ['glass_transparency', '玻璃透明度', 0, 100, '%'],
      ['saturation', '色彩浓度', 50, 150, '%'],
      ['edge_highlight', '边缘高光', 0, 100, '%'],
    ]);
  });

  it('normalizeWallpaperTuning：非对象/缺失全部默认；单字段缺失/非整数/负数回退该项默认；越界非负整数 clamp', () => {
    const defaults = { ...DEFAULT_WALLPAPER_TUNING };
    for (const invalid of [undefined, null, 'x', 12, true, [], [1, 2]]) {
      expect(normalizeWallpaperTuning(invalid)).toEqual(defaults);
    }
    expect(normalizeWallpaperTuning({})).toEqual(defaults);
    expect(normalizeWallpaperTuning({ frost: 30 })).toEqual({ ...defaults, frost: 30 });

    const nonIntegers: unknown[] = ['40', 40.5, Number.NaN, Number.POSITIVE_INFINITY, true, null, {}, []];
    for (const field of WALLPAPER_TUNING_FIELDS) {
      for (const bad of nonIntegers) {
        expect(
          normalizeWallpaperTuning({ [field.key]: bad })[field.key],
          `${field.key}=${String(bad)} 应回退默认`,
        ).toBe(DEFAULT_WALLPAPER_TUNING[field.key]);
      }
      expect(normalizeWallpaperTuning({ [field.key]: -1 })[field.key], `${field.key} 负数回退默认`).toBe(
        DEFAULT_WALLPAPER_TUNING[field.key],
      );
    }

    // 一个字段非法不牵连其它字段。
    expect(
      normalizeWallpaperTuning({
        background_blur: 12,
        frost: 'oops',
        glass_transparency: 35,
        saturation: -20,
        edge_highlight: 60,
      }),
    ).toEqual({
      background_blur: 12,
      frost: 100,
      glass_transparency: 35,
      saturation: 100,
      edge_highlight: 60,
    });

    // 越界 clamp（各字段上界 / saturation 下界）；边界值保持。
    expect(
      normalizeWallpaperTuning({
        background_blur: 999,
        frost: 101,
        glass_transparency: 101,
        saturation: 999,
        edge_highlight: 101,
      }),
    ).toEqual({
      background_blur: 24,
      frost: 100,
      glass_transparency: 100,
      saturation: 150,
      edge_highlight: 100,
    });
    expect(normalizeWallpaperTuning({ saturation: 0 }).saturation).toBe(50);
    expect(normalizeWallpaperTuning({ saturation: 49 }).saturation).toBe(50);
    expect(normalizeWallpaperTuning({ saturation: 151 }).saturation).toBe(150);
    expect(
      normalizeWallpaperTuning({
        background_blur: 24,
        frost: 0,
        glass_transparency: 100,
        saturation: 50,
        edge_highlight: 0,
      }),
    ).toEqual({
      background_blur: 24,
      frost: 0,
      glass_transparency: 100,
      saturation: 50,
      edge_highlight: 0,
    });
    // 返回新对象，不共享默认常量引用。
    const normalized = normalizeWallpaperTuning(undefined);
    expect(normalized).not.toBe(DEFAULT_WALLPAPER_TUNING);
  });

  /** 读取根元素上 JS 写入的调参相关变量快照。 */
  function tuningVars(): Record<string, string> {
    const style = document.documentElement.style;
    const names = [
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
    return Object.fromEntries(names.map((name) => [name, style.getPropertyValue(name)]));
  }

  it('深色主题基准：默认参数写回现有观感；自定义极端值按契约线性减薄/缩放', () => {
    const root = document.documentElement;
    root.dataset.theme = 'dark';

    applyWallpaperTuning({ ...DEFAULT_WALLPAPER_TUNING });
    expect(tuningVars()).toEqual({
      '--bg-blur': '0px',
      '--frost-scale': '1',
      '--saturation-scale': '1',
      '--surface': 'rgba(11, 15, 24, 0.58)',
      '--side-bg': 'rgba(8, 11, 18, 0.55)',
      '--drawer-bg': 'rgba(11, 15, 24, 0.86)',
      '--border': 'rgba(255, 255, 255, 0.09)',
      '--border-2': 'rgba(255, 255, 255, 0.17)',
      '--window-border': 'rgba(255, 255, 255, 0.12)',
    });

    // 极值：背景模糊 24、磨砂 0、玻璃透明度 100（alpha 减半）、色彩浓度 50、边缘高光 0（全透明）。
    applyWallpaperTuning({
      background_blur: 24,
      frost: 0,
      glass_transparency: 100,
      saturation: 50,
      edge_highlight: 0,
    });
    expect(tuningVars()).toEqual({
      '--bg-blur': '24px',
      '--frost-scale': '0',
      '--saturation-scale': '0.5',
      '--surface': 'rgba(11, 15, 24, 0.29)',
      '--side-bg': 'rgba(8, 11, 18, 0.275)',
      '--drawer-bg': 'rgba(11, 15, 24, 0.43)',
      '--border': 'rgba(255, 255, 255, 0)',
      '--border-2': 'rgba(255, 255, 255, 0)',
      '--window-border': 'rgba(255, 255, 255, 0)',
    });

    // 中间值：玻璃透明度 50（线性减薄 25%）、色彩浓度 150、边缘高光 50（alpha 减半）。
    applyWallpaperTuning({
      background_blur: 0,
      frost: 100,
      glass_transparency: 50,
      saturation: 150,
      edge_highlight: 50,
    });
    expect(tuningVars()).toEqual({
      '--bg-blur': '0px',
      '--frost-scale': '1',
      '--saturation-scale': '1.5',
      '--surface': 'rgba(11, 15, 24, 0.435)',
      '--side-bg': 'rgba(8, 11, 18, 0.4125)',
      '--drawer-bg': 'rgba(11, 15, 24, 0.645)',
      '--border': 'rgba(255, 255, 255, 0.045)',
      '--border-2': 'rgba(255, 255, 255, 0.085)',
      '--window-border': 'rgba(255, 255, 255, 0.06)',
    });
  });

  it('浅色主题基准各自计算；切换主题重算、不叠加旧主题，可恢复默认', () => {
    const root = document.documentElement;
    root.dataset.theme = 'light';

    applyWallpaperTuning({ ...DEFAULT_WALLPAPER_TUNING });
    expect(tuningVars()).toEqual({
      '--bg-blur': '0px',
      '--frost-scale': '1',
      '--saturation-scale': '1',
      '--surface': 'rgba(255, 255, 255, 0.66)',
      '--side-bg': 'rgba(255, 255, 255, 0.58)',
      '--drawer-bg': 'rgba(250, 251, 253, 0.9)',
      '--border': 'rgba(15, 23, 42, 0.1)',
      '--border-2': 'rgba(15, 23, 42, 0.2)',
      '--window-border': 'rgba(15, 23, 42, 0.1)',
    });

    const extreme = {
      background_blur: 24,
      frost: 0,
      glass_transparency: 100,
      saturation: 50,
      edge_highlight: 0,
    };
    applyWallpaperTuning(extreme);
    expect(tuningVars()).toEqual({
      '--bg-blur': '24px',
      '--frost-scale': '0',
      '--saturation-scale': '0.5',
      '--surface': 'rgba(255, 255, 255, 0.33)',
      '--side-bg': 'rgba(255, 255, 255, 0.29)',
      '--drawer-bg': 'rgba(250, 251, 253, 0.45)',
      '--border': 'rgba(15, 23, 42, 0)',
      '--border-2': 'rgba(15, 23, 42, 0)',
      '--window-border': 'rgba(15, 23, 42, 0)',
    });

    // 同一组参数切到深色主题后重算：按深色基准，不含浅色残留。
    const saved = {
      background_blur: 12,
      frost: 50,
      glass_transparency: 50,
      saturation: 150,
      edge_highlight: 50,
    };
    applyWallpaperTuning(saved);
    root.dataset.theme = 'dark';
    applyWallpaperTuning(saved);
    expect(tuningVars()).toEqual({
      '--bg-blur': '12px',
      '--frost-scale': '0.5',
      '--saturation-scale': '1.5',
      '--surface': 'rgba(11, 15, 24, 0.435)',
      '--side-bg': 'rgba(8, 11, 18, 0.4125)',
      '--drawer-bg': 'rgba(11, 15, 24, 0.645)',
      '--border': 'rgba(255, 255, 255, 0.045)',
      '--border-2': 'rgba(255, 255, 255, 0.085)',
      '--window-border': 'rgba(255, 255, 255, 0.06)',
    });

    // 切回浅色并回默认参数：完全回到浅色基准值（无深色旧覆盖残留）。
    root.dataset.theme = 'light';
    applyWallpaperTuning({ ...DEFAULT_WALLPAPER_TUNING });
    expect(tuningVars()).toEqual({
      '--bg-blur': '0px',
      '--frost-scale': '1',
      '--saturation-scale': '1',
      '--surface': 'rgba(255, 255, 255, 0.66)',
      '--side-bg': 'rgba(255, 255, 255, 0.58)',
      '--drawer-bg': 'rgba(250, 251, 253, 0.9)',
      '--border': 'rgba(15, 23, 42, 0.1)',
      '--border-2': 'rgba(15, 23, 42, 0.2)',
      '--window-border': 'rgba(15, 23, 42, 0.1)',
    });
  });

  it('缺少 data-theme 时按深色基准；applyWallpaperTuning 内部也按契约夹取非法输入', () => {
    const root = document.documentElement;
    delete root.dataset.theme;
    applyWallpaperTuning({
      background_blur: -5,
      frost: 999,
      glass_transparency: -1,
      saturation: 0,
      edge_highlight: 999,
    });
    expect(tuningVars()).toEqual({
      '--bg-blur': '0px',
      '--frost-scale': '1',
      '--saturation-scale': '0.5',
      '--surface': 'rgba(11, 15, 24, 0.58)',
      '--side-bg': 'rgba(8, 11, 18, 0.55)',
      '--drawer-bg': 'rgba(11, 15, 24, 0.86)',
      '--border': 'rgba(255, 255, 255, 0.09)',
      '--border-2': 'rgba(255, 255, 255, 0.17)',
      '--window-border': 'rgba(255, 255, 255, 0.12)',
    });
  });
});
