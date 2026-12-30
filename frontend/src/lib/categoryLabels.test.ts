import { describe, expect, it } from 'vitest';
import {
  ASSIGNABLE_CATEGORIES,
  dirLevelLabel,
  isValidManualDirPath,
  manualDirDepth,
  normalizeDirKey,
} from './categoryLabels';

describe('categoryLabels 手动分类路径工具', () => {
  it('ASSIGNABLE_CATEGORIES 固定 12 类且不含兜底「其他已用」', () => {
    expect(ASSIGNABLE_CATEGORIES).toHaveLength(12);
    expect(ASSIGNABLE_CATEGORIES).not.toContain('其他已用');
  });

  it('normalizeDirKey 去空白、统一斜杠、去尾部反斜杠并转小写', () => {
    expect(normalizeDirKey('  F:/Games/Steam/  ')).toBe('f:\\games\\steam');
    expect(normalizeDirKey('F:\\Games\\')).toBe('f:\\games');
    expect(normalizeDirKey('')).toBe('');
  });

  it('manualDirDepth 按盘符根下目录段数计层级，非法路径返回 0', () => {
    expect(manualDirDepth('G:\\data')).toBe(1);
    expect(manualDirDepth('g:/Data/Sub/')).toBe(2);
    expect(manualDirDepth('C:\\Program Files (x86)\\Steam\\steamapps\\common\\Game')).toBe(5);
    expect(manualDirDepth('G:\\')).toBe(0);
    expect(manualDirDepth('Games\\Steam')).toBe(0);
    expect(manualDirDepth('G:\\Games\\\\Steam')).toBe(0);
    expect(manualDirDepth('G:\\Games\\..\\Steam')).toBe(0);
    expect(manualDirDepth('G:\\Games\\.\\Steam')).toBe(0);
    expect(manualDirDepth('G:\\a\\b\\c\\d\\e\\f')).toBe(6);
  });

  it('isValidManualDirPath 只接受第 1 至第 5 级合法目录', () => {
    expect(isValidManualDirPath('G:\\data')).toBe(true);
    expect(isValidManualDirPath('  f:/Games/Steam/  ')).toBe(true);
    expect(isValidManualDirPath('f:/Games/Steam/')).toBe(true);
    expect(isValidManualDirPath('')).toBe(false);
    expect(isValidManualDirPath('E:\\SteamLibrary\\steamapps\\common\\StellarBlade')).toBe(true);
    expect(isValidManualDirPath('C:\\Program Files (x86)\\Steam\\steamapps\\common\\CS2')).toBe(true);
    expect(isValidManualDirPath('G:\\')).toBe(false);
    expect(isValidManualDirPath('G:\\a\\b\\c\\d\\e\\f')).toBe(false);
    expect(isValidManualDirPath('relative\\dir')).toBe(false);
    expect(isValidManualDirPath('G:\\Games\\..\\Steam')).toBe(false);
  });

  it('dirLevelLabel 返回中文层级名，越界有兜底', () => {
    expect([1, 2, 3, 4, 5].map(dirLevelLabel)).toEqual(['一级', '二级', '三级', '四级', '五级']);
    expect(dirLevelLabel(6)).toBe('6 级');
  });
});
