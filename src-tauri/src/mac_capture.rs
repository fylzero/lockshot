//! Per-display screen capture on macOS using ScreenCaptureKit (`SCScreenshotManager`)
//! with a `CGDisplayCreateImage` fallback for macOS < 14.
//!
//! `xcap` captures monitors via the obsoleted `CGWindowListCreateImage(CGDisplayBounds(id),
//! OptionAll, 0, Default)`, which composites a global desktop rect with default options and
//! can mismatch backing scales or distort captures across mixed-DPI multi-display setups
//! (issue #49). Targeting each `SCDisplay` / `CGDirectDisplayID` directly and normalizing
//! the resulting `CGImage` into an 8-bit sRGB RGBA bitmap context guarantees exact native
//! resolution and aspect ratio per display.

use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use image::RgbaImage;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::AnyThread;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGBitmapContextCreate, CGBlendMode, CGColorSpace, CGContext,
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, CGInterpolationQuality,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCScreenshotManager, SCShareableContent,
    SCStreamConfiguration, SCWindow,
};

const SCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Computes the target capture resolution in physical pixels for a display,
/// preferring `SCContentFilter`'s `contentRect` and `pointPixelScale` and
/// falling back to display logical dimensions and display-mode scale.
pub(crate) fn target_pixel_size(
    filter_w: f64,
    filter_h: f64,
    filter_scale: f64,
    fallback_w: f64,
    fallback_h: f64,
    fallback_scale: f64,
) -> (usize, usize) {
    let (w, h) = if filter_w > 0.0 && filter_h > 0.0 {
        (filter_w, filter_h)
    } else {
        (fallback_w, fallback_h)
    };
    let scale = if filter_scale.is_finite() && filter_scale >= 1.0 {
        filter_scale
    } else if fallback_scale.is_finite() && fallback_scale >= 1.0 {
        fallback_scale
    } else {
        1.0
    };
    let pw = (w * scale).round().max(1.0) as usize;
    let ph = (h * scale).round().max(1.0) as usize;
    (pw, ph)
}

fn display_scale_factor(display_id: u32) -> f64 {
    let bounds = CGDisplayBounds(display_id);
    let mode = CGDisplayCopyDisplayMode(display_id);
    let pixel_w = CGDisplayMode::pixel_width(mode.as_deref()) as f64;
    if bounds.size.width > 0.0 && pixel_w > 0.0 {
        (pixel_w / bounds.size.width).max(1.0)
    } else {
        1.0
    }
}

/// Convert any `CGImage` (8-bit, 10-bit, 16-bit HDR, Display P3, etc.) into a
/// tightly packed 8-bit sRGB `RgbaImage` at its exact pixel dimensions.
pub(crate) fn cg_image_to_rgba(image: &CGImage) -> Result<RgbaImage, String> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    if width == 0 || height == 0 {
        return Err("Captured display image was empty.".into());
    }
    let color_space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .or_else(CGColorSpace::new_device_rgb)
        .ok_or("Could not create sRGB color space.")?;
    let bytes_per_row = width
        .checked_mul(4)
        .ok_or("Captured display dimensions overflowed.")?;
    let total_bytes = bytes_per_row
        .checked_mul(height)
        .ok_or("Captured display dimensions overflowed.")?;
    let mut buffer = vec![0u8; total_bytes];
    /*
     * 8-bit `[R, G, B, A]` in memory: `PremultipliedLast | Order32Big`.
     * Full display captures are opaque (alpha = 255), so premultiplied equals
     * straight RGBA, and `CGBlendMode::Copy` writes exact source pixels.
     */
    let bitmap_info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    let ctx = unsafe {
        CGBitmapContextCreate(
            buffer.as_mut_ptr().cast(),
            width,
            height,
            8,
            bytes_per_row,
            Some(&color_space),
            bitmap_info,
        )
    }
    .ok_or("Could not create bitmap context for display capture.")?;
    CGContext::set_blend_mode(Some(&ctx), CGBlendMode::Copy);
    CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::None);
    let rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as f64, height as f64),
    );
    CGContext::draw_image(Some(&ctx), rect, Some(image));
    /* Release the context before moving `buffer` so nothing holds a pointer to it. */
    drop(ctx);
    RgbaImage::from_raw(width as u32, height as u32, buffer)
        .ok_or_else(|| "Could not assemble captured RGBA image.".into())
}

fn has_screenshot_manager() -> bool {
    AnyClass::get(c"SCScreenshotManager").is_some()
}

fn fetch_shareable_content() -> Option<Retained<SCShareableContent>> {
    if !has_screenshot_manager() {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel::<Option<Retained<SCShareableContent>>>(1);
    let handler = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let result = if !error.is_null() || content.is_null() {
                None
            } else {
                unsafe { Retained::retain(content) }
            };
            let _ = tx.send(result);
        },
    );
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            false,
            true,
            &handler,
        );
    }
    rx.recv_timeout(SCK_TIMEOUT).ok().flatten()
}

/// Holds a single `SCShareableContent` snapshot for capturing one or more
/// displays cleanly during a capture session.
pub struct DisplayCapturer {
    content: Option<Retained<SCShareableContent>>,
}

impl DisplayCapturer {
    pub fn new() -> Self {
        Self {
            content: fetch_shareable_content(),
        }
    }

    pub fn capture_display(&self, display_id: u32) -> Result<RgbaImage, String> {
        if let Some(Ok(image)) = self.capture_with_sck(display_id) {
            return Ok(image);
        }
        capture_with_cg_display(display_id)
    }

    fn capture_with_sck(&self, display_id: u32) -> Option<Result<RgbaImage, String>> {
        let content = self.content.as_ref()?;
        let displays = unsafe { content.displays() };
        let display = displays
            .iter()
            .find(|d| unsafe { d.displayID() } == display_id)?;

        let (filter, config) = unsafe {
            let empty_windows = NSArray::<SCWindow>::new();
            let filter = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &display,
                &empty_windows,
            );
            let rect = filter.contentRect();
            let scale = filter.pointPixelScale() as f64;
            let (pixel_w, pixel_h) = target_pixel_size(
                rect.size.width,
                rect.size.height,
                scale,
                display.width() as f64,
                display.height() as f64,
                display_scale_factor(display_id),
            );
            let config = SCStreamConfiguration::new();
            config.setWidth(pixel_w);
            config.setHeight(pixel_h);
            config.setShowsCursor(false);
            config.setPreservesAspectRatio(true);
            config.setCaptureResolution(SCCaptureResolutionType::Best);
            (filter, config)
        };

        let (tx, rx) = mpsc::sync_channel::<Result<RgbaImage, String>>(1);
        let handler = RcBlock::new(move |cg_image: *mut CGImage, error: *mut NSError| {
            let result = if !error.is_null() {
                let desc = unsafe { (&*error).localizedDescription().to_string() };
                Err(desc)
            } else if cg_image.is_null() {
                Err("ScreenCaptureKit returned no image.".into())
            } else {
                cg_image_to_rgba(unsafe { &*cg_image })
            };
            let _ = tx.send(result);
        });
        unsafe {
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filter,
                &config,
                Some(&handler),
            );
        }
        match rx.recv_timeout(SCK_TIMEOUT) {
            Ok(result) => Some(result),
            Err(_) => Some(Err("ScreenCaptureKit capture timed out.".into())),
        }
    }
}

#[allow(deprecated)]
fn capture_with_cg_display(display_id: u32) -> Result<RgbaImage, String> {
    let cg_image = objc2_core_graphics::CGDisplayCreateImage(display_id)
        .ok_or("CGDisplayCreateImage returned no image.")?;
    cg_image_to_rgba(&cg_image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGBitmapContextCreateImage;

    #[test]
    fn computes_pixel_size_for_mixed_dpi_and_rotated_displays() {
        /* MacBook Pro 14" built-in Retina (2x) */
        assert_eq!(
            target_pixel_size(1512.0, 982.0, 2.0, 1512.0, 982.0, 2.0),
            (3024, 1964)
        );
        /* External 1440p monitor (1x) */
        assert_eq!(
            target_pixel_size(2560.0, 1440.0, 1.0, 2560.0, 1440.0, 1.0),
            (2560, 1440)
        );
        /* 4K monitor scaled to "Looks like 2560x1440" (HiDPI 2x) */
        assert_eq!(
            target_pixel_size(2560.0, 1440.0, 2.0, 2560.0, 1440.0, 2.0),
            (5120, 2880)
        );
        /* Portrait rotated external monitor */
        assert_eq!(
            target_pixel_size(1440.0, 2560.0, 1.0, 1440.0, 2560.0, 1.0),
            (1440, 2560)
        );
        /* Falls back cleanly if SCContentFilter reports zero rect or scale */
        assert_eq!(
            target_pixel_size(0.0, 0.0, 0.0, 1512.0, 982.0, 2.0),
            (3024, 1964)
        );
    }

    #[test]
    fn converts_cg_image_preserving_channels_and_orientation() {
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        /* 2x2 source image: top row red (220, 30, 40), bottom row blue (15, 60, 230). */
        let mut src = vec![
            220u8, 30, 40, 255, 220, 30, 40, 255, // row 0 (top)
            15, 60, 230, 255, 15, 60, 230, 255, // row 1 (bottom)
        ];
        let bitmap_info =
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
        let ctx = unsafe {
            CGBitmapContextCreate(
                src.as_mut_ptr().cast(),
                2,
                2,
                8,
                8,
                Some(&space),
                bitmap_info,
            )
        }
        .unwrap();
        let cg_image = CGBitmapContextCreateImage(Some(&ctx)).unwrap();
        drop(ctx);

        let rgba = cg_image_to_rgba(&cg_image).unwrap();
        assert_eq!(rgba.dimensions(), (2, 2));
        assert_eq!(rgba.get_pixel(0, 0).0, [220, 30, 40, 255]);
        assert_eq!(rgba.get_pixel(1, 0).0, [220, 30, 40, 255]);
        assert_eq!(rgba.get_pixel(0, 1).0, [15, 60, 230, 255]);
        assert_eq!(rgba.get_pixel(1, 1).0, [15, 60, 230, 255]);
    }
}
