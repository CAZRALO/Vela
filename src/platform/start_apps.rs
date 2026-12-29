use crate::config::PinnedApp;
use crate::ipc::StartAppItem;
use crate::platform::apps::{extract_icon_data_uri, resolve_lnk_target};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const SKIP_KEYWORDS: &[&str] = &[
    "uninstall",
    "gỡ cài đặt",
    "readme",
    "help",
    "manual",
    "license",
    "release notes",
    "website",
    "remove ",
    "repair ",
    "check for updates",
];

pub fn should_include_shortcut(name: &str) -> bool {
    let clean = name.trim();
    if clean.is_empty() {
        return false;
    }
    let lower = clean.to_lowercase();
    !SKIP_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

pub fn category_letter_for(name: &str) -> String {
    let first = name.trim().chars().next().unwrap_or('#');
    let upper = first.to_ascii_uppercase();
    if upper.is_ascii_alphabetic() {
        upper.to_string()
    } else if first.is_alphabetic() {
        first.to_uppercase().next().unwrap_or('#').to_string()
    } else {
        "#".to_string()
    }
}

fn collect_lnks(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect_lnks(&path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            out.push(path);
        }
    }
}

pub fn scan_start_menu_apps(pinned: &[PinnedApp]) -> Vec<StartAppItem> {
    let mut roots = vec![PathBuf::from(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs",
    )];
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(
            Path::new(&appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    let mut lnks = Vec::new();
    for root in &roots {
        collect_lnks(root, 0, &mut lnks);
    }

    let pinned_set: HashSet<String> = pinned
        .iter()
        .map(|p| p.path.to_lowercase())
        .chain(pinned.iter().map(|p| p.name.to_lowercase()))
        .collect();

    let mut seen_names: HashSet<String> = HashSet::new();
    let mut items: Vec<StartAppItem> = Vec::new();

    for lnk in lnks {
        let name = lnk
            .file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        if !should_include_shortcut(&name) {
            continue;
        }
        let lower_name = name.to_lowercase();
        if !seen_names.insert(lower_name.clone()) {
            continue;
        }

        let launch_path = lnk.to_string_lossy().to_string();
        let target = resolve_lnk_target(&lnk).unwrap_or_default();
        let exe_path = if !target.is_empty() && Path::new(&target).exists() {
            target
        } else {
            launch_path.clone()
        };

        // Extract arrow-free icon from .lnk (custom icon location -> target exe -> clean image list), fallback to exe.
        let icon_data_uri = extract_icon_data_uri(&launch_path, None)
            .or_else(|| if exe_path != launch_path { extract_icon_data_uri(&exe_path, None) } else { None });

        let pinned_to_dock = pinned_set.contains(&exe_path.to_lowercase())
            || pinned_set.contains(&launch_path.to_lowercase())
            || pinned_set.contains(&lower_name);

        let category_letter = category_letter_for(&name);
        let id = format!(
            "start:{}",
            lower_name.replace(|c: char| !c.is_alphanumeric(), "_")
        );

        items.push(StartAppItem {
            id,
            name,
            launch_path,
            exe_path,
            icon_data_uri,
            category_letter,
            pinned_to_dock,
        });
    }

    items.sort_by(|a, b| {
        let a_hash = a.category_letter == "#";
        let b_hash = b.category_letter == "#";
        a_hash
            .cmp(&b_hash)
            .then(a.category_letter.cmp(&b.category_letter))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    items
}

pub fn launch_shortcut(path: &str) {
    if path.trim().is_empty() {
        return;
    }
    let _ = open::that(path);
}

pub fn open_user_folder(kind: &str) {
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let target = match kind {
        "downloads" => profile.map(|p| p.join("Downloads")),
        "documents" => profile.map(|p| p.join("Documents")),
        "pictures" => profile.map(|p| p.join("Pictures")),
        "explorer" => None,
        "taskmgr" => {
            let _ = open::that("taskmgr.exe");
            return;
        }
        "terminal" => {
            let wt = std::env::var_os("LOCALAPPDATA")
                .map(|l| PathBuf::from(l).join("Microsoft").join("WindowsApps").join("wt.exe"));
            if let Some(p) = wt {
                if p.exists() {
                    let _ = open::that(p);
                    return;
                }
            }
            let _ = open::that("cmd.exe");
            return;
        }
        _ => None,
    };

    if let Some(p) = target {
        let _ = open::that(p);
    } else {
        let _ = open::that("explorer.exe");
    }
}
