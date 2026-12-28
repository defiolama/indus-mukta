// 临时脚本：从旧构建产物中提取指定类的完整 CSS 规则
const fs = require('fs');
const path = require('path');

const dist = path.resolve(__dirname, '..', 'dist', 'assets');
const files = fs.readdirSync(dist)
  .filter((name) => name.endsWith('.css'))
  .map((name) => path.join(dist, name));
const targets = ['.btn-primary', '.btn-ghost', '.card', '.input', '.desktop-maximize-button'];

for (const f of files) {
  const s = fs.readFileSync(f, 'utf8');
  console.log('=== ' + f.split('/').pop() + ' ===');
  for (const t of targets) {
    // 逐字符扫描目标选择器开头的规则，输出完整 {} 块
    let idx = 0;
    const found = [];
    while ((idx = s.indexOf(t, idx)) !== -1) {
      // 向后找最近的 '{'
      const open = s.indexOf('{', idx);
      if (open === -1) break;
      // 向前回溯到规则起点（上一个 '}' 之后）
      const close = s.lastIndexOf('}', idx);
      const start = close === -1 ? 0 : close + 1;
      // 找匹配的闭合 '}'
      let depth = 0, end = -1;
      for (let i = open; i < s.length; i++) {
        if (s[i] === '{') depth++;
        else if (s[i] === '}') { depth--; if (depth === 0) { end = i; break; } }
      }
      if (end !== -1) {
        const rule = s.slice(start, end + 1);
        if (rule.includes(t)) found.push(rule);
      }
      idx = open + 1;
    }
    console.log('--- ' + t + ' (' + found.length + ' rules) ---');
    found.forEach((r) => console.log(r.replace(/;/g, ';\n')));
  }
}
