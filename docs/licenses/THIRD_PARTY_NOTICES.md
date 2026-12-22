# Сторонние компоненты сборки ASCIIfy

Платформа: x86_64-pc-windows-msvc.

Инвентарь построен по `cargo metadata --locked --format-version 1 --filter-platform` и графу `resolve.nodes`. В нём перечислены внешние пакеты, достижимые из workspace-членов.

## Лицензии

- Исходный код ASCIIfy помечен `UNLICENSED`. Публичную лицензию самого проекта выбирает его владелец.
- Тексты лицензий и уведомления для Windows-сборки 0.4.2 собраны в [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).
- JetBrains Mono и Noto Sans Symbols 2 поставляются со своими текстами SIL Open Font License 1.1 в `assets/fonts`.

## Сводка по SPDX-выражениям (222 пакетов)

| Пакетов | SPDX-выражение |
|---:|---|
| 130 | `MIT OR Apache-2.0` |
| 23 | `Apache-2.0 OR MIT` |
| 17 | `MIT` |
| 8 | `Apache-2.0` |
| 7 | `MIT OR Apache-2.0 OR Zlib` |
| 5 | `MIT/Apache-2.0` |
| 4 | `Unicode-3.0` |
| 4 | `Unlicense OR MIT` |
| 3 | `Zlib` |
| 2 | `(MIT OR Apache-2.0) AND Unicode-3.0` |
| 2 | `Apache-2.0 OR MIT OR Zlib` |
| 2 | `Apache-2.0/MIT` |
| 2 | `BSD-2-Clause OR Apache-2.0 OR MIT` |
| 2 | `BSD-3-Clause OR Apache-2.0` |
| 2 | `BSL-1.0` |
| 2 | `MIT OR Zlib OR Apache-2.0` |
| 2 | `Zlib OR Apache-2.0 OR MIT` |
| 1 | `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` |
| 1 | `0BSD OR MIT OR Apache-2.0` |
| 1 | `Apache-2.0 AND MIT` |
| 1 | `Apache-2.0 OR GPL-2.0-only` |
| 1 | `ISC` |

## Пакеты

| Пакет | Версия | Лицензия (SPDX) | Исходники |
|---|---:|---|---|
| `accesskit` | 0.25.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/AccessKit/accesskit) |
| `accesskit_consumer` | 0.39.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/AccessKit/accesskit) |
| `accesskit_windows` | 0.35.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/AccessKit/accesskit) |
| `accesskit_winit` | 0.34.3 | `Apache-2.0` | [ссылка](https://github.com/AccessKit/accesskit) |
| `adler2` | 2.0.1 | `0BSD OR MIT OR Apache-2.0` | [ссылка](https://github.com/oyvindln/adler2) |
| `ahash` | 0.8.17 | `MIT OR Apache-2.0` | [ссылка](https://github.com/tkaitchuck/ahash) |
| `allocator-api2` | 0.2.22 | `MIT OR Apache-2.0` | [ссылка](https://github.com/zakarumych/allocator-api2) |
| `anyhow` | 1.0.105 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/anyhow) |
| `arboard` | 3.7.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/1Password/arboard) |
| `arrayvec` | 0.7.9 | `MIT OR Apache-2.0` | [ссылка](https://github.com/bluss/arrayvec) |
| `ash` | 0.38.0+1.3.281 | `MIT OR Apache-2.0` | [ссылка](https://github.com/ash-rs/ash) |
| `autocfg` | 1.5.2 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/cuviper/autocfg) |
| `bit-set` | 0.10.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/contain-rs/bit-set) |
| `bit-set` | 0.11.1 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/contain-rs/bit-vec) |
| `bit-vec` | 0.10.2 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/contain-rs/bit-vec) |
| `bit-vec` | 0.9.1 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/contain-rs/bit-vec) |
| `bitflags` | 2.13.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/bitflags/bitflags) |
| `bytemuck` | 1.25.2 | `Zlib OR Apache-2.0 OR MIT` | [ссылка](https://github.com/Lokathor/bytemuck) |
| `bytemuck_derive` | 1.12.1 | `Zlib OR Apache-2.0 OR MIT` | [ссылка](https://github.com/Lokathor/bytemuck) |
| `byteorder-lite` | 0.1.0 | `Unlicense OR MIT` | [ссылка](https://github.com/image-rs/byteorder-lite) |
| `cfg-if` | 1.0.5 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/cfg-if) |
| `cfg_aliases` | 0.2.2 | `MIT` | [ссылка](https://github.com/katharostech/cfg_aliases) |
| `clipboard-win` | 5.5.0 | `BSL-1.0` | [ссылка](https://github.com/DoumanAsh/clipboard-win) |
| `codespan-reporting` | 0.13.1 | `Apache-2.0` | [ссылка](https://github.com/brendanzab/codespan) |
| `color` | 0.3.3 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/color) |
| `color_quant` | 1.1.0 | `MIT` | [ссылка](https://github.com/image-rs/color_quant.git) |
| `concurrent-queue` | 2.5.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/smol-rs/concurrent-queue) |
| `core_maths` | 0.1.1 | `MIT` | [ссылка](https://github.com/robertbastian/core_maths) |
| `crc32fast` | 1.5.6 | `MIT OR Apache-2.0` | [ссылка](https://github.com/srijs/rust-crc32fast) |
| `crossbeam-channel` | 0.5.17 | `MIT OR Apache-2.0` | [ссылка](https://github.com/crossbeam-rs/crossbeam) |
| `crossbeam-utils` | 0.8.23 | `MIT OR Apache-2.0` | [ссылка](https://github.com/crossbeam-rs/crossbeam) |
| `cursor-icon` | 1.2.0 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/rust-windowing/cursor-icon) |
| `document-features` | 0.2.12 | `MIT OR Apache-2.0` | [ссылка](https://github.com/slint-ui/document-features) |
| `dpi` | 0.1.2 | `Apache-2.0 AND MIT` | [ссылка](https://github.com/rust-windowing/winit) |
| `ecolor` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui) |
| `eframe` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui/tree/main/crates/eframe) |
| `egui` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui) |
| `egui-wgpu` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui/tree/main/crates/egui-wgpu) |
| `egui-winit` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui/tree/main/crates/egui-winit) |
| `either` | 1.19.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rayon-rs/either) |
| `emath` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui/tree/main/crates/emath) |
| `epaint` | 0.38.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/emilk/egui/tree/main/crates/epaint) |
| `epaint_default_fonts` | 0.38.1 | `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` | [ссылка](https://github.com/emilk/egui/tree/main/crates/epaint_default_fonts) |
| `equivalent` | 1.0.3 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/indexmap-rs/equivalent) |
| `error-code` | 3.4.0 | `BSL-1.0` | [ссылка](https://github.com/DoumanAsh/error-code) |
| `euclid` | 0.22.14 | `MIT OR Apache-2.0` | [ссылка](https://github.com/servo/euclid) |
| `fastrand` | 2.5.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/smol-rs/fastrand) |
| `fax` | 0.2.7 | `MIT` | [ссылка](https://github.com/pdf-rs/fax) |
| `fdeflate` | 0.3.7 | `MIT OR Apache-2.0` | [ссылка](https://github.com/image-rs/fdeflate) |
| `fearless_simd` | 1.3.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/fearless_simd) |
| `fearless_simd_macros` | 0.1.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/fearless_simd) |
| `flate2` | 1.1.11 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/flate2-rs) |
| `foldhash` | 0.1.5 | `Zlib` | [ссылка](https://github.com/orlp/foldhash) |
| `foldhash` | 0.2.0 | `Zlib` | [ссылка](https://github.com/orlp/foldhash) |
| `font-types` | 0.12.7 | `MIT OR Apache-2.0` | [ссылка](https://github.com/googlefonts/fontations) |
| `fontdue` | 0.9.5 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/mooman219/fontdue) |
| `getrandom` | 0.4.4 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-random/getrandom) |
| `gif` | 0.14.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/image-rs/image-gif) |
| `gl_generator` | 0.14.0 | `Apache-2.0` | [ссылка](https://github.com/brendanzab/gl-rs/) |
| `glifo` | 0.5.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/vello) |
| `glow` | 0.17.0 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/grovesNL/glow) |
| `glow` | 0.18.0 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/grovesNL/glow) |
| `glutin_wgl_sys` | 0.6.1 | `Apache-2.0` | [ссылка](https://github.com/rust-windowing/glutin) |
| `gpu-allocator` | 0.28.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/Traverse-Research/gpu-allocator) |
| `guillotiere` | 0.7.0 | `MIT/Apache-2.0` | [ссылка](https://github.com/nical/guillotiere) |
| `half` | 2.7.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/VoidStarKat/half-rs) |
| `harfrust` | 0.15.0 | `MIT` | [ссылка](https://github.com/harfbuzz/harfrust) |
| `hashbrown` | 0.15.5 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/hashbrown) |
| `hashbrown` | 0.16.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/hashbrown) |
| `hashbrown` | 0.17.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/hashbrown) |
| `image` | 0.25.10 | `MIT OR Apache-2.0` | [ссылка](https://github.com/image-rs/image) |
| `image-webp` | 0.2.5 | `MIT OR Apache-2.0` | [ссылка](https://github.com/image-rs/image-webp) |
| `indexmap` | 2.15.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/indexmap-rs/indexmap) |
| `itertools` | 0.15.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-itertools/itertools) |
| `itoa` | 1.0.19 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/itoa) |
| `keyboard-types` | 0.8.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-windowing/keyboard-types) |
| `khronos-egl` | 6.0.0 | `MIT/Apache-2.0` | [ссылка](https://github.com/timothee-haudebourg/khronos-egl) |
| `khronos_api` | 3.1.0 | `Apache-2.0` | [ссылка](https://github.com/brendanzab/gl-rs/) |
| `kurbo` | 0.13.2 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/kurbo) |
| `libc` | 0.2.191 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/libc) |
| `libloading` | 0.8.9 | `ISC` | [ссылка](https://github.com/nagisa/rust_libloading/) |
| `libm` | 0.2.16 | `MIT` | [ссылка](https://github.com/rust-lang/compiler-builtins) |
| `linebender_resource_handle` | 0.1.1 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/raw_resource_handle) |
| `litrs` | 1.1.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/LukasKalbertodt/litrs) |
| `lock_api` | 0.4.14 | `MIT OR Apache-2.0` | [ссылка](https://github.com/Amanieu/parking_lot) |
| `log` | 0.4.35 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/log) |
| `macro_rules_attribute` | 0.2.3 | `Apache-2.0 OR MIT OR Zlib` | [ссылка](https://github.com/danielhenrymantilla/macro_rules_attribute-rs) |
| `macro_rules_attribute-proc_macro` | 0.2.3 | `Apache-2.0 OR MIT OR Zlib` | [ссылка](https://github.com/danielhenrymantilla/macro_rules_attribute-rs) |
| `memchr` | 2.8.4 | `Unlicense OR MIT` | [ссылка](https://github.com/BurntSushi/memchr) |
| `miniz_oxide` | 0.8.9 | `MIT OR Zlib OR Apache-2.0` | [ссылка](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) |
| `miniz_oxide` | 0.9.1 | `MIT OR Zlib OR Apache-2.0` | [ссылка](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) |
| `moxcms` | 0.8.2 | `BSD-3-Clause OR Apache-2.0` | [ссылка](https://github.com/awxkee/moxcms.git) |
| `muda` | 0.22.3 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/tauri-apps/muda) |
| `naga` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `naga` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `naga-types` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `naga-types` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `nohash-hasher` | 0.2.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/paritytech/nohash-hasher) |
| `num-traits` | 0.2.19 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-num/num-traits) |
| `once_cell` | 1.21.4 | `MIT OR Apache-2.0` | [ссылка](https://github.com/matklad/once_cell) |
| `ordered-float` | 5.5.1 | `MIT` | [ссылка](https://github.com/reem/rust-ordered-float) |
| `parking_lot` | 0.12.5 | `MIT OR Apache-2.0` | [ссылка](https://github.com/Amanieu/parking_lot) |
| `parking_lot_core` | 0.9.12 | `MIT OR Apache-2.0` | [ссылка](https://github.com/Amanieu/parking_lot) |
| `pastey` | 0.2.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/as1100k/pastey) |
| `peniko` | 0.6.1 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/peniko) |
| `pin-project-lite` | 0.2.19 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/taiki-e/pin-project-lite) |
| `pkg-config` | 0.3.34 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-lang/pkg-config-rs) |
| `png` | 0.18.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/image-rs/image-png) |
| `pollster` | 0.4.0 | `Apache-2.0/MIT` | [ссылка](https://github.com/zesterer/pollster) |
| `pollster` | 1.0.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/zesterer/pollster) |
| `polycool` | 0.4.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/linebender/kurbo) |
| `presser` | 0.3.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/EmbarkStudios/presser) |
| `proc-macro2` | 1.0.107 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/proc-macro2) |
| `profiling` | 1.0.18 | `MIT OR Apache-2.0` | [ссылка](https://github.com/aclysma/profiling) |
| `pxfm` | 0.2.2 | `BSD-3-Clause OR Apache-2.0` | [ссылка](https://github.com/awxkee/pxfm) |
| `quick-error` | 2.0.1 | `MIT/Apache-2.0` | [ссылка](http://github.com/tailhook/quick-error) |
| `quote` | 1.0.47 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/quote) |
| `range-alloc` | 0.1.5 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/range-alloc) |
| `raw-window-handle` | 0.6.2 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/rust-windowing/raw-window-handle) |
| `read-fonts` | 0.46.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/googlefonts/fontations) |
| `renderdoc-sys` | 1.1.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/ebkalderon/renderdoc-rs) |
| `rfd` | 0.18.0 | `MIT` | [ссылка](https://github.com/PolyMeilex/rfd) |
| `rustc-hash` | 1.1.0 | `Apache-2.0/MIT` | [ссылка](https://github.com/rust-lang-nursery/rustc-hash) |
| `rustc-hash` | 2.1.5 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/rust-lang/rustc-hash) |
| `scopeguard` | 1.2.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/bluss/scopeguard) |
| `self_cell` | 1.3.0 | `Apache-2.0 OR GPL-2.0-only` | [ссылка](https://github.com/Voultapher/self_cell) |
| `serde` | 1.0.230 | `MIT OR Apache-2.0` | [ссылка](https://github.com/serde-rs/serde) |
| `serde_core` | 1.0.230 | `MIT OR Apache-2.0` | [ссылка](https://github.com/serde-rs/serde) |
| `serde_derive` | 1.0.230 | `MIT OR Apache-2.0` | [ссылка](https://github.com/serde-rs/serde) |
| `serde_json` | 1.0.157 | `MIT OR Apache-2.0` | [ссылка](https://github.com/serde-rs/json) |
| `serde_spanned` | 0.6.9 | `MIT OR Apache-2.0` | [ссылка](https://github.com/toml-rs/toml) |
| `simd-adler32` | 0.3.10 | `MIT` | [ссылка](https://github.com/mcountryman/simd-adler32) |
| `skrifa` | 0.49.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/googlefonts/fontations) |
| `smallvec` | 1.16.6 | `MIT OR Apache-2.0` | [ссылка](https://github.com/smallvec/smallvec) |
| `smol_str` | 0.2.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/rust-analyzer/smol_str) |
| `spirv` | 0.4.0+sdk-1.4.341.0 | `Apache-2.0` | [ссылка](https://github.com/gfx-rs/rspirv) |
| `stable_deref_trait` | 1.2.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/storyyeller/stable_deref_trait) |
| `static_assertions` | 1.1.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/nvzqz/static-assertions-rs) |
| `syn` | 2.0.119 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/syn) |
| `syn` | 3.0.10 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/syn) |
| `synstructure` | 0.14.0 | `MIT` | [ссылка](https://github.com/mystor/synstructure) |
| `tempfile` | 3.27.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/Stebalien/tempfile) |
| `termcolor` | 1.4.1 | `Unlicense OR MIT` | [ссылка](https://github.com/BurntSushi/termcolor) |
| `thiserror` | 2.0.21 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/thiserror) |
| `thiserror-impl` | 2.0.21 | `MIT OR Apache-2.0` | [ссылка](https://github.com/dtolnay/thiserror) |
| `tiff` | 0.11.3 | `MIT` | [ссылка](https://github.com/image-rs/image-tiff) |
| `toml` | 0.8.23 | `MIT OR Apache-2.0` | [ссылка](https://github.com/toml-rs/toml) |
| `toml_datetime` | 0.6.11 | `MIT OR Apache-2.0` | [ссылка](https://github.com/toml-rs/toml) |
| `toml_edit` | 0.22.27 | `MIT OR Apache-2.0` | [ссылка](https://github.com/toml-rs/toml) |
| `toml_write` | 0.1.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/toml-rs/toml) |
| `tracing` | 0.1.45 | `MIT` | [ссылка](https://github.com/tokio-rs/tracing) |
| `tracing-attributes` | 0.1.32 | `MIT` | [ссылка](https://github.com/tokio-rs/tracing) |
| `tracing-core` | 0.1.37 | `MIT` | [ссылка](https://github.com/tokio-rs/tracing) |
| `tray-icon` | 0.28.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/tauri-apps/tray-icon) |
| `ttf-parser` | 0.25.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/harfbuzz/ttf-parser) |
| `type-map` | 0.5.1 | `MIT/Apache-2.0` | [ссылка](https://github.com/kardeiz/type-map) |
| `unicode-general-category` | 1.1.0 | `Apache-2.0` | [ссылка](https://github.com/yeslogic/unicode-general-category) |
| `unicode-ident` | 1.0.27 | `(MIT OR Apache-2.0) AND Unicode-3.0` | [ссылка](https://github.com/dtolnay/unicode-ident) |
| `unicode-properties` | 0.1.5 | `(MIT OR Apache-2.0) AND Unicode-3.0` | [ссылка](https://github.com/unicode-rs/unicode-properties) |
| `unicode-segmentation` | 1.14.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/unicode-rs/unicode-segmentation) |
| `unicode-width` | 0.2.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/unicode-rs/unicode-width) |
| `uuid` | 1.29.3 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/uuid-rs/uuid) |
| `vello_common` | 0.4.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/vello) |
| `vello_cpu` | 0.4.0 | `Apache-2.0 OR MIT` | [ссылка](https://github.com/linebender/vello) |
| `version_check` | 0.9.5 | `MIT/Apache-2.0` | [ссылка](https://github.com/SergioBenitez/version_check) |
| `web-time` | 1.1.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/daxpedda/web-time) |
| `weezl` | 0.1.12 | `MIT OR Apache-2.0` | [ссылка](https://github.com/image-rs/weezl) |
| `wgpu` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-core` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-core` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-core-deps-windows` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-core-deps-windows-linux-android` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-hal` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-hal` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-naga-bridge` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-naga-bridge` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-sync` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-types` | 30.0.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `wgpu-types` | 31.0.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/gfx-rs/wgpu) |
| `winapi-util` | 0.1.11 | `Unlicense OR MIT` | [ссылка](https://github.com/BurntSushi/winapi-util) |
| `windows` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows` | 0.62.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-collections` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-collections` | 0.3.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-core` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-core` | 0.62.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-future` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-future` | 0.3.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-implement` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-implement` | 0.60.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-interface` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-interface` | 0.59.3 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-link` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-link` | 0.2.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-numerics` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-numerics` | 0.3.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-reference` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-result` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-result` | 0.4.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-strings` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-strings` | 0.5.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-sys` | 0.52.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-sys` | 0.61.2 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-targets` | 0.52.6 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-threading` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-threading` | 0.2.1 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows-time` | 0.101.0 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `windows_x86_64_msvc` | 0.52.6 | `MIT OR Apache-2.0` | [ссылка](https://github.com/microsoft/windows-rs) |
| `winit` | 0.30.13 | `Apache-2.0` | [ссылка](https://github.com/rust-windowing/winit) |
| `winnow` | 0.7.15 | `MIT` | [ссылка](https://github.com/winnow-rs/winnow) |
| `xml-rs` | 0.8.29 | `MIT` | [ссылка](https://github.com/kornelski/xml-rs) |
| `yoke` | 0.8.4 | `Unicode-3.0` | [ссылка](https://github.com/unicode-org/icu4x) |
| `yoke-derive` | 0.8.4 | `Unicode-3.0` | [ссылка](https://github.com/unicode-org/icu4x) |
| `zerocopy` | 0.8.66 | `BSD-2-Clause OR Apache-2.0 OR MIT` | [ссылка](https://github.com/google/zerocopy) |
| `zerocopy-derive` | 0.8.66 | `BSD-2-Clause OR Apache-2.0 OR MIT` | [ссылка](https://github.com/google/zerocopy) |
| `zerofrom` | 0.1.8 | `Unicode-3.0` | [ссылка](https://github.com/unicode-org/icu4x) |
| `zerofrom-derive` | 0.1.8 | `Unicode-3.0` | [ссылка](https://github.com/unicode-org/icu4x) |
| `zlib-rs` | 0.6.10 | `Zlib` | [ссылка](https://github.com/trifectatechfoundation/zlib-rs) |
| `zmij` | 1.0.23 | `MIT` | [ссылка](https://github.com/dtolnay/zmij) |
| `zune-core` | 0.5.5 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/etemesi254/zune-image) |
| `zune-jpeg` | 0.5.17 | `MIT OR Apache-2.0 OR Zlib` | [ссылка](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg) |

## Источники текстов

Тексты взяты из пакетов Cargo и соответствующих ревизий исходного кода зависимостей. При обновлении Cargo.lock обновите комплект текстов для новой сборки.
