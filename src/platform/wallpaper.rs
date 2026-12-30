use crate::ipc::{WallpaperItem, WallpaperSnapshot};
use base64::Engine;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, IShellItemImageFactory, SHCreateItemFromParsingName,
    SIIGBF_BIGGERSIZEOK,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

fn thumb_cache() -> &'static Mutex<HashMap<(String, Option<SystemTime>, i32, i32), Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, Option<SystemTime>, i32, i32), Option<String>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn current_wallpaper_path() -> String {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(dw) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL)
        {
            if let Ok(pw) = dw.GetWallpaper(PCWSTR::null()) {
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0 as *const _));
                if !s.is_empty() && Path::new(&s).is_file() {
                    return s;
                }
            }
        }
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"Control Panel\Desktop") {
        if let Ok(p) = key.get_value::<String, _>("WallPaper") {
            if !p.is_empty() && Path::new(&p).is_file() {
                return p;
            }
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let tc = Path::new(&appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        if tc.is_file() {
            return tc.to_string_lossy().into_owned();
        }
    }
    String::new()
}

pub fn set_wallpaper(path: &str) -> bool {
    if path.is_empty() || !Path::new(path).is_file() {
        return false;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(dw) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL)
        else {
            return false;
        };
        dw.SetWallpaper(PCWSTR::null(), &HSTRING::from(path)).is_ok()
    }
}

fn hbitmap_to_bgra(hbmp: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    if hbmp.0.is_null() {
        return None;
    }
    unsafe {
        let mut bmp = BITMAP::default();
        let res = GetObjectW(
            hbmp.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut BITMAP as *mut _),
        );
        if res == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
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
        let old = SelectObject(hdc, hbmp.into());
        let lines = GetDIBits(
            hdc,
            hbmp,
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
        Some((w, h, bgra))
    }
}

fn hbitmap_to_png_data_uri(hbmp: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<String> {
    let (w, h, bgra) = hbitmap_to_bgra(hbmp)?;
    let mut rgba = vec![0u8; w * h * 4];
    for i in 0..(w * h) {
        rgba[i * 4] = bgra[i * 4 + 2];
        rgba[i * 4 + 1] = bgra[i * 4 + 1];
        rgba[i * 4 + 2] = bgra[i * 4];
        rgba[i * 4 + 3] = 255;
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png_bytes)
    ))
}

/// Samples a wallpaper (JPG/PNG/BMP/WEBP/TranscodedWallpaper) into compact RGB pixels via Shell thumbnailing.
pub fn sample_rgb_pixels(path: &str, w: i32, h: i32) -> Option<Vec<(u8, u8, u8)>> {
    if path.is_empty() || !Path::new(path).is_file() {
        return None;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(
            &HSTRING::from(path),
            None,
        )
        .ok()?;
        let hbmp = factory
            .GetImage(SIZE { cx: w, cy: h }, SIIGBF_BIGGERSIZEOK)
            .ok()?;
        let res = hbitmap_to_bgra(hbmp).map(|(bw, bh, bgra)| {
            let mut out = Vec::with_capacity(bw * bh);
            for i in 0..(bw * bh) {
                out.push((bgra[i * 4 + 2], bgra[i * 4 + 1], bgra[i * 4]));
            }
            out
        });
        let _ = DeleteObject(hbmp.into());
        res
    }
}

fn direct_image_data_uri(path: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mime = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

pub fn thumb_data_uri(path: &str, w: i32, h: i32) -> Option<String> {
    if path.is_empty() || !Path::new(path).is_file() {
        return None;
    }
    let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
    let key = (path.to_lowercase(), mtime, w, h);
    if let Ok(cache) = thumb_cache().lock() {
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
    }

    let mut uri = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&HSTRING::from(path), None)
            .ok()
            .and_then(|factory| {
                let hbmp = factory
                    .GetImage(SIZE { cx: w, cy: h }, SIIGBF_BIGGERSIZEOK)
                    .ok()?;
                let res = hbitmap_to_png_data_uri(hbmp);
                let _ = DeleteObject(hbmp.into());
                res
            })
    };
    if uri.is_none() {
        uri = direct_image_data_uri(path);
    }

    if let Ok(mut cache) = thumb_cache().lock() {
        if cache.len() > 64 {
            cache.clear();
        }
        cache.insert(key, uri.clone());
    }
    uri
}

/// Exact Smooth discovery order: current wallpaper dir (excluding Themes), Pictures\Wallpapers, Windows\Web\Wallpaper\*.
pub fn discover_wallpaper_paths(max: usize) -> Vec<String> {
    let mut dirs = Vec::new();
    let cur = current_wallpaper_path();
    if !cur.is_empty() {
        if let Some(parent) = Path::new(&cur).parent() {
            if !parent.ends_with("Themes") {
                dirs.push(parent.to_path_buf());
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        dirs.push(Path::new(&home).join(r"Pictures\Wallpapers"));
    }
    if let Some(windir) = std::env::var_os("WINDIR") {
        let web = Path::new(&windir).join(r"Web\Wallpaper");
        if let Ok(rd) = std::fs::read_dir(web) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    dirs.push(e.path());
                }
            }
        }
    }

    let mut out: Vec<String> = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut v: Vec<String> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|ext| {
                        matches!(
                            ext.to_string_lossy().to_ascii_lowercase().as_str(),
                            "jpg" | "jpeg" | "png" | "bmp" | "webp"
                        )
                    })
            })
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}

pub fn get_wallpaper_snapshot(include_items: bool) -> WallpaperSnapshot {
    let current_path = current_wallpaper_path();
    let current_thumb = if !current_path.is_empty() {
        thumb_data_uri(&current_path, 160, 90)
    } else {
        None
    };

    let items = if include_items {
        discover_wallpaper_paths(24)
            .into_iter()
            .map(|path| {
                let name = Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                let active = !current_path.is_empty() && path.eq_ignore_ascii_case(&current_path);
                let thumb = thumb_data_uri(&path, 210, 118);
                WallpaperItem {
                    path,
                    name,
                    thumb_data_uri: thumb,
                    active,
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    WallpaperSnapshot {
        current_path,
        current_thumb,
        items,
    }
}

/// Center-crops a BGRA image to `tw × th` using cover scaling (matches Smooth `wallpaper.rs`).
fn crop_cover_bgra(src: &[u8], sw: usize, sh: usize, tw: usize, th: usize) -> Vec<u8> {
    if sw == 0 || sh == 0 || tw == 0 || th == 0 || src.len() < sw * sh * 4 {
        return vec![0u8; tw * th * 4];
    }
    let k = (tw as f32 / sw as f32).max(th as f32 / sh as f32);
    let cw = ((tw as f32 / k) as usize).min(sw);
    let ch = ((th as f32 / k) as usize).min(sh);
    let ox = (sw - cw) / 2;
    let oy = (sh - ch) / 2;
    let mut out = Vec::with_capacity(tw * th * 4);
    for r in 0..th {
        let sy = (oy + (r as f32 / k) as usize).min(sh - 1);
        for c in 0..tw {
            let sx = (ox + (c as f32 / k) as usize).min(sw - 1);
            let at = (sy * sw + sx) * 4;
            out.extend_from_slice(&src[at..at + 4]);
        }
    }
    out
}

/// 3-pass separable box blur approximating a Gaussian blur on premultiplied BGRA32 (output alpha = 255).
pub fn blur_bgra_premul(
    src: &[u8],
    w: usize,
    h: usize,
    radius: usize,
    passes: usize,
    sat_boost: f32,
) -> Vec<u8> {
    if w == 0 || h == 0 || src.len() < w * h * 4 {
        return Vec::new();
    }
    let mut cur = src[..w * h * 4].to_vec();
    let mut tmp = vec![0u8; w * h * 4];
    let r = radius as isize;
    let denom = (2 * radius + 1) as u32;

    if radius > 0 && passes > 0 {
        for _ in 0..passes {
            // Horizontal pass with edge clamping
            for y in 0..h {
                let row = y * w;
                let mut sb = 0u32;
                let mut sg = 0u32;
                let mut sr = 0u32;
                for dx in -r..=r {
                    let sx = dx.clamp(0, w as isize - 1) as usize;
                    let i = (row + sx) * 4;
                    sb += cur[i] as u32;
                    sg += cur[i + 1] as u32;
                    sr += cur[i + 2] as u32;
                }
                for x in 0..w {
                    let o = (row + x) * 4;
                    tmp[o] = (sb / denom) as u8;
                    tmp[o + 1] = (sg / denom) as u8;
                    tmp[o + 2] = (sr / denom) as u8;
                    tmp[o + 3] = 255;

                    let rem_x = (x as isize - r).clamp(0, w as isize - 1) as usize;
                    let add_x = (x as isize + r + 1).clamp(0, w as isize - 1) as usize;
                    let ri = (row + rem_x) * 4;
                    let ai = (row + add_x) * 4;
                    sb = sb + cur[ai] as u32 - cur[ri] as u32;
                    sg = sg + cur[ai + 1] as u32 - cur[ri + 1] as u32;
                    sr = sr + cur[ai + 2] as u32 - cur[ri + 2] as u32;
                }
            }
            // Vertical pass with edge clamping
            for x in 0..w {
                let mut sb = 0u32;
                let mut sg = 0u32;
                let mut sr = 0u32;
                for dy in -r..=r {
                    let sy = dy.clamp(0, h as isize - 1) as usize;
                    let i = (sy * w + x) * 4;
                    sb += tmp[i] as u32;
                    sg += tmp[i + 1] as u32;
                    sr += tmp[i + 2] as u32;
                }
                for y in 0..h {
                    let o = (y * w + x) * 4;
                    cur[o] = (sb / denom) as u8;
                    cur[o + 1] = (sg / denom) as u8;
                    cur[o + 2] = (sr / denom) as u8;
                    cur[o + 3] = 255;

                    let rem_y = (y as isize - r).clamp(0, h as isize - 1) as usize;
                    let add_y = (y as isize + r + 1).clamp(0, h as isize - 1) as usize;
                    let ri = (rem_y * w + x) * 4;
                    let ai = (add_y * w + x) * 4;
                    sb = sb + tmp[ai] as u32 - tmp[ri] as u32;
                    sg = sg + tmp[ai + 1] as u32 - tmp[ri + 1] as u32;
                    sr = sr + tmp[ai + 2] as u32 - tmp[ri + 2] as u32;
                }
            }
        }
    }

    let apply_sat = (sat_boost - 1.0).abs() > 1e-3;
    for px in cur.chunks_exact_mut(4) {
        if apply_sat {
            let b = px[0] as f32;
            let g = px[1] as f32;
            let r_f = px[2] as f32;
            let luma = 0.2126 * r_f + 0.7152 * g + 0.0722 * b;
            px[0] = (luma + (b - luma) * sat_boost).round().clamp(0.0, 255.0) as u8;
            px[1] = (luma + (g - luma) * sat_boost).round().clamp(0.0, 255.0) as u8;
            px[2] = (luma + (r_f - luma) * sat_boost).round().clamp(0.0, 255.0) as u8;
        }
        px[3] = 255;
    }
    cur
}

/// Returns a cached blurred copy of the current desktop wallpaper for Smooth-style glass surfaces.
pub fn get_blurred_wallpaper() -> Option<(u64, crate::native_ui::d2d::DecodedImage)> {
    use crate::native_ui::d2d::DecodedImage;
    use std::sync::atomic::{AtomicU64, Ordering};

    type CacheEntry = Option<(String, Option<SystemTime>, u64, DecodedImage)>;
    static CACHE: OnceLock<Mutex<CacheEntry>> = OnceLock::new();
    static VERSION: AtomicU64 = AtomicU64::new(1);

    let wp_path = current_wallpaper_path();
    if wp_path.is_empty() {
        return None;
    }
    let mtime = std::fs::metadata(&wp_path).ok().and_then(|m| m.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = cache.lock() {
        if let Some((ref cp, cm, ver, ref img)) = *g {
            if *cp == wp_path && cm == mtime {
                return Some((ver, img.clone()));
            }
        }
    }

    let raw = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(
            &HSTRING::from(wp_path.as_str()),
            None,
        )
        .ok()?;
        let hbmp = factory
            .GetImage(SIZE { cx: 240, cy: 135 }, SIIGBF_BIGGERSIZEOK)
            .ok()?;
        let res = hbitmap_to_bgra(hbmp);
        let _ = DeleteObject(hbmp.into());
        res
    }?;

    let (sw, sh, bgra) = raw;
    let (tw, th) = (192usize, 108usize);
    let cropped = crop_cover_bgra(&bgra, sw, sh, tw, th);
    let blurred = blur_bgra_premul(&cropped, tw, th, 7, 3, 1.12);
    let img = DecodedImage {
        width: tw as u32,
        height: th as u32,
        bgra_premul: blurred,
    };
    let ver = VERSION.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut g) = cache.lock() {
        *g = Some((wp_path, mtime, ver, img.clone()));
    }
    Some((ver, img))
}
