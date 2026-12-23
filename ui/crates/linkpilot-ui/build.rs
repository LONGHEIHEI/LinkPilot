//! Embeds the LinkPilot Windows icon into the UI executable.
//!
//! Windows resolves a desktop/Start Menu shortcut, taskbar button and Explorer
//! entry icon from the executable's `RT_GROUP_ICON`/`RT_ICON` resources. The
//! CPUI build is a plain Cargo binary (unlike the legacy Wails build, which
//! generated a `.syso`), so without this build script `linkpilot-ui.exe` has no
//! icon resource and Windows keeps showing a generic or stale cached icon. The
//! resource is compiled from the same master `desktop/build/windows/icon.ico`
//! that the NSIS installer and uninstaller embed.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const ICON_RELATIVE_PATH: &str = "../../../desktop/build/windows/icon.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON_RELATIVE_PATH}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env != "msvc" {
        println!(
            "cargo:warning=linkpilot-ui: skipping Windows icon resource for non-MSVC target env {target_env:?}"
        );
        return;
    }

    let manifest_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by Cargo"),
    );
    let icon_path = manifest_dir.join(ICON_RELATIVE_PATH);
    if !icon_path.is_file() {
        panic!(
            "linkpilot-ui: Windows icon source is missing: {}",
            icon_path.display()
        );
    }

    let rc_exe = match find_rc() {
        Some(path) => path,
        None => {
            let host = env::var("HOST").unwrap_or_default();
            if !host.contains("windows") {
                println!(
                    "cargo:warning=linkpilot-ui: rc.exe is unavailable on this cross-compilation host; linkpilot-ui.exe will not embed desktop/build/windows/icon.ico"
                );
                return;
            }
            panic!(
                "linkpilot-ui: cannot find Windows SDK rc.exe to embed desktop/build/windows/icon.ico (host={host}); install the Windows SDK or set RC to rc.exe"
            );
        }
    };

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let rc_path = out_dir.join("linkpilot-icon.rc");
    let res_path = out_dir.join("linkpilot-icon.res");
    // The resource ID is 1 to match the legacy `.syso`/NSIS master icon ID.
    // rc.exe expands C-style escapes inside quoted strings, so a literal
    // Windows path containing segments such as `\a` must use doubled
    // backslashes (or forward slashes) to remain a valid file path.
    let rc_icon_path = icon_path.display().to_string().replace('\\', "/");
    let rc_source = ["1 ICON \"", &rc_icon_path, "\"\n"].concat();
    fs::write(&rc_path, rc_source)
        .unwrap_or_else(|error| panic!("linkpilot-ui: write {}: {error}", rc_path.display()));

    let output = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .output()
        .unwrap_or_else(|error| panic!("linkpilot-ui: run {}: {error}", rc_exe.display()));
    if !output.status.success() {
        panic!(
            "linkpilot-ui: {} failed to compile {} (status {}): {}{}",
            rc_exe.display(),
            icon_path.display(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // Only binaries need the resource; tests and libraries do not link it.
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn find_rc() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("RC").filter(|value| !value.is_empty()) {
        let explicit = PathBuf::from(explicit);
        if explicit.is_file() {
            return Some(explicit);
        }
    }
    if let Some(path_env) = env::var_os("PATH") {
        for dir in env::split_paths(&path_env) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    find_sdk_rc()
}

fn find_sdk_rc() -> Option<PathBuf> {
    let host_arch = host_arch_dir();
    let mut roots: Vec<PathBuf> = Vec::new();
    for key in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
        if let Some(root) = env::var_os(key) {
            let root = PathBuf::from(root);
            if !root.as_os_str().is_empty() && !roots.contains(&root) {
                roots.push(root);
            }
        }
    }

    for root in roots {
        let bin = root.join("Windows Kits").join("10").join("bin");
        let entries = match fs::read_dir(&bin) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        let mut versions: Vec<(Vec<u32>, PathBuf)> = entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                if !path.is_dir() {
                    return None;
                }
                let name = path.file_name()?.to_str()?;
                let parts: Option<Vec<u32>> =
                    name.split('.').map(|part| part.parse().ok()).collect();
                Some((parts?, path))
            })
            .collect();
        versions.sort_by(|left, right| right.0.cmp(&left.0));
        for (_, version_dir) in versions {
            for arch in [host_arch, Some("x64"), Some("x86")].into_iter().flatten() {
                let candidate = version_dir.join(arch).join("rc.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn host_arch_dir() -> Option<&'static str> {
    let host = env::var("HOST").ok()?;
    match host.split('-').next()? {
        "x86_64" => Some("x64"),
        "aarch64" => Some("arm64"),
        "i686" | "i586" => Some("x86"),
        _ => None,
    }
}
