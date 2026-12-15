type InvokeArguments = Record<string, unknown> | Uint8Array;

export type UnlistenFn = () => void;

interface EventPayload<T> {
  event: string;
  id: number;
  payload: T;
}

declare global {
  interface Window {
    __TAURI__: {
      core: {
        invoke<T = unknown>(command: string, args?: InvokeArguments): Promise<T>;
      };
      event: {
        listen<T = unknown>(
          event: string,
          handler: (event: EventPayload<T>) => void,
        ): Promise<UnlistenFn>;
      };
    };
  }
}

/** 预览环境（浏览器里跑 `vite dev`）没有注入 __TAURI__，这里统一返回失败的 Promise，让调用方的 catch 生效。 */
const noBackend = () => new Error('当前环境没有 Tauri 后端');

export function invoke<T = unknown>(command: string, args?: InvokeArguments): Promise<T> {
  if (!window.__TAURI__) return Promise.reject(noBackend());
  return window.__TAURI__.core.invoke<T>(command, args);
}

/** 订阅后端事件；返回的函数用于取消订阅。 */
export function listen<T = unknown>(
  event: string,
  handler: (payload: T) => void,
): Promise<UnlistenFn> {
  if (!window.__TAURI__) return Promise.reject(noBackend());
  return window.__TAURI__.event.listen<T>(event, (received) => handler(received.payload));
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export interface Region {
  x: number;
  y: number;
  width: number;
  height: number;
}
