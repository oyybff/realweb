//! Coordinate transform for the native input bridge.
//!
//! The ASI sends the cursor as a normalized position (0..=65535 across the game's render
//! target). The in-page adapter places the cursor at `nx * innerWidth`, `ny * innerHeight`
//! CSS pixels of the top-level document (and hit-tests clicks at that same CSS position).
//! Chromium receives input through CDP `Input.dispatchMouseEvent`. The Host renders the
//! WebView2 controller with RasterizationScale = DPR and ZoomFactor = 1.0, so CDP mouse
//! coordinates arrive at the page as CSS pixels 1:1 in both mobile and desktop modes
//! (the mobile device-metrics override's DPR changes raster density and the page's
//! `devicePixelRatio`, not the CDP input coordinate units).
//!
//! So the mapping is fully determined by the page's reported inner size. There is no
//! runtime calibration/feedback loop: one formula, testable.

pub const NORMALIZED_MAX: f64 = 65535.0;

/// CSS viewport of the phone screen; output density is defined centrally in display.toml.
pub const DEFAULT_WIDTH: f64 = crate::display::CSS_WIDTH;
pub const DEFAULT_HEIGHT: f64 = crate::display::CSS_HEIGHT;

/// `deviceScaleFactor` in mobile device-metrics override.
pub const MOBILE_DPR: f64 = crate::display::DEVICE_SCALE_FACTOR;

/// Layout of the page currently shown in the phone browser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub inner_w: f64,
    pub inner_h: f64,
    /// CDP coordinate = CSS coordinate * cdp_scale.
    pub cdp_scale: f64,
}

impl Viewport {
    pub fn for_mode(_mobile: bool, inner_w: f64, inner_h: f64) -> Self {
        Self {
            inner_w,
            inner_h,
            // ZoomFactor is 1.0 and density comes from RasterizationScale, so CSS == CDP.
            cdp_scale: 1.0,
        }
    }

    /// Normalized ASI coordinates -> cursor position in page CSS pixels.
    pub fn cursor_css(&self, raw_x: f64, raw_y: f64) -> (f64, f64) {
        let nx = (raw_x / NORMALIZED_MAX).clamp(0.0, 1.0);
        let ny = (raw_y / NORMALIZED_MAX).clamp(0.0, 1.0);
        (nx * self.inner_w, ny * self.inner_h)
    }

    /// Page CSS pixels -> CDP `Input.dispatchMouseEvent` coordinates.
    pub fn css_to_cdp(&self, css_x: f64, css_y: f64) -> (f64, f64) {
        (css_x * self.cdp_scale, css_y * self.cdp_scale)
    }

    /// Convenience: normalized ASI coordinates -> both CSS and CDP positions.
    pub fn to_cdp(&self, raw_x: f64, raw_y: f64) -> ((f64, f64), (f64, f64)) {
        let (css_x, css_y) = self.cursor_css(raw_x, raw_y);
        ((css_x, css_y), self.css_to_cdp(css_x, css_y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_cdp_matches_css_at_dpr3() {
        // With RasterizationScale = DPR and ZoomFactor = 1, CDP coordinates equal CSS pixels.
        let vp = Viewport::for_mode(true, 345.0, 603.0);
        let raw_x = 170.0 / 345.0 * NORMALIZED_MAX;
        let raw_y = 247.0 / 603.0 * NORMALIZED_MAX;
        let ((css_x, css_y), (cdp_x, cdp_y)) = vp.to_cdp(raw_x, raw_y);
        assert!((css_x - 170.0).abs() < 1e-6);
        assert!((css_y - 247.0).abs() < 1e-6);
        assert!((cdp_x - 170.0).abs() < 1e-6);
        assert!((cdp_y - 247.0).abs() < 1e-6);
    }

    #[test]
    fn desktop_is_one_to_one() {
        let vp = Viewport::for_mode(false, 345.0, 603.0);
        let (_, (cdp_x, cdp_y)) = vp.to_cdp(32767.5, 32767.5);
        assert!((cdp_x - 172.5).abs() < 1e-6);
        assert!((cdp_y - 301.5).abs() < 1e-6);
    }

    #[test]
    fn wider_page_uses_reported_inner_size() {
        // A wider page still maps CSS pixels 1:1 through CDP.
        let vp = Viewport::for_mode(true, 690.0, 1206.0);
        let ((css_x, _), (cdp_x, _)) = vp.to_cdp(NORMALIZED_MAX, 0.0);
        assert!((css_x - 690.0).abs() < 1e-6);
        assert!((cdp_x - 690.0).abs() < 1e-6);
    }

    #[test]
    fn configured_output_matches_css_viewport_at_dpr3() {
        assert_eq!(crate::display::RENDER_WIDTH, 1035);
        assert_eq!(crate::display::RENDER_HEIGHT, 1809);
        assert_eq!(crate::display::CSS_WIDTH, 345.0);
        assert_eq!(crate::display::CSS_HEIGHT, 603.0);
        assert_eq!(crate::display::DEVICE_SCALE_FACTOR, 3.0);
        assert_eq!(crate::display::RENDER_WIDTH as f64 / crate::display::CSS_WIDTH, MOBILE_DPR);
        assert_eq!(crate::display::RENDER_HEIGHT as f64 / crate::display::CSS_HEIGHT, MOBILE_DPR);
    }

    #[test]
    fn clamps_out_of_range_values() {
        let vp = Viewport::for_mode(true, 345.0, 603.0);
        assert_eq!(vp.cursor_css(-100.0, 70000.0), (0.0, 603.0));
    }
}
