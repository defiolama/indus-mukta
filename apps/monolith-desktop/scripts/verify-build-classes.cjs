// 临时脚本：验证最新构建产物 CSS 是否包含所有组件用到的类
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..', 'src');
const walk = (d) =>
  fs.readdirSync(d, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]
  );

const tsx = walk(root).filter((f) => /\.(tsx|ts)$/.test(f));
const used = new Set();
for (const f of tsx) {
  const s = fs.readFileSync(f, 'utf8');
  for (const m of s.matchAll(/className=\{?[`"']([^`"'}]+)[`"']\}?/g)) {
    m[1].split(/\s+/).forEach((c) => c && used.add(c));
  }
}

// 找最新产物
const dist = path.resolve(__dirname, '..', 'dist', 'assets');
const cssFiles = fs.readdirSync(dist).filter((f) => f.endsWith('.css'));
const newest = cssFiles
  .map((f) => ({ f, m: fs.statSync(path.join(dist, f)).mtimeMs }))
  .sort((a, b) => b.m - a.m)[0].f;
const css = fs.readFileSync(path.join(dist, newest), 'utf8');
console.log('newest css:', newest, '| size:', css.length);

// 检查每个类：需要转义特殊字符
const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const missingInBuild = [...used].filter((c) => {
  // 类名可能带变体（hover:、md:、group-hover:），构建后 CSS 里选择器含该 token
  const token = c.split(':').pop();
  return !new RegExp(`\\.${esc(token)}(?=[\\s{.,:>~]|$)`).test(css);
});
console.log('used:', used.size, '| missing in build css:', missingInBuild.length);
missingInBuild.forEach((c) => console.log('  MISSING:', c));
