# 第三方依赖声明（Third-Party Notices）

本文件列出 Spacelume 使用的第三方软件包及其许可证，便于查阅并遵守各许可证的署名与声明要求。它不改变任何第三方组件自身的许可；如本表与上游包内的许可证文本不一致，以上游文本为准。

- 项目自身许可证：[PolyForm Noncommercial 1.0.0](LICENSE)，并附带 [No-Claude Addendum](NO-CLAUDE-ADDENDUM.md)（详见 [README.md](README.md) 的「来源与许可」）。
- 生成日期：2026-12-30。
- 数据来源：Rust 为 `Cargo.lock` 对应的依赖树（`cargo tree --target x86_64-pc-windows-msvc -e normal,build,dev --format '{p}|{l}'`），已排除本项目的 3 个 crate；前端为 `frontend/` 中 `pnpm licenses list --json` 列出的已安装依赖（含开发依赖与传递依赖）。

## 特别说明

- **MPL-2.0 组件**：Rust 依赖中有 5 个、前端依赖中有 2 个组件使用 MPL-2.0（文件级弱 copyleft）。本项目未修改这些包，仅作为依赖使用；其源码可从对应包仓库或包管理器获取。
  - Rust：`cssparser` 0.38.0、`cssparser-macros` 0.7.1、`dtoa-short` 0.3.5、`option-ext` 0.2.0、`selectors` 0.41.0
  - 前端：`lightningcss` 1.33.0、`lightningcss-win32-x64-msvc` 1.33.0
- `MIT OR Apache-2.0`、`MIT/Apache-2.0` 等多许可写法表示该包提供多个可选许可；使用方按其中任一许可使用即可。
- 各依赖按自身许可证提供，适用其各自的免责声明与责任限制；本项目自身的许可（PolyForm Noncommercial 1.0.0 及 No-Claude Addendum）不改变这些条款。
- 新增或升级依赖后请同步更新本文件。

## Rust 依赖（292 个包）

| 包 | 版本 | 许可证 |
|---|---|---|
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT |
| `alloc-no-stdlib` | 3.0.0 | BSD-3-Clause |
| `alloc-stdlib` | 0.3.0 | BSD-3-Clause |
| `anstream` | 1.0.1 | MIT OR Apache-2.0 |
| `anstyle` | 1.0.15 | MIT OR Apache-2.0 |
| `anstyle-parse` | 1.0.1 | MIT OR Apache-2.0 |
| `anstyle-query` | 1.1.6 | MIT OR Apache-2.0 |
| `anstyle-wincon` | 3.0.12 | MIT OR Apache-2.0 |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 |
| `autocfg` | 1.5.2 | Apache-2.0 OR MIT |
| `base64` | 0.23.1 | MIT OR Apache-2.0 |
| `bit-set` | 0.11.1 | Apache-2.0 OR MIT |
| `bit-vec` | 0.10.2 | Apache-2.0 OR MIT |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 |
| `block-buffer` | 0.10.4 | MIT OR Apache-2.0 |
| `block-buffer` | 0.12.3 | MIT OR Apache-2.0 |
| `brotli` | 9.1.6 | BSD-3-Clause AND MIT |
| `brotli-decompressor` | 6.4.2 | BSD-3-Clause/MIT |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| `byteorder` | 1.5.1 | Unlicense OR MIT |
| `byteorder-lite` | 0.1.0 | Unlicense OR MIT |
| `bytes` | 1.12.2 | MIT |
| `camino` | 1.2.6 | MIT OR Apache-2.0 |
| `cargo-platform` | 0.3.5 | MIT OR Apache-2.0 |
| `cargo_metadata` | 0.23.1 | MIT |
| `cargo_toml` | 1.0.1 | Apache-2.0 OR MIT |
| `cc` | 1.16.0 | MIT OR Apache-2.0 |
| `cfb` | 0.14.0 | MIT |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 |
| `clap` | 4.6.10 | MIT OR Apache-2.0 |
| `clap_builder` | 4.6.10 | MIT OR Apache-2.0 |
| `clap_derive` | 4.6.9 | MIT OR Apache-2.0 |
| `clap_lex` | 1.1.2 | MIT OR Apache-2.0 |
| `color_quant` | 1.1.0 | MIT |
| `colorchoice` | 1.0.6 | MIT OR Apache-2.0 |
| `const-oid` | 0.10.3 | Apache-2.0 OR MIT |
| `cookie` | 0.18.4 | MIT OR Apache-2.0 |
| `cpufeatures` | 0.2.17 | MIT OR Apache-2.0 |
| `cpufeatures` | 0.3.2 | MIT OR Apache-2.0 |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 |
| `crossbeam-channel` | 0.5.17 | MIT OR Apache-2.0 |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 |
| `crypto-common` | 0.1.7 | MIT OR Apache-2.0 |
| `crypto-common` | 0.2.2 | MIT OR Apache-2.0 |
| `cssparser` | 0.38.0 | MPL-2.0 |
| `cssparser-macros` | 0.7.1 | MPL-2.0 |
| `ctor` | 1.0.15 | Apache-2.0 OR MIT |
| `darling` | 0.24.1 | MIT |
| `darling_core` | 0.24.1 | MIT |
| `darling_macro` | 0.24.1 | MIT |
| `deranged` | 0.5.9 | MIT OR Apache-2.0 |
| `derive_more` | 2.1.1 | MIT |
| `derive_more-impl` | 2.1.1 | MIT |
| `digest` | 0.10.7 | MIT OR Apache-2.0 |
| `digest` | 0.11.3 | MIT OR Apache-2.0 |
| `dirs` | 7.0.0 | MIT OR Apache-2.0 |
| `dirs-sys` | 0.5.0 | MIT OR Apache-2.0 |
| `displaydoc` | 0.2.7 | MIT OR Apache-2.0 |
| `dom_query` | 0.30.1 | MIT |
| `dpi` | 0.1.2 | Apache-2.0 AND MIT |
| `dtoa` | 1.0.11 | MIT OR Apache-2.0 |
| `dtoa-short` | 0.3.5 | MPL-2.0 |
| `dunce` | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| `dyn-clone` | 1.0.20 | MIT OR Apache-2.0 |
| `embed-resource` | 3.0.12 | MIT |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT |
| `erased-serde` | 0.4.12 | MIT OR Apache-2.0 |
| `fallible-iterator` | 0.3.0 | MIT/Apache-2.0 |
| `fallible-streaming-iterator` | 0.1.9 | MIT/Apache-2.0 |
| `fastrand` | 2.5.0 | Apache-2.0 OR MIT |
| `fdeflate` | 0.3.7 | MIT OR Apache-2.0 |
| `find-msvc-tools` | 0.1.18 | MIT OR Apache-2.0 |
| `flate2` | 1.2.0 | MIT OR Apache-2.0 |
| `fnv` | 1.0.7 | Apache-2.0 / MIT |
| `foldhash` | 0.2.0 | Zlib |
| `form_urlencoded` | 1.2.3 | MIT OR Apache-2.0 |
| `generic-array` | 0.14.7 | MIT |
| `getrandom` | 0.3.4 | MIT OR Apache-2.0 |
| `getrandom` | 0.4.4 | MIT OR Apache-2.0 |
| `gif` | 0.14.2 | MIT OR Apache-2.0 |
| `glob` | 0.3.4 | MIT OR Apache-2.0 |
| `hashbrown` | 0.12.3 | MIT OR Apache-2.0 |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 |
| `hashlink` | 0.12.3 | MIT OR Apache-2.0 |
| `heck` | 0.5.0 | MIT OR Apache-2.0 |
| `html5ever` | 0.40.1 | MIT OR Apache-2.0 |
| `http` | 1.6.0 | MIT OR Apache-2.0 |
| `http-range` | 0.1.8 | MIT |
| `hybrid-array` | 0.4.16 | MIT OR Apache-2.0 |
| `ico` | 0.6.0 | MIT |
| `icu_collections` | 2.4.0 | Unicode-3.0 |
| `icu_locale_core` | 2.4.0 | Unicode-3.0 |
| `icu_normalizer` | 2.4.0 | Unicode-3.0 |
| `icu_normalizer_data` | 2.4.0 | Unicode-3.0 |
| `icu_properties` | 2.4.0 | Unicode-3.0 |
| `icu_properties_data` | 2.4.0 | Unicode-3.0 |
| `icu_provider` | 2.4.0 | Unicode-3.0 |
| `ident_case` | 1.0.1 | MIT/Apache-2.0 |
| `idna` | 1.1.0 | MIT OR Apache-2.0 |
| `idna_adapter` | 1.2.2 | Apache-2.0 OR MIT |
| `image` | 0.25.10 | MIT OR Apache-2.0 |
| `image-webp` | 0.2.5 | MIT OR Apache-2.0 |
| `indexmap` | 1.9.3 | Apache-2.0 OR MIT |
| `indexmap` | 2.15.0 | Apache-2.0 OR MIT |
| `infer` | 0.22.0 | MIT |
| `is_terminal_polyfill` | 1.70.2 | MIT OR Apache-2.0 |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 |
| `json-patch` | 5.0.0 | MIT/Apache-2.0 |
| `jsonptr` | 0.8.2 | MIT OR Apache-2.0 |
| `keyboard-types` | 0.8.3 | MIT OR Apache-2.0 |
| `lazy_static` | 1.5.1 | MIT OR Apache-2.0 |
| `libc` | 0.2.192 | MIT OR Apache-2.0 |
| `libsqlite3-sys` | 0.41.0 | MIT |
| `litemap` | 0.8.3 | Unicode-3.0 |
| `lock_api` | 0.4.14 | MIT OR Apache-2.0 |
| `log` | 0.4.35 | MIT OR Apache-2.0 |
| `markup5ever` | 0.40.0 | MIT OR Apache-2.0 |
| `memchr` | 2.8.4 | Unlicense OR MIT |
| `mime` | 0.3.18 | MIT OR Apache-2.0 |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| `mio` | 1.2.6 | MIT |
| `moxcms` | 0.8.2 | BSD-3-Clause OR Apache-2.0 |
| `muda` | 0.22.3 | Apache-2.0 OR MIT |
| `new_debug_unreachable` | 1.0.6 | MIT |
| `num-conv` | 0.2.2 | MIT OR Apache-2.0 |
| `num-traits` | 0.2.19 | MIT OR Apache-2.0 |
| `once_cell_polyfill` | 1.70.2 | MIT OR Apache-2.0 |
| `option-ext` | 0.2.0 | MPL-2.0 |
| `parking_lot` | 0.12.5 | MIT OR Apache-2.0 |
| `parking_lot_core` | 0.9.12 | MIT OR Apache-2.0 |
| `percent-encoding` | 2.3.2 | MIT OR Apache-2.0 |
| `phf` | 0.14.0 | MIT |
| `phf_codegen` | 0.14.0 | MIT |
| `phf_generator` | 0.14.0 | MIT |
| `phf_macros` | 0.14.0 | MIT |
| `phf_shared` | 0.14.0 | MIT |
| `pin-project-lite` | 0.2.19 | Apache-2.0 OR MIT |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 |
| `plist` | 1.11.0 | MIT |
| `png` | 0.18.1 | MIT OR Apache-2.0 |
| `potential_utf` | 0.1.6 | Unicode-3.0 |
| `powerfmt` | 0.2.1 | MIT OR Apache-2.0 |
| `precomputed-hash` | 0.1.1 | MIT |
| `proc-macro2` | 1.0.113 | MIT OR Apache-2.0 |
| `pxfm` | 0.2.5 | BSD-3-Clause OR Apache-2.0 |
| `quick-error` | 2.0.1 | MIT/Apache-2.0 |
| `quick-xml` | 0.42.0 | MIT |
| `quote` | 1.0.47 | MIT OR Apache-2.0 |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| `regex` | 1.13.2 | MIT OR Apache-2.0 |
| `regex-automata` | 0.4.19 | MIT OR Apache-2.0 |
| `regex-syntax` | 0.8.12 | MIT OR Apache-2.0 |
| `rfd` | 0.18.0 | MIT |
| `rusqlite` | 0.44.0 | MIT |
| `rustc-hash` | 2.1.5 | Apache-2.0 OR MIT |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 |
| `same-file` | 1.0.6 | Unlicense/MIT |
| `schemars` | 0.8.22 | MIT |
| `schemars_derive` | 0.8.22 | MIT |
| `scopeguard` | 1.2.0 | MIT OR Apache-2.0 |
| `selectors` | 0.41.0 | MPL-2.0 |
| `semver` | 1.0.28 | MIT OR Apache-2.0 |
| `serde` | 1.0.230 | MIT OR Apache-2.0 |
| `serde-untagged` | 0.1.9 | MIT OR Apache-2.0 |
| `serde_core` | 1.0.230 | MIT OR Apache-2.0 |
| `serde_derive` | 1.0.230 | MIT OR Apache-2.0 |
| `serde_derive_internals` | 0.29.1 | MIT OR Apache-2.0 |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 |
| `serde_repr` | 0.1.21 | MIT OR Apache-2.0 |
| `serde_spanned` | 1.1.3 | MIT OR Apache-2.0 |
| `serde_with` | 3.25.0 | MIT OR Apache-2.0 |
| `serde_with_macros` | 3.25.0 | MIT OR Apache-2.0 |
| `serialize-to-javascript` | 0.1.2 | MIT OR Apache-2.0 |
| `serialize-to-javascript-impl` | 0.1.2 | MIT OR Apache-2.0 |
| `servo_arc` | 0.5.0 | MIT OR Apache-2.0 |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 |
| `sharded-slab` | 0.1.7 | MIT |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 |
| `simd-adler32` | 0.3.10 | MIT |
| `siphasher` | 1.0.6 | MIT OR Apache-2.0 |
| `smallvec` | 1.16.7 | MIT OR Apache-2.0 |
| `socket2` | 0.6.7 | MIT OR Apache-2.0 |
| `stable_deref_trait` | 1.2.1 | MIT OR Apache-2.0 |
| `static_vcruntime` | 3.0.0 | MIT OR Apache-2.0 OR Zlib |
| `string_cache` | 0.11.0 | MIT OR Apache-2.0 |
| `string_cache_codegen` | 0.11.2 | MIT OR Apache-2.0 |
| `strsim` | 0.11.1 | MIT |
| `syn` | 2.0.119 | MIT OR Apache-2.0 |
| `syn` | 3.0.12 | MIT OR Apache-2.0 |
| `synstructure` | 0.14.0 | MIT |
| `tao` | 0.38.0 | Apache-2.0 |
| `tauri` | 2.13.1 | Apache-2.0 OR MIT |
| `tauri-build` | 2.8.1 | Apache-2.0 OR MIT |
| `tauri-codegen` | 2.8.1 | Apache-2.0 OR MIT |
| `tauri-macros` | 2.8.1 | Apache-2.0 OR MIT |
| `tauri-plugin` | 2.8.1 | Apache-2.0 OR MIT |
| `tauri-plugin-dialog` | 2.9.0 | Apache-2.0 OR MIT |
| `tauri-plugin-fs` | 2.8.0 | Apache-2.0 OR MIT |
| `tauri-plugin-single-instance` | 2.5.5 | Apache-2.0 OR MIT |
| `tauri-runtime` | 2.13.1 | Apache-2.0 OR MIT |
| `tauri-runtime-wry` | 2.14.0 | Apache-2.0 OR MIT |
| `tauri-utils` | 2.11.1 | Apache-2.0 OR MIT |
| `tauri-winres` | 0.3.7 | MIT |
| `tendril` | 0.5.1 | MIT OR Apache-2.0 |
| `termcolor` | 1.4.1 | Unlicense OR MIT |
| `thiserror` | 2.0.27 | MIT OR Apache-2.0 |
| `thiserror-impl` | 2.0.27 | MIT OR Apache-2.0 |
| `thread_local` | 1.1.10 | MIT OR Apache-2.0 |
| `time` | 0.3.55 | MIT OR Apache-2.0 |
| `time-core` | 0.1.9 | MIT OR Apache-2.0 |
| `time-macros` | 0.2.32 | MIT OR Apache-2.0 |
| `tinystr` | 0.8.5 | Unicode-3.0 |
| `tinyvec` | 1.13.3 | Zlib OR Apache-2.0 OR MIT |
| `tokio` | 1.55.1 | MIT |
| `toml` | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 |
| `toml_datetime` | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |
| `toml_parser` | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 |
| `toml_writer` | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 |
| `tracing` | 0.1.45 | MIT |
| `tracing-attributes` | 0.1.32 | MIT |
| `tracing-core` | 0.1.37 | MIT |
| `tracing-subscriber` | 0.3.24 | MIT |
| `ts-rs` | 12.0.1 | MIT |
| `ts-rs-macros` | 12.0.1 | MIT |
| `typeid` | 1.0.3 | MIT OR Apache-2.0 |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| `unicode-normalization` | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 |
| `url` | 2.5.9 | MIT OR Apache-2.0 |
| `urlpattern` | 0.6.0 | MIT |
| `utf8_iter` | 1.1.0 | Apache-2.0 OR MIT |
| `utf8parse` | 0.2.2 | Apache-2.0 OR MIT |
| `utf_types` | 1.0.0 | Apache-2.0 OR MIT |
| `uuid` | 1.30.0 | Apache-2.0 OR MIT |
| `vcpkg` | 0.2.15 | MIT/Apache-2.0 |
| `version_check` | 0.9.5 | MIT/Apache-2.0 |
| `vswhom` | 0.1.0 | MIT |
| `vswhom-sys` | 0.1.3 | MIT |
| `walkdir` | 2.5.1 | Unlicense/MIT |
| `web-time` | 1.1.0 | MIT OR Apache-2.0 |
| `web_atoms` | 0.3.0 | MIT OR Apache-2.0 |
| `webview2-com` | 0.39.1 | MIT |
| `webview2-com-macros` | 0.8.1 | MIT |
| `webview2-com-sys` | 0.39.1 | MIT |
| `weezl` | 0.1.12 | MIT OR Apache-2.0 |
| `winapi-util` | 0.1.11 | Unlicense OR MIT |
| `window-vibrancy` | 0.8.1 | Apache-2.0 OR MIT |
| `windows` | 0.101.0 | MIT OR Apache-2.0 |
| `windows` | 0.62.2 | MIT OR Apache-2.0 |
| `windows-collections` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-collections` | 0.3.2 | MIT OR Apache-2.0 |
| `windows-core` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 |
| `windows-future` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-future` | 0.3.2 | MIT OR Apache-2.0 |
| `windows-implement` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-implement` | 0.60.2 | MIT OR Apache-2.0 |
| `windows-interface` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-interface` | 0.59.3 | MIT OR Apache-2.0 |
| `windows-link` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 |
| `windows-numerics` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-numerics` | 0.3.1 | MIT OR Apache-2.0 |
| `windows-reference` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-result` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-result` | 0.4.1 | MIT OR Apache-2.0 |
| `windows-strings` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-strings` | 0.5.1 | MIT OR Apache-2.0 |
| `windows-sys` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 |
| `windows-threading` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-threading` | 0.2.1 | MIT OR Apache-2.0 |
| `windows-time` | 0.101.0 | MIT OR Apache-2.0 |
| `windows-version` | 0.1.7 | MIT OR Apache-2.0 |
| `winnow` | 1.0.5 | MIT |
| `winreg` | 0.56.0 | MIT |
| `writeable` | 0.6.4 | Unicode-3.0 |
| `wry` | 0.58.2 | Apache-2.0 OR MIT |
| `yoke` | 0.8.4 | Unicode-3.0 |
| `yoke-derive` | 0.8.4 | Unicode-3.0 |
| `zerofrom` | 0.1.8 | Unicode-3.0 |
| `zerofrom-derive` | 0.1.8 | Unicode-3.0 |
| `zerotrie` | 0.2.5 | Unicode-3.0 |
| `zerovec` | 0.11.9 | Unicode-3.0 |
| `zerovec-derive` | 0.11.7 | Unicode-3.0 |
| `zmij` | 1.0.23 | MIT |
| `zune-core` | 0.5.6 | MIT OR Apache-2.0 OR Zlib |
| `zune-jpeg` | 0.5.19 | MIT OR Apache-2.0 OR Zlib |

## 前端 / Node 依赖（221 个包）

| 包 | 版本 | 许可证 |
|---|---|---|
| `@babel/code-frame` | 7.29.20 | MIT |
| `@babel/compat-data` | 7.29.17 | MIT |
| `@babel/core` | 7.29.21 | MIT |
| `@babel/generator` | 7.29.21 | MIT |
| `@babel/helper-compilation-targets` | 7.29.17 | MIT |
| `@babel/helper-globals` | 7.29.17 | MIT |
| `@babel/helper-module-imports` | 7.29.17 | MIT |
| `@babel/helper-module-transforms` | 7.29.20 | MIT |
| `@babel/helper-string-parser` | 7.29.20 | MIT |
| `@babel/helper-validator-identifier` | 7.29.20 | MIT |
| `@babel/helper-validator-option` | 7.29.17 | MIT |
| `@babel/helpers` | 7.29.20 | MIT |
| `@babel/parser` | 7.29.21 | MIT |
| `@babel/runtime` | 7.29.20 | MIT |
| `@babel/template` | 7.29.17 | MIT |
| `@babel/traverse` | 7.29.20 | MIT |
| `@babel/types` | 7.29.20 | MIT |
| `@cacheable/memory` | 2.2.2 | MIT |
| `@cacheable/utils` | 2.5.2 | MIT |
| `@eslint-community/eslint-utils` | 4.10.1 | MIT |
| `@eslint-community/regexpp` | 4.12.4 | MIT |
| `@eslint/config-array` | 0.23.7 | Apache-2.0 |
| `@eslint/config-helpers` | 0.7.0 | Apache-2.0 |
| `@eslint/core` | 1.2.1 | Apache-2.0 |
| `@eslint/js` | 10.0.1 | MIT |
| `@eslint/object-schema` | 3.0.5 | Apache-2.0 |
| `@eslint/plugin-kit` | 0.7.3 | Apache-2.0 |
| `@exodus/bytes` | 1.16.0 | MIT |
| `@humanfs/core` | 0.19.2 | Apache-2.0 |
| `@humanfs/node` | 0.16.8 | Apache-2.0 |
| `@humanfs/types` | 0.15.0 | Apache-2.0 |
| `@humanwhocodes/module-importer` | 1.0.1 | Apache-2.0 |
| `@humanwhocodes/retry` | 0.4.3 | Apache-2.0 |
| `@isaacs/nonrecursive-glob-match` | 1.1.13 | BlueOak-1.0.0 |
| `@jridgewell/gen-mapping` | 0.3.13 | MIT |
| `@jridgewell/remapping` | 2.3.5 | MIT |
| `@jridgewell/resolve-uri` | 3.1.3 | MIT |
| `@jridgewell/sourcemap-codec` | 1.6.0 | MIT |
| `@jridgewell/trace-mapping` | 0.3.31 | MIT |
| `@keyv/bigmap` | 1.3.1 | MIT |
| `@keyv/serialize` | 1.1.1 | MIT |
| `@oxc-project/types` | 0.164.0 | MIT |
| `@rolldown/binding-win32-x64-msvc` | 1.6.0 | MIT |
| `@rolldown/pluginutils` | 1.1.2 | MIT |
| `@tauri-apps/api` | 2.13.0 | Apache-2.0 OR MIT |
| `@tauri-apps/plugin-dialog` | 2.9.0 | MIT OR Apache-2.0 |
| `@testing-library/dom` | 10.4.2 | MIT |
| `@testing-library/react` | 16.3.3 | MIT |
| `@types/aria-query` | 5.0.4 | MIT |
| `@types/chai` | 5.2.3 | MIT |
| `@types/deep-eql` | 4.0.2 | MIT |
| `@types/estree` | 1.0.11 | MIT |
| `@types/json-schema` | 7.0.15 | MIT |
| `@types/node` | 26.6.12 | MIT |
| `@types/react` | 19.3.4 | MIT |
| `@types/react-dom` | 19.3.0 | MIT |
| `@typescript-eslint/eslint-plugin` | 8.77.0 | MIT |
| `@typescript-eslint/parser` | 8.77.0 | MIT |
| `@typescript-eslint/project-service` | 8.77.0 | MIT |
| `@typescript-eslint/scope-manager` | 8.77.0 | MIT |
| `@typescript-eslint/tsconfig-utils` | 8.77.0 | MIT |
| `@typescript-eslint/type-utils` | 8.77.0 | MIT |
| `@typescript-eslint/types` | 8.77.0 | MIT |
| `@typescript-eslint/typescript-estree` | 8.77.0 | MIT |
| `@typescript-eslint/utils` | 8.77.0 | MIT |
| `@typescript-eslint/visitor-keys` | 8.77.0 | MIT |
| `@typescript/typescript-win32-x64` | 7.1.2 | Apache-2.0 |
| `@typescript/typescript6` | 6.0.2 | Apache-2.0 |
| `@vitejs/plugin-react` | 6.4.0 | MIT |
| `@vitest/mocker` | 5.1.2 | MIT |
| `@vitest/spy` | 5.1.2 | MIT |
| `acorn` | 8.19.2 | MIT |
| `acorn-jsx` | 5.3.2 | MIT |
| `ajv` | 6.15.1 | MIT |
| `ansi-regex` | 5.0.1 | MIT |
| `ansi-styles` | 5.2.0 | MIT |
| `aria-query` | 5.3.0 | Apache-2.0 |
| `assertion-error` | 2.0.1 | MIT |
| `balanced-match` | 4.0.4 | MIT |
| `baseline-browser-mapping` | 2.11.46 | Apache-2.0 |
| `bcp-47` | 3.0.1 | MIT |
| `bcp-47-match` | 3.0.0 | MIT |
| `brace-expansion` | 5.1.6 | MIT |
| `browserslist` | 4.30.0 | MIT |
| `cacheable` | 2.6.0 | MIT |
| `caniuse-lite` | 1.0.30001835 | CC-BY-4.0 |
| `chai` | 6.3.0 | MIT |
| `character-entities` | 2.0.2 | MIT |
| `convert-source-map` | 2.0.0 | MIT |
| `cross-spawn` | 7.1.2 | MIT |
| `csstype` | 3.2.4 | MIT |
| `data-urls` | 8.0.0 | MIT |
| `debug` | 4.4.3 | MIT |
| `decimal.js` | 10.6.0 | MIT |
| `deep-is` | 0.1.4 | MIT |
| `dequal` | 2.0.3 | MIT |
| `detect-libc` | 2.1.2 | Apache-2.0 |
| `dom-accessibility-api` | 0.5.16 | MIT |
| `electron-to-chromium` | 1.5.515 | ISC |
| `entities` | 9.0.0 | BSD-2-Clause |
| `es-module-lexer` | 2.3.2 | MIT |
| `escalade` | 3.2.0 | MIT |
| `escape-string-regexp` | 4.0.0 | MIT |
| `eslint` | 10.17.0 | MIT |
| `eslint-plugin-react-hooks` | 7.1.1 | MIT |
| `eslint-scope` | 9.1.3 | BSD-2-Clause |
| `eslint-visitor-keys` | 3.4.3 | Apache-2.0 |
| `eslint-visitor-keys` | 5.0.1 | Apache-2.0 |
| `espree` | 11.2.0 | BSD-2-Clause |
| `esquery` | 1.7.0 | BSD-3-Clause |
| `estraverse` | 5.3.0 | BSD-2-Clause |
| `estree-walker` | 3.0.3 | MIT |
| `esutils` | 2.0.3 | BSD-2-Clause |
| `expect-type` | 1.4.0 | Apache-2.0 |
| `fast-deep-equal` | 3.1.5 | MIT |
| `fast-json-stable-stringify` | 2.1.0 | MIT |
| `fast-levenshtein` | 2.0.6 | MIT |
| `fdir` | 6.5.0 | MIT |
| `file-entry-cache` | 11.1.7 | MIT |
| `find-up` | 5.0.0 | MIT |
| `flat-cache` | 6.1.25 | MIT |
| `flatted` | 3.6.1 | ISC |
| `gensync` | 1.0.0-beta.2 | MIT |
| `glob-parent` | 6.0.2 | ISC |
| `hashery` | 1.5.1 | MIT |
| `hashery` | 3.0.6 | MIT |
| `hermes-estree` | 0.25.1 | MIT |
| `hermes-parser` | 0.25.1 | MIT |
| `hookified` | 1.15.1 | MIT |
| `hookified` | 3.3.1 | MIT |
| `html-encoding-sniffer` | 7.0.0 | MIT |
| `ignore` | 5.3.2 | MIT |
| `ignore` | 7.0.18 | MIT |
| `imurmurhash` | 0.1.4 | MIT |
| `is-alphabetical` | 2.0.1 | MIT |
| `is-alphanumerical` | 2.0.1 | MIT |
| `is-decimal` | 2.0.1 | MIT |
| `is-extglob` | 2.1.1 | MIT |
| `is-glob` | 4.0.3 | MIT |
| `is-potential-custom-element-name` | 1.0.1 | MIT |
| `isexe` | 2.0.0 | ISC |
| `js-tokens` | 4.0.0 | MIT |
| `jsdom` | 31.3.0 | MIT |
| `jsesc` | 3.1.0 | MIT |
| `json-schema-traverse` | 0.4.1 | MIT |
| `json-stable-stringify-without-jsonify` | 1.0.1 | MIT |
| `json5` | 2.2.3 | MIT |
| `keyv` | 5.6.0 | MIT |
| `levn` | 0.4.1 | MIT |
| `lightningcss` | 1.33.0 | MPL-2.0 |
| `lightningcss-win32-x64-msvc` | 1.33.0 | MPL-2.0 |
| `locate-path` | 6.0.0 | MIT |
| `lru-cache` | 11.6.8 | BlueOak-1.0.0 |
| `lru-cache` | 5.1.1 | ISC |
| `lz-string` | 1.5.0 | MIT |
| `magic-string` | 1.5.3 | MIT |
| `minimatch` | 11.0.28 | BlueOak-1.0.0 |
| `ms` | 2.1.3 | MIT |
| `nanoid` | 3.3.20 | MIT |
| `napi-windows-process-start-time` | 0.1.0 | MIT |
| `natural-compare` | 1.4.0 | MIT |
| `node-releases` | 2.0.71 | MIT |
| `obug` | 3.0.0 | MIT |
| `optionator` | 0.9.4 | MIT |
| `p-limit` | 3.1.0 | MIT |
| `p-locate` | 5.0.0 | MIT |
| `parse5` | 8.1.1 | MIT |
| `parse5-parser-stream` | 8.1.1 | MIT |
| `path-exists` | 4.0.0 | MIT |
| `path-key` | 3.1.1 | MIT |
| `picocolors` | 1.1.1 | ISC |
| `picomatch` | 4.0.7 | MIT |
| `postcss` | 8.5.35 | MIT |
| `prelude-ls` | 1.2.1 | MIT |
| `prettier` | 3.10.3 | MIT |
| `pretty-format` | 27.5.1 | MIT |
| `punycode` | 2.3.1 | MIT |
| `qified` | 0.13.4 | MIT |
| `react` | 19.3.1 | MIT |
| `react-dom` | 19.3.1 | MIT |
| `react-is` | 17.0.2 | MIT |
| `rolldown` | 1.6.0 | MIT |
| `saxes` | 6.0.0 | ISC |
| `scheduler` | 0.28.0 | MIT |
| `semver` | 6.3.2 | ISC |
| `semver` | 7.8.6 | ISC |
| `shebang-command` | 2.0.0 | MIT |
| `shebang-regex` | 3.0.0 | MIT |
| `source-map-js` | 1.3.0 | BSD-3-Clause |
| `std-env` | 4.3.0 | MIT |
| `tinybench` | 6.2.6 | MIT |
| `tinyexec` | 1.6.0 | MIT |
| `tinyglobby` | 0.2.17 | MIT |
| `tldts` | 7.6.10 | MIT |
| `tldts-core` | 7.6.10 | MIT |
| `tough-cookie` | 6.1.1 | BSD-3-Clause |
| `tr46` | 7.0.0 | MIT |
| `ts-api-utils` | 2.5.0 | MIT |
| `type-check` | 0.4.0 | MIT |
| `typescript` | 6.0.3 | Apache-2.0 |
| `typescript` | 7.1.2 | Apache-2.0 |
| `typescript-eslint` | 8.77.0 | MIT |
| `undici` | 8.14.1 | MIT |
| `undici-types` | 8.9.0 | MIT |
| `update-browserslist-db` | 1.4.1 | MIT |
| `uri-js` | 4.4.1 | BSD-2-Clause |
| `vite` | 8.4.6 | MIT |
| `vitest` | 5.1.2 | MIT |
| `w3c-xmlserializer` | 6.0.0 | MIT |
| `webidl-conversions` | 8.0.1 | BSD-2-Clause |
| `whatwg-mimetype` | 5.0.0 | MIT |
| `whatwg-url` | 17.3.2 | MIT |
| `which` | 2.0.2 | ISC |
| `why-is-node-running` | 3.2.1 | MIT |
| `word-wrap` | 1.2.5 | MIT |
| `xml-name-validator` | 5.0.0 | Apache-2.0 |
| `xmlchars` | 2.2.0 | MIT |
| `yallist` | 3.1.1 | ISC |
| `yocto-queue` | 0.1.0 | MIT |
| `zod` | 4.6.7 | MIT |
| `zod-validation-error` | 4.0.2 | MIT |

## 说明

- 上表版本以 `Cargo.lock` 与 `frontend/pnpm-lock.yaml` 为准；同一包允许多个版本并存，故同一名称可能出现多次。
- 许可证字段取自各包元数据（Cargo 清单 / npm `package.json`），仅是索引，不替代各包自带的 LICENSE 文件。
- 仅在本机已解析的目标上有依赖（例如仅 Windows 可用的 Windows API crate）才出现在 Rust 表中；更换目标平台或启用新特性后请重新生成本表。
