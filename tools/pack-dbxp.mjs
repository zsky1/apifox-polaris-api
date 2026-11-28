/* 本地打包：把当前分支的构建产物打成可安装的 .dbxp（未签名，开发用）。
 *
 * 用法（仓库根）：
 *   cd backend && cargo build --release --target <target> && cd ..
 *   node tools/pack-dbxp.mjs
 *   node tools/pack-dbxp.mjs --bin /abs/path/to/dbx-plugin-apifox.exe
 *   node tools/pack-dbxp.mjs --out dist/custom-name.dbxp
 *
 * 产物：
 *   dist/<id>-<version>-<target>.dbxp        ← 与官方 CI 包同结构（含 checksums.json）
 *   dist/<id>-<version>-<target>.artifact.json
 *
 * 只做打包，不做签名、不改版本号、不碰 dist 里已有的其它版本。
 */
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const argOf = (name, dflt) => {
  const i = args.indexOf(name);
  if (i < 0) return dflt;
  return args[i + 1] || dflt;
};

const manifest = JSON.parse(fs.readFileSync(path.join(root, 'manifest.json'), 'utf8'));
const version = manifest.version;
const id = manifest.id;
const exeRel = manifest.entrypoints.backend.executable; // bin/<target>/<exe>
const target = argOf('--target', path.basename(path.dirname(exeRel)));
const exeName = path.basename(exeRel);
const workspaceTarget = argOf('--cargo-target', 'x86_64-pc-windows-gnu');
const bin = path.resolve(argOf('--bin', path.join(root, 'backend', 'target', workspaceTarget, 'release', exeName)));

if (!fs.existsSync(bin)) {
  console.error('找不到二进制：' + bin);
  console.error('先编译：cd backend && cargo build --release --target ' + workspaceTarget);
  process.exit(2);
}
const binSize = fs.statSync(bin).size;
if (binSize < 512 * 1024) {
  console.error('二进制只有 ' + binSize + ' 字节，不像 release 产物：' + bin);
  process.exit(2);
}

/* ---- 版本位一致性：manifest / Cargo.toml / Cargo.lock 必须一致 ---- */
const cargoToml = fs.readFileSync(path.join(root, 'backend', 'Cargo.toml'), 'utf8');
const cargoVer = (cargoToml.match(/^version\s*=\s*"([^"]+)"/m) || [])[1];
const lock = fs.readFileSync(path.join(root, 'backend', 'Cargo.lock'), 'utf8');
const lockBlock = lock.split(/\n\[\[package\]\]\n/).find((b) => b.includes('name = "dbx-plugin-apifox"')) || '';
const lockVer = (lockBlock.match(/^version\s*=\s*"([^"]+)"/m) || [])[1];
if (cargoVer !== version || lockVer !== version) {
  console.error(`版本位不一致：manifest=${version} Cargo.toml=${cargoVer} Cargo.lock=${lockVer}`);
  process.exit(2);
}

const dist = path.join(root, 'dist');
fs.mkdirSync(dist, { recursive: true });
const stage = path.join(dist, `.stage-${id}-${version}-${target}`);
fs.rmSync(stage, { recursive: true, force: true });
fs.mkdirSync(stage, { recursive: true });

const copy = (rel) => {
  const src = path.join(root, rel);
  if (!fs.existsSync(src)) throw new Error('缺少文件：' + rel);
  const dst = path.join(stage, rel);
  fs.mkdirSync(path.dirname(dst), { recursive: true });
  fs.copyFileSync(src, dst);
};

['manifest.json', 'LICENSE', 'NOTICE'].forEach(copy);
fs.cpSync(path.join(root, 'ui'), path.join(stage, 'ui'), { recursive: true });
fs.cpSync(path.join(root, 'assets'), path.join(stage, 'assets'), { recursive: true });
fs.mkdirSync(path.join(stage, path.dirname(exeRel)), { recursive: true });
fs.copyFileSync(bin, path.join(stage, exeRel));

/* ---- checksums.json：对除自身外的所有文件做 sha256 ---- */
const files = [];
(function walk(d) {
  for (const n of fs.readdirSync(d).sort()) {
    const p = path.join(d, n);
    if (fs.statSync(p).isDirectory()) walk(p);
    else files.push(path.relative(stage, p).split(path.sep).join('/'));
  }
})(stage);

const sums = {};
for (const rel of files) {
  const buf = fs.readFileSync(path.join(stage, rel));
  sums[rel] = crypto.createHash('sha256').update(buf).digest('hex');
}
const checksumBody = JSON.stringify({ algorithm: 'sha256', files: sums }, null, 2) + '\n';
fs.writeFileSync(path.join(stage, 'checksums.json'), checksumBody);

/* ---- 打 zip，扩展名换成 .dbxp ---- */
const base = `${id}-${version}-${target}`;
const outPath = path.resolve(argOf('--out', path.join(dist, base + '.dbxp')));
fs.rmSync(outPath, { force: true });
const zipPath = outPath.replace(/\.dbxp$/, '.zip');
fs.rmSync(zipPath, { force: true });

if (process.platform === 'win32') {
  execFileSync('powershell', ['-NoProfile', '-Command',
    `Compress-Archive -Path '${stage}\\*' -DestinationPath '${zipPath}' -Force`], { stdio: 'inherit' });
} else {
  execFileSync('zip', ['-qr', zipPath, '.'], { cwd: stage, stdio: 'inherit' });
}
fs.renameSync(zipPath, outPath);

const bytes = fs.readFileSync(outPath);
const sha = crypto.createHash('sha256').update(bytes).digest('hex');
fs.writeFileSync(path.join(dist, base + '.artifact.json'), JSON.stringify({
  target,
  url: path.basename(outPath),
  sha256: sha,
  size: bytes.length,
}, null, 2) + '\n');

fs.rmSync(stage, { recursive: true, force: true });

console.log('');
console.log(`版本 ${version} · ${target}`);
console.log(`包   ${path.relative(root, outPath)}`);
console.log(`大小 ${(bytes.length / 1048576).toFixed(2)} MB`);
console.log(`sha256 ${sha}`);
console.log(`文件 ${files.length + 1} 个（含 checksums.json），sidecar ${(binSize / 1048576).toFixed(1)} MB`);
