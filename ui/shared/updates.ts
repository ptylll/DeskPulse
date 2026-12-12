import { isTauri } from '@tauri-apps/api/core';
import { check, type Update } from '@tauri-apps/plugin-updater';
import { computed, ref, shallowRef } from 'vue';
import { errorText, invoke } from './tauri';

export const native = isTauri();
export const update = shallowRef<Update | null>(null);
export const checking = ref(false);
export const checked = ref(false);
export const error = ref('');
export const hasUpdate = computed(() => Boolean(update.value));
export const updateVersion = computed(() => update.value?.version ?? '');

let notified = false;
let watching = false;

/** 释放升级包句柄；Release 之前的字节不会再被安装。 */
export function releaseUpdate(value: Update | null = update.value): void {
  void value?.close().catch(() => {});
}

/** 托盘菜单与提示跟随更新状态，失败不影响红点。 */
async function notifyTray(available: boolean): Promise<void> {
  if (!native || available === notified) return;
  notified = available;
  try {
    await invoke('set_update_available', { available });
  } catch {
    /* 托盘不可用时忽略。 */
  }
}

export async function checkForUpdate(): Promise<void> {
  if (!native || checking.value) return;
  checking.value = true;
  checked.value = false;
  error.value = '';
  try {
    const result = await check({ timeout: 12_000 });
    releaseUpdate();
    update.value = result;
    checked.value = true;
    void notifyTray(Boolean(result));
  } catch (reason) {
    error.value = `无法检查更新：${errorText(reason)}`;
  } finally {
    checking.value = false;
  }
}

/** 安装开始或放弃后收起红点，并让托盘菜单回到「更新…」。 */
export function dropUpdate(): void {
  update.value = null;
  void notifyTray(false);
}

/** 主窗口启动后检查一次；重复调用无副作用。 */
export function startUpdateWatch(): void {
  if (!native || watching) return;
  watching = true;
  window.setTimeout(() => {
    if (!checked.value && !error.value && !update.value) void checkForUpdate();
  }, 1800);
}