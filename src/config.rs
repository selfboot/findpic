use std::{
    env, fs,
    path::{Path, PathBuf},
};

use directories::ProjectDirs;

use crate::error::{AppError, AppResult};

const QUALIFIER: &str = "com";
const ORGANIZATION: &str = "findpic";
const APPLICATION: &str = "FindPicDesktop";

fn project_dirs() -> AppResult<ProjectDirs> {
    ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
        .ok_or_else(|| AppError::InvalidInput("无法确定应用配置目录".to_string()))
}

fn ensure_dir(path: PathBuf) -> AppResult<PathBuf> {
    fs::create_dir_all(&path)?;
    Ok(path)
}

pub fn app_data_dir() -> AppResult<PathBuf> {
    if let Some(path) = env::var_os("FINDPIC_DATA_DIR") {
        return ensure_dir(PathBuf::from(path));
    }
    ensure_dir(project_dirs()?.data_dir().to_path_buf())
}

pub fn index_cache_path(source_root: &Path) -> AppResult<PathBuf> {
    let root = source_root
        .canonicalize()
        .unwrap_or_else(|_| source_root.to_path_buf());
    let digest = blake3::hash(root.to_string_lossy().as_bytes())
        .to_hex()
        .to_string();
    Ok(app_data_dir()?.join(format!("index-{digest}.json")))
}
