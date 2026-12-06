//! Hit-testing uses the radar-only texture, never chart/contact/marker pixels.
use eframe::egui::{ColorImage, Pos2};
pub struct EchoMask {
    width: usize,
    height: usize,
    alpha: Vec<u8>,
    range: u32,
    epoch: u64,
    generated: f64,
}
impl EchoMask {
    pub fn new(image: &ColorImage, range: u32, epoch: u64, generated: f64) -> Self {
        Self {
            width: image.size[0],
            height: image.size[1],
            alpha: image.pixels.iter().map(|p| p.a()).collect(),
            range,
            epoch,
            generated,
        }
    }
    /// Return the nearest visible echo pixel, snapped in the same screen quad as rendering.
    pub fn hit(
        &self,
        quad: [Pos2; 4],
        point: Pos2,
        range: u32,
        epoch: u64,
        now: f64,
    ) -> Option<Pos2> {
        if range != self.range
            || epoch != self.epoch
            || !now.is_finite()
            || !self.generated.is_finite()
            || now < self.generated
            || now - self.generated > 1.0
            || self.width == 0
            || self.height == 0
        {
            return None;
        }
        let x = quad[1] - quad[0];
        let y = quad[3] - quad[0];
        let p = point - quad[0];
        let det = x.x * y.y - x.y * y.x;
        if !det.is_finite() || det.abs() < 0.000001 {
            return None;
        }
        let u = (p.x * y.y - p.y * y.x) / det;
        let v = (x.x * p.y - x.y * p.x) / det;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        let cx = (u * self.width as f32).floor() as i32;
        let cy = (v * self.height as f32).floor() as i32;
        // A three-point screen tolerance stays small at every zoom; sampling is bounded.
        let rx = (3.0 / x.length() * self.width as f32).ceil().clamp(1., 24.) as i32;
        let ry = (3.0 / y.length() * self.height as f32)
            .ceil()
            .clamp(1., 24.) as i32;
        let mut nearest = None;
        let mut best = 3.0f32.powi(2);
        for j in (cy - ry).max(0)..=(cy + ry).min(self.height as i32 - 1) {
            for i in (cx - rx).max(0)..=(cx + rx).min(self.width as i32 - 1) {
                if self.alpha[j as usize * self.width + i as usize] < 8 {
                    continue;
                }
                let pos = quad[0]
                    + x * ((i as f32 + 0.5) / self.width as f32)
                    + y * ((j as f32 + 0.5) / self.height as f32);
                // Test the displayed pixel area, not just its centre. At close zoom a
                // single radar pixel can cover many screen points.
                let near = quad[0]
                    + x * u.clamp(
                        i as f32 / self.width as f32,
                        (i + 1) as f32 / self.width as f32,
                    )
                    + y * v.clamp(
                        j as f32 / self.height as f32,
                        (j + 1) as f32 / self.height as f32,
                    );
                let d = near.distance_sq(point);
                if d <= best {
                    best = d;
                    nearest = Some(pos);
                }
            }
        }
        nearest
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Vec2};
    fn quad(origin: Pos2, x: Vec2, y: Vec2) -> [Pos2; 4] {
        [origin, origin + x, origin + x + y, origin + y]
    }
    fn fixture() -> EchoMask {
        let mut image = ColorImage::new([64, 64], vec![Color32::TRANSPARENT; 4096]);
        image.pixels[20 * 64 + 40] = Color32::from_rgba_unmultiplied(60, 240, 130, 200);
        EchoMask::new(&image, 1852, 7, 100.)
    }
    #[test]
    fn blank_pixels_do_not_create_hits() {
        let m = fixture();
        let q = quad(Pos2::ZERO, Vec2::new(640., 0.), Vec2::new(0., 640.));
        assert!(m.hit(q, Pos2::new(100., 100.), 1852, 7, 100.2).is_none());
        assert!(m.hit(q, Pos2::new(-1., 205.), 1852, 7, 100.2).is_none());
    }
    #[test]
    fn echo_is_selected_and_snapped_with_small_tolerance() {
        let m = fixture();
        let q = quad(Pos2::ZERO, Vec2::new(640., 0.), Vec2::new(0., 640.));
        assert_eq!(
            m.hit(q, Pos2::new(407., 205.), 1852, 7, 100.2),
            Some(Pos2::new(405., 205.))
        );
        assert!(m.hit(q, Pos2::new(414., 205.), 1852, 7, 100.2).is_none());
    }
    #[test]
    fn close_zoom_accepts_the_whole_visible_echo_pixel() {
        let m = fixture();
        let q = quad(Pos2::ZERO, Vec2::new(6400., 0.), Vec2::new(0., 6400.));
        assert_eq!(
            m.hit(q, Pos2::new(4098., 2098.), 1852, 7, 100.2),
            Some(Pos2::new(4050., 2050.))
        );
        assert!(m.hit(q, Pos2::new(4104., 2050.), 1852, 7, 100.2).is_none());
    }
    #[test]
    fn head_up_pan_and_two_view_scales_match_the_render_quad() {
        let m = fixture();
        for q in [
            quad(
                Pos2::new(800., 100.),
                Vec2::new(0., 640.),
                Vec2::new(-640., 0.),
            ),
            quad(
                Pos2::new(-200., -300.),
                Vec2::new(1280., 0.),
                Vec2::new(0., 1280.),
            ),
            quad(
                Pos2::new(1000., 200.),
                Vec2::new(320., 0.),
                Vec2::new(0., 320.),
            ),
        ] {
            let hit = q[0] + (q[1] - q[0]) * (40.5 / 64.) + (q[3] - q[0]) * (20.5 / 64.);
            assert!(m.hit(q, hit, 1852, 7, 100.2).unwrap().distance(hit) < 0.01);
        }
    }
    #[test]
    fn stale_wrong_range_or_reconnected_radar_is_not_pickable() {
        let m = fixture();
        let q = quad(Pos2::ZERO, Vec2::new(640., 0.), Vec2::new(0., 640.));
        for (range, epoch, t) in [(3704, 7, 100.2), (1852, 8, 100.2), (1852, 7, 101.1)] {
            assert!(m.hit(q, Pos2::new(405., 205.), range, epoch, t).is_none());
        }
    }
    #[test]
    fn another_antenna_or_chart_cannot_supply_the_echo() {
        let m = fixture();
        let blank = EchoMask::new(
            &ColorImage::new([64, 64], vec![Color32::TRANSPARENT; 4096]),
            1852,
            7,
            100.,
        );
        let q = quad(Pos2::ZERO, Vec2::new(640., 0.), Vec2::new(0., 640.));
        let p = Pos2::new(405., 205.);
        assert!(m.hit(q, p, 1852, 7, 100.2).is_some());
        assert!(blank.hit(q, p, 1852, 7, 100.2).is_none());
    }
}
