/**
 * 校验 src/styles/tokens.css 是否与 src/theme/tokens.ts 同步（生成物不是最新则退出码 1）。
 *
 * 用法：pnpm check:tokens（已并入 pnpm check）
 * 什么时候会红：改了 tokens.ts 却没跑 pnpm gen:tokens，或有人手改了 tokens.css。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadTokens, renderTokensCss } from './gen-tokens.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const outPath = path.resolve(here, '../src/styles/tokens.css');

const expected = renderTokensCss(await loadTokens());
const actual = fs.existsSync(outPath) ? fs.readFileSync(outPath, 'utf8') : '';

if (actual !== expected) {
  console.error('❌ src/styles/tokens.css 与 src/theme/tokens.ts 不一致。\n   请运行：pnpm gen:tokens');
  process.exit(1);
}

console.log('✅ tokens.css 与 tokens.ts 一致');
