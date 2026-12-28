// 临时诊断脚本：对比组件 className 与 index.css 定义，输出缺失类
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
  // 匹配 className="..." / className={'...'} / className={`...`} 及模板拼接
  for (const m of s.matchAll(/className=\{?[`"']([^`"'}]+)[`"']\}?/g)) {
    m[1].split(/\s+/).forEach((c) => c && used.add(c));
  }
}

const css = fs.readFileSync(path.join(root, 'index.css'), 'utf8');
const defined = new Set();
for (const m of css.matchAll(/\.([a-zA-Z][\w-]*)/g)) defined.add(m[1]);

const missing = [...used].filter((c) => !defined.has(c)).sort();
console.log('used:', used.size, '| defined:', defined.size);
console.log('MISSING in css:', missing.length);
console.log(missing.join('\n'));
