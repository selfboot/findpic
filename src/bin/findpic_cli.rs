#![allow(dead_code)]

use std::{
    env,
    io::{self, Read},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};

#[path = "../config.rs"]
mod config;
#[path = "../error.rs"]
mod error;
#[path = "../fingerprint.rs"]
mod fingerprint;
#[path = "../indexer.rs"]
mod indexer;
#[path = "../model.rs"]
mod model;
#[path = "../opencv_match.rs"]
mod opencv_match;
#[path = "../search.rs"]
mod search;
#[path = "../segment.rs"]
mod segment;

use error::{AppError, AppResult};
use model::{SearchOptions, SearchOutcome};
use search::run_search;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchRequest {
    source_folder: String,
    query_images: Vec<String>,
    recursive: bool,
    min_score: f32,
    max_results: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResponse {
    success: bool,
    outcome: SearchOutcome,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> AppResult<()> {
    match env::args().nth(1).as_deref() {
        Some("search") => search_command(),
        Some(other) => Err(AppError::InvalidInput(format!("不支持的命令: {other}"))),
        None => Err(AppError::InvalidInput(
            "缺少命令，请使用 `search`".to_string(),
        )),
    }
}

fn search_command() -> AppResult<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    if input.trim().is_empty() {
        return Err(AppError::InvalidInput("缺少 JSON 输入".to_string()));
    }

    let request: SearchRequest = serde_json::from_str(&input)?;
    if request.source_folder.trim().is_empty() {
        return Err(AppError::InvalidInput("sourceFolder 不能为空".to_string()));
    }

    let query_images: Vec<PathBuf> = request
        .query_images
        .into_iter()
        .filter(|path| !path.trim().is_empty())
        .map(PathBuf::from)
        .collect();

    let source_root = PathBuf::from(request.source_folder);
    let options = SearchOptions {
        min_score: request.min_score.clamp(0.5, 0.98),
        max_results: request.max_results.clamp(5, 500),
    };

    let mut logger = |message: String| {
        eprintln!("{message}");
    };

    let outcome = run_search(
        &source_root,
        &query_images,
        request.recursive,
        &options,
        &mut logger,
    )?;

    let response = SearchResponse {
        success: true,
        outcome,
    };
    serde_json::to_writer(io::stdout(), &response)?;
    Ok(())
}
