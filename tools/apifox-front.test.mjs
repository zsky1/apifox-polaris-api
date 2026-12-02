/* apifox.js 前端归一化自测。运行：node tools/apifox-front.test.mjs
 * 重点覆盖 Apifox 内部 API 把 parameters 返回成对象而非数组的情况。 */
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
global.window = global.window || {};
global.document = { getElementById: () => null };
global.DBXBridge = null;
global.POLARIS_CORE = {};
const A = require('../ui/apifox.js');

let pass = 0;
function ok(name, fn) { fn(); pass++; console.log('  ok  ' + name); }

ok('asArray 兼容数组 / 分组对象 / 名称映射 / JSON 字符串', () => {
  assert.deepEqual(A._test.asArray([1, 2]), [1, 2]);
  const grouped = A._test.asArray({
    header: [{ name: 'X-A', value: '1' }],
    query: [{ name: 'q', value: '2' }]
  });
  assert.equal(grouped.length, 2);
  assert.equal(grouped[0]._group, 'header');
  assert.equal(grouped[1]._group, 'query');
  assert.deepEqual(A._test.asArray({ 'X-B': '2' }), [{ name: 'X-B', value: '2' }]);
  assert.equal(A._test.asArray('[{"name":"X-C","value":"3"}]').length, 1);
  assert.deepEqual(A._test.asArray(null), []);
});

ok('defHeaders 不再因 parameters 非数组报错，并过滤非 header 参数', () => {
  const h = A._test.defHeaders({
    headers: { 'Content-Type': 'application/json' },
    parameters: {
      header: [{ name: 'X-Token', value: 't', in: 'header' }],
      query: [{ name: 'q', value: '1', in: 'query' }]
    }
  });
  assert.deepEqual(h, ['Content-Type: application/json', 'X-Token: t']);
});

ok('defHeaders 兼容未标注 in 的 X- 头映射', () => {
  assert.deepEqual(A._test.defHeaders({ parameters: { 'X-Trace': 'abc', page: '1' } }), ['X-Trace: abc']);
});

ok('walkTree 兼容 children 非数组', () => {
  const out = [];
  A._test.walkTree({
    type: 'folder',
    name: 'F',
    children: { 0: { type: 'api', name: 'A', method: 'GET', path: '/a' } }
  }, '', out);
  assert.equal(out.length, 1);
  assert.equal(out[0].folderPath, 'F');
});

ok('只读插件：不暴露任何回写钩子与推送入口', () => {
  for (const key of ['push', 'onApiWritten', 'onEnvsWritten', 'onSourceSaved']) {
    assert.equal(A[key], undefined, '不应导出 ' + key);
  }
});

ok('只读插件：不提供任何写入辅助函数', () => {
  for (const key of ['findRec', 'folderForFile', 'folderIdForPath', 'reuseIid']) {
    assert.equal(A._test[key], undefined, '_test 不应暴露 ' + key);
  }
});

ok('接口搬移墓碑：apiKey 优先 apiId，无 apiId 时用 method+path', () => {
  const key = A._test.apiKey;
  assert.equal(key('123', 'GET', '/a'), 'id:123');
  assert.equal(key('', 'post', '/a'), 'mp:POST /a');
  assert.equal(key(null, 'GET', '/b'), 'mp:GET /b');
  /* 同一个接口，拉取端算出的 key 与搬移端必须一致（空格/大小写归一） */
  assert.equal(key('', ' get ', ' /x '), 'mp:GET /x');
});

ok('墓碑 API 只记录本地元数据，不提供任何 Apifox 回写', () => {
  assert.equal(typeof A.markMovedOut, 'function');
  assert.equal(typeof A.clearMovedOut, 'function');
  for (const key of ['push', 'pushApi', 'updateApi', 'createApi', 'deleteApi']) {
    assert.equal(A[key], undefined, '只读插件不应暴露 ' + key);
  }
});

ok('samePathKey：墓碑文件与本次重写的 Apifox 文件能对上（斜杠/大小写/尾斜杠）', () => {
  const k = A._test.samePathKey;
  assert.equal(k('C:\\Users\\654143\\apifox\\Apifox-未分类.http'),
               k('c:/users/654143/apifox/apifox-未分类.http/'));
  assert.notEqual(k('C:\\w\\Apifox-未分类.http'), k('C:\\w\\pe-指定环境.http'));
});

ok('拉取：墓碑判定必须在 forEach 之前完成（曾因声明顺序导致整次拉取 TypeError）', () => {
  const src = fs.readFileSync(path.join(root, 'ui', 'apifox.js'), 'utf8');
  const iDecl = src.indexOf('var movedKeys = {}');
  const iUse = src.indexOf('if (movedKeys[key])');
  const iLoop = src.indexOf('apis.forEach');
  assert.ok(iDecl > 0 && iUse > 0 && iLoop > 0, '找不到拉取里的墓碑判定代码');
  assert.ok(iDecl < iUse && iDecl < iLoop, 'movedKeys 必须先声明再使用');
});

console.log(pass + ' 项通过');
