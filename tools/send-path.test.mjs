/* send() 作用域回归测试（1.1.3）
 *
 * 目标：把 ui/app.js 里真实的 send() 拿出来，在 node:vm 里用一套桩跑一遍发送流程，
 * 断言「请求成功 + 脚本报告落到 tab 上」。
 *
 * 为什么需要它：1.1.1/1.1.2 的 `const r = await DBX.invoke(...)` 在内层块里，
 * 出块后的 `if(r.script)` 直接 ReferenceError —— 请求其实已经发出去了，UI 却把
 * 结果丢掉并显示「请求失败：r is not defined」。静态断言能挡住同类写法，
 * 但只有真跑一遍才能证明收尾段真的不会再炸。
 *
 * 用法：node tools/send-path.test.mjs [app.js 路径]
 *      默认跑仓库里的 ui/app.js；传旧版本（例如 git show 出来的临时文件）应当失败。
 */
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const appPath = process.argv[2] || path.join(root, 'ui', 'app.js');
const src = fs.readFileSync(appPath, 'utf8');

/* --- 从 app.js 里切出 send()：文件里它是顶层函数，收尾是独占一行的 "}" --- */
const startAt = src.indexOf('async function send(){');
if (startAt < 0) throw new Error('没找到 async function send(){');
const endAt = src.indexOf('\n}\n', startAt);
if (endAt < 0) throw new Error('没找到 send() 的收尾大括号');
const sendSrc = src.slice(startAt, endAt + 2);

/* --- 通配桩：任何没显式声明的全局标识符都能被 call / 取属性，不抛错 --- */
const anything = new Proxy(function () { return anything; }, {
  get(_t, k) {
    if (k === Symbol.toPrimitive) return () => '';
    if (k === 'then') return undefined;          // 别让 await 把桩当成 thenable
    if (k === Symbol.iterator) return function* () {};
    return anything;
  },
  apply() { return anything; },
  set() { return true; },
  has() { return true; },
});

const statusLog = [];
const element = () => anything;
const q = () => ({
  ...Object.create(null),
  style: {}, value: '', checked: false, textContent: '', innerHTML: '',
  classList: { add() {}, remove() {}, contains: () => false, toggle() {} },
  focus() {}, blur() {}, click() {}, appendChild() {}, remove() {},
  addEventListener() {}, removeEventListener() {},
  querySelector: element, querySelectorAll: () => [],
  getBoundingClientRect: () => ({ top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0 }),
  scrollIntoView() {},
});

const tab = {
  name: '未命名请求', method: 'POST', url: '{{baseUrl}}/router/rest',
  headers: [{ id: 'h1', on: true, k: 'token', v: 'TKN-ABC' }],
  bodyType: 'json', body: '{"a":1}', formBody: [], fileVars: {},
  sendSeq: 0, stopped: false, paramRows: [], hiddenCols: {}, sort: {}, colW: {}, treeOpen: 'auto',
  preScript: 'var x = 1;', postScript: '',
};

const env = { name: 'pe-uat环境', baseUrl: 'https://uat.example.com', vars: [] };
const invokeResult = {
  status: 200, statusText: 'OK', ok: true, timeMs: 12, size: 20,
  contentType: 'application/json', headers: {}, body: '{"code":0}', isBase64: false,
  sse: false, streamed: false,
  script: {
    pre: { logs: ['token=TKN-ABC'], error: null, tests: [], vars: { globals: {}, environment: {} } },
    post: null,
  },
};

const sandbox = {
  console,
  performance: { now: () => 12 },
  setTimeout, clearTimeout, setInterval, clearInterval,
  Promise, JSON, Math, Date, Object, Array, String, Number, Boolean, RegExp, Error, Symbol, Map, Set,
  document: { readyState: 'complete', getElementById: () => q(), querySelector: element, querySelectorAll: () => [], addEventListener() {}, createElement: item => item, body: q(), documentElement: q() },
  navigator: { userAgent: 'node' },
  location: { href: 'http://localhost/' },
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  /* 只给真实语义的几样，其余全走通配桩 */
  state: { envs: [env], activeEnv: 'env:pe-uat环境', collections: [] },
  ui: {}, DOCS: { enabled: false }, STORE: null,
  RESP_CACHE: {},
  BROWSER_STRIP: /^(cookie|user-agent|referer|origin)$/i,
  BINARY: /^(image\/|application\/octet-stream)/i,
  activeTab: () => tab,
  curEnv: () => env,
  resolveVars: (s) => String(s == null ? '' : s).replace(/\{\{\s*([\w.-]+)\s*\}\}/g, (m, k) => (k === 'baseUrl' ? env.baseUrl : m)),
  tryJSON: (s) => { try { return { ok: true, value: JSON.parse(s) }; } catch (e) { return { ok: false }; } },
  respSize: () => 20,
  b64ToBlob: () => null,
  ms: (n) => n + 'ms',
  bytes: (n) => n + 'B',
  esc: (s) => String(s == null ? '' : s),
  setStatus: (m, level) => statusLog.push(String(m)),
  renderResponse: () => {},
  persist: () => {},
  renderEnv: () => {},
  saveEnvsToFile: async () => {},
  recordHistory: () => {},
  cancelPathFor: () => 'C:/tmp/cancel.flag',
  writeCancelFlag: async () => {},
  clearCancelFlag: async () => {},
  captureScriptSettings: () => {},
  DBX: { invoke: async (method, params) => { sandbox.__lastParams = params; sandbox.__lastMethod = method; return invokeResult; } },
  window: {},
};
sandbox.window = sandbox;
sandbox.globalThis = sandbox;
sandbox.$ = q;

const ctx = vm.createContext(sandbox);
/* 沙箱就是普通对象：没声明的标识符在 vm 里会像浏览器一样抛 ReferenceError。
 * 这正是本测试的重点 —— 旧版 app.js 的 `if(r.script)` 就是这个错。
 * 但 send() 依赖的几十个 UI 辅助函数搬不过来，所以先把源码里出现过的
 * 「多字符标识符」按通配桩补齐；单字符标识符（r / t / k …）不补，
 * 它们是函数体内的局部变量，补了就会把块级作用域的错遮住。 */
{
  const keywords = new Set(['async', 'await', 'const', 'let', 'var', 'function', 'return', 'typeof', 'instanceof',
    'if', 'else', 'for', 'while', 'do', 'switch', 'case', 'default', 'break', 'continue', 'new', 'delete', 'void',
    'in', 'of', 'try', 'catch', 'finally', 'throw', 'class', 'extends', 'super', 'this', 'yield', 'static', 'null',
    'undefined', 'true', 'false', 'NaN', 'Infinity']);
  for (const m of sendSrc.matchAll(/[A-Za-z_$][A-Za-z0-9_$]{2,}/g)) {
    const name = m[0];
    if (keywords.has(name) || name in sandbox) continue;
    sandbox[name] = anything;
  }
}

const wrapped = `${sendSrc}\n;globalThis.__runSend = send;`;
try {
  vm.runInContext(wrapped, ctx, { filename: path.basename(appPath) });
} catch (error) {
  console.error('✗ send() 编译失败：' + error.message);
  process.exit(1);
}

let failed = false;
try {
  await vm.runInContext('__runSend()', ctx);
} catch (error) {
  failed = true;
  console.error('✗ send() 抛错：' + error.message);
}

const params = sandbox.__lastParams || {};
const resp = tab.response || {};
const report = tab.scriptReport || null;

function check(cond, okMsg, badMsg) {
  if (cond) { console.log('  ok ' + okMsg); return; }
  failed = true;
  console.error('  ✗ ' + badMsg);
}

console.log('—— send() 作用域 / 脚本回传 ——');
check(!failed, 'send() 跑完没有抛错', 'send() 抛错（见上）');
check(params.preScript === 'var x = 1;', 'preScript 传给了 sidecar', 'preScript 没传过去：' + params.preScript);
check(!!params.variables && !!params.variables.globals, '变量池随请求下发', '缺少 variables.globals');
check(resp && resp.error === undefined, 'tab.response 是正常响应而不是 { error }', 'tab.response 变成了错误：' + (resp && resp.error));
check((resp && resp.status) === 200, '响应状态 200 落到 tab 上', '响应状态不对：' + (resp && resp.status));
check(!!report && !!report.pre && report.pre.logs && report.pre.logs.length === 1, '脚本报告落到了 tab.scriptReport', 'tab.scriptReport 丢了');
check(statusLog.some((s) => s.includes('请求失败') === false && s.includes('200')), '状态栏显示成功而不是「请求失败」', '状态栏：' + JSON.stringify(statusLog));

if (failed) {
  console.error('\n结果：失败（' + path.basename(appPath) + '）');
  process.exit(1);
}
console.log('\n结果：通过（' + path.basename(appPath) + '）');
