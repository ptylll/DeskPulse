export const isWindows = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent);
export const isMac = typeof navigator !== 'undefined' && /Macintosh|Mac OS X/i.test(navigator.userAgent);

/** 删除后去的地方：macOS 是废纸篓，Windows 是回收站。文案统一引用，避免两边写死。 */
export const trashName = isWindows ? '回收站' : '废纸篓';
/** 定位文件所在的文件管理器名称。 */
export const fileManagerName = isWindows ? '文件资源管理器' : 'Finder';
