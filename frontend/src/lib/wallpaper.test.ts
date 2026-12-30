import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_WALLPAPER_ID, demoWallpapers, type WallpaperItem, type WallpaperList } from './data';
import {
  applyWallpaperVars,
  fallbackWallpaper,
  fallbackWallpaperList,
  isSupportedWallpaperFileName,
  preloadImage,
  prepareWallpaper,
  resolveCurrentWallpaper,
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
