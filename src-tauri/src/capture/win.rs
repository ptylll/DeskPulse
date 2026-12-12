//! Windows 抓屏、剪贴板与全局热键。只在 `cfg(windows)` 下编译。

use std::{
    ffi::c_void,
    path::Path,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc, Mutex, Once,
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::GlobalFree,
    Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS,
        HGDIOBJ, SRCCOPY,
    },
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        Ole::{CF_DIB, CF_UNICODETEXT},
        Threading::GetCurrentThreadId,
    },
    UI::{
        Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
            MOD_WIN,
        },
        WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, GetSystemMetrics, PostThreadMessageW, TranslateMessage,
            MSG, SM_CXSCREEN, SM_CYSCREEN, WM_APP, WM_HOTKEY,
        },
    },
};

const MAX_PIXELS: u64 = 40_000_000;
const HOTKEY_ID: i32 = 1;
const WAKE_MESSAGE: u32 = WM_APP + 1;

pub struct Screen {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn display_size() -> (u32, u32) {
    unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN).max(0) as u32,
            GetSystemMetrics(SM_CYSCREEN).max(0) as u32,
        )
    }
}

/// 抓取主屏幕。`region` 使用物理像素，坐标已由调用方校验。
pub fn grab(region: Option<(u32, u32, u32, u32)>) -> Result<Screen, String> {
    let (width, height) = display_size();
    if width < 2 || height < 2 {
        return Err("无法读取主屏幕尺寸".into());
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("主屏幕尺寸超出截图上限".into());
    }
    let rgba = capture(width, height)?;
    let (x, y, w, h) = match region {
        None => (0, 0, width, height),
        Some(region) => {
            let (x, y, w, h) = region;
            if w < 2 || h < 2 || x.saturating_add(w) > width || y.saturating_add(h) > height {
                return Err("固定范围超出主屏幕，请重新选择".into());
            }
            (x, y, w, h)
        }
    };
    if (x, y, w, h) == (0, 0, width, height) {
        return Ok(Screen {
            width,
            height,
            rgba,
        });
    }
    let stride = width as usize * 4;
    let mut cropped = Vec::with_capacity(w as usize * h as usize * 4);
    for row in y..y + h {
        let start = row as usize * stride + x as usize * 4;
        cropped.extend_from_slice(&rgba[start..start + w as usize * 4]);
    }
    Ok(Screen {
        width: w,
        height: h,
        rgba: cropped,
    })
}

fn capture(width: u32, height: u32) -> Result<Vec<u8>, String> {
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("无法读取屏幕画面".into());
        }
        let memory = CreateCompatibleDC(screen);
        if memory.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("无法创建截图画面".into());
        }
        let bitmap = CreateCompatibleBitmap(screen, width as i32, height as i32);
        if bitmap.is_null() {
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("无法创建截图画面".into());
        }
        let previous = SelectObject(memory, bitmap as HGDIOBJ);
        let copied = BitBlt(
            memory,
            0,
            0,
            width as i32,
            height as i32,
            screen,
            0,
            0,
            SRCCOPY | CAPTUREBLT,
        ) != 0;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of_val(&info.bmiHeader) as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut buffer = vec![0u8; width as usize * height as usize * 4];
        let lines = if copied {
            GetDIBits(
                memory,
                bitmap,
                0,
                height,
                buffer.as_mut_ptr() as *mut c_void,
                &mut info,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(memory, previous);
        DeleteObject(bitmap as HGDIOBJ);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        if lines != height as i32 {
            return Err("截屏失败，请重试".into());
        }
        for pixel in buffer.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(buffer)
    }
}

pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer
        .write_image_data(rgba)
        .map_err(|error| error.to_string())
}

pub fn copy_image(bytes: &[u8]) -> Result<(), String> {
    let (width, height, rgba) = decode_rgba(bytes)?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("图片尺寸无效".into());
    }
    let dib = dib_from_rgba(width, height, &rgba);
    set_clipboard(u32::from(CF_DIB), &dib)
}

pub fn copy_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("没有可复制的文字".into());
    }
    let mut bytes = Vec::with_capacity(text.len() * 2 + 2);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    set_clipboard(u32::from(CF_UNICODETEXT), &bytes)
}

pub fn decode_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let size = reader.output_buffer_size().ok_or("图片尺寸过大")?;
    let mut buffer = vec![0u8; size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    let data = &buffer[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        png::ColorType::Grayscale => data
            .iter()
            .flat_map(|value| [*value, *value, *value, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .chunks_exact(2)
            .flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]])
            .collect(),
        png::ColorType::Indexed => return Err("不支持的图片格式".into()),
    };
    Ok((info.width, info.height, rgba))
}

fn dib_from_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = width as usize * 4;
    let mut dib = Vec::with_capacity(40 + stride * height as usize);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(width as i32).to_le_bytes());
    dib.extend_from_slice(&(height as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&((stride * height as usize) as u32).to_le_bytes());
    dib.extend_from_slice(&2835i32.to_le_bytes());
    dib.extend_from_slice(&2835i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    for row in (0..height as usize).rev() {
        let start = row * stride;
        for pixel in rgba[start..start + stride].chunks_exact(4) {
            dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3].max(1)]);
        }
    }
    dib
}

fn set_clipboard(format: u32, bytes: &[u8]) -> Result<(), String> {
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if handle.is_null() {
            return Err("无法分配剪贴板内存".into());
        }
        let target = GlobalLock(handle);
        if target.is_null() {
            GlobalFree(handle);
            return Err("无法写入剪贴板内存".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target as *mut u8, bytes.len());
        GlobalUnlock(handle);
        if !open_clipboard() {
            GlobalFree(handle);
            return Err("剪贴板被其他应用占用，请稍后重试".into());
        }
        EmptyClipboard();
        let stored = SetClipboardData(format, handle as *mut c_void);
        CloseClipboard();
        if stored.is_null() {
            GlobalFree(handle);
            return Err("无法写入剪贴板".into());
        }
        Ok(())
    }
}

fn open_clipboard() -> bool {
    for _ in 0..20 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

enum Request {
    Set {
        vk: u32,
        modifiers: u32,
        reply: mpsc::SyncSender<bool>,
    },
    Clear {
        reply: mpsc::SyncSender<bool>,
    },
}

static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());
static CALLBACK: Mutex<Option<fn()>> = Mutex::new(None);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static START: Once = Once::new();

fn start_thread() {
    START.call_once(|| {
        std::thread::spawn(|| unsafe {
            THREAD_ID.store(GetCurrentThreadId(), Ordering::SeqCst);
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                match message.message {
                    WAKE_MESSAGE => drain(),
                    WM_HOTKEY if message.wParam == HOTKEY_ID as usize => trigger(),
                    _ => {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
        });
    });
}

fn trigger() {
    let callback = CALLBACK.lock().map(|slot| *slot).ok().flatten();
    if let Some(callback) = callback {
        callback();
    }
}

fn drain() {
    let requests = match REQUESTS.lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for request in requests {
        match request {
            Request::Set {
                vk,
                modifiers,
                reply,
            } => {
                let _ = reply.send(register_now(vk, modifiers));
            }
            Request::Clear { reply } => {
                let _ = reply.send(unregister_now());
            }
        }
    }
}

fn register_now(vk: u32, modifiers: u32) -> bool {
    unsafe {
        UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
        RegisterHotKey(
            std::ptr::null_mut(),
            HOTKEY_ID,
            modifiers | MOD_NOREPEAT,
            vk,
        ) != 0
    }
}

fn unregister_now() -> bool {
    unsafe { UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID) != 0 }
}

fn wake() {
    for _ in 0..200 {
        let thread = THREAD_ID.load(Ordering::SeqCst);
        if thread != 0 && unsafe { PostThreadMessageW(thread, WAKE_MESSAGE, 0, 0) } != 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn set_hotkey(vk: u32, modifiers: u32, callback: fn()) -> bool {
    start_thread();
    if let Ok(mut slot) = CALLBACK.lock() {
        *slot = Some(callback);
    }
    let (reply, received) = mpsc::sync_channel(1);
    match REQUESTS.lock() {
        Ok(mut queue) => queue.push(Request::Set {
            vk,
            modifiers,
            reply,
        }),
        Err(poisoned) => poisoned.into_inner().push(Request::Set {
            vk,
            modifiers,
            reply,
        }),
    }
    wake();
    received
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or(false)
}

pub fn clear_hotkey() -> bool {
    start_thread();
    let (reply, received) = mpsc::sync_channel(1);
    match REQUESTS.lock() {
        Ok(mut queue) => queue.push(Request::Clear { reply }),
        Err(poisoned) => poisoned.into_inner().push(Request::Clear { reply }),
    }
    wake();
    received
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or(false)
}

pub fn hotkey_modifiers(shortcut: &crate::settings::ShortcutSetting) -> u32 {
    let mut mask = 0;
    if shortcut.ctrl {
        mask |= MOD_CONTROL;
    }
    if shortcut.alt {
        mask |= MOD_ALT;
    }
    if shortcut.shift {
        mask |= MOD_SHIFT;
    }
    if shortcut.meta {
        mask |= MOD_WIN;
    }
    mask
}

pub fn vkcode(code: &str) -> Option<u32> {
    Some(match code {
        "KeyA" => 0x41,
        "KeyB" => 0x42,
        "KeyC" => 0x43,
        "KeyD" => 0x44,
        "KeyE" => 0x45,
        "KeyF" => 0x46,
        "KeyG" => 0x47,
        "KeyH" => 0x48,
        "KeyI" => 0x49,
        "KeyJ" => 0x4A,
        "KeyK" => 0x4B,
        "KeyL" => 0x4C,
        "KeyM" => 0x4D,
        "KeyN" => 0x4E,
        "KeyO" => 0x4F,
        "KeyP" => 0x50,
        "KeyQ" => 0x51,
        "KeyR" => 0x52,
        "KeyS" => 0x53,
        "KeyT" => 0x54,
        "KeyU" => 0x55,
        "KeyV" => 0x56,
        "KeyW" => 0x57,
        "KeyX" => 0x58,
        "KeyY" => 0x59,
        "KeyZ" => 0x5A,
        "Digit0" => 0x30,
        "Digit1" => 0x31,
        "Digit2" => 0x32,
        "Digit3" => 0x33,
        "Digit4" => 0x34,
        "Digit5" => 0x35,
        "Digit6" => 0x36,
        "Digit7" => 0x37,
        "Digit8" => 0x38,
        "Digit9" => 0x39,
        "F1" => 0x70,
        "F2" => 0x71,
        "F3" => 0x72,
        "F4" => 0x73,
        "F5" => 0x74,
        "F6" => 0x75,
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "F11" => 0x7A,
        "F12" => 0x7B,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "Space" => 0x20,
        "Tab" => 0x09,
        "Enter" => 0x0D,
        "Escape" => 0x1B,
        "Backquote" => 0xC0,
        "Minus" => 0xBD,
        "Equal" => 0xBB,
        "BracketLeft" => 0xDB,
        "BracketRight" => 0xDD,
        "Backslash" => 0xDC,
        "Semicolon" => 0xBA,
        "Quote" => 0xDE,
        "Comma" => 0xBC,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        _ => return None,
    })
}
