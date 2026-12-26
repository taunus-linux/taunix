//! On the device: stream N frames (default 90) through the profile's pipeline and the ISP, print
//! timing, exposure and white balance. Saves no pictures.
use std::time::Instant;
use taunus_camera::{exposure::Exposure, isp, pipeline, v4l2};

fn main() -> Result<(), String> {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(90);
    let p = taunus_device::get().map_err(|e| e.to_string())?;
    let c = p.camera.capture.as_ref().ok_or("no [camera.capture]")?;
    if let Ok(s) = std::os::unix::net::UnixStream::connect(taunus_system::hwd::SOCKET) {
        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
        let mut l = String::new();
        let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(s), &mut l);
        println!("taunus-hwd: {}", l.trim());
    }
    let t0 = Instant::now();
    let pl = pipeline::open(c)?;
    println!("open {} ms, stride {}", t0.elapsed().as_millis(), pl.stream.stride);
    let mut isp = isp::Isp::new(
        isp::Order::parse(&c.bayer).unwrap(),
        isp::Packing::parse(&c.packing).unwrap(),
        isp::Turn { rotation: c.rotation, mirror: c.front },
        c.black_level,
    );
    let r = |id| pl.sensor.range(id).map(|(a, b, d)| (a, b, pl.sensor.get(id).unwrap_or(d)));
    let mut ae = Exposure::new(
        r(v4l2::CID_EXPOSURE).ok_or("no exposure")?,
        r(v4l2::CID_ANALOGUE_GAIN).ok_or("no gain")?,
    );
    let (w, h) = isp.out_size(pl.stream.width, pl.stream.height);
    let mut out = vec![0u8; (w * h * 3) as usize];
    let (mut busy, mut last) = (0u128, Instant::now());
    for i in 0..n {
        let f = pl.stream.next(1000)?.ok_or("timeout")?;
        let t = Instant::now();
        let s = isp.process(
            f.data,
            pl.stream.stride as usize,
            pl.stream.width,
            pl.stream.height,
            &mut out,
        );
        busy += t.elapsed().as_micros();
        drop(f);
        isp.balance(&s);
        if let Some((e, g)) = ae.update(&s, isp.gains) {
            let _ = pl.sensor.set(v4l2::CID_EXPOSURE, e);
            let _ = pl.sensor.set(v4l2::CID_ANALOGUE_GAIN, g);
        }
        if i % 15 == 14 {
            let fps = 15.0 / last.elapsed().as_secs_f32();
            last = Instant::now();
            let ms = busy as f32 / 1000.0 / (i + 1) as f32;
            let (exp, gain, wb) = (ae.exposure, ae.gain_now, isp.gains);
            println!(
                "{i:3}: {fps:4.1} fps, isp {ms:.1} ms, rgb {:.3} {:.3} {:.3} clip {:.2}, \
                 exp {exp} gain {gain}, wb {:.2} {:.2}",
                s.r, s.g, s.b, s.clipped, wb[0], wb[2]
            );
        }
    }
    Ok(())
}
