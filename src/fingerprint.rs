use std::{ffi::OsStr, path::Path};

use image::{DynamicImage, Pixel, RgbImage, imageops};

use crate::error::AppResult;

pub fn is_supported_image(path: &Path) -> bool {
    matches!(
        path.extension().and_then(OsStr::to_str).map(|s| s.to_ascii_lowercase()),
        Some(ext)
            if matches!(
                ext.as_str(),
                "jpg" | "jpeg" | "png" | "bmp" | "gif" | "webp" | "tif" | "tiff"
            )
    )
}

pub fn load_image(path: &Path) -> AppResult<DynamicImage> {
    Ok(image::open(path)?)
}

pub fn crop_inset(image: &DynamicImage, inset_ratio: f32) -> Option<DynamicImage> {
    let rgb = image.to_rgb8();
    let (width, height) = rgb.dimensions();
    if width < 96 || height < 96 {
        return None;
    }

    let inset_x = ((width as f32 * inset_ratio).round() as u32).clamp(1, width / 10);
    let inset_y = ((height as f32 * inset_ratio).round() as u32).clamp(1, height / 10);
    if inset_x * 2 >= width.saturating_sub(8) || inset_y * 2 >= height.saturating_sub(8) {
        return None;
    }

    let cropped = imageops::crop_imm(
        &rgb,
        inset_x,
        inset_y,
        width - inset_x * 2,
        height - inset_y * 2,
    )
    .to_image();
    Some(DynamicImage::ImageRgb8(cropped))
}

pub fn estimate_border_color(image: &DynamicImage) -> [f32; 3] {
    estimate_border_color_rgb(&image.to_rgb8())
}

pub fn trim_border(image: &DynamicImage) -> DynamicImage {
    let rgb = image.to_rgb8();
    let (width, height) = rgb.dimensions();
    if width < 48 || height < 48 {
        return image.clone();
    }

    let border = estimate_border_color_rgb(&rgb);
    let x_limit = ((width as f32 * 0.15) as u32).max(4);
    let y_limit = ((height as f32 * 0.15) as u32).max(4);
    let mut left = 0u32;
    let mut right = width.saturating_sub(1);
    let mut top = 0u32;
    let mut bottom = height.saturating_sub(1);

    while left < right && left < x_limit && column_matches_border(&rgb, left, border) {
        left += 1;
    }
    while right > left
        && width.saturating_sub(right + 1) < x_limit
        && column_matches_border(&rgb, right, border)
    {
        right = right.saturating_sub(1);
    }
    while top < bottom && top < y_limit && row_matches_border(&rgb, top, border) {
        top += 1;
    }
    while bottom > top
        && height.saturating_sub(bottom + 1) < y_limit
        && row_matches_border(&rgb, bottom, border)
    {
        bottom = bottom.saturating_sub(1);
    }

    let cropped_width = right.saturating_sub(left) + 1;
    let cropped_height = bottom.saturating_sub(top) + 1;
    if cropped_width < width / 2 || cropped_height < height / 2 {
        return image.clone();
    }
    if left == 0 && top == 0 && cropped_width == width && cropped_height == height {
        return image.clone();
    }

    let cropped = imageops::crop_imm(&rgb, left, top, cropped_width, cropped_height).to_image();
    DynamicImage::ImageRgb8(cropped)
}

fn estimate_border_color_rgb(image: &RgbImage) -> [f32; 3] {
    let (width, height) = image.dimensions();
    let step_x = (width / 12).max(1);
    let step_y = (height / 12).max(1);
    let span_x = (width / 10).clamp(1, 24);
    let span_y = (height / 10).clamp(1, 24);

    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    for &origin_x in &[0, width.saturating_sub(span_x)] {
        for &origin_y in &[0, height.saturating_sub(span_y)] {
            let end_x = (origin_x + span_x).min(width);
            let end_y = (origin_y + span_y).min(height);
            let mut y = origin_y;
            while y < end_y {
                let mut x = origin_x;
                while x < end_x {
                    let pixel = image.get_pixel(x, y).channels();
                    sum[0] += pixel[0] as f32;
                    sum[1] += pixel[1] as f32;
                    sum[2] += pixel[2] as f32;
                    count += 1.0;
                    x += step_x.min(end_x.saturating_sub(x).max(1));
                }
                y += step_y.min(end_y.saturating_sub(y).max(1));
            }
        }
    }

    if count == 0.0 {
        [255.0, 255.0, 255.0]
    } else {
        [sum[0] / count, sum[1] / count, sum[2] / count]
    }
}

fn row_matches_border(image: &RgbImage, y: u32, border: [f32; 3]) -> bool {
    let width = image.width();
    let step = (width / 40).max(1);
    let mut diff_sum = 0.0f32;
    let mut count = 0.0f32;
    let mut x = 0u32;
    while x < width {
        let pixel = image.get_pixel(x, y).channels();
        diff_sum += color_distance(pixel, border);
        count += 1.0;
        x += step;
    }
    count > 0.0 && diff_sum / count < 12.5
}

fn column_matches_border(image: &RgbImage, x: u32, border: [f32; 3]) -> bool {
    let height = image.height();
    let step = (height / 40).max(1);
    let mut diff_sum = 0.0f32;
    let mut count = 0.0f32;
    let mut y = 0u32;
    while y < height {
        let pixel = image.get_pixel(x, y).channels();
        diff_sum += color_distance(pixel, border);
        count += 1.0;
        y += step;
    }
    count > 0.0 && diff_sum / count < 12.5
}

pub fn color_distance(pixel: &[u8], border: [f32; 3]) -> f32 {
    let dr = pixel[0] as f32 - border[0];
    let dg = pixel[1] as f32 - border[1];
    let db = pixel[2] as f32 - border[2];
    (dr.abs() + dg.abs() + db.abs()) / 3.0
}
