<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue';
import {
  defaultShortcut, delayRange, isModifierKey, isSupportedCode, keyLabel, modifierHint, readCaptureSettings,
  saveDelay, saveShortcut, shortcutLabel, type CaptureSettings, type ShortcutSetting,
} from '../shared/capture-settings';
import { errorText } from '../shared/tauri';

const dialog = ref<HTMLDialogElement>();
const settings = ref<CaptureSettings>({ shortcut: { ...defaultShortcut }, delay: { enabled: false, seconds: 3 } });
const delaySeconds = ref(3);
const recording = ref(false);
const busy = ref(false);
const message = ref('');

function sync(next: CaptureSettings): void {
  settings.value = next;
  delaySeconds.value = next.delay.seconds;
}

async function open(): Promise<void> {
  message.value = '';
  recording.value = false;
  sync(await readCaptureSettings());
  dialog.value?.showModal();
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
        <h3 id="entry-label">截图入口</h3>
        <ul class="entry-list" aria-labelledby="entry-label">
          <li><span>全局快捷键</span><small>{{ settings.shortcut.enabled ? shortcutLabel(settings.shortcut) + ' 直接进入区域选区' : '已关闭，可用下面这些入口' }}</small></li>
          <li><span>主窗口「截图」</span><small>右上角按钮，框选当前画面</small></li>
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
.setting-section h3 { margin: 0 0 7px; color: var(--muted); font-size: 12px; }
.setting-note, .setting-hint { margin: 6px 0 0; color: var(--muted); font-size: 11px; }
.shortcut-row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.shortcut-row kbd {
  min-width: 92px; padding: 7px 10px; border: 1px solid var(--line); border-radius: 8px;
  background: var(--input); font: 600 14px ui-monospace, SFMono-Regular, Menlo, monospace; text-align: center;
}
.shortcut-row kbd[data-recording="true"] { color: var(--accent); border-color: var(--accent-line); }
.shortcut-actions { display: flex; gap: 6px; flex-wrap: wrap; }
.shortcut-actions button[aria-pressed="true"] { color: var(--accent); border-color: var(--accent-line); background: var(--selected); }
.delay-row { display: flex; align-items: center; gap: 14px; flex-wrap: wrap; }
.delay-row label { display: inline-flex; align-items: center; gap: 6px; color: var(--muted); font-size: 12px; }
#delay-seconds {
  width: 64px; background: var(--input); color: inherit; border: 1px solid var(--line);
  border-radius: 6px; padding: 5px;
}
.entry-list { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
.entry-list li { display: flex; justify-content: space-between; gap: 12px; font-size: 12px; }
.entry-list small { color: var(--muted); text-align: right; }
.setting-status { min-height: 18px; margin: 12px 0 0; font-size: 12px; color: var(--muted); }
</style>