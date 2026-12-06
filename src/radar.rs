use crate::{
    model::{Shared, now},
    wire::{Spoke, untag},
};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{Color32, ColorImage};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};
pub struct RadarImage {
    pub id: String,
    pub image: ColorImage,
    pub range: u32,
    pub epoch: u64,
    pub generated: f64,
}
pub struct Radar {
    pub sweeps: Arc<Mutex<BTreeMap<String, crate::rotation::Sweep>>>,
    pub images: Receiver<RadarImage>,
    pub threshold: Arc<AtomicU32>,
    pub persistence: Arc<AtomicU32>,
}
struct Buffer {
    amps: Vec<u8>,
    times: Vec<f64>,
    range: u32,
    last: f64,
    epoch: u64,
    rotation: crate::rotation::Rotation,
}
pub fn start(s: Arc<Shared>, master: bool) -> Radar {
    let (tx, images) = bounded(16);
    let sweeps = Arc::new(Mutex::new(BTreeMap::new()));
    let sweep_out = sweeps.clone();
    let threshold = Arc::new(AtomicU32::new(12));
    let persistence = Arc::new(AtomicU32::new(8));
    let (th, pe) = (threshold.clone(), persistence.clone());
    let mut rx = s.video.subscribe();
    std::thread::spawn(move || {
        let mut buffers = BTreeMap::<String, Buffer>::new();
        loop {
            let bytes = match rx.blocking_recv() {
                Ok(v) => v,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            };
            if s.stop.load(Ordering::Relaxed) {
                break;
            }
            let Ok((tag, bytes)) = untag(&bytes) else {
                continue;
            };
            let Ok(spoke) = Spoke::unpack(bytes) else {
                continue;
            };
            let (id, own, colors, epoch) = if master {
                let own = s.nav.lock().unwrap().snapshot(now());
                let child = s.radars.lock().unwrap().get(tag).cloned();
                let meta = if let Some(child) = child {
                    let state = child.state.lock().unwrap();
                    (
                        state.radar_id.clone(),
                        state.caps["legend"]["pixelColors"].as_u64().unwrap_or(256),
                        state.radar_epoch,
                    )
                } else {
                    let state = s.state.lock().unwrap();
                    (
                        state.radar_id.clone(),
                        state.caps["legend"]["pixelColors"].as_u64().unwrap_or(256),
                        state.radar_epoch,
                    )
                };
                (
                    if tag.is_empty() { meta.0 } else { tag.into() },
                    own,
                    meta.1,
                    meta.2,
                )
            } else {
                let state = s.state.lock().unwrap();
                let r = state.radars.get(tag);
                (
                    if tag.is_empty() {
                        state.radar_id.clone()
                    } else {
                        tag.into()
                    },
                    state.own.clone(),
                    r.map(|r| &r.caps).unwrap_or(&state.caps)["legend"]["pixelColors"]
                        .as_u64()
                        .unwrap_or(256),
                    r.map(|r| r.epoch).unwrap_or(state.radar_epoch),
                )
            };
            if buffers.len() >= 8 && !buffers.contains_key(&id) {
                buffers.retain(|_, v| now() - v.last < 10.);
                if buffers.len() >= 8 {
                    continue;
                }
            }
            let buffer = buffers.entry(id.clone()).or_insert_with(|| Buffer {
                amps: vec![0; 262144],
                times: vec![0.; 262144],
                range: 0,
                last: 0.,
                epoch,
                rotation: Default::default(),
            });
            if buffer.range != spoke.range || buffer.epoch != epoch {
                buffer.rotation = Default::default();
                buffer.range = spoke.range;
                buffer.epoch = epoch;
                buffer.amps.fill(0);
                buffer.times.fill(0.);
            }
            let a = spoke
                .bearing
                .map(|v| v as f64)
                .unwrap_or(
                    spoke.angle as f64 * 360. / spoke.spokes as f64 + own.orientation.unwrap_or(0.),
                )
                .to_radians();
            let stamp = now();
            buffer.rotation.observe(
                spoke.angle as f64 * 360. / spoke.spokes as f64,
                spoke.time,
                stamp,
            );
            {
                let mut values = sweep_out.lock().unwrap();
                values.retain(|_, sweep: &mut crate::rotation::Sweep| stamp - sweep.received < 10.);
                values.insert(
                    id.clone(),
                    crate::rotation::Sweep {
                        bearing: a.to_degrees(),
                        received: stamp,
                        range: spoke.range,
                        epoch,
                        rpm: buffer.rotation.rpm,
                    },
                );
            }
            let colors = colors.clamp(2, 256) as usize;
            for (i, v) in spoke.data.iter().enumerate() {
                if *v == 0 {
                    continue;
                }
                let amplitude = if (*v as usize) < colors {
                    (*v as f32 / (colors - 1) as f32 * 255.) as u8
                } else {
                    255
                };
                let r = i as f64 / (spoke.data.len() - 1).max(1) as f64 * 255.;
                let (x, y) = (
                    (256. + r * a.sin()).round() as i32,
                    (256. - r * a.cos()).round() as i32,
                );
                for dx in 0..2 {
                    for dy in 0..2 {
                        let (x, y) = (x + dx, y + dy);
                        if (0..512).contains(&x) && (0..512).contains(&y) {
                            let i = y as usize * 512 + x as usize;
                            buffer.amps[i] = amplitude;
                            buffer.times[i] = stamp;
                        }
                    }
                }
            }
            if stamp - buffer.last >= 0.1 {
                let age = pe.load(Ordering::Relaxed).max(1) as f64;
                let mut image = ColorImage::new([512, 512], vec![Color32::TRANSPARENT; 262144]);
                let demo = s.state.lock().unwrap().demo_position.is_some();
                for (i, p) in image.pixels.iter_mut().enumerate() {
                    let f = (1. - (stamp - buffer.times[i]) / age).clamp(0., 1.);
                    if buffer.amps[i] >= th.load(Ordering::Relaxed) as u8 && f > 0. {
                        *p = if demo {
                            demo_color(buffer.amps[i], f)
                        } else {
                            Color32::from_rgba_unmultiplied(
                                60,
                                240,
                                130,
                                (buffer.amps[i] as f64 * f * 0.85) as u8,
                            )
                        };
                    }
                }
                let _ = tx.try_send(RadarImage {
                    id,
                    image,
                    range: buffer.range,
                    epoch: buffer.epoch,
                    generated: stamp,
                });
                buffer.last = stamp;
            }
        }
    });
    Radar {
        sweeps,
        images,
        threshold,
        persistence,
    }
}

fn demo_color(amplitude: u8, fade: f64) -> Color32 {
    let t = ((amplitude as f64 - 64.) / 191.).clamp(0., 1.);
    Color32::from_rgba_unmultiplied(
        (255. * (2. * t).min(1.)).round() as u8,
        (255. * (2. * (1. - t)).min(1.)).round() as u8,
        0,
        (220. * fade.clamp(0., 1.) * (amplitude as f64 / 64.).min(1.)) as u8,
    )
}
#[cfg(test)]
mod demo_tests {
    use super::*;
    #[test]
    fn demo_palette_has_green_edge_yellow_middle_red_core() {
        assert_eq!(demo_color(64, 1.).to_array(), [0, 220, 0, 220]);
        let middle = demo_color(160, 1.);
        assert!(middle.r() >= 218 && middle.g() >= 218);
        assert_eq!(demo_color(255, 1.).to_array(), [220, 0, 0, 220]);
        assert_eq!(demo_color(255, 0.).a(), 0);
    }
}
