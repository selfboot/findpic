use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::{
    config::index_cache_path,
    error::{AppError, AppResult},
    fingerprint::{is_supported_image, load_image},
    model::{INDEX_VERSION, IndexSummary, IndexedImage, PersistentIndex},
    opencv_match::build_orb_index,
};

struct UpdateJob {
    path: PathBuf,
    relative_path: String,
    file_size: u64,
    modified_unix: u64,
}

pub fn load_cached_index(source_root: &Path) -> AppResult<Option<PersistentIndex>> {
    let cache_path = index_cache_path(source_root)?;
    if !cache_path.exists() {
        return Ok(None);
    }

    let bytes = fs::read(&cache_path)?;
    let index: PersistentIndex = match serde_json::from_slice(&bytes) {
        Ok(index) => index,
        Err(_) => {
            fs::remove_file(&cache_path).ok();
            return Ok(None);
        }
    };
    if index.version != INDEX_VERSION {
        fs::remove_file(&cache_path).ok();
        return Ok(None);
    }
    Ok(Some(index))
}

pub fn sync_index(
    source_root: &Path,
    recursive: bool,
    progress: &mut dyn FnMut(String),
) -> AppResult<(PersistentIndex, IndexSummary)> {
    if !source_root.exists() || !source_root.is_dir() {
        return Err(AppError::MissingPath(source_root.to_path_buf()));
    }

    let canonical_root = source_root.canonicalize()?;
    let cache_path = index_cache_path(&canonical_root)?;
    let cache_exists = cache_path.exists();
    let previous = load_cached_index(&canonical_root)?.unwrap_or(PersistentIndex {
        version: INDEX_VERSION,
        source_root: canonical_root.clone(),
        recursive,
        built_at_unix: 0,
        images: Vec::new(),
    });

    let existing: HashMap<PathBuf, IndexedImage> = previous
        .images
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let previous_count = existing.len();

    let mut walker = WalkDir::new(&canonical_root);
    if !recursive {
        walker = walker.max_depth(1);
    }

    let mut images = Vec::new();
    let mut reused_count = 0usize;
    let mut skipped_count = 0usize;
    let mut processed_files = 0usize;
    let mut seen_existing_paths = 0usize;
    let mut update_jobs = Vec::new();

    progress(format!(
        "开始扫描素材目录: {}",
        canonical_root.to_string_lossy()
    ));
    if cache_exists && previous_count == 0 {
        progress("检测到旧版或不可用索引缓存，本次将重建 OpenCV 特征库。".to_string());
    } else if previous_count > 0 {
        progress(format!(
            "发现可用 OpenCV 特征缓存，共 {} 张图片，正在检查是否需要更新。",
            previous_count
        ));
    }

    for entry in walker.into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }

        let path = entry.path().to_path_buf();
        if !is_supported_image(&path) {
            continue;
        }

        processed_files += 1;
        let metadata = match entry.metadata() {
            Ok(meta) => meta,
            Err(error) => {
                skipped_count += 1;
                progress(format!("跳过 {}: {}", path.to_string_lossy(), error));
                continue;
            }
        };

        let modified_unix = metadata
            .modified()
            .ok()
            .and_then(unix_timestamp)
            .unwrap_or(0);

        if let Some(old) = existing.get(&path)
            && old.file_size == metadata.len()
            && old.modified_unix == modified_unix
            && old.orb.has_descriptors()
        {
            reused_count += 1;
            seen_existing_paths += 1;
            images.push(old.clone());
        } else {
            update_jobs.push(UpdateJob {
                relative_path: path
                    .strip_prefix(&canonical_root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .to_string(),
                path,
                file_size: metadata.len(),
                modified_unix,
            });
        }

        if processed_files % 25 == 0 {
            progress(format!(
                "目录扫描中：已检查 {processed_files} 个文件，复用 {reused_count}，待更新 {}。",
                update_jobs.len()
            ));
        }
    }

    if !update_jobs.is_empty() {
        progress(format!(
            "开始提取 OpenCV ORB 特征：{} 张图片需要更新。",
            update_jobs.len()
        ));
    }

    let extracted: Vec<_> = update_jobs
        .par_iter()
        .map(|job| build_index_entry(job))
        .collect();

    let mut updated_count = 0usize;
    for result in extracted {
        match result {
            Ok(entry) => {
                if existing.contains_key(&entry.path) {
                    seen_existing_paths += 1;
                }
                updated_count += 1;
                images.push(entry);
            }
            Err((path, error)) => {
                skipped_count += 1;
                progress(format!(
                    "跳过不可读取文件 {}: {}",
                    path.to_string_lossy(),
                    error
                ));
            }
        }
    }

    images.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    let built_at_unix = unix_timestamp(SystemTime::now()).unwrap_or(0);
    let index = PersistentIndex {
        version: INDEX_VERSION,
        source_root: canonical_root.clone(),
        recursive,
        built_at_unix,
        images,
    };

    let removed_count = previous_count.saturating_sub(seen_existing_paths);
    let bytes = serde_json::to_vec(&index)?;
    fs::write(&cache_path, bytes)?;

    let summary = IndexSummary {
        source_root: canonical_root,
        cache_path,
        image_count: index.images.len(),
        reused_count,
        updated_count,
        removed_count,
        skipped_count,
        built_at_unix,
    };

    progress(format!(
        "OpenCV 特征索引完成：{} 张图片，复用 {}，更新 {}，跳过 {}。",
        summary.image_count, summary.reused_count, summary.updated_count, summary.skipped_count
    ));

    Ok((index, summary))
}

fn build_index_entry(job: &UpdateJob) -> Result<IndexedImage, (PathBuf, AppError)> {
    let image = load_image(&job.path).map_err(|error| (job.path.clone(), error))?;
    let (original_width, original_height, orb) =
        build_orb_index(&image).map_err(|error| (job.path.clone(), error))?;

    Ok(IndexedImage {
        relative_path: job.relative_path.clone(),
        path: job.path.clone(),
        file_size: job.file_size,
        modified_unix: job.modified_unix,
        original_width,
        original_height,
        orb,
    })
}

fn unix_timestamp(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::load_cached_index;
    use crate::config::index_cache_path;

    #[test]
    fn ignores_old_schema_cache_and_deletes_file() {
        let temp_root = make_temp_dir("findpic-index-cache");
        let source_root = temp_root.join("source");
        fs::create_dir_all(&source_root).unwrap();

        let cache_dir = temp_root.join("cache");
        fs::create_dir_all(&cache_dir).unwrap();
        unsafe {
            std::env::set_var("FINDPIC_DATA_DIR", &cache_dir);
        }

        let cache_path = index_cache_path(&source_root).unwrap();
        fs::write(
            &cache_path,
            r#"{
  "version": 2,
  "source_root": "/tmp/old",
  "recursive": true,
  "built_at_unix": 0,
  "images": [
    {
      "path": "/tmp/old/a.jpg",
      "relative_path": "a.jpg",
      "file_size": 1,
      "modified_unix": 0,
      "fingerprint": {
        "width": 10,
        "height": 10,
        "ahash": 0,
        "dhash": 0,
        "histogram": []
      }
    }
  ]
}"#,
        )
        .unwrap();

        let loaded = load_cached_index(&source_root).unwrap();
        assert!(loaded.is_none());
        assert!(!cache_path.exists());

        fs::remove_dir_all(&temp_root).ok();
    }

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{nonce}"));
        fs::create_dir_all(&path).unwrap();
        path
    }
}
