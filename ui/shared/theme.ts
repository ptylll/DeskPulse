import { applyBrandTheme } from './brand';
import { isWindows } from './platform';
import { invoke } from './tauri';

export type ThemePreference = 'system' | 'light' | 'dark';

export const palettes = [
  { id: 'silver-violet', label: '雾银紫' },
  { id: 'copper', label: '玄岩铜' },
  { id: 'indigo', label: '靛夜蓝' },
  { id: 'pine', label: '深松绿' },
  { id: 'neon', label: '深夜霓虹' },
  { id: 'glass', label: '玻璃偏振' },
  { id: 'mint', label: '终端仪表' },
  { id: 'aurora', label: '极光岩板' },
] as const;
export type Palette = typeof palettes[number]['id'];

const themeKey = 'disklens.theme';
const paletteKey = 'disklens.palette';
const systemTheme = window.matchMedia('(prefers-color-scheme: dark)');

export function readTheme(): ThemePreference {
  const value = localStorage.getItem(themeKey);
  return value === 'light' || value === 'dark' ? value : 'system';
}

export function readPalette(): Palette {
  const value = localStorage.getItem(paletteKey);
  return palettes.find(palette => palette.id === value)?.id ?? palettes[0].id;
}

function effectiveTheme(preference: ThemePreference): 'light' | 'dark' {
  return preference === 'system'
    ? (systemTheme.matches ? 'dark' : 'light')
    : preference;
}

function applyTheme(): void {
  const theme = effectiveTheme(readTheme());
  document.documentElement.dataset.theme = theme;
  document.documentElement.dataset.palette = readPalette();
  applyBrandTheme(theme);
  syncWindowCaption(theme);
}

/** 读取当前主题下的变量值，作为系统标题栏的颜色。 */
function themeColor(name: string, fallback: string): string {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return /^#[0-9a-f]{6}$/i.test(value) ? value : fallback;
}

/** 系统绘制的标题栏跟随主题：每次换主题或换配色都会重新上报。 */
function syncWindowCaption(theme: 'light' | 'dark'): void {
  if (!isWindows || !window.__TAURI__) return;
  void invoke('set_window_caption', {
    caption: themeColor('--page', theme === 'dark' ? '#18161c' : '#f5f2ee'),
    text: themeColor('--text', theme === 'dark' ? '#f6effb' : '#201c22'),
    dark: theme === 'dark',
  }).catch(() => {});
}

export function initializeTheme(syncNative = false): void {
  applyTheme();
  systemTheme.addEventListener('change', () => {
    applyTheme();
    if (syncNative && readTheme() === 'system') syncNativeTheme('system');
  });
  window.addEventListener('storage', event => {
    if (event.key === themeKey || event.key === paletteKey || event.key === null) applyTheme();
  });
  window.addEventListener('focus', applyTheme);
}

export function syncNativeTheme(preference: ThemePreference): void {
  if (!window.__TAURI__) return;
  const dark = effectiveTheme(preference) === 'dark';
  void invoke('set_app_theme', { preference, dark })
    // 原生主题切换会重排窗口外观，随后再对齐一次标题栏配色。
    .then(() => syncWindowCaption(dark ? 'dark' : 'light'))
    .catch(console.warn);
}

export function changeTheme(preference: ThemePreference): void {
  localStorage.setItem(themeKey, preference);
  applyTheme();
  syncNativeTheme(preference);
}

export function changePalette(palette: Palette): void {
  localStorage.setItem(paletteKey, palette);
  applyTheme();
  // 配色变化不影响原生外观，但要重新把新的变量值送到系统标题栏。
  syncWindowCaption(effectiveTheme(readTheme()));
}
