use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rayon::prelude::*;

use crate::{
    error::{AppError, AppResult},
    indexer::sync_index,
    model::{MatchRecord, SearchOptions, SearchOutcome, SearchReport, SearchResult},
    opencv_match::{FeatureMatchEvidence, best_orb_match, build_query_variants},
    segment::generate_segments,
};

const OVERLAP_DEDUP_RATIO: f32 = 0.72;
const STRONG_TIE_SCORE: f32 = 0.88;
const STRONG_TIE_GAP: f32 = 0.03;
const CANDIDATE_SHORTLIST_LIMIT: usize = 24;

pub fn run_search(
    source_root: &Path,
    query_images: &[PathBuf],
    recursive: bool,
    options: &SearchOptions,
    progress: &mut dyn FnMut(String),
) -> AppResult<SearchOutcome> {
    if query_images.is_empty() {
        return Err(AppError::InvalidInput("请至少添加一张待查图片".to_string()));
    }

    let (index, index_summary) = sync_index(source_root, recursive, progress)?;
    if index.images.is_empty() {
        return Err(AppError::InvalidInput(format!(
            "图片文件夹里没有可用图片，无法开始查找。当前检查到 {} 张可用图片，请确认文件夹中包含 jpg、png、webp、tiff 等图片文件。",
            index_summary.image_count
        )));
    }

    let mut segment_count = 0usize;
    let mut aggregate: HashMap<PathBuf, SearchAccumulator> = HashMap::new();

    for query_image in query_images {
        let segments = generate_segments(query_image)?;
        let total_segments = segments.len();
        progress(format!(
            "正在识别 {}，找到 {} 个候选区域。",
            query_image.to_string_lossy(),
            total_segments
        ));

        for (segment_index, segment) in segments.into_iter().enumerate() {
            segment_count += 1;
            progress(format!(
                "正在比对区域 {}/{}：{}",
                segment_index + 1,
                total_segments,
                segment.label
            ));

            let query_variants = build_query_variants(&segment.image)?;
            if query_variants.is_empty() {
                progress(format!("区域 {} 特征不足，已跳过。", segment.label));
                continue;
            }

            let evaluated: Vec<_> = index
                .images
                .par_iter()
                .map(|candidate| {
                    best_orb_match(&query_variants, candidate).map(|evidence| (candidate, evidence))
                })
                .collect();

            let mut verified = Vec::new();
            for result in evaluated {
                let (candidate, evidence) = result?;
                let Some(evidence) = evidence else {
                    continue;
                };
                if evidence.score < options.min_score {
                    continue;
                }

                verified.push((candidate, evidence));
            }

            if verified.is_empty() {
                progress(format!("区域 {} 未找到通过几何验证的原图。", segment.label));
                continue;
            }

            verified.sort_by(|left, right| compare_evidence(&right.1, &left.1));
            verified.truncate(CANDIDATE_SHORTLIST_LIMIT);
            progress(format!(
                "区域 {} 完成 OpenCV 比对，命中 {} 张候选图。",
                segment.label,
                verified.len()
            ));

            let best_score = verified[0].1.score;
            for (rank, (candidate, evidence)) in verified.into_iter().enumerate() {
                let keep = rank == 0
                    || (evidence.score >= STRONG_TIE_SCORE
                        && best_score - evidence.score <= STRONG_TIE_GAP);
                if !keep {
                    continue;
                }

                let entry =
                    aggregate
                        .entry(candidate.path.clone())
                        .or_insert_with(|| SearchAccumulator {
                            candidate_path: candidate.path.clone(),
                            candidate_relative_path: candidate.relative_path.clone(),
                            matches: Vec::new(),
                        });

                insert_match(
                    entry,
                    MatchRecord {
                        query_image: segment.query_image.clone(),
                        segment_label: segment.label.clone(),
                        segment_rect: segment.rect,
                        score: evidence.score,
                    },
                );
            }
        }
    }

    let mut results: Vec<_> = aggregate
        .into_values()
        .map(|mut entry| {
            entry
                .matches
                .sort_by(|left, right| right.score.total_cmp(&left.score));
            let best_score = entry
                .matches
                .iter()
                .map(|item| item.score)
                .fold(0.0f32, f32::max);
            let total_score = entry.matches.iter().map(|item| item.score).sum::<f32>();

            SearchResult {
                candidate_path: entry.candidate_path,
                candidate_relative_path: entry.candidate_relative_path,
                best_score,
                total_score,
                match_count: entry.matches.len(),
                matches: entry.matches,
            }
        })
        .collect();

    results.sort_by(|left, right| {
        let left_avg = left.total_score / left.match_count.max(1) as f32;
        let right_avg = right.total_score / right.match_count.max(1) as f32;
        right
            .best_score
            .total_cmp(&left.best_score)
            .then_with(|| right_avg.total_cmp(&left_avg))
            .then_with(|| right.match_count.cmp(&left.match_count))
            .then_with(|| right.total_score.total_cmp(&left.total_score))
            .then_with(|| {
                left.candidate_relative_path
                    .cmp(&right.candidate_relative_path)
            })
    });
    results.truncate(options.max_results);

    progress(format!(
        "查找完成：共识别 {} 个区域，返回 {} 张图片。",
        segment_count,
        results.len()
    ));

    Ok(SearchOutcome {
        index_summary,
        report: SearchReport {
            source_root: index.source_root,
            query_images: query_images.to_vec(),
            segment_count,
            results,
        },
    })
}

fn compare_evidence(
    left: &FeatureMatchEvidence,
    right: &FeatureMatchEvidence,
) -> std::cmp::Ordering {
    left.score
        .total_cmp(&right.score)
        .then_with(|| left.inliers.cmp(&right.inliers))
        .then_with(|| left.good_matches.cmp(&right.good_matches))
}

fn insert_match(entry: &mut SearchAccumulator, record: MatchRecord) {
    if let Some(existing) = entry.matches.iter_mut().find(|current| {
        current.query_image == record.query_image
            && current.segment_rect.overlap_ratio(&record.segment_rect) >= OVERLAP_DEDUP_RATIO
    }) {
        if record.score > existing.score {
            *existing = record;
        }
        return;
    }

    entry.matches.push(record);
}

struct SearchAccumulator {
    candidate_path: PathBuf,
    candidate_relative_path: String,
    matches: Vec<MatchRecord>,
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use image::{DynamicImage, ImageBuffer, Rgb, RgbImage, imageops};

    use super::run_search;
    use crate::model::SearchOptions;

    #[test]
    fn search_returns_originals_from_horizontal_collage() {
        let temp_root = make_temp_dir("findpic-search");
        let source_dir = temp_root.join("source");
        fs::create_dir_all(&source_dir).unwrap();

        let first = pattern_image(360, 260, Pattern::CheckerRed);
        let second = pattern_image(360, 260, Pattern::StripesGreen);
        let third = pattern_image(360, 260, Pattern::DiagonalBlue);
        let distractor_a = pattern_image(360, 260, Pattern::BandsPurple);
        let distractor_b = pattern_image(360, 260, Pattern::CrossYellow);

        let originals = [
            ("first.png", first.clone()),
            ("second.png", second.clone()),
            ("third.png", third.clone()),
        ];
        for (name, image) in originals.iter().chain(
            [
                ("distractor-a.png", distractor_a),
                ("distractor-b.png", distractor_b),
            ]
            .iter(),
        ) {
            image.save(source_dir.join(name)).unwrap();
        }

        let collage = concat_horizontal(&[first, second, third]);
        let query_path = temp_root.join("query.png");
        collage.save(&query_path).unwrap();

        let cache_dir = temp_root.join("cache");
        fs::create_dir_all(&cache_dir).unwrap();
        unsafe {
            std::env::set_var("FINDPIC_DATA_DIR", &cache_dir);
        }

        let options = SearchOptions {
            min_score: 0.70,
            max_results: 6,
        };
        let mut progress = |_message: String| {};
        let outcome = run_search(
            &source_dir,
            std::slice::from_ref(&query_path),
            false,
            &options,
            &mut progress,
        )
        .unwrap();

        let top_three: HashSet<_> = outcome
            .report
            .results
            .iter()
            .take(3)
            .map(|result| result.candidate_relative_path.clone())
            .collect();

        assert_eq!(top_three.len(), 3);
        assert!(top_three.contains("first.png"));
        assert!(top_three.contains("second.png"));
        assert!(top_three.contains("third.png"));

        fs::remove_dir_all(&temp_root).ok();
    }

    #[test]
    fn search_returns_originals_from_vertical_collage() {
        let temp_root = make_temp_dir("findpic-search-vertical");
        let source_dir = temp_root.join("source");
        fs::create_dir_all(&source_dir).unwrap();

        let first = pattern_image(340, 240, Pattern::CheckerRed);
        let second = pattern_image(340, 240, Pattern::StripesGreen);
        let third = pattern_image(340, 240, Pattern::DiagonalBlue);
        let distractor_a = pattern_image(340, 240, Pattern::BandsPurple);
        let distractor_b = pattern_image(340, 240, Pattern::CrossYellow);

        let originals = [
            ("first.png", first.clone()),
            ("second.png", second.clone()),
            ("third.png", third.clone()),
        ];
        for (name, image) in originals.iter().chain(
            [
                ("distractor-a.png", distractor_a),
                ("distractor-b.png", distractor_b),
            ]
            .iter(),
        ) {
            image.save(source_dir.join(name)).unwrap();
        }

        let collage = concat_vertical(&[first, second, third], 12, Rgb([250, 250, 250]));
        let query_path = temp_root.join("query-vertical.png");
        collage.save(&query_path).unwrap();

        let cache_dir = temp_root.join("cache");
        fs::create_dir_all(&cache_dir).unwrap();
        unsafe {
            std::env::set_var("FINDPIC_DATA_DIR", &cache_dir);
        }

        let options = SearchOptions {
            min_score: 0.70,
            max_results: 6,
        };
        let mut progress = |_message: String| {};
        let outcome = run_search(
            &source_dir,
            std::slice::from_ref(&query_path),
            false,
            &options,
            &mut progress,
        )
        .unwrap();

        let top_three: HashSet<_> = outcome
            .report
            .results
            .iter()
            .take(3)
            .map(|result| result.candidate_relative_path.clone())
            .collect();

        assert_eq!(top_three.len(), 3);
        assert!(top_three.contains("first.png"));
        assert!(top_three.contains("second.png"));
        assert!(top_three.contains("third.png"));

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

    #[derive(Clone, Copy)]
    enum Pattern {
        CheckerRed,
        StripesGreen,
        DiagonalBlue,
        BandsPurple,
        CrossYellow,
    }

    fn pattern_image(width: u32, height: u32, pattern: Pattern) -> DynamicImage {
        let image = ImageBuffer::from_fn(width, height, |x, y| match pattern {
            Pattern::CheckerRed => {
                if ((x / 18) + (y / 18)) % 2 == 0 || x % 52 < 5 || y % 48 < 5 {
                    Rgb([220, 40, 40])
                } else {
                    Rgb([250, 230, 230])
                }
            }
            Pattern::StripesGreen => {
                if (x / 14) % 2 == 0 || y % 42 < 4 {
                    Rgb([40, 170, 90])
                } else {
                    Rgb([220, 245, 230])
                }
            }
            Pattern::DiagonalBlue => {
                if ((x + y) / 18) % 2 == 0 || (x / 40 + y / 40) % 3 == 0 {
                    Rgb([30, 90, 220])
                } else {
                    Rgb([210, 225, 250])
                }
            }
            Pattern::BandsPurple => {
                if (y / 14) % 2 == 0 || x.abs_diff(width / 2) < 18 {
                    Rgb([155, 90, 200])
                } else {
                    Rgb([235, 220, 248])
                }
            }
            Pattern::CrossYellow => {
                if x.abs_diff(width / 2) < 18
                    || y.abs_diff(height / 2) < 18
                    || ((x / 22) ^ (y / 22)) % 2 == 0
                {
                    Rgb([240, 205, 70])
                } else {
                    Rgb([250, 246, 215])
                }
            }
        });
        DynamicImage::ImageRgb8(image)
    }

    fn concat_horizontal(images: &[DynamicImage]) -> DynamicImage {
        let width = images.iter().map(DynamicImage::width).sum();
        let height = images.iter().map(DynamicImage::height).max().unwrap_or(1);
        let mut canvas = RgbImage::new(width, height);

        let mut cursor = 0u32;
        for image in images {
            let rgb = image.to_rgb8();
            imageops::overlay(&mut canvas, &rgb, cursor.into(), 0);
            cursor += rgb.width();
        }

        DynamicImage::ImageRgb8(canvas)
    }

    fn concat_vertical(images: &[DynamicImage], gap: u32, gap_color: Rgb<u8>) -> DynamicImage {
        let width = images.iter().map(DynamicImage::width).max().unwrap_or(1);
        let height = images.iter().map(DynamicImage::height).sum::<u32>()
            + gap.saturating_mul(images.len().saturating_sub(1) as u32);
        let mut canvas = RgbImage::from_pixel(width, height, gap_color);

        let mut cursor = 0u32;
        for image in images {
            let rgb = image.to_rgb8();
            let x = (width.saturating_sub(rgb.width())) / 2;
            imageops::overlay(&mut canvas, &rgb, x.into(), cursor.into());
            cursor += rgb.height() + gap;
        }

        DynamicImage::ImageRgb8(canvas)
    }
}
