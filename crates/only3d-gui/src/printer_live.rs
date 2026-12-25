//! Live chamber camera for the Printer panel.
//!
//! Frames come from one open camera session (`only3d_studio::camera::LiveView`) on a thread of
//! their own, so slicing and the tool worker never wait on the camera. The session is opened
//! when the panel starts asking for frames and closed, with a teardown, a few seconds after it
//! is hidden; the thread ends with it. Printers without a stream to stay connected to (P1 and
//! A1 series) are asked for single pictures instead.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

/// Time between the end of one single picture and the start of the next (printers without a
/// stream), and the base of the back-off after a failure.
const INTERVAL: Duration = Duration::from_secs(2);
/// Width single pictures are scaled to (enough for a side panel, cheap to decode and upload).
const WIDTH: u32 = 960;
/// How often the thread looks whether frames are still wanted while it waits for one.
const TICK: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Shared {
    want_until: Option<Instant>,
    running: bool,
    frame: Option<(u64, egui::ColorImage)>,
    at: Option<Instant>,
    error: Option<String>,
    seq: u64,
}

#[derive(Default)]
pub struct CameraFeed {
    shared: Arc<Mutex<Shared>>,
    texture: Option<egui::TextureHandle>,
    shown: u64,
}

impl CameraFeed {
    /// Keep frames coming for the next few seconds (call it every frame the camera is shown).
    pub fn want(&mut self, ctx: &egui::Context, printer: Option<String>) {
        let mut g = self.shared.lock().unwrap();
        g.want_until = Some(Instant::now() + Duration::from_secs(4));
        if g.running {
            return;
        }
        g.running = true;
        drop(g);
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("printer-camera".into())
            .spawn(move || {
                use only3d_studio::camera::LiveView;
                let text = |e: only3d_studio::ToolError| format!("{}\n→ {}", e.message, e.hint);
                let mut failures: u32 = 0;
                let mut live: Option<LiveView> = None;
                // a printer without a stream: single pictures
                let mut single = false;
                loop {
                    let wanted = shared.lock().unwrap().want_until.is_some_and(|t| Instant::now() < t);
                    if !wanted {
                        // the panel is hidden: close the session (a teardown) before the thread ends
                        drop(live.take());
                        shared.lock().unwrap().running = false;
                        return;
                    }
                    let r = if single {
                        only3d_studio::printer::camera_jpeg(printer.as_deref(), Some(WIDTH)).map(|(_, jpg)| jpg).map_err(text)
                    } else {
                        if live.is_none() {
                            match LiveView::open(printer.as_deref()) {
                                Ok(l) => live = Some(l),
                                Err(e) if e.code == "camera_no_stream" => {
                                    single = true;
                                    continue;
                                }
                                Err(e) => {
                                    failures = fail(&shared, &ctx, text(e), failures);
                                    continue;
                                }
                            }
                        }
                        match live.as_mut().unwrap().next_frame(TICK) {
                            Ok(Some(jpg)) => Ok(jpg),
                            // none yet: look whether frames are still wanted
                            Ok(None) => continue,
                            Err(e) => {
                                // the session is over; the next round opens a new one
                                live = None;
                                Err(text(e))
                            }
                        }
                    };
                    match r.and_then(|jpg| decode(&jpg)) {
                        Ok(img) => {
                            let mut g = shared.lock().unwrap();
                            g.seq += 1;
                            let seq = g.seq;
                            g.frame = Some((seq, img));
                            g.at = Some(Instant::now());
                            g.error = None;
                            drop(g);
                            ctx.request_repaint();
                            failures = 0;
                            if single {
                                std::thread::sleep(INTERVAL);
                            }
                        }
                        Err(e) => failures = fail(&shared, &ctx, e, failures),
                    }
                }
            })
            .ok();
    }

    /// The newest frame as a texture, how old it is, and the last error (if the latest grab failed).
    pub fn frame(&mut self, ctx: &egui::Context) -> (Option<egui::TextureHandle>, Option<Duration>, Option<String>) {
        let mut g = self.shared.lock().unwrap();
        if let Some((seq, img)) = g.frame.take() {
            if seq != self.shown {
                self.shown = seq;
                match &mut self.texture {
                    Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                    None => self.texture = Some(ctx.load_texture("printer-camera", img, egui::TextureOptions::LINEAR)),
                }
            }
        }
        (self.texture.clone(), g.at.map(|t| t.elapsed()), g.error.clone())
    }
}

/// Show the error and wait before the next try. After failures the wait grows (10 s, 20 s,
/// 40 s, then every 60 s): a camera that is down or busy with another viewer should not be
/// hammered with connections. No session is open during the wait. Returns the new count.
fn fail(shared: &Mutex<Shared>, ctx: &egui::Context, error: String, failures: u32) -> u32 {
    shared.lock().unwrap().error = Some(error);
    ctx.request_repaint();
    std::thread::sleep(backoff(failures + 1));
    failures + 1
}

fn backoff(failures: u32) -> Duration {
    (INTERVAL * 5 * 2u32.pow(failures.saturating_sub(1).min(3))).min(Duration::from_secs(60))
}

pub(crate) fn decode(jpg: &[u8]) -> Result<egui::ColorImage, String> {
    let mut d = zune_jpeg::JpegDecoder::new(zune_core::bytestream::ZCursor::new(jpg));
    let rgb = d.decode().map_err(|e| format!("camera frame: {e:?}"))?;
    let (w, h) = d.dimensions().ok_or("camera frame without a size")?;
    if rgb.len() != w * h * 3 {
        return Err(format!("camera frame: unexpected {} bytes for {w}x{h}", rgb.len()));
    }
    Ok(egui::ColorImage::from_rgb([w, h], &rgb))
}

#[cfg(test)]
mod tests {
    #[test]
    fn waits_longer_after_each_failure() {
        let secs: Vec<u64> = (1..=6).map(|n| super::backoff(n).as_secs()).collect();
        assert_eq!(secs, [10, 20, 40, 60, 60, 60]);
    }

    #[test]
    fn decodes_a_jpeg() {
        // 2x2 baseline JPEG written by ffmpeg
        let jpg = include_bytes!("../tests/data/tiny.jpg");
        let img = super::decode(jpg).unwrap();
        assert_eq!(img.size, [2, 2]);
    }
}
