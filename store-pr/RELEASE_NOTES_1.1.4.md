## 1.1.4 — 接口可以搬了：跨文件夹、跨 `.http`、同文件内调序

之前接口建完就定在那儿了——位置不对只能删了重建。这版把「搬移」补齐，两条路都能走。

### 跨文件夹 / 跨 `.http` 搬移

- **拖**:把接口行直接拖到别的文件夹标题、别的文件标题、或它们的主体空白区,松手即入库。
- **选**:接口行的 ✎ 编辑弹窗里多了「目标文件夹 / 文件」下拉,选好确认,同时完成改名与搬移。
- 空文件夹也在下拉里(标「移入时新建 .http」),第一次往里放接口时会自动建一个同名文件。
- 文件夹里只有一个 `.http` 时不再多显示一层文件,标题上的数字直接是接口数。

### 同文件内调序

拖着上下走,插入位置显示一条 2px 实线;拖到列表中间就是插到那里,不再被扔到末尾。
接口多到一屏放不下时,指针停在侧栏上下边缘会自动滚动。

### 搬的是什么

不是反序列化后重建,而是**按偏移搬原文**:注释、空行、`@interface_id`、前置/后置脚本原样跟走,目标文件其余部分一个字节不动。搬运涉及两个文件,任一文件在此期间被外部改过(mtime 变了)就整体放弃并提示,不会写坏。

从 `Apifox-*.http` 搬出去的接口会记一条本地墓碑,下次从 Apifox 拉取时跳过它,不会重复出现;搬回去则清掉墓碑,恢复正常同步。

### 顺手修的

- 从 Apifox 拉取时报 `Cannot read properties of undefined` 导致整次同步失败(1.1.3 引入的声明顺序问题)。
- `drop-target` 落点解析此前只认标题行,拖到文件夹空白区会被当成「回根目录」。

### 测试

`tools/all.mjs` 18/18、`tools/verify.mjs` 71 项、拖动落点 `drop-target` 18 项、store 层真文件端到端 5 种落点顺序校验通过。

### English

1.1.4 — requests can finally be moved. Drag a request onto another folder or another `.http` file, or pick the target from the ✎ dialog; drag up/down inside a file to reorder (with an insertion line and edge auto-scroll). The segment is moved as raw source text — comments, blank lines, `@interface_id` and scripts travel intact, the rest of both files is untouched, and a concurrent external edit aborts the move. Requests moved out of a pulled `Apifox-*.http` file are tombstoned so a re-pull won't duplicate them. Also fixes the `Cannot read properties of undefined` crash during Apifox pull, and makes drop targets cover a folder's body instead of only its header.
