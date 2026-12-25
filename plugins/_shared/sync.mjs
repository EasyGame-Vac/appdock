#!/usr/bin/env node
// 把 plugins/_shared/kit.mjs 同步到每个包含入口脚本（entry）的插件目录 lib/kit.mjs。
// 使用 --check 模式只校验不写入，方便 CI / 验证脚本检查是否过期。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const sharedDir = path.dirname(fileURLToPath(import.meta.url));
const pluginsRoot = path.dirname(sharedDir);
const sourcePath = path.join(sharedDir, 'kit.mjs');
const sourceContent = fs.readFileSync(sourcePath, 'utf8');
const checkOnly = process.argv.includes('--check');

const dirs = fs.readdirSync(pluginsRoot, { withFileTypes: true })
  .filter((d) => d.isDirectory() && !d.name.startsWith('.') && d.name !== '_shared')
  .map((d) => path.join(pluginsRoot, d.name))
  .sort();

let synced = 0;
const stale = [];

for (const dir of dirs) {
  const manifestPath = path.join(dir, 'plugin.json');
  if (!fs.existsSync(manifestPath)) continue;
  let manifest;
  try {
    manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  } catch {
    continue;
  }
  if (!Array.isArray(manifest.entry) || manifest.entry.length === 0) continue;
  const targetDir = path.join(dir, 'lib');
  const targetPath = path.join(targetDir, 'kit.mjs');
  const current = fs.existsSync(targetPath) ? fs.readFileSync(targetPath, 'utf8') : null;
  if (current === sourceContent) continue;
  if (checkOnly) {
    stale.push(path.basename(dir));
  } else {
    fs.mkdirSync(targetDir, { recursive: true });
    fs.writeFileSync(targetPath, sourceContent, 'utf8');
    synced += 1;
  }
}

if (checkOnly) {
  if (stale.length > 0) {
    console.error(`lib/kit.mjs 与 _shared/kit.mjs 不一致：${stale.join(', ')}`);
    process.exit(1);
  }
  console.log('所有插件 lib/kit.mjs 均已同步。');
} else {
  console.log(`已同步 ${synced} 个插件的 lib/kit.mjs。`);
}
