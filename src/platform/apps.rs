use crate::config::PinnedApp;
use crate::ipc::{AppWindowInfo, DockAppItem};
use base64::Engine;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use windows::core::{Interface, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CreateCompatibleDC, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    STGM_READ,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_LWIN,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName,
    SHGetFileInfoW, SHGetImageList, ShellLink, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_LARGE, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumChildWindows, EnumWindows, GetClassLongPtrW, GetForegroundWindow,
    GetIconInfo, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, PostMessageW, SendMessageTimeoutW, SetForegroundWindow, ShowWindow,
    GCLP_HICON, GCLP_HICONSM, GWL_EXSTYLE, HICON, ICONINFO, SMTO_ABORTIFHUNG, SW_MINIMIZE,
    SW_RESTORE, WM_CLOSE, WM_GETICON, WS_EX_TOOLWINDOW,
};

const ICON_BIG: usize = 1;
const ICON_SMALL2: usize = 2;
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn icon_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + rel_end;
                let var_name: String = chars[i + 1..end].iter().collect();
                if !var_name.is_empty() {
                    if let Ok(val) = std::env::var(&var_name) {
                        out.push_str(&val);
                        i = end + 1;
                        continue;
                    }
                }
                out.push('%');
                out.push_str(&var_name);
                out.push('%');
                i = end + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn resolve_lnk_icon(lnk_path: &Path) -> Option<(String, i32)> {
    if !lnk_path.exists() {
        return None;
    }
    let wide = to_wide_null(&lnk_path.to_string_lossy());
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        persist.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        let mut icon_idx: i32 = 0;
        link.GetIconLocation(&mut buf, &mut icon_idx).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let raw = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if raw.is_empty() {
            return None;
        }
        let expanded = expand_env_vars(&raw);
        if Path::new(&expanded).exists() {
            Some((expanded, icon_idx))
        } else {
            None
        }
    }
}

fn extract_shgetfileinfo_icon(path: &str) -> Option<String> {
    let wide = to_wide_null(path);
    let mut shfi = SHFILEINFOW::default();
    let ret = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if ret != 0 && !shfi.hIcon.0.is_null() {
        let uri = hicon_to_png_data_uri(shfi.hIcon);
        unsafe {
            let _ = DestroyIcon(shfi.hIcon);
        }
        uri
    } else {
        None
    }
}

fn extract_icon_from_location(file_path: &str, icon_index: i32) -> Option<String> {
    let wide = to_wide_null(file_path);
    let mut large = HICON::default();
    let count = unsafe {
        ExtractIconExW(
            PCWSTR(wide.as_ptr()),
            icon_index,
            Some(&mut large),
            None,
            1,
        )
    };
    if count > 0 && !large.0.is_null() {
        let uri = hicon_to_png_data_uri(large);
        unsafe {
            let _ = DestroyIcon(large);
        }
        if uri.is_some() {
            return uri;
        }
    }
    if !file_path.to_ascii_lowercase().ends_with(".lnk") && Path::new(file_path).exists() {
        return extract_shgetfileinfo_icon(file_path);
    }
    None
}

fn extract_sys_imagelist_icon(path: &str) -> Option<String> {
    let wide = to_wide_null(path);
    let mut shfi = SHFILEINFOW::default();
    let ret = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_LARGEICON,
        )
    };
    if ret == 0 {
        return None;
    }
    for shil in [SHIL_EXTRALARGE, SHIL_LARGE] {
        if let Ok(img_list) = unsafe { SHGetImageList::<IImageList>(shil as i32) } {
            if let Ok(hicon) = unsafe { img_list.GetIcon(shfi.iIcon, ILD_TRANSPARENT.0) } {
                if !hicon.0.is_null() {
                    let uri = hicon_to_png_data_uri(hicon);
                    unsafe {
                        let _ = DestroyIcon(hicon);
                    }
                    if uri.is_some() {
                        return uri;
                    }
                }
            }
        }
    }
    None
}

pub fn resolve_lnk_target(lnk_path: &Path) -> Option<String> {
    if !lnk_path.exists() {
        return None;
    }
    let wide = to_wide_null(&lnk_path.to_string_lossy());
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        persist.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let target = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if target.is_empty() {
            None
        } else {
            Some(target)
        }
    }
}

pub fn default_pinned_apps() -> Vec<PinnedApp> {
    let mut list: Vec<PinnedApp> = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();

    // Always include Explorer first.
    let explorer = r"C:\Windows\explorer.exe";
    if Path::new(explorer).exists() {
        seen_paths.insert(explorer.to_lowercase());
        list.push(PinnedApp {
            id: "explorer".to_string(),
            name: "Explorer".to_string(),
            path: explorer.to_string(),
            args: String::new(),
        });
    }

    // Mirror the user's real Windows pinned taskbar shortcuts (never force Edge/etc.).
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let tb_dir = Path::new(&appdata)
            .join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar");
        if let Ok(entries) = std::fs::read_dir(&tb_dir) {
            let mut lnks: Vec<_> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                })
                .collect();
            lnks.sort();

            for lnk in lnks {
                let stem = lnk
                    .file_stem()
                    .map(|s| s.to_string_lossy().trim().to_string())
                    .unwrap_or_default();
                if stem.is_empty() {
                    continue;
                }
                let target = resolve_lnk_target(&lnk).unwrap_or_default();
                let resolved_path = if !target.is_empty() && Path::new(&target).exists() {
                    target
                } else {
                    lnk.to_string_lossy().to_string()
                };
                let key = resolved_path.to_lowercase();
                if seen_paths.contains(&key) {
                    continue;
                }
                seen_paths.insert(key);
                let id = stem
                    .to_lowercase()
                    .replace(|c: char| !c.is_alphanumeric(), "_");
                list.push(PinnedApp {
                    id,
                    name: stem,
                    path: resolved_path,
                    args: String::new(),
                });
            }
        }
    }

    // Fallback to Explorer + Terminal only if the user's pinned folder is empty.
    if list.len() <= 1 {
        let wt_path = std::env::var_os("LOCALAPPDATA")
            .map(|l| format!(r"{}\Microsoft\WindowsApps\wt.exe", l.to_string_lossy()));
        if let Some(wt) = wt_path {
            if Path::new(&wt).exists() {
                list.push(PinnedApp {
                    id: "terminal".to_string(),
                    name: "Terminal".to_string(),
                    path: wt,
                    args: String::new(),
                });
            }
        }
    }

    list
}

fn friendly_name_from_path(exe_path: &str, fallback_title: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    match stem.to_lowercase().as_str() {
        "explorer" => "Explorer".to_string(),
        "msedge" => "Edge".to_string(),
        "chrome" => "Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        "code" => "VS Code".to_string(),
        "windowsterminal" | "wt" => "Terminal".to_string(),
        "notepad" => "Notepad".to_string(),
        "calculatorapp" | "calc" => "Calculator".to_string(),
        "applicationframehost" => {
            let t = fallback_title.trim();
            if t.is_empty() {
                "App".to_string()
            } else {
                t.split(" - ").last().unwrap_or(t).to_string()
            }
        }
        "discord" => "Discord".to_string(),
        "spotify" => "Spotify".to_string(),
        "telegram" => "Telegram".to_string(),
        "zalo" => "Zalo".to_string(),
        "steam" => "Steam".to_string(),
        "" => fallback_title.to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => stem,
            }
        }
    }
}

pub fn process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

fn encode_rgba_png_data_uri(rgba: &[u8], w: u32, h: u32) -> Option<String> {
    if !rgba.chunks_exact(4).any(|px| px[3] > 0) {
        return None;
    }
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
    Some(format!("data:image/png;base64,{b64}"))
}

fn hbitmap_to_png_data_uri(hbm: HBITMAP) -> Option<String> {
    if hbm.0.is_null() {
        return None;
    }
    unsafe {
        let mut bmp = BITMAP::default();
        if GetObjectW(
            hbm.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut BITMAP as *mut _),
        ) == 0
            || bmp.bmWidth <= 0
            || bmp.bmHeight <= 0
        {
            return None;
        }
        let w = bmp.bmWidth as usize;
        let h = bmp.bmHeight as usize;
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; w * h * 4];
        let old = SelectObject(hdc, hbm.into());
        let lines = GetDIBits(
            hdc,
            hbm,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc, old);
        let _ = DeleteDC(hdc);
        if lines == 0 {
            return None;
        }
        let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
        let mut rgba = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let b = bgra[i * 4];
            let g = bgra[i * 4 + 1];
            let r = bgra[i * 4 + 2];
            let a = if has_alpha { bgra[i * 4 + 3] } else { 255 };
            rgba[i * 4] = r;
            rgba[i * 4 + 1] = g;
            rgba[i * 4 + 2] = b;
            rgba[i * 4 + 3] = a;
        }
        encode_rgba_png_data_uri(&rgba, w as u32, h as u32)
    }
}

fn extract_shell_item_icon(path: &str, size: i32) -> Option<String> {
    if path.is_empty() || !Path::new(path).exists() {
        return None;
    }
    let wide = to_wide_null(path);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbm = factory
            .GetImage(
                SIZE { cx: size, cy: size },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let uri = hbitmap_to_png_data_uri(hbm);
        let _ = DeleteObject(hbm.into());
        uri
    }
}

fn extract_window_icon(hwnd: HWND) -> Option<String> {
    for kind in [ICON_BIG, ICON_SMALL2, 0] {
        let mut result: usize = 0;
        unsafe {
            let _ = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                120,
                Some(&mut result),
            );
        }
        if result != 0 {
            if let Some(uri) = hicon_to_png_data_uri(HICON(result as *mut _)) {
                return Some(uri);
            }
        }
    }
    for idx in [GCLP_HICON, GCLP_HICONSM] {
        let raw = unsafe { GetClassLongPtrW(hwnd, idx) };
        if raw != 0 {
            if let Some(uri) = hicon_to_png_data_uri(HICON(raw as *mut _)) {
                return Some(uri);
            }
        }
    }
    None
}

fn resolve_uwp_real_exe(parent_hwnd: HWND) -> Option<String> {
    let mut parent_pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(parent_hwnd, Some(&mut parent_pid));
    }
    struct ChildCtx {
        parent_pid: u32,
        found_exe: Option<String>,
    }
    unsafe extern "system" fn child_cb(child: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut ChildCtx);
        let mut cpid = 0u32;
        GetWindowThreadProcessId(child, Some(&mut cpid));
        if cpid != 0 && cpid != ctx.parent_pid {
            if let Some(p) = process_exe_path(cpid) {
                if !p.to_lowercase().ends_with("applicationframehost.exe") {
                    ctx.found_exe = Some(p);
                    return BOOL(0);
                }
            }
        }
        BOOL(1)
    }
    let mut ctx = ChildCtx {
        parent_pid,
        found_exe: None,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(parent_hwnd),
            Some(child_cb),
            LPARAM(&mut ctx as *mut ChildCtx as isize),
        );
    }
    ctx.found_exe
}

fn hicon_to_png_data_uri(hicon: HICON) -> Option<String> {
    if hicon.0.is_null() {
        return None;
    }
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let color_bmp = info.hbmColor;
        let mask_bmp = info.hbmMask;
        let target_bmp = if !color_bmp.0.is_null() {
            color_bmp
        } else {
            mask_bmp
        };

        let mut bmp = BITMAP::default();
        let res = GetObjectW(
            target_bmp.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut BITMAP as *mut _),
        );
        if res == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            if !color_bmp.0.is_null() {
                let _ = DeleteObject(color_bmp.into());
            }
            if !mask_bmp.0.is_null() {
                let _ = DeleteObject(mask_bmp.into());
            }
            return None;
        }

        let w = bmp.bmWidth as usize;
        let h = if !color_bmp.0.is_null() {
            bmp.bmHeight as usize
        } else {
            (bmp.bmHeight / 2).max(1) as usize
        };

        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            if !color_bmp.0.is_null() {
                let _ = DeleteObject(color_bmp.into());
            }
            if !mask_bmp.0.is_null() {
                let _ = DeleteObject(mask_bmp.into());
            }
            return None;
        }

        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; w * h * 4];
        let old = SelectObject(hdc, target_bmp.into());
        let scan_lines = GetDIBits(
            hdc,
            target_bmp,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc, old);

        if scan_lines == 0 {
            let _ = DeleteDC(hdc);
            if !color_bmp.0.is_null() {
                let _ = DeleteObject(color_bmp.into());
            }
            if !mask_bmp.0.is_null() {
                let _ = DeleteObject(mask_bmp.into());
            }
            return None;
        }

        // Convert BGRA -> RGBA and handle legacy icons where all alpha bytes are 0.
        let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
        let mut mask_bgra = Vec::new();
        if !has_alpha && !mask_bmp.0.is_null() {
            mask_bgra.resize(w * h * 4, 0u8);
            let old_m = SelectObject(hdc, mask_bmp.into());
            let _ = GetDIBits(
                hdc,
                mask_bmp,
                0,
                h as u32,
                Some(mask_bgra.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );
            SelectObject(hdc, old_m);
        }

        let _ = DeleteDC(hdc);
        if !color_bmp.0.is_null() {
            let _ = DeleteObject(color_bmp.into());
        }
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp.into());
        }

        let mut rgba = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let b = bgra[i * 4];
            let g = bgra[i * 4 + 1];
            let r = bgra[i * 4 + 2];
            let a = if has_alpha {
                bgra[i * 4 + 3]
            } else if !mask_bgra.is_empty() {
                if mask_bgra[i * 4] == 0 && mask_bgra[i * 4 + 1] == 0 && mask_bgra[i * 4 + 2] == 0
                {
                    255
                } else {
                    0
                }
            } else {
                255
            };
            rgba[i * 4] = r;
            rgba[i * 4 + 1] = g;
            rgba[i * 4 + 2] = b;
            rgba[i * 4 + 3] = a;
        }

        encode_rgba_png_data_uri(&rgba, w as u32, h as u32)
    }
}

pub fn extract_icon_data_uri(exe_path: &str, hwnd: Option<HWND>) -> Option<String> {
    extract_icon_data_uri_keyed(&exe_path.to_lowercase(), exe_path, hwnd)
}

pub fn extract_icon_data_uri_keyed(
    cache_key: &str,
    exe_path: &str,
    hwnd: Option<HWND>,
) -> Option<String> {
    if !cache_key.is_empty() {
        if let Ok(cache) = icon_cache().lock() {
            if let Some(Some(hit)) = cache.get(cache_key) {
                return Some(hit.clone());
            }
        }
    }

    let mut uri: Option<String> = None;

    // 1. High-resolution shell icon extraction (supports crisp 64x64 .exe, .lnk, MSIX/WindowsApps).
    if !exe_path.is_empty() && Path::new(exe_path).exists() {
        let is_lnk = exe_path.to_ascii_lowercase().ends_with(".lnk");
        if is_lnk {
            let p = Path::new(exe_path);
            uri = resolve_lnk_icon(p)
                .and_then(|(ico_path, ico_idx)| extract_icon_from_location(&ico_path, ico_idx));
            if uri.is_none() {
                if let Some(target) = resolve_lnk_target(p) {
                    let expanded = expand_env_vars(&target);
                    if !expanded.is_empty()
                        && !expanded.to_ascii_lowercase().ends_with(".lnk")
                        && Path::new(&expanded).exists()
                    {
                        uri = extract_shell_item_icon(&expanded, 64)
                            .or_else(|| extract_sys_imagelist_icon(&expanded))
                            .or_else(|| extract_shgetfileinfo_icon(&expanded));
                    }
                }
            }
            if uri.is_none() {
                uri = extract_shell_item_icon(exe_path, 64)
                    .or_else(|| extract_sys_imagelist_icon(exe_path))
                    .or_else(|| extract_shgetfileinfo_icon(exe_path));
            }
        } else {
            uri = extract_shell_item_icon(exe_path, 64)
                .or_else(|| extract_sys_imagelist_icon(exe_path))
                .or_else(|| extract_icon_from_location(exe_path, 0))
                .or_else(|| extract_shgetfileinfo_icon(exe_path));
        }
    }

    // 2. Fallback to window WM_GETICON / class icon (fixes blank/missing icons for Electron/custom apps).
    if uri.is_none() {
        if let Some(h) = hwnd {
            uri = extract_window_icon(h);
        }
    }

    // Never permanently cache None so icons retry once a window finishes initializing.
    if !cache_key.is_empty() {
        if let Some(ref valid_uri) = uri {
            if let Ok(mut cache) = icon_cache().lock() {
                cache.insert(cache_key.to_string(), Some(valid_uri.clone()));
            }
        }
    }
    uri
}

struct WindowEntry {
    hwnd: HWND,
    title: String,
    exe_path: String,
}

pub fn enumerate_running_apps(pinned: &[PinnedApp]) -> Vec<DockAppItem> {
    let my_pid = std::process::id();
    let fg = unsafe { GetForegroundWindow() };

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = &mut *(lparam.0 as *mut (u32, Vec<WindowEntry>));
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        // Skip DWM-cloaked UWP background windows.
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }

        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]).trim().to_string();
        if title.is_empty() || title == "Program Manager" || title == "Windows Input Experience" {
            return BOOL(1);
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == out.0 {
            return BOOL(1);
        }
        let mut exe_path = process_exe_path(pid).unwrap_or_default();
        if exe_path.to_lowercase().ends_with("applicationframehost.exe") {
            if let Some(real) = resolve_uwp_real_exe(hwnd) {
                exe_path = real;
            }
        }
        let lower_exe = exe_path.to_lowercase();
        if lower_exe.ends_with("textinputhost.exe")
            || lower_exe.ends_with("shellexperiencehost.exe")
            || lower_exe.ends_with("wpscloudsvr.exe")
            || lower_exe.ends_with("searchhost.exe")
            || lower_exe.ends_with("startmenuexperiencehost.exe")
        {
            return BOOL(1);
        }

        out.1.push(WindowEntry {
            hwnd,
            title,
            exe_path,
        });
        BOOL(1)
    }

    let mut ctx: (u32, Vec<WindowEntry>) = (my_pid, Vec::new());
    unsafe {
        let _ = EnumWindows(
            Some(enum_cb),
            LPARAM(&mut ctx as *mut (u32, Vec<WindowEntry>) as isize),
        );
    }

    // Group running windows by normalized exe path (or title for ApplicationFrameHost).
    let mut grouped: HashMap<String, Vec<&WindowEntry>> = HashMap::new();
    for w in &ctx.1 {
        let key = if w.exe_path.to_lowercase().ends_with("applicationframehost.exe") {
            format!("uwp:{}", w.title.to_lowercase())
        } else {
            w.exe_path.to_lowercase()
        };
        grouped.entry(key).or_default().push(w);
    }

    let mut items: Vec<DockAppItem> = Vec::new();
    let mut consumed_keys = std::collections::HashSet::new();

    // 1. Pinned apps first, enriched with live running status.
    for p in pinned {
        let key = p.path.to_lowercase();
        let matched = grouped.get(&key);
        let running = matched.is_some();
        let window_count = matched.map(|v| v.len()).unwrap_or(0);
        let active = matched
            .map(|v| v.iter().any(|w| w.hwnd == fg))
            .unwrap_or(false);
        let mut windows: Vec<AppWindowInfo> = matched
            .map(|v| {
                v.iter()
                    .map(|w| AppWindowInfo {
                        hwnd: w.hwnd.0 as isize,
                        title: w.title.clone(),
                        active: w.hwnd == fg,
                        minimized: unsafe { IsIconic(w.hwnd).as_bool() },
                    })
                    .collect()
            })
            .unwrap_or_default();
        windows.sort_by(|a, b| b.active.cmp(&a.active));
        let primary_hwnd = windows.first().map(|w| w.hwnd);
        if running {
            consumed_keys.insert(key);
        }
        items.push(DockAppItem {
            id: p.id.clone(),
            name: p.name.clone(),
            exe_path: p.path.clone(),
            args: p.args.clone(),
            icon_data_uri: extract_icon_data_uri(
                &p.path,
                matched.and_then(|v| v.first().map(|w| w.hwnd)),
            ),
            pinned: true,
            running,
            active,
            window_count,
            primary_hwnd,
            windows,
        });
    }

    // 2. Remaining running apps.
    let mut extras: Vec<(String, Vec<&WindowEntry>)> = grouped
        .into_iter()
        .filter(|(k, _)| !consumed_keys.contains(k))
        .collect();
    extras.sort_by(|a, b| a.0.cmp(&b.0));

    for (key, wins) in extras {
        let first = wins[0];
        let active = wins.iter().any(|w| w.hwnd == fg);
        let mut windows: Vec<AppWindowInfo> = wins
            .iter()
            .map(|w| AppWindowInfo {
                hwnd: w.hwnd.0 as isize,
                title: w.title.clone(),
                active: w.hwnd == fg,
                minimized: unsafe { IsIconic(w.hwnd).as_bool() },
            })
            .collect();
        windows.sort_by(|a, b| b.active.cmp(&a.active));
        let primary_hwnd = windows.first().map(|w| w.hwnd);
        items.push(DockAppItem {
            id: format!("run:{}", key),
            name: friendly_name_from_path(&first.exe_path, &first.title),
            exe_path: first.exe_path.clone(),
            args: String::new(),
            icon_data_uri: extract_icon_data_uri_keyed(&key, &first.exe_path, Some(first.hwnd)),
            pinned: false,
            running: true,
            active,
            window_count: wins.len(),
            primary_hwnd,
            windows,
        });
    }

    items
}

pub fn activate_or_toggle_window(hwnd_opt: Option<isize>, exe_path: &str, args: &str) {
    if let Some(raw) = hwnd_opt {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            let fg = GetForegroundWindow();
            if fg == hwnd && !IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                return;
            }
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let fg_thread = GetWindowThreadProcessId(fg, None);
            let cur_thread = GetCurrentThreadId();
            if fg_thread != cur_thread && fg_thread != 0 {
                let _ = AttachThreadInput(cur_thread, fg_thread, true);
                let _ = SetForegroundWindow(hwnd);
                let _ = AttachThreadInput(cur_thread, fg_thread, false);
            } else {
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return;
    }
    launch_app(exe_path, args);
}

pub fn launch_app(exe_path: &str, args: &str) {
    if exe_path.is_empty() {
        return;
    }
    let mut cmd = Command::new(exe_path);
    if !args.trim().is_empty() {
        cmd.args(args.split_whitespace());
    }
    let _ = cmd.creation_flags(CREATE_NO_WINDOW).spawn();
}

pub fn close_window(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn focus_window(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let cur_thread = GetCurrentThreadId();
        if fg_thread != cur_thread && fg_thread != 0 {
            let _ = AttachThreadInput(cur_thread, fg_thread, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(cur_thread, fg_thread, false);
        } else {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn fullscreen_monitor_rect() -> Option<crate::windows_ui::PhysRect> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowRect};

    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(fg, &mut cls_buf);
        if cls_len > 0 {
            let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);
            if matches!(
                cls.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return None;
            }
        }
        let mut wr = RECT::default();
        if GetWindowRect(fg, &mut wr).is_err() {
            return None;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let mr = mi.rcMonitor;
        if wr.left <= mr.left && wr.top <= mr.top && wr.right >= mr.right && wr.bottom >= mr.bottom {
            Some(crate::windows_ui::PhysRect {
                left: mr.left,
                top: mr.top,
                right: mr.right,
                bottom: mr.bottom,
            })
        } else {
            None
        }
    }
}

#[allow(dead_code)]
pub fn is_foreground_fullscreen() -> bool {
    fullscreen_monitor_rect().is_some()
}

pub fn open_start_menu() {
    unsafe {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}
