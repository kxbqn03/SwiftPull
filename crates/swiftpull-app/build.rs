use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/swiftpull.rc");
    println!("cargo:rerun-if-changed=assets/swiftpull.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_file = manifest_dir.join("assets").join("swiftpull.rc");
    let ico_file = manifest_dir.join("assets").join("swiftpull.ico");

    if !rc_file.is_file() || !ico_file.is_file() {
        panic!(
            "Missing Windows icon resources: {} / {}",
            rc_file.display(),
            ico_file.display()
        );
    }

    let rc_exe = find_rc_exe().expect(
        "Failed to locate rc.exe on PATH or in Windows Kits 10 bin directories",
    );

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res_file = out_dir.join("swiftpull.res");

    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .unwrap_or_else(|e| panic!("Failed to spawn {}: {e}", rc_exe.display()));

    if !status.success() {
        panic!(
            "rc.exe failed with status {status} while compiling {}",
            rc_file.display()
        );
    }

    println!(
        "cargo:rustc-link-arg-bin=swiftpull-app={}",
        res_file.display()
    );
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = std::fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_dir())
        .collect();
    versions.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

    for arch in ["x64", "arm64", "x86"] {
        for ver in &versions {
            let candidate = ver.join(arch).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}
