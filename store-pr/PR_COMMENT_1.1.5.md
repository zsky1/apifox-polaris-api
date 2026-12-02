插件作者补充说明（对应 1.1.5，**只重写介绍文档 / 元数据，功能无变化**）。

## 这次改了什么

商店详情里的介绍此前基本是照搬上游 polaris-api 的文案，看不出这个 fork 现在有哪些能力、怎么用。本版把 `.dbx-store.json` 的 description（中英文）与 manifest 描述重写为功能导向：

- 一句话定位：`.http` 文件是唯一真源，Apifox 单向只读拉取，请求由本机 Rust sidecar 发出；
- 按场景直接列出能力：侧栏目录与文件挂载、拖拽 / ✎ 弹窗搬接口与同文件调序、▶ 单条与 ▶▶ 批量运行 / ■ 停止、multipart / SSE / WebSocket、`_history` / `_results`、⇅ Apifox 配置与拉取、前置后置脚本的 QuickJS 边界、变量与环境；
- README 顶部同步重写，并补上「3 分钟上手」五步。

上游署名与出处保留在 README「许可与署名」和包内 NOTICE，没有删改任何许可声明。

## 审核要点

- **功能与 1.1.4 完全相同**：没有新增能力、没有行为变化、没有新增权限，manifest 仍是 `host.storage` + `host.events`。
- 本版只为让商店展示新介绍而发：商店详情页读的是清单元数据 `description`，不是仓库 README，改描述必须有新版本才会生效。
- sidecar 逻辑未改，仅随版本号重新构建；仍是一个平台一个可执行文件、stdio JSON-RPC、无监听端口、无子进程、无 shell / `dlopen`。
- 网络访问、文件访问范围与 1.1.4 一致：只读写用户选定的工作区，除用户自己的请求与 Apifox 只读拉取外无第三方调用、无遥测。
- 候选包由仓库 `plugin-release.yml` 调用官方 reusable workflow 从 tag `v1.1.5` 构建，五平台 sha256 / size 与候选清单逐字节对应。

## 验证

`tools/all.mjs` 18/18、`tools/verify.mjs` 71 项、`tools/store-meta.mjs` 版本一致，全绿。
