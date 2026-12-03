//! Optional cover ambience. Extraction happens on artwork replacement, never on progress frames.
use eframe::egui::{Color32, ColorImage};

const FADE_SECONDS: f64 = 0.32;

#[derive(Default)]
pub(crate) struct Appearance {
    cover: Option<Color32>,
    from: Color32,
    current: Color32,
    target: Color32,
    started: f64,
}

impl Appearance {
    pub(crate) fn set_cover(&mut self, image: Option<&ColorImage>) {
        self.cover = image.and_then(cover_color);
    }

    pub(crate) fn update(&mut self, enabled: bool, now: f64, animate: bool) {
        // Turning it off or losing real artwork must not leave the previous song's color behind.
        let Some(target) = self.cover.filter(|_| enabled) else {
            self.current = Color32::TRANSPARENT;
            self.target = self.current;
            self.from = self.current;
            return;
        };
        if self.target != target {
            self.from = self.current;
            self.target = target;
            self.started = now;
        }
        let t = if animate { ((now - self.started) / FADE_SECONDS).clamp(0.0, 1.0) as f32 } else { 1.0 };
        self.current = crate::paint::mix(self.from, self.target, t * t * (3.0 - 2.0 * t));
    }

    /// Alpha is transition strength. Consumers apply their own restrained surface opacity.
    pub(crate) fn tint(&self) -> Option<Color32> {
        (self.current.a() > 0).then_some(self.current)
    }

    pub(crate) fn animating(&self) -> bool {
        self.current != self.target
    }
}

/// Bounded sampling, weighted towards visible colored pixels. Gray/transparent covers stay neutral.
fn cover_color(image: &ColorImage) -> Option<Color32> {
    let [width, height] = image.size;
    if width == 0 || height == 0 { return None; }
    let step_x = width.div_ceil(32);
    let step_y = height.div_ceil(32);
    let mut sum = [0.0_f32; 3];
    let mut weight = 0.0;
    for y in (0..height).step_by(step_y) {
        for x in (0..width).step_by(step_x) {
            let pixel = image.pixels[y * width + x];
            if pixel.a() < 32 { continue; }
            let [r, g, b, a] = pixel.to_srgba_unmultiplied();
            let rgb = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
            let max = rgb[0].max(rgb[1]).max(rgb[2]);
            let min = rgb[0].min(rgb[1]).min(rgb[2]);
            let saturation = if max > 0.08 { (max - min) / max } else { 0.0 };
            if saturation < 0.12 { continue; }
            let w = saturation * max * a as f32 / 255.0;
            for channel in 0..3 { sum[channel] += rgb[channel] * w; }
            weight += w;
        }
    }
    if weight < 0.001 { return None; }
    let channel = |i: usize| (sum[i] / weight * 255.0).round() as u8;
    Some(Color32::from_rgb(channel(0), channel(1), channel(2)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_color_ignores_gray_and_hidden_pixels() {
        for color in [Color32::BLACK, Color32::WHITE, Color32::GRAY, Color32::TRANSPARENT] {
            assert_eq!(cover_color(&ColorImage::new([8, 8], color)), None);
        }
        let mut image = ColorImage::new([8, 8], Color32::TRANSPARENT);
        image.pixels[0] = Color32::from_rgb(220, 60, 40);
        assert_eq!(cover_color(&image), Some(image.pixels[0]));
        assert_eq!(cover_color(&ColorImage::new([0, 0], Color32::RED)), None);
    }

    #[test]
    fn cover_changes_settle_and_loss_or_disabled_option_clear_immediately() {
        let mut appearance = Appearance::default();
        appearance.set_cover(Some(&ColorImage::new([4, 4], Color32::RED)));
        appearance.update(false, 0.0, true);
        assert_eq!(appearance.tint(), None);
        appearance.update(true, 1.0, true);
        assert!(appearance.animating());
        appearance.update(true, 1.16, true);
        assert!(appearance.tint().unwrap().a() > 0);
        appearance.update(true, 1.33, true);
        assert_eq!(appearance.tint(), Some(Color32::RED));
        assert!(!appearance.animating());
        appearance.set_cover(Some(&ColorImage::new([4, 4], Color32::BLUE)));
        appearance.update(true, 2.0, false);
        assert_eq!(appearance.tint(), Some(Color32::BLUE));
        assert!(!appearance.animating());
        appearance.set_cover(None);
        appearance.update(true, 2.1, true);
        assert_eq!(appearance.tint(), None);
        assert!(!appearance.animating());
    }
}
