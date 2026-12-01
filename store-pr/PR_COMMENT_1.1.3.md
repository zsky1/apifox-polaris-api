插件作者补充说明（对应已合并的 #602，本次只加版本，权限未变）。

## 1.1.3 改了什么
1. **前置 / 后置脚本**：请求编辑区两个新标签，正文存在用户自己的 `.http` 文件里（前置 `{% ... %}`、后置 `> {% ... %}`）。API 是 Apifox / Postman 写法：`pm.request.*`、`pm.response.*`、`pm.globals/environment/variables`、`CryptoJS.MD5/SHA1/SHA256/HmacMD5/HmacSHA256`、`require('crypto-js')`、`client.test` / `pm.test` / `pm.expect`、`console.log`。前置可改写 URL / 请求头 / 正文并回写变量；后置可断言、读响应。日志、断言、错误显示在响应区「脚本」标签，报错带行号与源码行。
2. **修复 1.1.1 引入的界面 bug**：请求成功之后 UI 抛 `ReferenceError: r is not defined`，把已经拿到的响应丢掉并显示「请求失败」（用户视角是「每个请求都失败」，其实请求已经发出去了）。已加 `tools/send-path.test.mjs` 在 `node:vm` 里跑真链路防回归。
3. `pm.request.body.raw`、`headers.upsert({key,value})` 等脚本兼容问题。

说明：`1.1.1` / `1.1.2` 只是本地自测构建，从未打 tag、发布或上架，所以商店版本从 `1.1.0` 直接到 `1.1.3`。

## 脚本执行模型（新增面，完整披露）
- 脚本文本是**用户自己**写在自己的 `.http` 文件里的，和请求 URL、cURL 片段同一信任级别；插件不下载、不生成脚本。
- 执行发生在 **Rust sidecar 内嵌的 QuickJS（rquickjs）**，不在 UI iframe 里；iframe 依旧禁 `eval`，用户代码不会在页面上下文执行。
- 运行时只暴露上面那套 API 加 `JSON` / `Math` / `Date` / `console`：**没有**网络、**没有**文件系统、**没有**进程或 shell、**没有**定时器 / `Promise` / `fetch` / 任意 `require`，也**拿不到**宿主 API（脚本里访问不到 `dbxPlugin`）。
- 每个请求一个运行时，跑完即释放；脚本报错只报错，不阻断请求。SSE 流式响应不跑后置脚本（没有完整 body）。
- **权限没有新增**：manifest 仍然是 `host.storage` + `host.events`。

## 构建侧
Windows 候选在官方 reusable workflow 上第一跑失败：`rquickjs-sys` 会把 quickjs 的 `.c` 复制进 `OUT_DIR` 再交给 `cc`，而 windows runner 的 `OUT_DIR` 是 verbatim 路径，`cl.exe` 报 `C1083: Cannot open source file: '\\libregexp.c'`。修法是把 `rquickjs-sys` 0.15.0 原样 vendored 到 `backend/vendor/rquickjs-sys`（MIT，来源与改动见该目录 `VENDOR.md`），`build.rs` 只加一处「剥掉 `\\?\` 前缀」，用 `[patch.crates-io]` 指过去。第二次构建五平台全绿，本 PR 里的 sha256 就来自那次构建。

审核要点、能力清单与数据访问的完整描述在仓库 `store-pr/PR_BODY.md`（结构同 #602）。
