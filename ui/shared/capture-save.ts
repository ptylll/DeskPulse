import { invoke } from './tauri';

/**
 * 保存 PNG：目录为空时弹系统对话框，目录已设置且开启自动保存时直接写入。
 * 返回实际写入的路径；用户取消时返回 null。
 */
export async function saveCapture(png: Uint8Array): Promise<string | null> {
  return invoke<string | null>('save_capture', png);
}