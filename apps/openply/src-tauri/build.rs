use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    emit_build_metadata();
    // Tauri links its default manifest only into application binaries. Supply the same manifest
    // to tests as well, or Common Controls v6 makes them fail before the test harness starts.
    let attributes = tauri_build::Attributes::new()
        .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
    #[cfg(target_os = "windows")]
    embed_resource::compile_for_everything("windows-app-manifest.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}

fn emit_build_metadata() {
    for var in [
        "OPENPLY_GIT_SHA",
        "OPENPLY_GIT_BRANCH",
        "OPENPLY_GIT_COMMIT_DATE",
        "OPENPLY_GIT_DIRTY",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    if let Some(git_dir) = resolve_git_dir(&manifest_dir) {
        let head = git_dir.join("HEAD");
        if head.is_file() {
            println!("cargo:rerun-if-changed={}", head.display());
            if let Ok(contents) = std::fs::read_to_string(&head)
                && let Some(ref_path) = contents.trim().strip_prefix("ref: ")
            {
                let full_ref = git_dir.join(ref_path.trim());
                if full_ref.is_file() {
                    println!("cargo:rerun-if-changed={}", full_ref.display());
                }
            }
        }
        let packed = git_dir.join("packed-refs");
        if packed.is_file() {
            println!("cargo:rerun-if-changed={}", packed.display());
        }
    }

    let explicit_sha = non_empty_env("OPENPLY_GIT_SHA");
    let sha = explicit_sha
        .clone()
        .or_else(|| git_output(&manifest_dir, &["rev-parse", "HEAD"]))
        .unwrap_or_default();
    let short_sha: String = sha.chars().take(7).collect();

    let branch = non_empty_env("OPENPLY_GIT_BRANCH")
        .or_else(|| {
            git_output(&manifest_dir, &["rev-parse", "--abbrev-ref", "HEAD"])
                .filter(|name| name != "HEAD")
        })
        .unwrap_or_default();

    let commit_date = non_empty_env("OPENPLY_GIT_COMMIT_DATE")
        .or_else(|| git_output(&manifest_dir, &["show", "-s", "--format=%cI", "HEAD"]))
        .unwrap_or_default();

    let dirty = if explicit_sha.is_some() {
        non_empty_env("OPENPLY_GIT_DIRTY").unwrap_or_else(|| "false".to_string())
    } else {
        match git_output(&manifest_dir, &["status", "--porcelain"]) {
            Some(status) if !status.is_empty() => "true".to_string(),
            _ => "false".to_string(),
        }
    };

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    println!("cargo:rustc-env=OPENPLY_GIT_SHA={sha}");
    println!("cargo:rustc-env=OPENPLY_GIT_SHORT_SHA={short_sha}");
    println!("cargo:rustc-env=OPENPLY_GIT_BRANCH={branch}");
    println!("cargo:rustc-env=OPENPLY_GIT_COMMIT_DATE={commit_date}");
    println!("cargo:rustc-env=OPENPLY_GIT_DIRTY={dirty}");
    println!("cargo:rustc-env=OPENPLY_TARGET_OS={target_os}");
    println!("cargo:rustc-env=OPENPLY_TARGET_ARCH={target_arch}");
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn git_output(cwd: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn resolve_git_dir(cwd: &Path) -> Option<PathBuf> {
    let raw = git_output(cwd, &["rev-parse", "--git-dir"])?;
    let path = PathBuf::from(&raw);
    Some(if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    })
}
