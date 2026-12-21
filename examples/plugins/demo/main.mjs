import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = path.dirname(fileURLToPath(import.meta.url));
const countFile = path.join(dir, 'count.txt');

function readCount() {
  try {
    return Number.parseInt(fs.readFileSync(countFile, 'utf8').trim(), 10) || 0;
  } catch {
    return 0;
  }
}

function writeCount(n) {
  fs.writeFileSync(countFile, String(n), 'utf8');
}

function render() {
  const count = readCount();
  return {
    type: 'col',
    gap: 10,
    children: [
      {
        type: 'row',
        gap: 8,
        align: 'center',
        children: [
          { type: 'text', text: '演示插件已运行', size: 'body', grow: true, truncate: true },
          { type: 'badge', text: count > 0 ? '已交互' : '就绪', tone: count > 0 ? 'ok' : 'muted', dot: true },
        ],
      },
      { type: 'text', text: `当前计数：${count}`, tone: 'muted', size: 'small' },
      { type: 'progress', value: Math.min(count / 10, 1), tone: 'accent' },
      { type: 'row', gap: 8, children: [
        { type: 'button', key: 'inc', label: '+1', action: 'inc', tone: 'accent', icon: 'plus', grow: true },
        { type: 'button', key: 'reset', label: '归零', action: 'reset', tone: 'default', icon: 'refresh', disabled: count === 0 },
      ] },
    ],
  };
}

let raw = '';
process.stdin.setEncoding('utf8');
for await (const chunk of process.stdin) raw += chunk;
const lines = raw.split(/\r?\n/).filter((l) => l.trim());
const request = JSON.parse(lines[lines.length - 1] || '{}');

if (request.method === 'render') {
  console.log(JSON.stringify({ ok: true, ui: render() }));
} else if (request.method === 'action') {
  if (request.action === 'inc') {
    const next = readCount() + 1;
    writeCount(next);
    console.log(JSON.stringify({ ok: true, toast: `计数已更新为 ${next}`, ui: render() }));
  } else if (request.action === 'reset') {
    writeCount(0);
    console.log(JSON.stringify({ ok: true, toast: '计数已归零', ui: render() }));
  } else {
    console.log(JSON.stringify({ ok: false, error: `未知 action：${request.action}` }));
  }
} else {
  console.log(JSON.stringify({ ok: false, error: `不支持的方法：${request.method}` }));
}
