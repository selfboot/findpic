use std::path::PathBuf;

use image::DynamicImage;
use serde::{Deserialize, Serialize};

pub const INDEX_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenCvPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrbFeatureIndex {
    pub work_width: u32,
    pub work_height: u32,
    pub aspect_ratio: f32,
    pub descriptor_cols: usize,
    pub keypoints: Vec<OpenCvPoint>,
    pub descriptors: Vec<u8>,
}

impl OrbFeatureIndex {
    pub fn keypoint_count(&self) -> usize {
        self.keypoints.len()
    }

    pub fn has_descriptors(&self) -> bool {
        self.descriptor_cols > 0
            && !self.keypoints.is_empty()
            && self.descriptors.len() == self.keypoint_count() * self.descriptor_cols
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedImage {
    pub path: PathBuf,
    pub relative_path: String,
    pub file_size: u64,
    pub modified_unix: u64,
    pub original_width: u32,
    pub original_height: u32,
    pub orb: OrbFeatureIndex,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistentIndex {
    pub version: u32,
    pub source_root: PathBuf,
    pub recursive: bool,
    pub built_at_unix: u64,
    pub images: Vec<IndexedImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexSummary {
    pub source_root: PathBuf,
    pub cache_path: PathBuf,
    pub image_count: usize,
    pub reused_count: usize,
    pub updated_count: usize,
    pub removed_count: usize,
    pub skipped_count: usize,
    pub built_at_unix: u64,
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub min_score: f32,
    pub max_results: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn area(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    pub fn intersection_area(&self, other: &Rect) -> u64 {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(other.x.saturating_add(other.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(other.y.saturating_add(other.height));

        if right <= left || bottom <= top {
            0
        } else {
            (right - left) as u64 * (bottom - top) as u64
        }
    }

    pub fn overlap_ratio(&self, other: &Rect) -> f32 {
        let intersection = self.intersection_area(other) as f32;
        let base = self.area().min(other.area()).max(1) as f32;
        intersection / base
    }
}

#[derive(Debug, Clone)]
pub struct CandidateSegment {
    pub query_image: PathBuf,
    pub label: String,
    pub rect: Rect,
    pub image: DynamicImage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRecord {
    pub query_image: PathBuf,
    pub segment_label: String,
    pub segment_rect: Rect,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub candidate_path: PathBuf,
    pub candidate_relative_path: String,
    pub best_score: f32,
    pub total_score: f32,
    pub match_count: usize,
    pub matches: Vec<MatchRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchReport {
    pub source_root: PathBuf,
    pub query_images: Vec<PathBuf>,
    pub segment_count: usize,
    pub results: Vec<SearchResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchOutcome {
    pub index_summary: IndexSummary,
    pub report: SearchReport,
}
