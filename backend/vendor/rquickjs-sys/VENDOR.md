# rquickjs-sys（本地副本）

- 上游：crates.io `rquickjs-sys` 0.15.0（MIT），源码来自 GitHub `DelSkayn/rquickjs`。
- 为什么在这里：`[patch.crates-io]` 指向本目录，只为修一处 Windows 构建问题。

## 唯一改动

`build.rs` 里把 `OUT_DIR` 的 verbatim 前缀剥掉：

```rust
let out_dir_clean = match out_dir_raw.strip_prefix(r"\\?\") { ... };
```

原因：本 crate 会把 `quickjs/*.c` 复制进 `OUT_DIR` 再交给 `cc` 编译。GitHub Actions 的
windows runner 拿到的 `OUT_DIR` 形如 `\\?\D:/a/.../out`，`cl.exe` 不认这个前缀，直接报

```
c1: fatal error C1083: Cannot open source file: '\\libregexp.c': No such file or directory
```

剥掉前缀后仍是同一个目录，cl.exe 能正常读。macOS / Linux / Windows-GNU 不受影响
（剥不到就原样返回）。

## 裁剪

删掉了与本 crate 编译无关的大件：`vendor/wasi-libc`（wasm 专用）、`wasm-shim`、
`quickjs/tests`、`quickjs/docs`、`Cargo.lock`。其余（`build.rs`、`src/bindings`、
`quickjs/*.c|h`）原样保留。

升级 rquickjs 时请先确认上游 `build.rs` 是否已经处理 verbatim 路径；已处理就可以
删掉这个目录和 `Cargo.toml` 里的 `[patch.crates-io]`。
