use std::{collections::HashSet, path::Path};

use image::{DynamicImage, GenericImageView, Pixel, RgbImage, imageops};

use crate::{
    error::AppResult,
    fingerprint::{color_distance, estimate_border_color, load_image, trim_border},
    model::{CandidateSegment, Rect},
};

pub fn generate_segments(query_path: &Path) -> AppResult<Vec<CandidateSegment>> {
    let image = load_image(query_path)?;
    Ok(generate_segments_from_image(&image, query_path))
}

fn generate_segments_from_image(image: &DynamicImage, query_path: &Path) -> Vec<CandidateSegment> {
    let (width, height) = image.dimensions();
    let full_area = width as u64 * height as u64;
    let min_side = width.min(height);
    let min_segment_side = (min_side / 4).clamp(72, 280);
    let min_area = (full_area / 14).max(72 * 72);
    let full_rect = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };

    let mut seen = HashSet::new();
    let mut segments = Vec::new();

    let separator_rects = auto_separator_rects(image);
    if is_partition_layout(&separator_rects, full_area) {
        for (idx, rect) in separator_rects.into_iter().enumerate() {
            push_segment(
                &mut segments,
                &mut seen,
                image,
                query_path,
                rect,
                format!("主切分 #{idx}"),
                min_segment_side,
                min_area,
            );
        }
        segments.sort_by(|left, right| {
            left.rect
                .y
                .cmp(&right.rect.y)
                .then_with(|| left.rect.x.cmp(&right.rect.x))
                .then_with(|| left.rect.area().cmp(&right.rect.area()))
        });
        return segments;
    }

    push_segment(
        &mut segments,
        &mut seen,
        image,
        query_path,
        full_rect,
        "整图".to_string(),
        min_segment_side,
        min_area,
    );

    for (rows, cols) in [(1, 2), (2, 1), (2, 2), (1, 3), (3, 1)] {
        let cells = grid_rects(width, height, rows, cols);
        for (idx, rect) in cells.into_iter().enumerate() {
            push_segment(
                &mut segments,
                &mut seen,
                image,
                query_path,
                rect,
                format!("规则切分 {rows}x{cols} #{idx}"),
                min_segment_side,
                min_area,
            );
        }
    }

    for (idx, rect) in separator_rects.into_iter().enumerate() {
        push_segment(
            &mut segments,
            &mut seen,
            image,
            query_path,
            rect,
            format!("留白切分 #{idx}"),
            min_segment_side,
            min_area,
        );
    }

    for (idx, rect) in recursive_seam_rects(image, full_rect, min_segment_side, min_area)
        .into_iter()
        .enumerate()
    {
        push_segment(
            &mut segments,
            &mut seen,
            image,
            query_path,
            rect,
            format!("智能切分 #{idx}"),
            min_segment_side,
            min_area,
        );
    }

    segments.sort_by(|left, right| {
        left.rect
            .area()
            .cmp(&right.rect.area())
            .then_with(|| left.rect.x.cmp(&right.rect.x))
            .then_with(|| left.rect.y.cmp(&right.rect.y))
    });
    segments
}

fn is_partition_layout(rects: &[Rect], full_area: u64) -> bool {
    if rects.len() < 2 || rects.len() > 6 {
        return false;
    }

    let covered_area = rects.iter().map(Rect::area).sum::<u64>();
    if covered_area < full_area.saturating_mul(70) / 100 {
        return false;
    }

    for (index, left) in rects.iter().enumerate() {
        for right in rects.iter().skip(index + 1) {
            if left.overlap_ratio(right) > 0.06 {
                return false;
            }
        }
    }

    true
}

fn push_segment(
    segments: &mut Vec<CandidateSegment>,
    seen: &mut HashSet<Rect>,
    image: &DynamicImage,
    query_path: &Path,
    rect: Rect,
    label: String,
    min_segment_side: u32,
    min_area: u64,
) {
    if rect.width < min_segment_side || rect.height < min_segment_side || rect.area() < min_area {
        return;
    }
    if !seen.insert(rect) {
        return;
    }

    let rgba = image.to_rgba8();
    let cropped = imageops::crop_imm(&rgba, rect.x, rect.y, rect.width, rect.height).to_image();
    let trimmed = trim_border(&DynamicImage::ImageRgba8(cropped));
    let (trimmed_w, trimmed_h) = trimmed.dimensions();
    if trimmed_w < min_segment_side / 2 || trimmed_h < min_segment_side / 2 {
        return;
    }

    segments.push(CandidateSegment {
        query_image: query_path.to_path_buf(),
        label,
        rect,
        image: trimmed,
    });
}

fn grid_rects(width: u32, height: u32, rows: u32, cols: u32) -> Vec<Rect> {
    let mut rects = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let x0 = width * col / cols;
            let x1 = width * (col + 1) / cols;
            let y0 = height * row / rows;
            let y1 = height * (row + 1) / rows;
            rects.push(Rect {
                x: x0,
                y: y0,
                width: x1.saturating_sub(x0),
                height: y1.saturating_sub(y0),
            });
        }
    }
    rects
}

fn recursive_seam_rects(
    image: &DynamicImage,
    root: Rect,
    min_segment_side: u32,
    min_area: u64,
) -> Vec<Rect> {
    let rgb = image.to_rgb8();
    let mut rects = Vec::new();
    collect_recursive_splits(&rgb, root, min_segment_side, min_area, 0, 3, &mut rects);
    rects
}

fn collect_recursive_splits(
    image: &RgbImage,
    rect: Rect,
    min_segment_side: u32,
    min_area: u64,
    depth: usize,
    max_depth: usize,
    output: &mut Vec<Rect>,
) {
    if depth >= max_depth {
        return;
    }

    let split = find_best_split(image, rect, min_segment_side);
    let Some((axis, position)) = split else {
        return;
    };

    let (first, second) = split_rect(rect, axis, position);
    if first.width < min_segment_side
        || first.height < min_segment_side
        || second.width < min_segment_side
        || second.height < min_segment_side
        || first.area() < min_area
        || second.area() < min_area
    {
        return;
    }

    output.push(first);
    output.push(second);

    collect_recursive_splits(
        image,
        first,
        min_segment_side,
        min_area,
        depth + 1,
        max_depth,
        output,
    );
    collect_recursive_splits(
        image,
        second,
        min_segment_side,
        min_area,
        depth + 1,
        max_depth,
        output,
    );
}

fn find_best_split(image: &RgbImage, rect: Rect, min_segment_side: u32) -> Option<(Axis, u32)> {
    let vertical = find_axis_split(image, rect, Axis::Vertical, min_segment_side);
    let horizontal = find_axis_split(image, rect, Axis::Horizontal, min_segment_side);

    match (vertical, horizontal) {
        (Some(left), Some(right)) => {
            if left.quality >= right.quality {
                Some((Axis::Vertical, left.position))
            } else {
                Some((Axis::Horizontal, right.position))
            }
        }
        (Some(split), None) => Some((Axis::Vertical, split.position)),
        (None, Some(split)) => Some((Axis::Horizontal, split.position)),
        (None, None) => None,
    }
}

fn find_axis_split(
    image: &RgbImage,
    rect: Rect,
    axis: Axis,
    min_segment_side: u32,
) -> Option<SplitCandidate> {
    let axis_len = match axis {
        Axis::Horizontal => rect.height,
        Axis::Vertical => rect.width,
    };
    if axis_len <= min_segment_side.saturating_mul(2) {
        return None;
    }

    let start = axis_origin(rect, axis) + min_segment_side;
    let end = axis_origin(rect, axis) + axis_len - min_segment_side;
    if end <= start {
        return None;
    }

    let mut values = Vec::new();
    for position in start..end {
        let score = smoothed_boundary_strength(image, rect, axis, position);
        values.push((position, score));
    }
    if values.len() < 3 {
        return None;
    }

    let mean = values.iter().map(|(_, score)| *score).sum::<f32>() / values.len() as f32;
    let variance = values
        .iter()
        .map(|(_, score)| {
            let diff = *score - mean;
            diff * diff
        })
        .sum::<f32>()
        / values.len() as f32;
    let std_dev = variance.sqrt();

    let &(position, score) = values
        .iter()
        .max_by(|left, right| left.1.total_cmp(&right.1))?;
    let quality = (score - mean) / (std_dev + 1.0);

    if score < 24.0 || quality < 1.35 {
        return None;
    }

    Some(SplitCandidate { position, quality })
}

fn smoothed_boundary_strength(image: &RgbImage, rect: Rect, axis: Axis, position: u32) -> f32 {
    let mut total = 0.0f32;
    let mut weight = 0.0f32;

    for (offset, factor) in [(-1i32, 0.25f32), (0, 0.5f32), (1, 0.25f32)] {
        let current = position as i32 + offset;
        let start = axis_origin(rect, axis) as i32 + 1;
        let end = axis_origin(rect, axis) as i32 + axis_length(rect, axis) as i32 - 1;
        if current < start || current >= end {
            continue;
        }

        total += boundary_strength(image, rect, axis, current as u32) * factor;
        weight += factor;
    }

    if weight == 0.0 { 0.0 } else { total / weight }
}

fn boundary_strength(image: &RgbImage, rect: Rect, axis: Axis, position: u32) -> f32 {
    let sample_len = match axis {
        Axis::Horizontal => rect.width,
        Axis::Vertical => rect.height,
    };
    let step = (sample_len / 96).max(1);
    let mut diff_sum = 0.0f32;
    let mut count = 0.0f32;

    match axis {
        Axis::Vertical => {
            let mut y = rect.y;
            while y < rect.y + rect.height {
                let left = image.get_pixel(position.saturating_sub(1), y).channels();
                let right = image.get_pixel(position, y).channels();
                diff_sum += pixel_delta(left, right);
                count += 1.0;
                y = y.saturating_add(step);
            }
        }
        Axis::Horizontal => {
            let mut x = rect.x;
            while x < rect.x + rect.width {
                let top = image.get_pixel(x, position.saturating_sub(1)).channels();
                let bottom = image.get_pixel(x, position).channels();
                diff_sum += pixel_delta(top, bottom);
                count += 1.0;
                x = x.saturating_add(step);
            }
        }
    }

    if count == 0.0 { 0.0 } else { diff_sum / count }
}

fn pixel_delta(left: &[u8], right: &[u8]) -> f32 {
    ((left[0] as f32 - right[0] as f32).abs()
        + (left[1] as f32 - right[1] as f32).abs()
        + (left[2] as f32 - right[2] as f32).abs())
        / 3.0
}

fn split_rect(rect: Rect, axis: Axis, position: u32) -> (Rect, Rect) {
    match axis {
        Axis::Vertical => {
            let left_width = position.saturating_sub(rect.x);
            let right_x = position;
            let right_width = rect.x + rect.width - right_x;
            (
                Rect {
                    x: rect.x,
                    y: rect.y,
                    width: left_width,
                    height: rect.height,
                },
                Rect {
                    x: right_x,
                    y: rect.y,
                    width: right_width,
                    height: rect.height,
                },
            )
        }
        Axis::Horizontal => {
            let top_height = position.saturating_sub(rect.y);
            let bottom_y = position;
            let bottom_height = rect.y + rect.height - bottom_y;
            (
                Rect {
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: top_height,
                },
                Rect {
                    x: rect.x,
                    y: bottom_y,
                    width: rect.width,
                    height: bottom_height,
                },
            )
        }
    }
}

fn axis_origin(rect: Rect, axis: Axis) -> u32 {
    match axis {
        Axis::Horizontal => rect.y,
        Axis::Vertical => rect.x,
    }
}

fn axis_length(rect: Rect, axis: Axis) -> u32 {
    match axis {
        Axis::Horizontal => rect.height,
        Axis::Vertical => rect.width,
    }
}

fn auto_separator_rects(image: &DynamicImage) -> Vec<Rect> {
    let (width, height) = image.dimensions();
    let border = estimate_border_color(image);
    let columns = detect_separator_runs(image, Axis::Vertical, border);
    let rows = detect_separator_runs(image, Axis::Horizontal, border);

    let x_intervals = build_intervals(width, &columns);
    let y_intervals = build_intervals(height, &rows);
    if x_intervals.len() <= 1 && y_intervals.len() <= 1 {
        return Vec::new();
    }

    let mut rects = Vec::new();
    for (x0, x1) in &x_intervals {
        for (y0, y1) in &y_intervals {
            rects.push(Rect {
                x: *x0,
                y: *y0,
                width: x1.saturating_sub(*x0),
                height: y1.saturating_sub(*y0),
            });
        }
    }
    rects
}

#[derive(Clone, Copy)]
enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy)]
struct Run {
    start: u32,
    end: u32,
}

struct SplitCandidate {
    position: u32,
    quality: f32,
}

fn detect_separator_runs(image: &DynamicImage, axis: Axis, border: [f32; 3]) -> Vec<Run> {
    let rgb = image.to_rgb8();
    let (width, height) = rgb.dimensions();
    let len = match axis {
        Axis::Horizontal => height,
        Axis::Vertical => width,
    };

    if len < 120 {
        return Vec::new();
    }

    let min_run = (len / 80).clamp(4, 24);
    let mut runs = Vec::new();
    let mut current: Option<u32> = None;

    for index in 0..len {
        let (mean_diff, deviation) = sample_line(&rgb, axis, index, border);
        let matches_border_separator = mean_diff < 18.0 && deviation < 9.0;
        let matches_uniform_separator = deviation < 4.8;
        let matches_separator = matches_border_separator || matches_uniform_separator;
        if matches_separator {
            current.get_or_insert(index);
        } else if let Some(start) = current.take() {
            if index.saturating_sub(start) >= min_run && start > min_run && index + min_run < len {
                runs.push(Run {
                    start,
                    end: index.saturating_sub(1),
                });
            }
        }
    }

    if let Some(start) = current {
        let end = len.saturating_sub(1);
        if end.saturating_sub(start) + 1 >= min_run && start > min_run {
            runs.push(Run { start, end });
        }
    }

    runs
}

fn sample_line(image: &RgbImage, axis: Axis, index: u32, border: [f32; 3]) -> (f32, f32) {
    let line_len = match axis {
        Axis::Horizontal => image.width(),
        Axis::Vertical => image.height(),
    };
    let step = (line_len / 80).max(1);
    let mut diff_sum = 0.0f32;
    let mut variance_sum = 0.0f32;
    let mut count = 0.0f32;
    let mut values = Vec::new();

    let mut offset = 0u32;
    while offset < line_len {
        let pixel = match axis {
            Axis::Horizontal => image.get_pixel(offset, index),
            Axis::Vertical => image.get_pixel(index, offset),
        }
        .channels()
        .to_vec();

        let diff = color_distance(&pixel, border);
        diff_sum += diff;
        values.push((pixel[0] as f32 + pixel[1] as f32 + pixel[2] as f32) / 3.0);
        count += 1.0;
        offset += step;
    }

    let mean = if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f32>() / values.len() as f32
    };
    for value in values {
        variance_sum += (value - mean).abs();
    }

    if count == 0.0 {
        (255.0, 255.0)
    } else {
        (diff_sum / count, variance_sum / count)
    }
}

fn build_intervals(len: u32, runs: &[Run]) -> Vec<(u32, u32)> {
    if runs.is_empty() {
        return vec![(0, len)];
    }

    let mut intervals = Vec::new();
    let mut cursor = 0u32;
    let min_span = (len / 6).clamp(72, 420);
    for run in runs {
        if run.start > cursor && run.start.saturating_sub(cursor) >= min_span {
            intervals.push((cursor, run.start));
        }
        cursor = run.end.saturating_add(1);
    }
    if len > cursor && len.saturating_sub(cursor) >= min_span {
        intervals.push((cursor, len));
    }
    if intervals.is_empty() {
        vec![(0, len)]
    } else {
        intervals
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use image::{DynamicImage, ImageBuffer, Rgb, RgbImage, imageops};

    use super::generate_segments_from_image;

    #[test]
    fn detects_horizontal_collage_segments() {
        let left = pattern_image(120, 100, Pattern::CheckerRed);
        let middle = pattern_image(120, 100, Pattern::StripesGreen);
        let right = pattern_image(120, 100, Pattern::DiagonalBlue);
        let collage = concat_horizontal(&[left, middle, right]);

        let segments = generate_segments_from_image(&collage, Path::new("query.png"));

        assert!(segments.iter().any(|segment| {
            segment.rect.x == 0 && segment.rect.y == 0 && segment.rect.width == 120
        }));
        assert!(segments.iter().any(|segment| {
            segment.rect.x == 120 && segment.rect.y == 0 && segment.rect.width == 120
        }));
        assert!(segments.iter().any(|segment| {
            segment.rect.x == 240 && segment.rect.y == 0 && segment.rect.width == 120
        }));
    }

    #[test]
    fn detects_vertical_collage_segments_with_white_gaps() {
        let top = pattern_image(140, 100, Pattern::CheckerRed);
        let middle = pattern_image(140, 100, Pattern::StripesGreen);
        let bottom = pattern_image(140, 100, Pattern::DiagonalBlue);
        let collage = concat_vertical(&[top, middle, bottom], 12, Rgb([250, 250, 250]));

        let segments = generate_segments_from_image(&collage, Path::new("query.png"));

        assert!(segments.iter().any(|segment| {
            segment.rect.x == 0 && segment.rect.y == 0 && segment.rect.width == 140
        }));
        assert!(segments.iter().any(|segment| {
            segment.rect.x == 0 && segment.rect.y == 112 && segment.rect.width == 140
        }));
        assert!(segments.iter().any(|segment| {
            segment.rect.x == 0 && segment.rect.y == 224 && segment.rect.width == 140
        }));
    }

    #[derive(Clone, Copy)]
    enum Pattern {
        CheckerRed,
        StripesGreen,
        DiagonalBlue,
    }

    fn pattern_image(width: u32, height: u32, pattern: Pattern) -> DynamicImage {
        let image = ImageBuffer::from_fn(width, height, |x, y| match pattern {
            Pattern::CheckerRed => {
                if ((x / 12) + (y / 12)) % 2 == 0 {
                    Rgb([220, 40, 40])
                } else {
                    Rgb([250, 230, 230])
                }
            }
            Pattern::StripesGreen => {
                if (x / 10) % 2 == 0 {
                    Rgb([40, 170, 90])
                } else {
                    Rgb([220, 245, 230])
                }
            }
            Pattern::DiagonalBlue => {
                if ((x + y) / 14) % 2 == 0 {
                    Rgb([30, 90, 220])
                } else {
                    Rgb([210, 225, 250])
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
