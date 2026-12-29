use crate::ipc::MediaSnapshot;
use base64::Engine;
use std::sync::{Mutex, OnceLock};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

fn ensure_winrt() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn thumb_cache() -> &'static Mutex<(String, Option<String>)> {
    static CACHE: OnceLock<Mutex<(String, Option<String>)>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new((String::new(), None)))
}

fn empty_media() -> MediaSnapshot {
    MediaSnapshot {
        has_media: false,
        title: String::new(),
        artist: String::new(),
        album: String::new(),
        app_id: String::new(),
        status: "stopped".to_string(),
        position_secs: 0.0,
        duration_secs: 0.0,
        thumbnail_data_uri: None,
    }
}

pub fn get_media_snapshot() -> MediaSnapshot {
    ensure_winrt();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return empty_media();
    };
    let Ok(mgr) = op.get() else {
        return empty_media();
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return empty_media();
    };

    let app_id = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    let status = session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .map(|s| {
            if s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
                "playing"
            } else if s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused {
                "paused"
            } else {
                "stopped"
            }
        })
        .unwrap_or("stopped")
        .to_string();

    let (position_secs, duration_secs) = session
        .GetTimelineProperties()
        .map(|t| {
            let pos = t.Position().map(|d| d.Duration as f64 / 10_000_000.0).unwrap_or(0.0);
            let end = t.EndTime().map(|d| d.Duration as f64 / 10_000_000.0).unwrap_or(0.0);
            (pos.max(0.0), end.max(0.0))
        })
        .unwrap_or((0.0, 0.0));

    let Ok(props_op) = session.TryGetMediaPropertiesAsync() else {
        return empty_media();
    };
    let Ok(props) = props_op.get() else {
        return empty_media();
    };

    let title = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();
    let album = props.AlbumTitle().map(|s| s.to_string_lossy()).unwrap_or_default();

    let thumb_key = format!("{title}|{artist}|{album}");
    let cached_thumb = thumb_cache()
        .lock()
        .ok()
        .and_then(|g| if g.0 == thumb_key { Some(g.1.clone()) } else { None });

    let thumbnail_data_uri = if let Some(hit) = cached_thumb {
        hit
    } else {
        let decoded = props.Thumbnail().ok().and_then(|thumb_ref| {
            let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
            let size = stream.Size().ok()? as u32;
            if size == 0 || size > 2 * 1024 * 1024 {
                return None;
            }
            let reader = DataReader::CreateDataReader(&stream).ok()?;
            let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
            let mut bytes = vec![0u8; loaded as usize];
            reader.ReadBytes(&mut bytes).ok()?;
            let mime = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
                "image/png"
            } else {
                "image/jpeg"
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Some(format!("data:{mime};base64,{b64}"))
        });
        if let Ok(mut g) = thumb_cache().lock() {
            *g = (thumb_key, decoded.clone());
        }
        decoded
    };

    MediaSnapshot {
        has_media: !title.is_empty() || !artist.is_empty(),
        title,
        artist,
        album,
        app_id,
        status,
        position_secs,
        duration_secs,
        thumbnail_data_uri,
    }
}

pub fn media_play_pause() -> bool {
    ensure_winrt();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TryTogglePlayPauseAsync()
        .and_then(|o| o.get())
        .unwrap_or(false)
}

pub fn media_next() -> bool {
    ensure_winrt();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TrySkipNextAsync()
        .and_then(|o| o.get())
        .unwrap_or(false)
}

pub fn media_prev() -> bool {
    ensure_winrt();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TrySkipPreviousAsync()
        .and_then(|o| o.get())
        .unwrap_or(false)
}

pub fn media_seek(position_secs: f64) -> bool {
    ensure_winrt();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    let ticks = (position_secs.max(0.0) * 10_000_000.0) as i64;
    session
        .TryChangePlaybackPositionAsync(ticks)
        .and_then(|o| o.get())
        .unwrap_or(false)
}
