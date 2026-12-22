//! Unit tests for IPC client resolution, settings, routing and system helpers.

use super::*;
use std::fs;

struct TempTree(PathBuf);

impl TempTree {
    fn new(label: &str) -> Self {
        let unique = format!(
            "linkpilot-ipc-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn candidates_cover_installer_sibling_and_dev_layouts() {
    let tree = TempTree::new("candidates");
    let name = backend_exe_name();
    let exe = tree.0.join("install").join("linkpilot-ui.exe");
    let manifest = tree
        .0
        .join("repo")
        .join("ui")
        .join("crates")
        .join("linkpilot-ipc");
    let cwd = tree.0.join("repo");
    let candidates = backend_candidates(Some(&exe), Some(&manifest), Some(&cwd));
    // Installer sibling comes first.
    assert_eq!(candidates[0], tree.0.join("install").join(name));
    assert!(candidates.contains(&exe.parent().unwrap().join("backend").join(name)));
    assert!(candidates.contains(&tree.0.join("repo").join("desktop").join("bin").join(name)));
    assert!(candidates.contains(
        &tree
            .0
            .join("repo")
            .join("ui")
            .join("target")
            .join("release")
            .join(name)
    ));
    assert!(candidates.contains(&cwd.join(name)));
    // De-duplicated.
    let mut unique = candidates.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), candidates.len());
}

#[test]
fn override_wins_and_missing_override_is_reported_alone() {
    let tree = TempTree::new("override");
    let name = backend_exe_name();
    let sibling = tree.0.join(name);
    fs::write(&sibling, b"stub").unwrap();
    let override_path = tree.0.join("custom-backend.exe");
    fs::write(&override_path, b"stub").unwrap();

    let resolved = resolve_backend(
        Some(override_path.as_os_str()),
        Some(&tree.0.join("linkpilot-ui.exe")),
        None,
        None,
    )
    .unwrap();
    assert_eq!(resolved, override_path);

    let missing = tree.0.join("missing-backend.exe");
    let error = resolve_backend(
        Some(missing.as_os_str()),
        Some(&tree.0.join("linkpilot-ui.exe")),
        None,
        None,
    )
    .unwrap_err();
    match error {
        IpcError::BackendNotFound { searched } => {
            assert_eq!(searched, vec![missing.display().to_string()]);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn resolution_order_prefers_sibling_then_subdir_then_repo() {
    let tree = TempTree::new("order");
    let name = backend_exe_name();
    let exe = tree.0.join("install").join("linkpilot-ui.exe");
    let sibling = tree.0.join("install").join(name);
    fs::create_dir_all(sibling.parent().unwrap()).unwrap();
    fs::write(&sibling, b"stub").unwrap();
    let subdir = tree.0.join("repo").join("desktop").join("bin").join(name);
    fs::create_dir_all(subdir.parent().unwrap()).unwrap();
    let manifest = tree
        .0
        .join("repo")
        .join("ui")
        .join("crates")
        .join("linkpilot-ipc");

    let resolved = resolve_backend(None, Some(&exe), Some(&manifest), None).unwrap();
    assert_eq!(resolved, sibling);

    fs::remove_file(&sibling).unwrap();
    let subdir_file = tree.0.join("install").join("backend").join(name);
    fs::create_dir_all(subdir_file.parent().unwrap()).unwrap();
    fs::write(&subdir_file, b"stub").unwrap();
    let resolved = resolve_backend(None, Some(&exe), Some(&manifest), None).unwrap();
    assert_eq!(resolved, subdir_file);

    fs::remove_file(&subdir_file).unwrap();
    fs::write(&subdir, b"stub").unwrap();
    let resolved = resolve_backend(None, Some(&exe), Some(&manifest), None).unwrap();
    assert_eq!(resolved, subdir);
}

#[test]
fn cwd_layout_and_missing_report_searched_paths() {
    let tree = TempTree::new("missing");
    let name = backend_exe_name();
    let cwd = tree.0.join("work");
    fs::create_dir_all(&cwd).unwrap();
    let error = resolve_backend(None, None, None, Some(&cwd)).unwrap_err();
    match error {
        IpcError::BackendNotFound { searched } => {
            assert!(searched.contains(&cwd.join(name).display().to_string()));
            assert!(searched.contains(
                &cwd.join("desktop")
                    .join("bin")
                    .join(name)
                    .display()
                    .to_string()
            ));
            assert!(!searched.is_empty());
        }
        other => panic!("unexpected error: {other:?}"),
    }
    let nested = cwd.join("desktop").join("bin").join(name);
    fs::create_dir_all(nested.parent().unwrap()).unwrap();
    fs::write(&nested, b"stub").unwrap();
    let resolved = resolve_backend(None, None, None, Some(&cwd)).unwrap();
    assert_eq!(resolved, nested);
}
