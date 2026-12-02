/* drop-target.js 自测。运行：node tools/drop-target.test.mjs
 *
 * 用一份假 DOM 还原侧栏结构（文件夹 → 文件 → 请求行），断言「鼠标落在哪」会解析成
 * 哪个投放目标。这块出错的后果很直观：拖到文件夹空白处，接口跑到根目录去了。 */
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';

const require = createRequire(import.meta.url);
global.window = global.window || {};
const D = require('../ui/drop-target.js');

let pass = 0;
function ok(name, fn) { fn(); pass++; console.log('  ok  ' + name); }

/* 极简元素：只要 closest / querySelector / dataset / classList 语义够用即可 */
class FakeEl {
  constructor(cls, dataset, id) {
    this._cls = cls ? cls.split(' ').filter(Boolean) : [];
    this.dataset = dataset || {};
    this.id = id || '';
    this.parent = null;
    this.children = [];
  }
  add(child) { child.parent = this; this.children.push(child); return child; }
  matches(sel) {
    if (sel[0] === '#') return this.id === sel.slice(1);
    if (sel[0] === '.') return this._cls.includes(sel.slice(1));
    return false;
  }
  closest(selStr) {
    const sels = selStr.split(',').map(s => s.trim());
    let n = this;
    while (n) { if (sels.some(s => n.matches(s))) return n; n = n.parent; }
    return null;
  }
  querySelector(selStr) {
    const sels = selStr.split(',').map(s => s.trim());
    for (const c of this.children) {
      if (sels.some(s => c.matches(s))) return c;
      const deep = c.querySelector(selStr);
      if (deep) return deep;
    }
    return null;
  }
}

/* 侧栏结构：
 * #tree
 *   ├ .folder A  (.folder-head[data-folder=A])  ← 空文件夹（没有文件分组）
 *   ├ .folder B
 *   │   ├ .folder-head[data-folder=B]
 *   │   └ .folder-body
 *   │       └ .group (gid=gb)
 *   │           ├ .group-head[data-gid=gb] > span.gname
 *   │           └ .reqs > .req-item[data-rid=rb1] > span.rn
 *   └ .root-zone > .group (gid=gr)
 */
function buildTree() {
  const tree = new FakeEl('', {}, 'tree');

  const fA = tree.add(new FakeEl('folder'));
  fA.add(new FakeEl('folder-head', { folder: 'A' }));

  const fB = tree.add(new FakeEl('folder'));
  fB.add(new FakeEl('folder-head', { folder: 'B' }));
  const fBBody = fB.add(new FakeEl('folder-body'));
  const gB = fBBody.add(new FakeEl('group'));
  const gBHead = gB.add(new FakeEl('group-head', { gid: 'gb' }));
  const gBName = gBHead.add(new FakeEl('gname'));
  const gBReqs = gB.add(new FakeEl('reqs'));
  const rB1 = gBReqs.add(new FakeEl('req-item', { rid: 'rb1' }));
  const rB1Name = rB1.add(new FakeEl('rn'));
  const rB2 = gBReqs.add(new FakeEl('req-item', { rid: 'rb2' }));
  const rB2Name = rB2.add(new FakeEl('rn'));

  const rootZone = tree.add(new FakeEl('root-zone'));
  const gRoot = rootZone.add(new FakeEl('group'));
  gRoot.add(new FakeEl('group-head', { gid: 'gr' }));

  return { tree, fA, fB, fBBody, gB, gBHead, gBName, gBReqs, rB1, rB1Name, rB2, rB2Name, rootZone, gRoot };
}

const T = buildTree();
const SELF = T.rB1;

ok('落在空文件夹的标题行 → 投放该文件夹（空文件夹也能当目标）', () => {
  const t = D.resolve(T.fA.querySelector('.folder-head'), SELF);
  assert.equal(t.kind, 'folder');
  assert.equal(t.folder, 'A');
});

ok('落在文件夹主体（文件下方空白）→ 仍是该文件夹，而不是穿到 #tree 变回根目录', () => {
  const t = D.resolve(T.fBBody, SELF);
  assert.equal(t.kind, 'folder');
  assert.equal(t.folder, 'B');
});

ok('落在另一个文件的标题行 → 投放该文件', () => {
  const t = D.resolve(T.gBName, SELF);
  assert.equal(t.kind, 'file');
  assert.equal(t.gid, 'gb');
});

ok('落在另一个文件的请求区空白（空分组）→ 投放该文件', () => {
  const t = D.resolve(T.gBReqs, SELF);
  assert.equal(t.kind, 'file');
  assert.equal(t.gid, 'gb');
});

ok('落在另一条接口行上 → 走插入位置（上/下半区）', () => {
  const t = D.resolve(T.rB2Name, SELF);
  assert.equal(t.kind, 'req');
  assert.equal(t.el, T.rB2);
});

ok('落在自己身上 → 没有目标，不闪高亮', () => {
  assert.equal(D.resolve(T.rB1, SELF), null);
});

ok('落在根区 → 回根目录', () => {
  assert.equal(D.resolve(T.rootZone, SELF).kind, 'root');
});

ok('落在侧栏空白（#tree 本身）→ 回根目录', () => {
  assert.equal(D.resolve(T.tree, SELF).kind, 'root');
});

ok('落在侧栏之外（拿不到任何祖先）→ null，不乱搬', () => {
  assert.equal(D.resolve(new FakeEl('body'), SELF), null);
  assert.equal(D.resolve(null, SELF), null);
  assert.equal(D.resolve({}, SELF), null);
});

/* ---- insertBeforeId：落点 → moveSaved 的 beforeId ----
 * 这是「同文件夹内换位置」的核心换算。after=true 传 null 会被当成"追加到文件末尾"，
 * 用户拖到列表中间却看到接口跑到最末尾，就是这个换算错了。 */
const IDS = ['r1', 'r2', 'r3'];

ok('上半区（before）→ 插到该条之前', () => {
  assert.equal(D.insertBeforeId(IDS, 'r2', false), 'r2');
});

ok('下半区（after）→ 插到它的下一条之前，而不是文件末尾', () => {
  assert.equal(D.insertBeforeId(IDS, 'r2', true), 'r3');
  assert.equal(D.insertBeforeId(IDS, 'r1', true), 'r2');
});

ok('下半区落在最后一条 → 才是真的追加末尾（null）', () => {
  assert.equal(D.insertBeforeId(IDS, 'r3', true), null);
});

ok('目标不在列表里 / 入参异常 → null，不乱搬', () => {
  assert.equal(D.insertBeforeId(IDS, 'nope', false), null);
  assert.equal(D.insertBeforeId(IDS, 'nope', true), null);
  assert.equal(D.insertBeforeId(null, 'r1', true), null);
});

ok('首条上半区 → 排到第一位', () => {
  assert.equal(D.insertBeforeId(IDS, 'r1', false), 'r1');
});

/* insertBeforeId 的输出喂给 moveSegment 后，列表最终应该是什么顺序 —— 把两段逻辑
 * （落点换算 + 段搬移）串起来断言，确保「拖到谁的上/下方」和用户预期一致。 */
function reorder(ids, fromId, overId, after) {
  const beforeId = D.insertBeforeId(ids, overId, after);
  const rest = ids.filter(x => x !== fromId);
  const at = beforeId == null ? rest.length : rest.indexOf(beforeId);
  rest.splice(at, 0, fromId);
  return rest;
}

ok('把 A 拖到 C 的下半区 → A 排在 C 后面（是"放到它下面"，不是"扔到末尾"）', () => {
  assert.deepEqual(reorder(IDS, 'r1', 'r3', true), ['r2', 'r3', 'r1']);
});

ok('把 D 拖到 A 的上半区 → D 排到第一位', () => {
  assert.deepEqual(reorder(IDS, 'r3', 'r1', false), ['r3', 'r1', 'r2']);
});

ok('把 C 拖到 A 的下半区 → 只挪一格，落到 A、B 之间', () => {
  assert.deepEqual(reorder(IDS, 'r3', 'r1', true), ['r1', 'r3', 'r2']);
});

ok('把 B 拖到最后一条的下半区 → 排到末尾', () => {
  assert.deepEqual(reorder(IDS, 'r2', 'r3', true), ['r1', 'r3', 'r2']);
});

console.log(pass + ' 项通过');
