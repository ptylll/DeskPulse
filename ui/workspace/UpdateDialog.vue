<script setup lang="ts">
import { relaunch } from '@tauri-apps/plugin-process';
import type { DownloadEvent } from '@tauri-apps/plugin-updater';
import { computed, ref } from 'vue';
import { version } from '../../package.json';
import { getHubSnapshot, stopHubService } from '../shared/device-hub/client';
import { errorText } from '../shared/tauri';
import { checkForUpdate, checking, checked, dropUpdate, error, native, releaseUpdate, update } from '../shared/updates';

const dialog = ref<HTMLDialogElement>();
const phase = ref<'download' | 'install' | 'restart'>();
const installed = ref(false);
const received = ref(0);
const total = ref<number>();
const progress = computed(() => total.value ? Math.min(100, Math.floor(received.value / total.value * 100)) : undefined);

/**
 * autoInstall 为真时（图标红点、托盘「更新…」）发现更新就直接下载安装，
 * 否则只展示新版本信息，等用户点按钮。
 */
function open(autoInstall = false) {
  if (dialog.value?.open) return;
  dialog.value?.showModal();
  if (!native || installed.value || phase.value) return;
  if (update.value) {
    if (autoInstall) void installUpdate();
    return;
  }
  void checkForUpdate().then(() => {
    if (autoInstall && update.value) void installUpdate();
  });
}

async function ensureSharingClosed() {
  const hub = await getHubSnapshot();
  if (hub.sharing || hub.service === 'upgrade_required') {
    throw new Error('请先在「互传」中关闭局域网互传及后台服务。');
  }
  return hub;
}

function onDownload(event: DownloadEvent) {
  if (event.event === 'Started') total.value = event.data.contentLength;
  if (event.event === 'Progress') received.value += event.data.chunkLength;
}

async function restart() {
  phase.value = 'restart';
  try {
    await relaunch();
  } catch (reason) {
    error.value = `无法自动重启，请退出后重新打开 DeskPulse：${errorText(reason)}`;
    phase.value = undefined;
  }
}

async function installUpdate() {
  if (!update.value || phase.value || checking.value) return;
  const candidate = update.value;
  error.value = '';
  total.value = undefined;
  received.value = 0;
  phase.value = 'download';
  try {
    await ensureSharingClosed();
    await candidate.download(onDownload, { timeout: 300_000 });
    phase.value = 'install';
    const hub = await ensureSharingClosed();
    if (hub.service === 'idle') await stopHubService();
    await candidate.install();
    installed.value = true;
    dropUpdate();
    releaseUpdate(candidate);
    await restart();
  } catch (reason) {
    error.value = `更新未安装：${errorText(reason)}`;
    phase.value = undefined;
    // A new check releases any package bytes retained by a failed installation.
    releaseUpdate(candidate);
    dropUpdate();
  }
}

function cancel(event: Event) {
  if (phase.value) event.preventDefault();
}

defineExpose({ open });
</script>

<template>
  <dialog ref="dialog" class="update-dialog" aria-labelledby="update-title" @cancel="cancel">
    <h2 id="update-title">软件更新</h2>
    <p>当前版本 v{{ version }}</p>
    <div aria-live="polite">
      <p v-if="phase === 'restart'">更新已安装，正在重启…</p>
      <p v-else-if="phase === 'install'">正在安装已验证的更新…</p>
      <template v-else-if="phase === 'download'">
        <p>正在下载并验证更新<span v-if="progress !== undefined"> {{ progress }}%</span>…</p>
        <progress aria-label="下载进度" :value="progress" max="100"></progress>
      </template>
      <p v-else-if="checking">正在检查更新…</p>
      <p v-else-if="installed">更新已安装，重启后生效。</p>
      <p v-else-if="update">发现新版本 <strong>v{{ update.version }}</strong>，安装后将重启 DeskPulse。</p>
      <p v-else-if="checked && !error">已是最新版本。</p>
      <p v-if="error" class="update-error">{{ error }}</p>
    </div>
    <p v-if="update?.body && !phase" class="update-notes">{{ update.body }}</p>
    <menu>
      <button type="button" autofocus :disabled="!!phase" @click="dialog?.close()">关闭</button>
      <button v-if="installed" type="button" class="primary" :disabled="!!phase" @click="restart">重新启动</button>
      <button v-else-if="update" type="button" class="primary" :disabled="checking || !!phase"
        @click="installUpdate">下载并安装</button>
      <button v-else type="button" class="primary" :disabled="checking || !!phase" @click="checkForUpdate">检查更新</button>
    </menu>
  </dialog>
</template>

<style scoped>
.update-dialog progress { width: 100%; accent-color: var(--accent); }
.update-notes { white-space: pre-wrap; overflow: auto; max-height: min(180px, 36vh); padding: 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--input); }
.update-error { color: var(--danger-text); }
</style>
