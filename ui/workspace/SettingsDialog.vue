<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue';
import {
  defaultShortcut, delayRange, isModifierKey, isSupportedCode, keyLabel, modifierHint, readCaptureSettings,
  saveDelay, saveOutput, saveShortcut, saveTrends, shortcutLabel, trendRange, trendWindows,
  type CaptureSettings, type OutputSetting, type ShortcutSetting, type TrendsSetting,
} from '../shared/capture-settings';
import { errorText, invoke } from '../shared/tauri';
import { isMac } from '../shared/platform';

/** 主窗口自己的设置入口在不同平台不同：macOS 是右上角下拉，Windows 是直通按钮。 */
const windowEntryHint = isMac ? '右上角「设置 → 截图设置…」或 ⌘,' : '右上角「设置」按钮或 Ctrl+,';

const dialog = ref<HTMLDialogElement>();
const settings = ref<CaptureSettings>({
  shortcut: { ...defaultShortcut },
  delay: { enabled: false, seconds: 3 },
  output: { directory: '', template: 'DeskPulse-{date}-{time}', auto_copy: false, auto_save: false },
  trends: { alert: true, notify: false, threshold_gb: 5, window_days: 7 },
});
const threshold = ref(settings.value.trends.threshold_gb);
const template = ref(settings.value.output.template);
const autostart = ref(false);
const autostartBusy = ref(false);
const delaySeconds = ref(3);
const recording = ref(false);
const busy = ref(false);
const message = ref('');

function sync(next: CaptureSettings): void {
  settings.value = next;
  threshold.value = next.trends.threshold_gb;
  delaySeconds.value = next.delay.seconds;
  template.value = next.output.template;
}

async function open(): Promise<void> {
  message.value = '';
  recording.value = false;
  if (dialog.value?.open) return;
  sync(await readCaptureSettings());
  dialog.value?.showModal();
  void refreshAutostart();
}

/** 自启状态以系统为准，每次打开面板现场查询。 */
async function refreshAutostart(): Promise<void> {
  try {
    autostart.value = await invoke<boolean>('autostart_enabled');
  } catch (reason) {
    autostart.value = false;
    announce('无法读取开机自启状态：' + errorText(reason));
  }
}

function announce(text: string): void {
  message.value = text;
}

function stopRecording(note = ''): void {
  recording.value = false;
  window.removeEventListener('keydown', captureKey, true);
  if (note) announce(note);
}

async function applyShortcut(next: ShortcutSetting): Promise<boolean> {
  busy.value = true;
  try {
    sync(await saveShortcut(next));
    announce('快捷键已更新为 ' + shortcutLabel(settings.value.shortcut));
    return true;
  } catch (reason) {
    announce(errorText(reason));
    return false;
  } finally {
    busy.value = false;
  }
}

function captureKey(event: KeyboardEvent): void {
  if (!recording.value) return;
  event.preventDefault();
  event.stopPropagation();
  if (event.repeat) return;
  if (event.code === 'Escape') {
    stopRecording('已取消更改');
    return;
  }
  if (!event.code) {
    announce('无法识别这个按键，请再按一次');
    return;
  }
  if (isModifierKey(event.code)) {
    announce('请再按一个字母、数字或功能键');
    return;
  }
  if (!isSupportedCode(event.code)) {
    announce('暂不支持 ' + keyLabel(event.code) + '，请换一个按键');
    return;
  }
  if (!event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
    announce('快捷键至少需要搭配 ' + modifierHint);
    return;
  }
  const next: ShortcutSetting = {
    enabled: true,
    code: event.code,
    meta: event.metaKey,
    shift: event.shiftKey,
    alt: event.altKey,
    ctrl: event.ctrlKey,
  };
  void applyShortcut(next).then(ok => {
    if (ok) stopRecording();
  });
}

function startRecording(): void {
  if (recording.value) return;
  announce('请按下新的组合键，Esc 取消');
  recording.value = true;
  window.addEventListener('keydown', captureKey, true);
}

async function resetShortcut(): Promise<void> {
  stopRecording();
  await applyShortcut({ ...defaultShortcut });
}

async function toggleShortcut(): Promise<void> {
  stopRecording();
  await applyShortcut({ ...settings.value.shortcut, enabled: !settings.value.shortcut.enabled });
}

async function saveDelaySettings(next: { enabled: boolean; seconds: number }): Promise<void> {
  busy.value = true;
  try {
    sync(await saveDelay(next));
    announce('延时截图已设为 ' + settings.value.delay.seconds + ' 秒');
  } catch (reason) {
    announce(errorText(reason));
  } finally {
    busy.value = false;
  }
}

function toggleDelay(event: Event): void {
  const enabled = (event.target as HTMLInputElement).checked;
  void saveDelaySettings({ enabled, seconds: settings.value.delay.seconds });
}

function applyDelay(): void {
  const raw = Number(delaySeconds.value);
  const seconds = Math.min(delayRange.max, Math.max(delayRange.min, Number.isFinite(raw) ? Math.round(raw) : settings.value.delay.seconds));
  delaySeconds.value = seconds;
  void saveDelaySettings({ enabled: settings.value.delay.enabled, seconds });
}

async function saveOutputSettings(next: OutputSetting, note: string): Promise<void> {
  busy.value = true;
  try {
    sync(await saveOutput(next));
    announce(note);
  } catch (reason) {
    announce(errorText(reason));
  } finally {
    busy.value = false;
  }
}

async function pickDirectory(): Promise<void> {
  try {
    const picked = await invoke<string | null>('pick_save_directory');
    if (!picked) return;
    await saveOutputSettings({ ...settings.value.output, directory: picked }, '保存目录已设为 ' + picked);
  } catch (reason) {
    announce(errorText(reason));
  }
}

function clearDirectory(): void {
  void saveOutputSettings({ ...settings.value.output, directory: '' }, '保存目录已清除，保存时会询问位置');
}

function applyTemplate(): void {
  const value = template.value.trim() || 'DeskPulse-{date}-{time}';
  template.value = value;
  void saveOutputSettings({ ...settings.value.output, template: value }, '文件名模板已更新');
}

function toggleAutoSave(event: Event): void {
  const checked = (event.target as HTMLInputElement).checked;
  void saveOutputSettings({ ...settings.value.output, auto_save: checked },
    checked ? '目录已设置时直接保存' : '保存时会先询问位置');
}

function toggleAutoCopy(event: Event): void {
  const checked = (event.target as HTMLInputElement).checked;
  void saveOutputSettings({ ...settings.value.output, auto_copy: checked },
    checked ? '保存后会自动复制到剪贴板' : '保存后不再自动复制');
}

async function saveTrendSettings(next: TrendsSetting, message: string): Promise<void> {
  busy.value = true;
  try {
    sync(await saveTrends(next));
    announce(message);
  } catch (reason) {
    announce(errorText(reason));
  } finally {
    busy.value = false;
  }
}

function toggleTrendAlert(event: Event): void {
  const checked = (event.target as HTMLInputElement).checked;
  void saveTrendSettings({ ...settings.value.trends, alert: checked },
    checked ? '会在应用趋势页标记超过阈值的应用' : '不再标记异常增长');
}

function toggleTrendNotify(event: Event): void {
  const checked = (event.target as HTMLInputElement).checked;
  void saveTrendSettings({ ...settings.value.trends, notify: checked },
    checked ? '异常增长时会发一次系统通知' : '不再发系统通知');
}

function changeTrendWindow(event: Event): void {
  const days = Number((event.target as HTMLSelectElement).value) === 30 ? 30 : 7;
  void saveTrendSettings({ ...settings.value.trends, window_days: days }, '比较窗口已设为 ' + days + ' 天');
}

function applyThreshold(): void {
  const raw = Number(threshold.value);
  const gb = Math.min(trendRange.max, Math.max(trendRange.min,
    Number.isFinite(raw) ? Math.round(raw) : settings.value.trends.threshold_gb));
  threshold.value = gb;
  void saveTrendSettings({ ...settings.value.trends, threshold_gb: gb }, '阈值已设为 ' + gb + ' GB');
}

async function toggleAutostart(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const wanted = input.checked;
  autostartBusy.value = true;
  try {
    await invoke('set_autostart', { enabled: wanted });
    autostart.value = wanted;
    announce(wanted ? '已开启开机自启' : '已关闭开机自启');
  } catch (reason) {
    input.checked = !wanted;
    announce('设置开机自启失败：' + errorText(reason));
  } finally {
    autostartBusy.value = false;
  }
}

async function openLogs(): Promise<void> {
  try {
    await invoke('open_log_folder');
    announce('已在文件管理器中打开日志目录');
  } catch (reason) {
    announce('打开日志目录失败：' + errorText(reason));
  }
}

async function exportDiagnostics(): Promise<void> {
  try {
    const saved = await invoke<string | null>('export_diagnostics');
    announce(saved ? '诊断信息已保存：' + saved : '已取消导出');
  } catch (reason) {
    announce('导出失败：' + errorText(reason));
  }
}

onBeforeUnmount(() => stopRecording());

defineExpose({ open });
</script>

<template>
  <dialog id="settings-dialog" ref="dialog" class="settings-dialog" aria-labelledby="settings-title">
    <form method="dialog">
      <h2 id="settings-title">设置</h2>
      <section class="setting-section">
        <h3 id="shortcut-label">截图快捷键</h3>
        <div class="shortcut-row">
          <kbd id="shortcut-value" :data-recording="recording">{{ recording ? '请按下新的组合键…' : shortcutLabel(settings.shortcut) }}</kbd>
          <div class="shortcut-actions">
            <button v-if="!recording" type="button" id="shortcut-record" :disabled="busy" @click="startRecording">更改</button>
            <button v-else type="button" id="shortcut-cancel" @click="stopRecording('已取消更改')">取消</button>
            <button type="button" id="shortcut-reset" :disabled="busy" @click="resetShortcut">恢复默认</button>
            <button type="button" id="shortcut-toggle" :aria-pressed="settings.shortcut.enabled" :disabled="busy"
              @click="toggleShortcut">{{ settings.shortcut.enabled ? '已启用' : '已关闭' }}</button>
          </div>
        </div>
        <p class="setting-hint">录制时直接按下新组合，需包含 {{ modifierHint }}；Esc 取消。组合被其他应用占用时会保留原来的快捷键。</p>
      </section>
      <section class="setting-section">
        <h3 id="delay-label">延时截图</h3>
        <div class="delay-row">
          <label><input id="delay-enabled" type="checkbox" :checked="settings.delay.enabled" :disabled="busy" @change="toggleDelay"> 截图工作台默认勾选延时</label>
          <label>等待
            <input id="delay-seconds" v-model.number="delaySeconds" type="number" :min="delayRange.min"
              :max="delayRange.max" step="1" :disabled="busy" @change="applyDelay">
            秒
          </label>
        </div>
        <p class="setting-hint">托盘菜单的「延时截图」会等待同样的秒数，标题显示为「延时截图 · {{ settings.delay.seconds }} 秒」。</p>
      </section>
      <section class="setting-section">
        <h3 id="output-label">保存与输出</h3>
        <div class="path-row">
          <code id="output-directory">{{ settings.output.directory || '每次保存时询问位置' }}</code>
          <button type="button" id="output-pick" :disabled="busy" @click="pickDirectory">选择目录…</button>
          <button v-if="settings.output.directory" type="button" id="output-clear" :disabled="busy" @click="clearDirectory">清除</button>
        </div>
        <label class="field" for="output-template">文件名模板
          <input id="output-template" v-model="template" :disabled="busy" @change="applyTemplate">
        </label>
        <div class="delay-row">
          <label><input id="output-auto-save" type="checkbox" :checked="settings.output.auto_save" :disabled="busy" @change="toggleAutoSave"> 目录已设置时直接保存</label>
          <label><input id="output-auto-copy" type="checkbox" :checked="settings.output.auto_copy" :disabled="busy" @change="toggleAutoCopy"> 保存后复制到剪贴板</label>
        </div>
        <p class="setting-hint">模板支持 {date} 与 {time}，同名文件会自动追加 -2、-3，不会覆盖。</p>
      </section>
      <section class="setting-section">
        <h3 id="trends-label">应用趋势提醒</h3>
        <div class="delay-row">
          <label><input id="trends-alert" type="checkbox" :checked="settings.trends.alert" :disabled="busy"
            @change="toggleTrendAlert"> 标记增长过快的应用</label>
          <label>窗口
            <select id="trends-window" :value="settings.trends.window_days" :disabled="busy" @change="changeTrendWindow">
              <option v-for="days in trendWindows" :key="days" :value="days">{{ days }} 天</option>
            </select>
          </label>
          <label>阈值
            <input id="trends-threshold" v-model.number="threshold" type="number" :min="trendRange.min"
              :max="trendRange.max" step="1" :disabled="busy || !settings.trends.alert" @change="applyThreshold">
            GB
          </label>
        </div>
        <div class="delay-row">
          <label><input id="trends-notify" type="checkbox" :checked="settings.trends.notify"
            :disabled="busy || !settings.trends.alert" @change="toggleTrendNotify"> 同时发系统通知（每天最多一次）</label>
        </div>
        <p class="setting-hint">
          按应用数据目录统计占用，涨过阈值才提醒；减少不提醒，没有可比基准的新应用也不提醒。
          Windows 开发版通知的标题会显示为 PowerShell，安装版正常。
        </p>
      </section>
      <section class="setting-section">
        <h3 id="general-label">通用</h3>
        <div class="delay-row">
          <label><input id="autostart" type="checkbox" :checked="autostart" :disabled="autostartBusy" @change="toggleAutostart"> 开机时自动启动桌面脉搏</label>
        </div>
        <div class="delay-row">
          <button type="button" id="open-logs" @click="openLogs">打开日志文件夹</button>
          <button type="button" id="export-diagnostics" @click="exportDiagnostics">导出诊断…</button>
        </div>
        <p class="setting-hint">诊断文件包含版本、平台、当前设置与最近日志，反馈问题时可直接附上。</p>
      </section>
      <section class="setting-section">
        <h3 id="entry-label">截图入口</h3>
        <ul class="entry-list" aria-labelledby="entry-label">
          <li><span>全局快捷键</span><small>{{ settings.shortcut.enabled ? shortcutLabel(settings.shortcut) + ' 直接进入区域选区' : '已关闭，可用下面这些入口' }}</small></li>
          <li><span>主窗口设置</span><small>{{ windowEntryHint }}</small></li>
          <li><span>菜单栏弹窗「截图」</span><small>状态面板顶部按钮</small></li>
          <li><span>托盘菜单</span><small>截图工作台 · 区域截图 · 延时截图 · 截图设置…</small></li>
          <li><span>截图工作台</span><small>区域、主屏幕、导入图片与延时；窗口截图仅 macOS</small></li>
        </ul>
      </section>
      <p id="settings-status" class="setting-status" role="status">{{ message }}</p>
      <menu><button class="primary">完成</button></menu>
    </form>
  </dialog>
</template>

<style scoped>
.settings-dialog { width: min(520px, 92vw); max-height: calc(100vh - 32px); padding: 20px; }
.settings-dialog h2 { margin-bottom: 14px; }
.setting-section + .setting-section { margin-top: 16px; }
.setting-section h3 { margin: 0 0 7px; color: var(--muted); font-size: var(--text-sm); }
.setting-note, .setting-hint { margin: 6px 0 0; color: var(--muted); font-size: var(--text-xs); }
.shortcut-row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.shortcut-row kbd {
  min-width: 92px; min-height: var(--control-h); display: inline-flex; align-items: center; justify-content: center;
  padding: 0 10px; border: 1px solid var(--line); border-radius: var(--control-radius);
  background: var(--input); font: 600 var(--text-md) ui-monospace, SFMono-Regular, Menlo, monospace; text-align: center;
}
.shortcut-row kbd[data-recording="true"] { color: var(--accent); border-color: var(--accent-line); }
.shortcut-actions { display: flex; gap: 6px; flex-wrap: wrap; }
.shortcut-actions button[aria-pressed="true"] { color: var(--accent); border-color: var(--accent-line); background: var(--selected); }
.delay-row { display: flex; align-items: center; gap: 14px; flex-wrap: wrap; }
.delay-row label { display: inline-flex; align-items: center; gap: 6px; color: var(--muted); font-size: var(--text-sm); }
#delay-seconds {
  width: 64px; min-height: var(--control-h); padding: 0 8px; background: var(--input); color: inherit;
  border: 1px solid var(--line); border-radius: var(--control-radius-sm); font-size: var(--control-font-sm);
}
.path-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.path-row code {
  flex: 1; min-width: 160px; min-height: var(--control-h); display: flex; align-items: center;
  padding: 0 9px; border: 1px solid var(--line); border-radius: var(--control-radius-sm);
  background: var(--input); font-size: var(--text-xs); overflow-wrap: anywhere;
}
.field { display: block; margin-top: 10px; color: var(--muted); font-size: var(--text-sm); }
.field input {
  display: block; width: 100%; margin-top: 5px; min-height: var(--control-h); padding: 0 10px;
  border: 1px solid var(--line); border-radius: var(--control-radius); background: var(--input);
  color: inherit; font: inherit; font-size: var(--control-font);
}
.entry-list { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
.entry-list li { display: flex; justify-content: space-between; gap: 12px; font-size: var(--text-sm); }
.entry-list small { color: var(--muted); text-align: right; }
.setting-status { min-height: 18px; margin: 12px 0 0; font-size: var(--text-sm); color: var(--muted); }
</style>