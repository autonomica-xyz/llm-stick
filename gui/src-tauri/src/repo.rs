use crate::error::{AppError, Result};
use std::env;
use std::path::{Path, PathBuf};

pub fn find_repo_root() -> Result<PathBuf> {
    if let Ok(p) = env::var("LLM_STICK_ROOT") {
        let path = PathBuf::from(p);
        if is_repo(&path) {
            return Ok(path);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.to_path_buf());
        }
    }
    for start in candidates {
        let mut cur = start;
        for _ in 0..8 {
            if is_repo(&cur) {
                return Ok(cur);
            }
            if !cur.pop() {
                break;
            }
        }
    }
    Err(AppError::msg(
        "Could not find the llm-stick repository (stick/build.sh). Run the app from a checkout, or set LLM_STICK_ROOT.",
    ))
}

pub fn is_repo(path: &Path) -> bool {
    path.join("stick/build.sh").is_file() && path.join("stick/write-usb.sh").is_file()
}

pub fn default_image_path(root: &Path, profile_id: &str) -> PathBuf {
    match profile_id {
        "ram16" | "ram24" => root.join("out/llm-stick-16g.img"),
        "ram32_q4" => root.join("out/llm-stick-32g.img"),
        "gemma4" => root.join("out/gemma4.img"),
        "toy" => root.join("out/tiny.img"),
        _ => root.join("out/llm-stick.img"),
    }
}

pub fn can_build_here() -> bool {
    cfg!(target_os = "linux")
        && Path::new("/usr/lib/shim/shimx64.efi.dualsigned").is_file()
        && which("mformat")
        && which("sgdisk")
}

fn which(name: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|p| p.join(name).is_file()))
        .unwrap_or(false)
}
