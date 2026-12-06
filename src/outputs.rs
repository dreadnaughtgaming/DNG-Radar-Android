use crate::{
    model::{Output, Shared, now},
    wire::{Spoke, cat240},
};
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::Arc,
};
fn socket(o: &Output) -> anyhow::Result<UdpSocket> {
    let s = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    s.set_multicast_if_v4(&o.adapter.parse::<Ipv4Addr>()?)?;
    s.set_multicast_ttl_v4(1)?;
    s.set_nonblocking(true)?;
    Ok(s.into())
}
pub fn raw(s: Arc<Shared>) {
    let mut rx = s.video.subscribe();
    std::thread::spawn(move || {
        let mut sock = None;
        let mut last = String::new();
        let mut index = 0;
        loop {
            let b = match rx.blocking_recv() {
                Ok(v) => v,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            };
            if s.stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let c = s.config.lock().unwrap().clone();
            if !c.raw.enabled {
                continue;
            }
            let key = format!("{}:{}:{}", c.raw.address, c.raw.port, c.raw.adapter);
            if key != last {
                match socket(&c.raw) {
                    Ok(v) => {
                        sock = Some(v);
                        last = key
                    }
                    Err(e) => {
                        s.log("Outputs", e.to_string());
                        continue;
                    }
                }
            }
            let Ok((id, bytes)) = crate::wire::untag(&b) else {
                continue;
            };
            let wanted = if !c.raw_radar_id.is_empty() {
                c.raw_radar_id.clone()
            } else if !c.radar_id.is_empty() {
                c.radar_id.clone()
            } else {
                s.radars
                    .lock()
                    .unwrap()
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_default()
            };
            if !id.is_empty() && id != wanted {
                continue;
            }
            if let Ok(spoke) = Spoke::unpack(bytes) {
                match cat240(&spoke, c.sac, c.sic, &mut index) {
                    Ok(packets) => {
                        if let Some(sock) = &sock {
                            let dest =
                                SocketAddrV4::new(c.raw.address.parse().unwrap(), c.raw.port);
                            for p in packets {
                                if let Err(e) = sock.send_to(&p, dest) {
                                    s.log("Outputs", e.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    Err(_) => s.state.lock().unwrap().raw_skipped += 1,
                }
            }
        }
    });
}
pub async fn metadata(s: Arc<Shared>) {
    let mut sock = None;
    let mut last = String::new();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let c = s.config.lock().unwrap().clone();
        if !c.metadata.enabled {
            continue;
        }
        let key = format!(
            "{}:{}:{}",
            c.metadata.address, c.metadata.port, c.metadata.adapter
        );
        if key != last {
            match socket(&c.metadata) {
                Ok(v) => {
                    sock = Some(v);
                    last = key
                }
                Err(e) => {
                    s.log("Outputs", e.to_string());
                    continue;
                }
            }
        }
        let state = s.snapshot();
        let markers: Vec<Value> = state
            .markers
            .iter()
            .map(|m| {
                let mut v = serde_json::to_value(m).unwrap();
                if let (Some(a), Some(b)) = (state.own.lat, state.own.lon) {
                    let (d, t) = crate::nav::bearing(a, b, m.lat, m.lon);
                    v["vrm_m"] = json!(d);
                    v["ebl_true_deg"] = json!(t);
                }
                v
            })
            .collect();
        let value = json!({"format":"DNG-JSON/1","timestamp":now(),"radar_id":state.radar_id,"radars":state.radars,"raw_radar_id":if c.raw_radar_id.is_empty(){&state.radar_id}else{&c.raw_radar_id},"own_ship":state.own,"controls":state.controls,"tracks":state.tracks,"contacts":state.contacts,"sensors":state.sensors,"measurements":state.measurements,"alerts":state.alerts,"grounding":state.safety,"classification":"operator labels are in markers and linked tracks","ais":state.ais,"markers":markers,"video_encoding":"8-bit Mayara palette indices; not RF amplitudes","legend":state.caps["legend"]});
        if let Ok(bytes) = serde_json::to_vec(&value) {
            if bytes.len() <= 60000 {
                if let Some(sock) = &sock {
                    if let Err(e) = sock.send_to(
                        &bytes,
                        format!("{}:{}", c.metadata.address, c.metadata.port),
                    ) {
                        s.log("Outputs", e.to_string());
                    }
                }
            } else {
                s.log(
                    "Outputs",
                    "Metadata exceeds 60 kB; this snapshot was not sent",
                );
            }
        }
    }
}
