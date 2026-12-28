// 构建体积预算 gate（双口径）
//
// 1. 启动 JS（主包）：dist/index.html 中 <script type="module"> 与
//    <link rel="modulepreload"> 引用的全部 JS 之和。这是应用启动时必然
//    下载/解析的代码，预算收紧为实测值 + ~10% 余量（2026-08-12 实测
//    752,490 B，预算 830,000 B；旧单一预算为 1,300,000 B，只收紧不放松）。
// 2. 懒加载 chunk / worker：其余全部 JS（Monaco 编辑器 chunk、语言
//    worker、xterm、语言包等），按需加载不计入主包，单文件预算以最大的
//    ts.worker（实测 6,023,473 B）+ ~10% 余量为上限。
import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDirectory = path.dirname(fileURLToPath(import.meta.url));
const distRoot = path.resolve(scriptDirectory, "..", "dist");
const assetsRoot = path.join(distRoot, "assets");
const entryBudget = Number(process.env.MONOLITH_JS_ENTRY_BUDGET_BYTES ?? 830_000);
const lazyChunkBudget = Number(process.env.MONOLITH_JS_LAZY_CHUNK_BUDGET_BYTES ?? 6_600_000);

async function collectJavaScriptFiles(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...await collectJavaScriptFiles(absolute));
    else if (entry.isFile() && entry.name.endsWith(".js")) files.push(absolute);
  }
  return files;
}

/** 从 dist/index.html 提取启动即加载的 JS（entry script + modulepreload）。 */
async function collectStartupScripts() {
  const html = await readFile(path.join(distRoot, "index.html"), "utf8");
  const sources = new Set();
  for (const match of html.matchAll(/<script[^>]+type="module"[^>]+src="([^"]+\.js)"/g)) sources.add(match[1]);
  for (const match of html.matchAll(/<link[^>]+rel="modulepreload"[^>]+href="([^"]+\.js)"/g)) sources.add(match[1]);
  return [...sources].map((source) => path.join(distRoot, source.replace(/^\//, "")));
}

const startupFiles = await collectStartupScripts();
if (startupFiles.length === 0) throw new Error(`no startup module script found in ${path.join(distRoot, "index.html")}`);

const allFiles = await collectJavaScriptFiles(assetsRoot);
if (allFiles.length === 0) throw new Error(`no frontend JavaScript chunks found in ${assetsRoot}`);

const startupSet = new Set(startupFiles.map((file) => path.normalize(file)));
const sized = await Promise.all(allFiles.map(async (file) => ({ file, bytes: (await stat(file)).size })));
const startup = sized.filter(({ file }) => startupSet.has(path.normalize(file)));
const lazy = sized.filter(({ file }) => !startupSet.has(path.normalize(file))).sort((a, b) => b.bytes - a.bytes);

const startupTotal = startup.reduce((sum, { bytes }) => sum + bytes, 0);
const relative = (file) => path.relative(process.cwd(), file);
console.log(`Startup JS (entry + modulepreload): ${startupTotal} bytes across ${startup.length} file(s); budget ${entryBudget} bytes`);
for (const { file, bytes } of startup) console.log(`  - ${relative(file)}: ${bytes} bytes`);
if (startupTotal > entryBudget) {
  throw new Error(`startup JS budget exceeded: ${startupTotal} > ${entryBudget} bytes`);
}

if (lazy.length > 0) {
  const largest = lazy[0];
  console.log(`Largest lazy/worker chunk: ${largest.bytes} bytes (${relative(largest.file)}); budget ${lazyChunkBudget} bytes`);
  if (largest.bytes > lazyChunkBudget) {
    throw new Error(`lazy/worker chunk budget exceeded: ${largest.bytes} > ${lazyChunkBudget} bytes (${relative(largest.file)})`);
  }
}

const totalBytes = sized.reduce((sum, { bytes }) => sum + bytes, 0);
console.log(`Total JS in dist/assets: ${totalBytes} bytes across ${sized.length} file(s)`);
