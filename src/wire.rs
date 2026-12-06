use anyhow::{Result, ensure};
#[derive(Clone)]
pub struct Spoke {
    pub spokes: u16,
    pub angle: u16,
    pub range: u32,
    pub bearing: Option<f32>,
    pub time: f64,
    pub data: Vec<u8>,
}
impl Spoke {
    pub fn pack(&self) -> Vec<u8> {
        let mut b = b"DNG1".to_vec();
        b.extend(self.spokes.to_be_bytes());
        b.extend(self.angle.to_be_bytes());
        b.extend(self.range.to_be_bytes());
        b.extend(self.bearing.unwrap_or(f32::NAN).to_be_bytes());
        b.extend(self.time.to_be_bytes());
        b.extend((self.data.len() as u16).to_be_bytes());
        b.extend(&self.data);
        b
    }
    pub fn unpack(b: &[u8]) -> Result<Self> {
        ensure!(b.len() >= 26 && &b[..4] == b"DNG1", "Invalid video frame");
        let n = u16::from_be_bytes(b[4..6].try_into()?);
        let a = u16::from_be_bytes(b[6..8].try_into()?);
        let r = u32::from_be_bytes(b[8..12].try_into()?);
        let v = f32::from_be_bytes(b[12..16].try_into()?);
        let t = f64::from_be_bytes(b[16..24].try_into()?);
        let c = u16::from_be_bytes(b[24..26].try_into()?) as usize;
        ensure!(
            n > 0 && a < n && r > 0 && c > 0 && c <= 16384 && b.len() == 26 + c && t.is_finite(),
            "Invalid video geometry"
        );
        Ok(Self {
            spokes: n,
            angle: a,
            range: r,
            bearing: v.is_finite().then_some(v),
            time: t,
            data: b[26..].into(),
        })
    }
}
fn var(b: &[u8], p: &mut usize) -> Result<u64> {
    let mut v = 0;
    for s in (0..70).step_by(7) {
        ensure!(*p < b.len(), "Truncated protobuf");
        let c = b[*p];
        *p += 1;
        ensure!(s < 63 || c < 2, "Protobuf overflow");
        v |= ((c & 127) as u64) << s;
        if c < 128 {
            return Ok(v);
        }
    }
    anyhow::bail!("Invalid varint")
}
enum F<'a> {
    N(u64),
    B(&'a [u8]),
}
fn fields(b: &[u8]) -> Result<Vec<(u64, F<'_>)>> {
    let mut p = 0;
    let mut out = vec![];
    while p < b.len() {
        let k = var(b, &mut p)?;
        ensure!(k >> 3 > 0, "Invalid tag");
        let v = match k & 7 {
            0 => F::N(var(b, &mut p)?),
            1 | 2 | 5 => {
                let n = if k & 7 == 2 {
                    var(b, &mut p)? as usize
                } else if k & 7 == 1 {
                    8
                } else {
                    4
                };
                ensure!(n <= b.len() - p, "Truncated field");
                let v = &b[p..p + n];
                p += n;
                F::B(v)
            }
            _ => anyhow::bail!("Invalid wire type"),
        };
        out.push((k >> 3, v));
    }
    Ok(out)
}
pub fn mayara(b: &[u8], n: u16) -> Result<Vec<Spoke>> {
    ensure!(
        b.len() <= 4 * 1024 * 1024 && n > 0,
        "Oversized radar message"
    );
    let mut out = vec![];
    for (k, v) in fields(b)? {
        if k != 2 {
            continue;
        }
        let F::B(msg) = v else { continue };
        let (mut a, mut r, mut bearing, mut t, mut data) =
            (0, 0, None, crate::model::now(), &[][..]);
        for (k, v) in fields(msg)? {
            match (k, v) {
                (1, F::N(v)) => a = v,
                (2, F::N(v)) => bearing = Some(v as f32 * 360. / n as f32),
                (3, F::N(v)) => r = v,
                (4, F::N(v)) => t = v as f64 / 1000.,
                (5, F::B(v)) => data = v,
                _ => {}
            }
        }
        if a < n as u64 && r > 0 && r <= u32::MAX as u64 && !data.is_empty() && data.len() <= 16384
        {
            out.push(Spoke {
                spokes: n,
                angle: a as u16,
                range: r as u32,
                bearing,
                time: t,
                data: data.into(),
            })
        }
    }
    Ok(out)
}
pub fn cat240(s: &Spoke, sac: u8, sic: u8, index: &mut u32) -> Result<Vec<Vec<u8>>> {
    let b = s
        .bearing
        .ok_or_else(|| anyhow::anyhow!("Measured true bearing required"))?;
    ensure!(s.data.len() > 1, "Insufficient cells");
    let ns = s.range as f64 / (s.data.len() - 1) as f64 * 2e9 / 299792458.;
    let nano = ns.round().max(1.);
    let femto = (ns * 1e6).round();
    let fine = (nano - ns).abs() / ns > 0.005 && femto >= 1. && femto <= u32::MAX as f64;
    let cell = if fine { femto } else { nano } as u32;
    let a = (b as f64 / 360. * 65536.).round() as u16;
    let e = (((b as f64 + 360. / s.spokes as f64) % 360.) / 360. * 65536.).round() as u16;
    let tod = ((s.time.rem_euclid(86400.) * 128.) as u32).to_be_bytes();
    let mut out = vec![];
    for (i, part) in s.data.chunks(1344).enumerate() {
        let mut p = vec![240, 0, 0, if fine { 0xe7 } else { 0xeb }, 0xa8, sac, sic, 2];
        p.extend(index.to_be_bytes());
        p.extend(a.to_be_bytes());
        p.extend(e.to_be_bytes());
        p.extend(((i * 1344) as u32).to_be_bytes());
        p.extend(cell.to_be_bytes());
        p.extend([0, 4]);
        p.extend((part.len() as u16).to_be_bytes());
        p.extend(&(part.len() as u32).to_be_bytes()[1..]);
        let blocks = part.len().div_ceil(64);
        p.push(blocks as u8);
        p.extend(part);
        p.resize(p.len() + blocks * 64 - part.len(), 0);
        p.extend(&tod[1..]);
        let len = p.len() as u16;
        p[1..3].copy_from_slice(&len.to_be_bytes());
        out.push(p);
        *index = index.wrapping_add(1);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_and_cat() {
        let mut s = Spoke {
            spokes: 2048,
            angle: 3,
            range: 1852,
            bearing: Some(12.),
            time: 100.,
            data: vec![50; 4096],
        };
        let b = s.pack();
        assert_eq!(Spoke::unpack(&b).unwrap().data, s.data);
        assert!(Spoke::unpack(&b[..b.len() - 1]).is_err());
        for p in cat240(&s, 3, 7, &mut 0).unwrap() {
            assert!(p.len() <= 1400);
            assert_eq!(u16::from_be_bytes([p[1], p[2]]) as usize, p.len());
        }
        s.bearing = None;
        assert!(cat240(&s, 0, 1, &mut 0).is_err());
    }
    #[test]
    fn malformed_proto() {
        assert!(mayara(&[18, 255], 2048).is_err());
    }
}

#[cfg(test)]
mod reference_test {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn cat_matches_python_reference() {
        let s = Spoke {
            spokes: 2048,
            angle: 3,
            range: 1852,
            bearing: Some(12.),
            time: 100.,
            data: vec![50; 4096],
        };
        let packets = cat240(&s, 3, 7, &mut 0).unwrap();
        let data: Vec<u8> = packets.into_iter().flatten().collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(data)),
            "da4f584a6494e75d111f96d80d9af5cdb8dc45807624e9980e91bf9cf937056d"
        );
    }
}

/// DNG2 envelope scopes the unchanged DNG1 spoke to one antenna.
pub fn tagged(id: &str, spoke: &[u8]) -> anyhow::Result<Vec<u8>> {
    ensure!(!id.is_empty() && id.len() <= 128, "Invalid radar ID");
    let mut b = b"DNG2".to_vec();
    b.push(id.len() as u8);
    b.extend(id.as_bytes());
    b.extend(spoke);
    Ok(b)
}
pub fn untag(b: &[u8]) -> anyhow::Result<(&str, &[u8])> {
    if b.starts_with(b"DNG1") {
        Spoke::unpack(b)?;
        return Ok(("", b));
    }
    ensure!(
        b.len() >= 6 && b.starts_with(b"DNG2"),
        "Invalid antenna frame"
    );
    let n = b[4] as usize;
    ensure!(
        n > 0 && n <= 128 && b.len() >= 5 + n + 26,
        "Invalid antenna ID length"
    );
    let id = std::str::from_utf8(&b[5..5 + n])?;
    Spoke::unpack(&b[5 + n..])?;
    Ok((id, &b[5 + n..]))
}

#[cfg(test)]
mod antenna_tests {
    use super::*;
    #[test]
    fn antenna_envelopes_keep_identity_and_reject_truncation() {
        let spoke = Spoke {
            spokes: 1024,
            angle: 1,
            range: 1852,
            bearing: Some(0.),
            time: 1.,
            data: vec![1, 2, 3],
        }
        .pack();
        for id in ["HALO24-A", "Radar-B"] {
            let b = tagged(id, &spoke).unwrap();
            let (tag, p) = untag(&b).unwrap();
            assert_eq!(tag, id);
            assert_eq!(p, spoke);
            assert!(untag(&b[..8]).is_err());
        }
        assert!(tagged("", &spoke).is_err());
    }
}
