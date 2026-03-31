use image::{DynamicImage, GenericImageView, imageops::FilterType};
use opencv::{
    calib3d, core,
    features2d::{self, ORB_ScoreType},
    prelude::*,
};

use crate::{
    error::AppResult,
    fingerprint::{crop_inset, trim_border},
    model::{IndexedImage, OpenCvPoint, OrbFeatureIndex},
};

const MAX_FEATURE_SIDE: u32 = 1120;
const ORB_FEATURES: i32 = 960;
const MIN_KEYPOINTS: usize = 18;
const MIN_GOOD_MATCHES: usize = 12;
const MIN_INLIERS: usize = 10;
const MIN_INLIER_RATIO: f32 = 0.46;

pub struct FeatureMatchEvidence {
    pub score: f32,
    pub good_matches: usize,
    pub inliers: usize,
}

pub struct QueryVariant {
    pub width: u32,
    pub height: u32,
    pub aspect_ratio: f32,
    pub points: core::Vector<core::Point2f>,
    pub descriptors: core::Mat,
}

pub fn build_orb_index(image: &DynamicImage) -> AppResult<(u32, u32, OrbFeatureIndex)> {
    let (original_width, original_height) = image.dimensions();
    let prepared = prepare_feature_image(image);
    let (work_width, work_height) = prepared.dimensions();
    let gray = to_gray_mat(&prepared)?;
    let (points, descriptors) = detect_orb(&gray)?;

    let descriptor_cols = descriptors.cols().max(0) as usize;
    let descriptors = if descriptors.empty() {
        Vec::new()
    } else {
        descriptors.data_typed::<u8>()?.to_vec()
    };

    Ok((
        original_width,
        original_height,
        OrbFeatureIndex {
            work_width,
            work_height,
            aspect_ratio: aspect_ratio(work_width, work_height),
            descriptor_cols,
            keypoints: points_to_serializable(&points),
            descriptors,
        },
    ))
}

pub fn build_query_variants(image: &DynamicImage) -> AppResult<Vec<QueryVariant>> {
    let trimmed = trim_border(image);
    let mut prepared = vec![prepare_feature_image(&trimmed)];
    if let Some(cropped) = crop_inset(&trimmed, 0.04) {
        let cropped = prepare_feature_image(&cropped);
        if cropped.dimensions() != prepared[0].dimensions() {
            prepared.push(cropped);
        }
    }

    let mut variants = Vec::new();
    for candidate in prepared {
        let (width, height) = candidate.dimensions();
        let gray = to_gray_mat(&candidate)?;
        let (points, descriptors) = detect_orb(&gray)?;
        if points.len() < MIN_KEYPOINTS || descriptors.empty() {
            continue;
        }
        variants.push(QueryVariant {
            width,
            height,
            aspect_ratio: aspect_ratio(width, height),
            points,
            descriptors,
        });
    }

    Ok(variants)
}

pub fn best_orb_match(
    query_variants: &[QueryVariant],
    candidate: &IndexedImage,
) -> AppResult<Option<FeatureMatchEvidence>> {
    if query_variants.is_empty() || !candidate.orb.has_descriptors() {
        return Ok(None);
    }

    let candidate_desc = descriptors_to_mat(
        &candidate.orb.descriptors,
        candidate.orb.keypoint_count(),
        candidate.orb.descriptor_cols,
    )?;

    let mut best = None;
    for variant in query_variants {
        if !aspect_ratio_compatible(variant.aspect_ratio, candidate.orb.aspect_ratio) {
            continue;
        }
        let Some(evidence) = match_orb_variant(variant, &candidate.orb, &candidate_desc)? else {
            continue;
        };

        if best
            .as_ref()
            .map(|current: &FeatureMatchEvidence| evidence.score > current.score)
            .unwrap_or(true)
        {
            best = Some(evidence);
        }
    }

    Ok(best)
}

fn prepare_feature_image(image: &DynamicImage) -> DynamicImage {
    let trimmed = trim_border(image);
    let (width, height) = trimmed.dimensions();
    let max_side = width.max(height);
    if max_side <= MAX_FEATURE_SIDE {
        trimmed
    } else {
        trimmed.resize(MAX_FEATURE_SIDE, MAX_FEATURE_SIDE, FilterType::CatmullRom)
    }
}

fn to_gray_mat(image: &DynamicImage) -> AppResult<core::Mat> {
    let gray = image.grayscale().to_luma8();
    let rows = gray.height() as i32;
    let mat = core::Mat::from_slice(gray.as_raw())?;
    Ok(mat.reshape(1, rows)?.try_clone()?)
}

fn detect_orb(image: &core::Mat) -> AppResult<(core::Vector<core::Point2f>, core::Mat)> {
    let mut detector = features2d::ORB::create(
        ORB_FEATURES,
        1.2,
        8,
        31,
        0,
        2,
        ORB_ScoreType::HARRIS_SCORE,
        31,
        20,
    )?;
    let mut keypoints = core::Vector::<core::KeyPoint>::new();
    let mut descriptors = core::Mat::default();
    detector.detect_and_compute(
        image,
        &core::Mat::default(),
        &mut keypoints,
        &mut descriptors,
        false,
    )?;

    let mut points = core::Vector::<core::Point2f>::new();
    for index in 0..keypoints.len() {
        points.push(keypoints.get(index)?.pt());
    }
    Ok((points, descriptors))
}

fn descriptors_to_mat(data: &[u8], rows: usize, cols: usize) -> AppResult<core::Mat> {
    if data.is_empty() || rows == 0 || cols == 0 {
        return Ok(core::Mat::default());
    }

    let mat = core::Mat::from_slice(data)?;
    Ok(mat.reshape(1, rows as i32)?.try_clone()?)
}

fn match_orb_variant(
    query: &QueryVariant,
    candidate: &OrbFeatureIndex,
    candidate_desc: &core::Mat,
) -> AppResult<Option<FeatureMatchEvidence>> {
    if query.points.len() < MIN_KEYPOINTS
        || candidate.keypoint_count() < MIN_KEYPOINTS
        || candidate_desc.empty()
    {
        return Ok(None);
    }

    let matches = ratio_test_matches(&query.descriptors, candidate_desc, core::NORM_HAMMING, 0.74)?;
    if matches.len() < MIN_GOOD_MATCHES {
        return Ok(None);
    }

    let (src, dst) = matched_points_from_stored(&query.points, &candidate.keypoints, &matches)?;
    let mut mask = core::Mat::default();
    let homography =
        calib3d::find_homography_ext(&src, &dst, calib3d::RANSAC, 3.0, &mut mask, 2000, 0.995)?;
    if homography.empty() {
        return Ok(None);
    }

    let inliers = core::count_non_zero(&mask)? as usize;
    if inliers < MIN_INLIERS {
        return Ok(None);
    }

    let good_matches = matches.len();
    let inlier_ratio = (inliers as f32 / good_matches as f32).clamp(0.0, 1.0);
    if inlier_ratio < MIN_INLIER_RATIO {
        return Ok(None);
    }

    let geometry_score = homography_geometry_score(
        &homography,
        query.width as f32,
        query.height as f32,
        candidate.work_width as f32,
        candidate.work_height as f32,
    )?;
    if geometry_score < 0.52 {
        return Ok(None);
    }

    let support_score = (inliers as f32 / 30.0).min(1.0);
    let density_score = (good_matches as f32 / 60.0).min(1.0);
    let score =
        (0.48 * inlier_ratio + 0.22 * support_score + 0.18 * geometry_score + 0.12 * density_score)
            .clamp(0.0, 1.0);

    Ok(Some(FeatureMatchEvidence {
        score,
        good_matches,
        inliers,
    }))
}

fn ratio_test_matches(
    query_descriptors: &core::Mat,
    train_descriptors: &core::Mat,
    norm: i32,
    ratio: f32,
) -> AppResult<core::Vector<core::DMatch>> {
    let matcher = features2d::BFMatcher::create(norm, false)?;
    let mut knn = core::Vector::<core::Vector<core::DMatch>>::new();
    matcher.knn_train_match(
        query_descriptors,
        train_descriptors,
        &mut knn,
        2,
        &core::no_array(),
        false,
    )?;

    let mut good = core::Vector::<core::DMatch>::new();
    for index in 0..knn.len() {
        let group = knn.get(index)?;
        if group.len() < 2 {
            continue;
        }

        let first = group.get(0)?;
        let second = group.get(1)?;
        if first.distance < second.distance * ratio {
            good.push(first);
        }
    }
    Ok(good)
}

fn matched_points_from_stored(
    query_points: &core::Vector<core::Point2f>,
    candidate_points: &[OpenCvPoint],
    matches: &core::Vector<core::DMatch>,
) -> AppResult<(core::Vector<core::Point2f>, core::Vector<core::Point2f>)> {
    let mut src = core::Vector::<core::Point2f>::new();
    let mut dst = core::Vector::<core::Point2f>::new();

    for index in 0..matches.len() {
        let matched = matches.get(index)?;
        let query = query_points.get(matched.query_idx as usize)?;
        let candidate = &candidate_points[matched.train_idx as usize];
        src.push(query);
        dst.push(core::Point2f::new(candidate.x, candidate.y));
    }

    Ok((src, dst))
}

fn homography_geometry_score(
    homography: &core::Mat,
    query_width: f32,
    query_height: f32,
    candidate_width: f32,
    candidate_height: f32,
) -> AppResult<f32> {
    let mut src = core::Vector::<core::Point2f>::new();
    src.push(core::Point2f::new(0.0, 0.0));
    src.push(core::Point2f::new(query_width, 0.0));
    src.push(core::Point2f::new(query_width, query_height));
    src.push(core::Point2f::new(0.0, query_height));

    let mut projected = core::Vector::<core::Point2f>::new();
    core::perspective_transform(&src, &mut projected, homography)?;
    if projected.len() != 4 {
        return Ok(0.0);
    }

    let points = (0..projected.len())
        .map(|index| projected.get(index))
        .collect::<opencv::Result<Vec<_>>>()?;
    if points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return Ok(0.0);
    }
    if !is_convex_quad(&points) {
        return Ok(0.0);
    }

    let quad_area = polygon_area(&points).abs();
    let candidate_area = (candidate_width * candidate_height).max(1.0);
    let area_ratio = quad_area / candidate_area;
    if !(0.56..=1.48).contains(&area_ratio) {
        return Ok(0.0);
    }

    let min_x = points
        .iter()
        .map(|point| point.x)
        .fold(f32::INFINITY, f32::min);
    let max_x = points
        .iter()
        .map(|point| point.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = points
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    let max_y = points
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);

    let x_margin = candidate_width * 0.18;
    let y_margin = candidate_height * 0.18;
    let inside_count = points
        .iter()
        .filter(|point| {
            point.x >= -x_margin
                && point.x <= candidate_width + x_margin
                && point.y >= -y_margin
                && point.y <= candidate_height + y_margin
        })
        .count();
    if inside_count < 3 {
        return Ok(0.0);
    }

    let bbox_width = (max_x - min_x).max(1.0);
    let bbox_height = (max_y - min_y).max(1.0);
    let bbox_ratio = bbox_width / bbox_height;
    let candidate_ratio = candidate_width.max(1.0) / candidate_height.max(1.0);
    let ratio_score =
        (1.0 - ((bbox_ratio.ln() - candidate_ratio.ln()).abs() / 0.55)).clamp(0.0, 1.0);
    let coverage_score = (1.0 - ((1.0 - area_ratio).abs() / 0.55)).clamp(0.0, 1.0);
    let inside_score = inside_count as f32 / 4.0;

    Ok((0.42 * coverage_score + 0.34 * ratio_score + 0.24 * inside_score).clamp(0.0, 1.0))
}

fn points_to_serializable(points: &core::Vector<core::Point2f>) -> Vec<OpenCvPoint> {
    let mut serialized = Vec::with_capacity(points.len());
    for index in 0..points.len() {
        if let Ok(point) = points.get(index) {
            serialized.push(OpenCvPoint {
                x: point.x,
                y: point.y,
            });
        }
    }
    serialized
}

fn aspect_ratio(width: u32, height: u32) -> f32 {
    if height == 0 {
        1.0
    } else {
        width as f32 / height as f32
    }
}

fn aspect_ratio_compatible(left: f32, right: f32) -> bool {
    let left = left.max(0.01);
    let right = right.max(0.01);
    (left.ln() - right.ln()).abs() <= 0.42
}

fn polygon_area(points: &[core::Point2f]) -> f32 {
    if points.len() < 3 {
        return 0.0;
    }

    let mut sum = 0.0f32;
    for index in 0..points.len() {
        let current = &points[index];
        let next = &points[(index + 1) % points.len()];
        sum += current.x * next.y - current.y * next.x;
    }
    sum * 0.5
}

fn is_convex_quad(points: &[core::Point2f]) -> bool {
    if points.len() != 4 {
        return false;
    }

    let mut sign = 0.0f32;
    for index in 0..points.len() {
        let a = &points[index];
        let b = &points[(index + 1) % points.len()];
        let c = &points[(index + 2) % points.len()];
        let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        if cross.abs() < 1e-4 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if sign * cross < 0.0 {
            return false;
        }
    }
    sign != 0.0
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use image::{DynamicImage, ImageBuffer, Rgb};

    use super::{best_orb_match, build_orb_index, build_query_variants};
    use crate::model::IndexedImage;

    #[test]
    fn orb_matches_identical_textured_image() {
        let image = textured_image(Pattern::GridOrange);
        let (_, _, orb) = build_orb_index(&image).unwrap();
        let candidate = IndexedImage {
            path: PathBuf::from("same.png"),
            relative_path: "same.png".to_string(),
            file_size: 1,
            modified_unix: 0,
            original_width: image.width(),
            original_height: image.height(),
            orb,
        };

        let query_variants = build_query_variants(&image).unwrap();
        let evidence = best_orb_match(&query_variants, &candidate)
            .unwrap()
            .expect("expected a valid match");

        assert!(evidence.score > 0.78);
        assert!(evidence.inliers >= 10);
    }

    #[test]
    fn orb_rejects_unrelated_textured_image() {
        let left = textured_image(Pattern::GridOrange);
        let right = textured_image(Pattern::DiagonalCyan);
        let (_, _, orb) = build_orb_index(&right).unwrap();
        let candidate = IndexedImage {
            path: PathBuf::from("other.png"),
            relative_path: "other.png".to_string(),
            file_size: 1,
            modified_unix: 0,
            original_width: right.width(),
            original_height: right.height(),
            orb,
        };

        let query_variants = build_query_variants(&left).unwrap();
        let evidence = best_orb_match(&query_variants, &candidate).unwrap();

        assert!(evidence.is_none());
    }

    #[derive(Clone, Copy)]
    enum Pattern {
        GridOrange,
        DiagonalCyan,
    }

    fn textured_image(pattern: Pattern) -> DynamicImage {
        let image = ImageBuffer::from_fn(260, 200, |x, y| match pattern {
            Pattern::GridOrange => {
                if x % 26 < 5 || y % 24 < 5 {
                    Rgb([240, 120, 30])
                } else if ((x / 14) + (y / 12)) % 2 == 0 {
                    Rgb([70, 25, 20])
                } else {
                    Rgb([250, 220, 180])
                }
            }
            Pattern::DiagonalCyan => {
                if ((x + y) / 16) % 2 == 0 {
                    Rgb([30, 190, 220])
                } else if ((x / 18) ^ (y / 18)) % 2 == 0 {
                    Rgb([10, 50, 90])
                } else {
                    Rgb([205, 245, 250])
                }
            }
        });
        DynamicImage::ImageRgb8(image)
    }
}
