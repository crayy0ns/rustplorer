use crate::error::{BrowserError, Result};
use arboard::{Clipboard, ImageData};
use image::{DynamicImage, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Cursor;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CaptureRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotResult {
    pub saved_path: Option<String>,
    pub copied_to_clipboard: bool,
    pub width: u32,
    pub height: u32,
}

/// Captures the screen region corresponding to the browser viewport (in physical pixels).
pub fn capture_viewport_rgba(
    win_x: i32,
    win_y: i32,
    content_x: i32,
    content_y: i32,
    content_w: u32,
    content_h: u32,
    region: Option<CaptureRegion>,
) -> Result<RgbaImage> {
    let abs_x = win_x + content_x;
    let abs_y = win_y + content_y;

    let monitors = xcap::Monitor::all()
        .map_err(|e| BrowserError::Screenshot(format!("Failed to enumerate monitors: {e}")))?;

    // Find monitor containing the center of the viewport, or fall back to primary/first monitor.
    let center_x = abs_x + (content_w as i32) / 2;
    let center_y = abs_y + (content_h as i32) / 2;

    let monitor = monitors
        .iter()
        .find(|m| {
            let mx = m.x().unwrap_or(0);
            let my = m.y().unwrap_or(0);
            let mw = m.width().unwrap_or(0) as i32;
            let mh = m.height().unwrap_or(0) as i32;
            center_x >= mx && center_x < mx + mw && center_y >= my && center_y < my + mh
        })
        .or_else(|| monitors.first())
        .ok_or_else(|| BrowserError::Screenshot("No monitor available".into()))?;

    let mon_x = monitor.x().unwrap_or(0);
    let mon_y = monitor.y().unwrap_or(0);
    let captured = monitor
        .capture_image()
        .map_err(|e| BrowserError::Screenshot(format!("Monitor capture failed: {e}")))?;

    let img_w = captured.width();
    let img_h = captured.height();

    let rel_x = (abs_x - mon_x).max(0) as u32;
    let rel_y = (abs_y - mon_y).max(0) as u32;

    let (crop_x, crop_y, crop_w, crop_h) = if let Some(r) = region {
        let rx = (rel_x + r.x).min(img_w.saturating_sub(1));
        let ry = (rel_y + r.y).min(img_h.saturating_sub(1));
        let rw = r.width.max(1).min(img_w.saturating_sub(rx));
        let rh = r.height.max(1).min(img_h.saturating_sub(ry));
        (rx, ry, rw, rh)
    } else {
        let rx = rel_x.min(img_w.saturating_sub(1));
        let ry = rel_y.min(img_h.saturating_sub(1));
        let rw = content_w.max(1).min(img_w.saturating_sub(rx));
        let rh = content_h.max(1).min(img_h.saturating_sub(ry));
        (rx, ry, rw, rh)
    };

    let dyn_img = DynamicImage::ImageRgba8(captured);
    let cropped = dyn_img.crop_imm(crop_x, crop_y, crop_w, crop_h);
    Ok(cropped.to_rgba8())
}

pub fn encode_png(rgba: &RgbaImage) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(rgba.clone())
        .write_to(&mut buf, ImageFormat::Png)
        .map_err(|e| BrowserError::Screenshot(format!("PNG encoding failed: {e}")))?;
    Ok(buf.into_inner())
}

pub fn copy_rgba_to_clipboard(rgba: &RgbaImage) -> Result<()> {
    let mut clipboard = Clipboard::new()
        .map_err(|e| BrowserError::Screenshot(format!("Clipboard unavailable: {e}")))?;
    let image_data = ImageData {
        width: rgba.width() as usize,
        height: rgba.height() as usize,
        bytes: Cow::Borrowed(rgba.as_raw()),
    };
    clipboard
        .set_image(image_data)
        .map_err(|e| BrowserError::Screenshot(format!("Clipboard write failed: {e}")))?;
    Ok(())
}

pub fn save_png_to_dir(rgba: &RgbaImage, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let filename = format!("rustplorer_screenshot_{ts}.png");
    let dest = dir.join(filename);
    let bytes = encode_png(rgba)?;
    std::fs::write(&dest, bytes)?;
    Ok(dest)
}
