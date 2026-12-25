#!/usr/bin/env node
// AppDock 工作区插件统一校验脚本：
// - 校验所有插件的 plugin.json（id / apiVersion / widgets 与 pages 互斥 / 图标白名单 / mcpTools / themes / locales）
// - 校验 _shared/kit.mjs 与各插件 lib/kit.mjs 同步一致
// - 检查硬编码密钥风险特征
// - 检查 JS 入口脚本语法（node --check）

import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.dirname(fileURLToPath(import.meta.url));
const ALLOWED_ICONS = new Set([
  'terminal', 'folder', 'refresh', 'play', 'stop', 'download', 'note', 'music',
  'grid', 'sparkle', 'info', 'shield', 'close', 'plus', 'arrow-right', 'arrow-left',
  'console', 'updates', 'activity', 'clock', 'system', 'code', 'branch', 'design',
  'media', 'gamepad', 'monitor', 'sun', 'moon', 'gear', 'bell', 'search', 'filter',
  'chevron-down', 'check', 'trash', 'volume', 'volume-off', 'pin', 'prev', 'next', 'pause',
]);
const PALETTE_COLORS = [
  'bg', 'topbar', 'sidebar', 'drawerBg', 'drawerBgDeep', 'modalBg', 'modalBgDeep', 'toastBg',
  'text', 'text2', 'muted', 'ink', 'accent', 'accent2', 'warn', 'warnSoft', 'ok', 'okSoft',
  'danger', 'dangerSoft', 'overlayRgb', 'scrim',
];
const PALETTE_GAINS = ['overlayGain', 'scrimGain'];
const PALETTE_ALL = new Set([...PALETTE_COLORS, ...PALETTE_GAINS]);
const SECRET_PATTERNS = [
  { name: 'GitHub PAT', re: /\bghp_[A-Za-z0-9]{20,}\b/ },
  { name: 'OpenAI Key', re: /\bsk-[A-Za-z0-9_-]{24,}\b/ },
  { name: 'AWS Key', re: /\bAKIA[0-9A-Z]{16}\b/ },
  { name: 'Private Key', re: /-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----/ },
];

const errors = [];
const fail = (msg) => errors.push(msg);

function validId(id) {
  return typeof id === 'string' && id.length > 0 && id.length <= 64
    && /^[A-Za-z0-9._-]+$/.test(id) && !id.startsWith('.') && !id.startsWith('core.');
}

function validLocaleTag(tag) {
  return typeof tag === 'string' && tag.trim().length > 0 && tag.trim().length <= 35
    && /^[A-Za-z]{2,3}([-_][A-Za-z0-9]{1,8})*$/.test(tag.trim());
}

function placeholders(text) {
  return [...String(text).matchAll(/\{[^{}]*\}/g)].map((m) => m[0]).sort();
}

function checkPalette(pal, where) {
  if (!pal || typeof pal !== 'object' || Array.isArray(pal)) {
    fail(`${where}: 必须是对象`);
    return;
  }
  for (const k of Object.keys(pal)) {
    if (!PALETTE_ALL.has(k)) fail(`${where}: 未知字段 ${k}`);
  }
  for (const k of PALETTE_COLORS) {
    if (typeof pal[k] !== 'string' || !/^#[0-9a-fA-F]{6}$/.test(pal[k])) {
      fail(`${where}.${k}: 必须是 #RRGGBB`);
    }
  }
  for (const k of PALETTE_GAINS) {
    if (typeof pal[k] !== 'number' || !Number.isFinite(pal[k]) || pal[k] < 0 || pal[k] > 2) {
      fail(`${where}.${k}: 必须是 0..=2 的数字`);
    }
  }
}

const dirs = fs.readdirSync(root, { withFileTypes: true })
  .filter((d) => d.isDirectory() && !d.name.startsWith('.') && d.name !== '_shared')
  .map((d) => d.name)
  .sort();

const seenIds = new Set();
const sharedKit = fs.readFileSync(path.join(root, '_shared', 'kit.mjs'), 'utf8');

for (const name of dirs) {
  const dir = path.join(root, name);
  const manifestPath = path.join(dir, 'plugin.json');
  if (!fs.existsSync(manifestPath)) {
    fail(`${name}: 缺少 plugin.json`);
    continue;
  }
  let manifest;
  try {
    manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  } catch (err) {
    fail(`${name}/plugin.json: JSON 非法：${err.message}`);
    continue;
  }
  if (!validId(manifest.id)) fail(`${name}: 非法 id ${JSON.stringify(manifest.id)}`);
  else if (seenIds.has(manifest.id)) fail(`${name}: 重复 id ${manifest.id}`);
  else seenIds.add(manifest.id);

  if (typeof manifest.name !== 'string' || !manifest.name.trim()) fail(`${name}: 缺少 name`);
  if (manifest.apiVersion !== 1) fail(`${name}: apiVersion 必须为 1`);

  const hasWidgets = Array.isArray(manifest.widgets) && manifest.widgets.length > 0;
  const hasPages = Array.isArray(manifest.pages) && manifest.pages.length > 0;
  const hasThemes = Array.isArray(manifest.themes) && manifest.themes.length > 0;
  const hasLocales = Array.isArray(manifest.locales) && manifest.locales.length > 0;
  const hasMcp = Array.isArray(manifest.mcpTools) && manifest.mcpTools.length > 0;
  if (hasWidgets && hasPages) fail(`${name}: widgets 与 pages 不能同时声明`);
  if (!hasWidgets && !hasPages && !hasThemes && !hasLocales && !hasMcp) {
    fail(`${name}: 至少需要声明 widgets / pages / themes / locales / mcpTools 之一`);
  }
  const needsEntry = hasWidgets || hasPages || hasMcp;
  if (needsEntry && (!Array.isArray(manifest.entry) || manifest.entry.length === 0)) {
    fail(`${name}: 必须声明非空 entry`);
  }

  for (const section of ['widgets', 'pages']) {
    const seen = new Set();
    for (const item of manifest[section] || []) {
      if (!item.id || seen.has(item.id)) fail(`${name}: ${section} id 无效或重复：${item.id}`);
      seen.add(item.id);
      if (item.icon && !ALLOWED_ICONS.has(item.icon)) {
        fail(`${name}: ${section}.${item.id} 未知图标 ${item.icon}`);
      }
    }
  }

  if (hasThemes) {
    if (manifest.themes.length > 16) fail(`${name}: themes 最多 16 套`);
    const seenT = new Set();
    for (const t of manifest.themes) {
      if (!validId(t.id) || seenT.has(t.id)) fail(`${name}: 主题 id 无效或重复：${t.id}`);
      seenT.add(t.id);
      checkPalette(t.dark, `${name}.themes.${t.id}.dark`);
      checkPalette(t.light, `${name}.themes.${t.id}.light`);
    }
  }

  if (hasLocales) {
    const localeDir = path.join(dir, 'locales');
    for (const tag of manifest.locales) {
      if (!validLocaleTag(tag)) {
        fail(`${name}: 非法语言标签 ${tag}`);
        continue;
      }
      const fp = path.join(localeDir, `${tag}.json`);
      if (!fs.existsSync(fp)) {
        fail(`${name}: 缺少语言包文件 locales/${tag}.json`);
        continue;
      }
      const pack = JSON.parse(fs.readFileSync(fp, 'utf8'));
      if (pack._template === true) fail(`${name}: 语言包 ${tag} 仍是模板`);
      if (!pack.messages || typeof pack.messages !== 'object' || Object.keys(pack.messages).length === 0) {
        fail(`${name}: 语言包 ${tag} messages 为空`);
      } else {
        for (const [k, v] of Object.entries(pack.messages)) {
          if (typeof v !== 'string' || !v.trim()) fail(`${name}: 语言包 ${tag} 词条为空：${k}`);
          else if (/[{}]/.test(k) && JSON.stringify(placeholders(k)) !== JSON.stringify(placeholders(v))) {
            fail(`${name}: 语言包 ${tag} 占位符不一致：${k}`);
          }
        }
      }
    }
  }

  if (hasMcp) {
    const seenM = new Set();
    for (const tool of manifest.mcpTools) {
      if (!/^[a-z0-9_]{1,48}$/.test(String(tool.name || '')) || seenM.has(tool.name)) {
        fail(`${name}: mcpTools 工具名无效或重复：${tool.name}`);
      }
      seenM.add(tool.name);
      if (tool.readOnly && tool.destructive) {
        fail(`${name}: mcpTools.${tool.name} 不能同时 readOnly 与 destructive`);
      }
    }
  }

  // 校验 kit.mjs 同步 & 入口语法 & 硬编码密钥
  if (needsEntry) {
    const kitPath = path.join(dir, 'lib', 'kit.mjs');
    if (!fs.existsSync(kitPath)) {
      fail(`${name}: 缺少 lib/kit.mjs（运行 node plugins/_shared/sync.mjs）`);
    } else if (fs.readFileSync(kitPath, 'utf8') !== sharedKit) {
      fail(`${name}: lib/kit.mjs 与 _shared/kit.mjs 不一致`);
    }
    const entryScript = manifest.entry[1];
    if (entryScript && entryScript.endsWith('.mjs')) {
      const scriptPath = path.join(dir, entryScript);
      if (!fs.existsSync(scriptPath)) {
        fail(`${name}: 入口脚本不存在：${entryScript}`);
      } else {
        try {
          execFileSync(process.execPath, ['--check', scriptPath], { stdio: 'pipe' });
        } catch (err) {
          fail(`${name}: ${entryScript} 语法错误：${err.stderr?.toString() || err.message}`);
        }
      }
    }
  }

  const scanDir = (cur) => {
    for (const ent of fs.readdirSync(cur, { withFileTypes: true })) {
      if (ent.name === 'node_modules' || ent.name.startsWith('.')) continue;
      const full = path.join(cur, ent.name);
      if (ent.isDirectory()) scanDir(full);
      else if (/\.(mjs|js|json|md)$/.test(ent.name)) {
        const text = fs.readFileSync(full, 'utf8');
        for (const pat of SECRET_PATTERNS) {
          if (pat.re.test(text)) fail(`${name}/${path.relative(dir, full)}: 疑似硬编码密钥（${pat.name}）`);
        }
      }
    }
  };
  scanDir(dir);
}

// 版本兼容清单与真实插件目录必须一致：表中声明的每个插件（模板 _template 用清单 id example.template）都要存在。
const compatPath = path.join(root, 'COMPATIBILITY.md');
if (fs.existsSync(compatPath)) {
  const compatText = fs.readFileSync(compatPath, 'utf8');
  const compatIds = [];
  for (const line of compatText.split('\n')) {
    const m = /^\|\s*`([^`]+)`/.exec(line);
    if (m) compatIds.push(m[1]);
  }
  const byManifestId = new Set(seenIds);
  // 模板目录的清单 id 允许以 example. 开头（_template 自身也是示例，不参与发布）
  for (const id of compatIds) {
    if (!byManifestId.has(id)) {
      fail(`COMPATIBILITY.md 声明了不存在的插件：${id}`);
    }
  }
  for (const id of byManifestId) {
    if (!compatIds.includes(id)) {
      fail(`插件 ${id} 已存在但 COMPATIBILITY.md 未登记`);
    }
  }
}

if (errors.length > 0) {
  console.error(`校验失败（${errors.length} 项）：`);
  for (const e of errors) console.error(` - ${e}`);
  process.exit(1);
}
console.log(`校验通过：${dirs.length} 个插件目录均符合协议、同步与安全要求。`);
