// 临时脚本：定位缺失类分布在哪些源码文件
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..', 'src');
const walk = (d) =>
  fs.readdirSync(d, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]
  );

const tsx = walk(root).filter((f) => /\.(tsx|ts)$/.test(f));

// 缺失类清单（从 verify-build-classes 输出）
const missing = `z-[100] bg-black/40 z-[101] w-[380px] bg-accent/10 text-[10px] h-0.5 mb-1.5 space-y-0.5 gap-1.5 py-1.5 py-0.5 mt-0.5 px-1.5 text-[9px] mt-1.5 w-1/3 border-status-waiting/30 gap-0.5 pt-[20vh] bg-black/30 max-h-[300px] max-w-[120px] desktop-maximize-button max-w-[140px] p-0.5 group-hover:opacity-100 disabled:opacity-50 top-1/2 -translate-y-1/2 text-[12px] max-w-[110px] max-w-[90px] h-1.5 w-1.5 text-[11px] tracking-[0.18em] text-[25px] bg-status-failed/10 p-1.5 bg-black/50 h-[600px] w-[720px] max-w-[90vw] min-h-[60px] hover:underline text-[38px] bg-status-waiting/5`
  .split(/\s+/)
  .filter(Boolean);

// 统计：每个文件里出现的缺失类数量
const perFile = {};
for (const f of tsx) {
  const s = fs.readFileSync(f, 'utf8');
  const hits = missing.filter((c) => s.includes(c));
  if (hits.length) perFile[path.relative(root, f)] = hits.length;
}
console.log('文件内缺失类数量分布:');
Object.entries(perFile)
  .sort((a, b) => b[1] - a[1])
  .forEach(([f, n]) => console.log(' ', String(n).padStart(2), f));

// 重点抽查：gap-1.5 的上下文（静态字符串 or 模板拼接）
for (const f of tsx) {
  const s = fs.readFileSync(f, 'utf8');
  const re = /className=\{?[`"'][^`"'}]*gap-1\.5[^`"'}]*[`"']\}?/g;
  let m;
  while ((m = re.exec(s))) {
    console.log('\ngap-1.5 in', path.relative(root, f), ':');
    console.log('  ', m[0].slice(0, 120));
  }
}
