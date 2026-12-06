//! Rotation is measured from relative antenna azimuth and source timestamps.
//! Heading changes therefore cannot change the measured antenna RPM.
#[derive(Clone, Copy, Default)]
pub struct Sweep {
    pub bearing: f64,
    pub received: f64,
    pub range: u32,
    pub epoch: u64,
    pub rpm: Option<f64>,
}
impl Sweep {
    pub fn fresh(&self, now: f64, epoch: u64) -> bool {
        self.epoch == epoch && (0.0..=1.0).contains(&(now - self.received))
    }
    pub fn bearing_at(&self, now: f64) -> f64 {
        // Short interpolation only; never animate through an outage.
        (self.bearing + self.rpm.unwrap_or(0.) * 6. * (now - self.received).clamp(0., 0.15))
            .rem_euclid(360.)
    }
}
#[derive(Default)]
pub struct Rotation {
    previous: Option<(f64, f64, f64)>,
    start: f64,
    last_motion: f64,
    degrees: f64,
    pub rpm: Option<f64>,
}
impl Rotation {
    pub fn observe(&mut self, angle: f64, source: f64, received: f64) {
        if !angle.is_finite() || !source.is_finite() || !received.is_finite() {
            return;
        }
        let angle = angle.rem_euclid(360.);
        let previous = self.previous.replace((angle, source, received));
        let Some((old, time, arrival)) = previous else {
            self.start = source;
            self.last_motion = received;
            return;
        };
        let delta = (angle - old).rem_euclid(360.);
        if source < time || received < arrival || received - arrival > 1. || delta > 90. {
            self.start = source;
            self.degrees = 0.;
            self.rpm = None;
            return;
        }
        if delta > 0. {
            self.last_motion = received;
        } else if received - self.last_motion > 1. {
            self.rpm = None;
            self.start = source;
            self.degrees = 0.;
        }
        self.degrees += delta;
        if self.degrees >= 360. {
            let elapsed = source - self.start;
            let rpm = self.degrees / 6. / elapsed;
            self.rpm = (elapsed > 0. && (1.0..=120.0).contains(&rpm)).then_some(rpm);
            self.start = source;
            self.degrees = 0.;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrap_and_batched_arrivals_measure_source_speed() {
        let mut r = Rotation::default();
        for i in 0..=720 {
            r.observe(
                (350. + i as f64) % 360.,
                i as f64 / 144.,
                (i / 20) as f64 * 20. / 144.,
            );
        }
        assert!((r.rpm.unwrap() - 24.).abs() < 0.001);
    }
    #[test]
    fn speed_changes_and_outages() {
        let mut r = Rotation::default();
        for i in 0..=360 {
            r.observe(i as f64 % 360., i as f64 / 144., i as f64 / 144.);
        }
        for i in 1..=360 {
            r.observe(
                i as f64 % 360.,
                2.5 + i as f64 / 288.,
                2.5 + i as f64 / 288.,
            );
        }
        assert!((r.rpm.unwrap() - 48.).abs() < 0.001);
        r.observe(1., 10., 10.);
        assert!(r.rpm.is_none());
        r.observe(359., 10.1, 10.1);
        assert!(r.rpm.is_none());
    }
    #[test]
    fn repeated_stationary_spokes_clear_old_rpm() {
        let mut r = Rotation::default();
        for i in 0..=360 {
            r.observe(i as f64 % 360., i as f64 / 144., i as f64 / 144.);
        }
        assert!(r.rpm.is_some());
        for i in 1..=20 {
            r.observe(0., 2.5 + i as f64 * 0.1, 2.5 + i as f64 * 0.1);
        }
        assert!(r.rpm.is_none());
    }
    #[test]
    fn sweep_is_bounded_and_epoch_scoped() {
        let s = Sweep {
            bearing: 350.,
            received: 100.,
            range: 1852,
            epoch: 4,
            rpm: Some(24.),
        };
        assert!(s.fresh(100.2, 4));
        assert!(!s.fresh(101.1, 4));
        assert!(!s.fresh(100.2, 5));
        assert!((s.bearing_at(100.1) - 4.4).abs() < 0.001);
        assert_eq!(s.bearing_at(101.), s.bearing_at(102.));
    }
}
