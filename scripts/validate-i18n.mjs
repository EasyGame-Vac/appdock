#!/usr/bin/env node
// AppDock 内置语言表与语言包格式校验（不访问网络，供本地和 CI 使用）。
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const localesDir = path.join(root, 'crates', 'appdock-i18n', 'locales');
const errors = [];
const fail = (message) => errors.push(message);

function validLocaleTag(tag) {
  return typeof tag === 'string'
    && tag.trim().length > 0
    && tag.trim().length <= 35
    && /^[A-Za-z]{2,3}([-_][A-Za-z0-9]{1,8})*$/.test(tag.trim());
}

function placeholders(text) {
  return [...String(text).matchAll(/\{[^{}]*\}/g)].map((match) => match[0]).sort();
}

function isSemanticKey(key) {
  return /^[a-z][a-z0-9_.-]*$/.test(key);
}

function readJson(file) {
  const rel = path.relative(root, file).replace(/\\/g, '/');
  try {
    const raw = fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '');
    return JSON.parse(raw);
  } catch (error) {
    fail(`${rel}: 无法解析 JSON：${error.message}`);
    return null;
  }
}

if (!fs.existsSync(localesDir)) {
  fail('缺少目录 crates/appdock-i18n/locales');
} else {
  const files = fs
    .readdirSync(localesDir)
    .filter((name) => name.endsWith('.json'))
    .sort();
  if (files.length === 0) fail('crates/appdock-i18n/locales 下没有语言表文件');

  const catalogs = new Map();
  for (const file of files) {
    const rel = `crates/appdock-i18n/locales/${file}`;
    const data = readJson(path.join(localesDir, file));
    if (!data) continue;
    if (data._template === true) {
      fail(`${rel}: 内置语言表不能是未启用的模板文件`);
      continue;
    }
    const expectedLocale = file.slice(0, -'.json'.length);
    if (!validLocaleTag(data.locale)) {
      fail(`${rel}: locale 字段不是有效语言标签：${JSON.stringify(data.locale)}`);
    }
    if (data.locale !== expectedLocale) {
      fail(`${rel}: 文件名 ${expectedLocale} 与 locale 字段 ${data.locale} 不一致`);
    }
    if (typeof data.name !== 'string' || !data.name.trim()) {
      fail(`${rel}: 缺少 name`);
    }
    if (!data.messages || typeof data.messages !== 'object' || Array.isArray(data.messages)) {
      fail(`${rel}: messages 必须是对象`);
      continue;
    }
    const entries = Object.entries(data.messages);
    if (entries.length === 0) fail(`${rel}: messages 不能为空`);
    for (const [key, value] of entries) {
      if (typeof value !== 'string' || !value.trim()) {
        fail(`${rel}: ${JSON.stringify(key)} 的译文必须是非空字符串`);
        continue;
      }
      // 源文 key 自带占位符时，译文必须保留完全一致的占位符。
      const keyPlaceholders = placeholders(key);
      if (keyPlaceholders.length > 0) {
        const valuePlaceholders = placeholders(value);
        if (JSON.stringify(keyPlaceholders) !== JSON.stringify(valuePlaceholders)) {
          fail(
            `${rel}: ${JSON.stringify(key)} 的占位符 ${JSON.stringify(keyPlaceholders)} 与译文 ${JSON.stringify(valuePlaceholders)} 不一致`,
          );
        }
      }
    }
    catalogs.set(expectedLocale, { rel, data });
  }

  // 语义 key（如 settings.language）在每种内置语言中都必须存在，且占位符一致。
  const base = catalogs.get('en-US');
  if (!base) {
    fail('缺少内置语言表 en-US.json');
  } else {
    const baseSemantic = Object.keys(base.data.messages).filter(isSemanticKey);
    for (const [locale, { rel, data }] of catalogs) {
      if (locale === 'en-US') continue;
      const semanticKeys = Object.keys(data.messages).filter(isSemanticKey);
      for (const key of baseSemantic) {
        if (!semanticKeys.includes(key)) {
          fail(`${rel}: 缺少语义 key ${JSON.stringify(key)}`);
          continue;
        }
        const expected = placeholders(base.data.messages[key]);
        const actual = placeholders(data.messages[key]);
        if (JSON.stringify(expected) !== JSON.stringify(actual)) {
          fail(
            `${rel}: 语义 key ${JSON.stringify(key)} 的占位符 ${JSON.stringify(actual)} 与 en-US ${JSON.stringify(expected)} 不一致`,
          );
        }
      }
      for (const key of semanticKeys) {
        if (!baseSemantic.includes(key)) {
          fail(`${rel}: 语义 key ${JSON.stringify(key)} 在 en-US.json 中缺失`);
        }
      }
    }
  }
}

if (errors.length > 0) {
  console.error(`语言表校验失败（${errors.length} 项）：`);
  for (const error of errors) console.error(` - ${error}`);
  process.exit(1);
}

console.log('语言表校验通过：zh-CN / en-US 格式、占位符与语义 key 一致。');
