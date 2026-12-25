// AppDock 标准插件模板：复制本目录后修改 PLUGIN_ID 与 plugin.json 即可开始开发。
import path from 'node:path';
import {
  fail,
  instanceDataDir,
  loadSettings,
  okResult,
  okUi,
  readJsonFile,
  runPlugin,
  saveSettings,
  writeJsonAtomic,
} from './lib/kit.mjs';

const PLUGIN_ID = 'example.template';

function stateFile(instanceId) {
  return path.join(instanceDataDir(PLUGIN_ID, instanceId), 'state.json');
}

function loadState(instanceId) {
  return readJsonFile(stateFile(instanceId), { count: 0, note: '' });
}

function saveState(instanceId, data) {
  writeJsonAtomic(stateFile(instanceId), data);
}

function buildUi(data, settings) {
  return {
    type: 'col',
    gap: 8,
    children: [
      {
        type: 'row',
        gap: 8,
        align: 'center',
        children: [
          { type: 'text', text: settings.title || '插件模板', size: 'small', grow: true, maxLines: 1, truncate: true },
          { type: 'badge', text: `计数 ${data.count}`, tone: data.count > 0 ? 'ok' : 'muted', dot: true },
        ],
      },
      { type: 'text', text: data.note ? `备注：${data.note}` : '输入备注后按回车或点击保存', size: 'micro', tone: 'muted' },
      {
        type: 'row',
        gap: 8,
        align: 'center',
        children: [
          { type: 'input', key: 'note', value: data.note || '', placeholder: '写点什么…', grow: true, submitAction: 'save-note' },
          { type: 'button', key: 'save', label: '保存', action: 'save-note', tone: 'accent' },
        ],
      },
      {
        type: 'row',
        gap: 8,
        children: [
          { type: 'button', key: 'inc', label: '+1', icon: 'plus', action: 'inc', grow: true },
          { type: 'button', key: 'reset', label: '重置', icon: 'refresh', action: 'reset', disabled: data.count === 0 },
          { type: 'button', key: 'job', label: '演示任务', icon: 'play', action: 'start-task' },
        ],
      },
    ],
  };
}

runPlugin({
  pluginId: PLUGIN_ID,
  async render(req) {
    const settings = loadSettings(PLUGIN_ID, { title: '插件模板' });
    const data = loadState(req.instanceId);
    return okUi(buildUi(data, settings));
  },
  async action(req) {
    const settings = loadSettings(PLUGIN_ID, { title: '插件模板' });
    const data = loadState(req.instanceId);
    if (req.action === 'inc') {
      data.count += 1;
      saveState(req.instanceId, data);
      return okUi(buildUi(data, settings), { toast: `计数已更新为 ${data.count}` });
    }
    if (req.action === 'reset') {
      data.count = 0;
      saveState(req.instanceId, data);
      return okUi(buildUi(data, settings), { toast: '已重置' });
    }
    if (req.action === 'save-note') {
      data.note = String(req.state?.note ?? '').trim().slice(0, 200);
      saveState(req.instanceId, data);
      saveSettings(PLUGIN_ID, settings);
      return okUi(buildUi(data, settings), { toast: '已保存备注', state: { note: data.note } });
    }
    if (req.action === 'start-task') {
      return okUi(buildUi(data, settings), {
        task: { title: '模板任务', subtitle: '演示流式进度', action: 'demo-task', cancelable: true },
      });
    }
    return fail(`未知操作：${String(req.action)}`, 'unknown_action');
  },
  async task(req, { emit }) {
    if (req.action !== 'demo-task') {
      emit({ event: 'error', error: `未知任务：${String(req.action)}`, code: 'unknown_task', retryable: false });
      process.exitCode = 1;
      return;
    }
    emit({ event: 'progress', progress: 0.5, message: '执行中…' });
    emit({ event: 'log', text: '模板任务日志示例' });
    emit({ event: 'done', message: '模板任务完成', toast: '任务已完成' });
  },
  async mcp(req) {
    if (req.tool === 'echo') {
      return okResult({ message: String(req.args?.message ?? ''), pluginId: PLUGIN_ID });
    }
    return fail(`未知 MCP 工具：${String(req.tool)}`, 'unknown_tool');
  },
});
