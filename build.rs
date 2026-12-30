use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path) = Command::new("rc.exe").arg("/?").output() {
        if path.status.success() || !path.stdout.is_empty() || !path.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(kits_bin) {
        for entry in entries.flatten() {
            let p = entry.path().join("x64").join("rc.exe");
            if p.is_file() {
                candidates.push(p);
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/vela.manifest");
    println!("cargo:rerun-if-changed=assets/vela.rc");
    println!("cargo:rerun-if-changed=assets/vela.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let assets_dir = manifest_dir.join("assets");
        let manifest = assets_dir.join("vela.manifest");

        // Embed PerMonitorV2 DPI-awareness manifest directly via MSVC linker.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );

        // Compile and link application icon + PE VersionInfo when Windows SDK rc.exe is present.
        if let Some(rc_exe) = find_rc_exe() {
            let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
            let rc_file = assets_dir.join("vela.rc");
            let res_file = out_dir.join("vela.res");
            let status = Command::new(&rc_exe)
                .args(["/nologo", "/fo"])
                .arg(&res_file)
                .arg(&rc_file)
                .current_dir(&assets_dir)
                .status();
            if let Ok(st) = status {
                if st.success() && res_file.is_file() {
                    println!("cargo:rustc-link-arg-bins={}", res_file.display());
                } else {
                    println!("cargo:warning=rc.exe failed to compile vela.rc; exe icon skipped");
                }
            }
        } else {
            println!("cargo:warning=Windows SDK rc.exe not found; exe icon/version resource skipped");
        }
    }
}
