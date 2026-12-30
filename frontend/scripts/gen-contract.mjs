/**
 * 从 Rust DTO（spacelume-core 的 query.rs / ipc.rs / wallpapers.rs）重新生成 TS 契约类型。
 *
 * 原理：这些 DTO 在 `cfg(test)` 下派生 ts-rs；`cargo test -p spacelume-core --lib export_bindings`
 * 会把每个类型写到 `src/lib/bindings/<Type>.ts`（目录由 .cargo/config.toml 的 TS_RS_EXPORT_DIR 指定）。
 * 手写的 `src/lib/bindings/index.ts` barrel 不会被覆盖；`pnpm gen:contract` 只负责重跑 Rust 侧生成。
 *
 * 用法：pnpm gen:contract（在 frontend/ 下）；等价于在仓库根目录跑
 *   cargo test -p spacelume-core --lib export_bindings
 * 单独跑 `cargo test -p spacelume-core` 也会自动刷新这些文件。
 */
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(here, '../..');
const cargo = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
const result = spawnSync(cargo, ['test', '-p', 'spacelume-core', '--lib', 'export_bindings'], {
  cwd: projectRoot,
  stdio: 'inherit',
});
if (result.error) {
  console.error(`❌ 无法启动 cargo：${result.error.message}`);
  process.exit(1);
}
if (result.status !== 0) {
  process.exit(result.status ?? 1);
}
console.log('✅ 契约 TS 已生成到 frontend/src/lib/bindings/（手写 barrel index.ts 不会被动）');
