/* drop-target.js — 侧栏「接口拖到哪儿」的落点归并（纯函数，可单测）
 *
 * 为什么单独一个文件：这个判定决定接口最终落到哪个 .http 文件，是拖拽里最容易错的一环
 * （之前只认标题行，拖到文件夹空白处就穿到 #tree 变成「回根目录」，用户看到的是"拖不进文件夹"）。
 * 抽出来的好处是能在 Node 里用假 DOM 跑断言，不必开 DBX 手点。
 *
 * 约束：只用 closest / querySelector / dataset / classList，不依赖真实浏览器对象。
 * 优先级（由内到外，先命中先返回）：
 *   另一条接口行 > 文件头 > 文件夹头 > 文件主体 > 文件夹主体 > 根区 / 侧栏空白
 */
(function () {
  var root = typeof window !== 'undefined' ? window : globalThis;

  function resolveReqDrop(hit, selfItem) {
    if (!hit || !hit.closest) return null;
    var req = hit.closest('.req-item');
    if (req) return req === selfItem ? null : { kind: 'req', el: req };   // 拖到自己身上 = 没有目标，不闪高亮
    var ghead = hit.closest('.group-head');
    if (ghead) return { kind: 'file', el: ghead, gid: ghead.dataset && ghead.dataset.gid };
    var fhead = hit.closest('.folder-head');
    if (fhead) return { kind: 'folder', el: fhead, folder: fhead.dataset && fhead.dataset.folder };
    var grp = hit.closest('.group');
    if (grp) {
      var gh = grp.querySelector ? grp.querySelector('.group-head') : null;
      if (gh) return { kind: 'file', el: grp, gid: gh.dataset && gh.dataset.gid };
    }
    var fld = hit.closest('.folder');
    if (fld) {
      var fh = fld.querySelector ? fld.querySelector('.folder-head') : null;
      if (fh) return { kind: 'folder', el: fld, folder: fh.dataset && fh.dataset.folder };
    }
    if (hit.closest('.root-zone') || hit.closest('#tree')) return { kind: 'root', el: hit.closest('#tree') };
    return null;
  }

  /* 「拖到某条接口的上/下半区」→ 转换成 moveSaved 需要的 beforeId。
   * after=true 必须翻译成「它下一条之前」，传 null 会变成"追加到文件末尾"，
   * 表现就是拖到列表中间也被扔到最末尾（同文件内调不了顺序的根因）。
   * after=true 且它已是最后一条 → null（真·追加末尾）。 */
  function insertBeforeId(ids, overId, after) {
    if (!ids || typeof ids.indexOf !== 'function') return null;
    var i = ids.indexOf(overId);
    if (i < 0) return null;
    if (!after) return overId;
    return i + 1 < ids.length ? ids[i + 1] : null;
  }

  root.POLARIS_DROP = { resolve: resolveReqDrop, insertBeforeId: insertBeforeId };
  if (typeof module !== 'undefined' && module.exports) module.exports = root.POLARIS_DROP;
})();
