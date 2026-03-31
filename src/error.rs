use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),
    #[error("读取图片失败: {0}")]
    Image(#[from] image::ImageError),
    #[error("JSON 处理失败: {0}")]
    Json(#[from] serde_json::Error),
    #[error("CSV 处理失败: {0}")]
    Csv(#[from] csv::Error),
    #[error("OpenCV 处理失败: {0}")]
    OpenCv(#[from] opencv::Error),
    #[error("遍历目录失败: {0}")]
    Walkdir(#[from] walkdir::Error),
    #[error("路径不存在或不可访问: {0}")]
    MissingPath(PathBuf),
    #[error("{0}")]
    InvalidInput(String),
}

pub type AppResult<T> = Result<T, AppError>;
