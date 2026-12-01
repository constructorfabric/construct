//! The camera of a Mac: a screenshot of everything that is on the screens, taken in memory.
//!
//! Built on macOS only, with safe bindings only (the workspace forbids unsafe code).
//!
//! * The picture comes from the window server's own image of the windows that are on the screens
//!   (`CGWindowListCreateImage`, over the whole desktop, at the nominal resolution of the
//!   displays so that the buffer stays small). The system deprecates that call in favour of
//!   `ScreenCaptureKit`, whose stream cannot be used without unsafe code; the call still works,
//!   and this is the one place to move it from when it does not.
//! * Nothing is written anywhere: the pixels are copied out of the image into memory, and the
//!   image is released when the call returns. The `screencapture` program is never used, as it
//!   writes a file.
//! * The Screen Recording grant is read without asking ([`CGPreflightScreenCaptureAccess`], no
//!   prompt). Without it the system gives a picture of the desktop alone, which is a wrong
//!   answer that looks right, so a missing grant is reported as [`Failure::NeedsPermission`]
//!   and no picture is taken. The system's own prompt cannot be raised without unsafe code, and
//!   a run cannot click it: the person gives the grant in System Settings.
//! * The grant is looked at just before the call, not during it: a grant taken away in between
//!   gives a picture of the desktop alone, which the reader of this version never looks at (it
//!   keeps the time, and the person was there).
//! * What the picture shows is never logged or put in an error: the failures are fixed codes.

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
#[allow(deprecated)] // see the module doc: the replacement needs unsafe code
use objc2_core_graphics::CGWindowListCreateImage;
use objc2_core_graphics::{
    CGDataProvider, CGImage, CGPreflightScreenCaptureAccess, CGWindowImageOption,
    CGWindowListOption, kCGNullWindowID,
};

use crate::screen::Failure;
use crate::screenshots::{Camera, Screenshot};

/// Bits in each part of a pixel, and in a whole pixel: blue, green, red and alpha, a byte each.
const BITS_PER_COMPONENT: usize = 8;
const BITS_PER_PIXEL: usize = 32;

/// The camera of a Mac.
pub struct MacCamera;

/// The rectangle that holds every display: the system's `CGRectInfinite`, which the bindings do
/// not give.
fn whole_desktop() -> CGRect {
    CGRect::new(
        CGPoint::new(-f64::MAX / 2.0, -f64::MAX / 2.0),
        CGSize::new(f64::MAX, f64::MAX),
    )
}

/// Whether the person has given this program the Screen Recording grant. It asks nothing.
#[must_use]
pub fn screen_recording_granted() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// The size of the picture is what its pixels say: a picture that is not 8 bits to a part and 32
/// to a pixel, or whose buffer is shorter than its rows, is not one this program can read.
fn layout_is_sound(
    width: usize,
    height: usize,
    bytes_per_row: usize,
    bits_per_component: usize,
    bits_per_pixel: usize,
    length: usize,
) -> bool {
    width > 0
        && height > 0
        && bits_per_component == BITS_PER_COMPONENT
        && bits_per_pixel == BITS_PER_PIXEL
        && width
            .checked_mul(BITS_PER_PIXEL / 8)
            .is_some_and(|row| bytes_per_row >= row)
        && bytes_per_row
            .checked_mul(height)
            .is_some_and(|total| length >= total)
}

fn copy_out(image: &CGImage) -> Result<Screenshot, Failure> {
    let (width, height) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let bytes_per_row = CGImage::bytes_per_row(Some(image));
    let provider = CGImage::data_provider(Some(image)).ok_or(Failure::Failed("no pixels"))?;
    let data = CGDataProvider::data(Some(&provider)).ok_or(Failure::Failed("no pixels"))?;
    let pixels = data.to_vec();
    if !layout_is_sound(
        width,
        height,
        bytes_per_row,
        CGImage::bits_per_component(Some(image)),
        CGImage::bits_per_pixel(Some(image)),
        pixels.len(),
    ) {
        return Err(Failure::Failed("pixel format"));
    }
    Ok(Screenshot {
        width,
        height,
        bytes_per_row,
        pixels,
    })
}

impl Camera for MacCamera {
    fn supported(&self) -> bool {
        true
    }

    #[allow(deprecated)] // see the module doc: the replacement needs unsafe code
    fn capture(&self) -> Result<Screenshot, Failure> {
        if !screen_recording_granted() {
            return Err(Failure::NeedsPermission);
        }
        let image = CGWindowListCreateImage(
            whole_desktop(),
            CGWindowListOption::OptionOnScreenOnly,
            kCGNullWindowID,
            CGWindowImageOption::NominalResolution,
        )
        .ok_or(Failure::Failed("no image"))?;
        copy_out(&image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_layout_is_accepted() {
        // 3 pixels wide, 2 rows, 16 bytes to a row (padding at the end of each row).
        assert!(layout_is_sound(3, 2, 16, 8, 32, 32));
        assert!(layout_is_sound(3, 2, 12, 8, 32, 24));
    }

    #[test]
    fn a_wrong_layout_is_refused() {
        // no size
        assert!(!layout_is_sound(0, 2, 12, 8, 32, 24));
        assert!(!layout_is_sound(3, 0, 12, 8, 32, 24));
        // another pixel format
        assert!(!layout_is_sound(3, 2, 12, 16, 64, 24));
        assert!(!layout_is_sound(3, 2, 12, 8, 24, 24));
        // a row shorter than its pixels
        assert!(!layout_is_sound(3, 2, 8, 8, 32, 24));
        // a buffer shorter than its rows
        assert!(!layout_is_sound(3, 2, 12, 8, 32, 23));
        // sizes that overflow
        assert!(!layout_is_sound(usize::MAX, 2, usize::MAX, 8, 32, 24));
        assert!(!layout_is_sound(3, usize::MAX, 12, 8, 32, 24));
    }
}
