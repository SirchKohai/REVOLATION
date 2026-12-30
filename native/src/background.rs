//! Fond d'écran des menus : image fixe, GIF/WebP animé ou vidéo (MP4, MKV, AVI).
//! Tout le décodage se fait hors du fil de l'interface.

use crate::themes::VIDEO_EXT;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::AnimationDecoder;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Les fonds animés sont réduits à cette largeur pour rester légers.
const MAX_ANIM_WIDTH: u32 = 1280;
const MAX_STILL_SIDE: u32 = 3840;

#[derive(Default)]
struct Shared {
    frame: Mutex<Option<ColorImage>>,
    error: Mutex<Option<String>>,
    paused: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn publish(&self, w: usize, h: usize, rgba: &[u8]) {
        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(ColorImage::from_rgba_unmultiplied([w, h], rgba));
    }

    /// Attend l'heure d'affichage de l'image suivante. `false` : fond fermé.
    fn wait(&self, next: &mut Instant, delay: Duration) -> bool {
        *next += delay;
        while !self.stopped() {
            let now = Instant::now();
            if self.paused.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(60));
                *next = Instant::now();
            } else if now >= *next {
                // Machine trop lente : on ne cherche pas à rattraper le retard.
                if now.duration_since(*next) > Duration::from_millis(250) {
                    *next = now;
                }
                return true;
            } else {
                std::thread::sleep((*next - now).min(Duration::from_millis(40)));
            }
        }
        false
    }
}

pub struct Background {
    shared: Arc<Shared>,
    tex: Option<TextureHandle>,
}

impl Background {
    pub fn open(path: &Path) -> Self {
        let shared = Arc::new(Shared::default());
        let (s, p) = (Arc::clone(&shared), path.to_path_buf());
        std::thread::spawn(move || {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let res = if VIDEO_EXT.contains(&ext.as_str()) {
                play_video(&p, &s)
            } else {
                play_image(&p, &ext, &s)
            };
            if let Err(e) = res {
                *s.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            }
        });
        Self { shared, tex: None }
    }

    /// Envoie la dernière image décodée au GPU et renvoie la texture à afficher.
    pub fn texture(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        let frame = self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(img) = frame {
            match self.tex.as_mut() {
                Some(t) => t.set(img, TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("menu_background", img, TextureOptions::LINEAR)),
            }
        }
        self.tex.as_ref()
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Relaxed);
    }

    pub fn take_error(&self) -> Option<String> {
        self.shared.error.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn play_image(path: &Path, ext: &str, s: &Shared) -> Result<(), String> {
    let open = || File::open(path).map(BufReader::new).map_err(|e| format!("Fond illisible : {}", e));
    let bad = |e: image::ImageError| format!("Image non reconnue : {}", e);
    let animated = match ext {
        "gif" => true,
        "webp" => image::codecs::webp::WebPDecoder::new(open()?).map_err(bad)?.has_animation(),
        _ => false,
    };
    if !animated {
        let img = image::ImageReader::new(open()?)
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .decode()
            .map_err(bad)?;
        let img = if img.width().max(img.height()) > MAX_STILL_SIDE {
            img.resize(MAX_STILL_SIDE, MAX_STILL_SIDE, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        s.publish(rgba.width() as usize, rgba.height() as usize, rgba.as_raw());
        return Ok(());
    }
    let mut next = Instant::now();
    while !s.stopped() {
        let frames = if ext == "gif" {
            image::codecs::gif::GifDecoder::new(open()?).map_err(bad)?.into_frames()
        } else {
            image::codecs::webp::WebPDecoder::new(open()?).map_err(bad)?.into_frames()
        };
        let mut count = 0u32;
        for frame in frames {
            let frame = frame.map_err(bad)?;
            let (num, den) = frame.delay().numer_denom_ms();
            // Un délai nul signifie « 100 ms » dans la pratique des navigateurs.
            let ms = if num == 0 { 100.0 } else { (num as f64 / den.max(1) as f64).max(20.0) };
            let buf = frame.into_buffer();
            let buf = if buf.width() > MAX_ANIM_WIDTH {
                let h = (buf.height() as u64 * MAX_ANIM_WIDTH as u64 / buf.width() as u64).max(1) as u32;
                image::imageops::resize(&buf, MAX_ANIM_WIDTH, h, image::imageops::FilterType::Triangle)
            } else {
                buf
            };
            s.publish(buf.width() as usize, buf.height() as usize, buf.as_raw());
            count += 1;
            if !s.wait(&mut next, Duration::from_secs_f64(ms / 1000.0)) {
                return Ok(());
            }
        }
        if count <= 1 {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn play_video(path: &Path, s: &Shared) -> Result<(), String> {
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let codec = |e: windows::core::Error| {
        format!("Windows ne sait pas lire cette vidéo ({}). Essaie un MP4 en H.264.", e.code())
    };
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(codec)?;
        let play = || -> windows::core::Result<()> {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.unwrap();
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;

            let native = reader.GetNativeMediaType(VIDEO, 0)?;
            let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (mut w, mut h) = ((size >> 32) as u32, size as u32);
            if w > MAX_ANIM_WIDTH {
                h = (h as u64 * MAX_ANIM_WIDTH as u64 / w as u64) as u32 & !1;
                w = MAX_ANIM_WIDTH;
            }
            let want = MFCreateMediaType()?;
            want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            want.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64)?;
            // Cadence imposée : celle annoncée par les MKV est parfois deux fois trop basse.
            want.SetUINT64(&MF_MT_FRAME_RATE, (30u64 << 32) | 1)?;
            reader.SetCurrentMediaType(VIDEO, None, &want)?;
            let got = reader.GetCurrentMediaType(VIDEO)?;
            let stride = got.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or(w as i32 * 4);
            let (wu, hu) = (w as usize, h as usize);
            let mut rgba = vec![0u8; wu * hu * 4];

            let mut next = Instant::now();
            let mut last_ts: Option<i64> = None;
            let mut shown = 0u32;
            while !s.stopped() {
                let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    if shown == 0 {
                        return Ok(()); // fichier sans image : ne pas tourner à vide
                    }
                    reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0i64))?;
                    last_ts = None;
                    shown = 0;
                    continue;
                }
                let Some(sample) = sample else { continue };
                // Au plus 30 images par seconde : au-delà, on saute l'affichage.
                let delay = last_ts.map_or(0, |t| (ts - t).clamp(0, 10_000_000));
                if last_ts.is_some() && delay < 250_000 {
                    continue;
                }
                last_ts = Some(ts);
                let buf = sample.ConvertToContiguousBuffer()?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                buf.Lock(&mut ptr, None, Some(&mut len))?;
                let src = std::slice::from_raw_parts(ptr, len as usize);
                let row = stride.unsigned_abs() as usize;
                if src.len() >= row * hu && row >= wu * 4 {
                    for y in 0..hu {
                        let sy = if stride < 0 { hu - 1 - y } else { y };
                        let line = &src[sy * row..sy * row + wu * 4];
                        for (d, p) in rgba[y * wu * 4..].chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                            d.copy_from_slice(&[p[2], p[1], p[0], 255]);
                        }
                    }
                }
                buf.Unlock()?;
                if !s.wait(&mut next, Duration::from_nanos(delay as u64 * 100)) {
                    break;
                }
                s.publish(wu, hu, &rgba);
                shown += 1;
            }
            Ok(())
        };
        let res = play();
        let _ = MFShutdown();
        res.map_err(codec)
    }
}

/// Sous Linux, le décodage est confié à ffmpeg.
#[cfg(target_os = "linux")]
fn play_video(path: &Path, s: &Shared) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    const W: usize = 1280;
    const H: usize = 720;
    let filter = format!("scale={W}:{H}:force_original_aspect_ratio=increase,crop={W}:{H},fps=30");
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-stream_loop", "-1", "-i"])
        .arg(path)
        .args(["-an", "-vf", &filter, "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Installe ffmpeg pour utiliser une vidéo en fond.".to_string())?;
    let mut out = child.stdout.take().ok_or("Lecture vidéo impossible.")?;
    let mut buf = vec![0u8; W * H * 4];
    let mut next = Instant::now();
    let mut shown = false;
    while !s.stopped() && out.read_exact(&mut buf).is_ok() {
        s.publish(W, H, &buf);
        shown = true;
        if !s.wait(&mut next, Duration::from_secs_f64(1.0 / 30.0)) {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if shown { Ok(()) } else { Err("Vidéo illisible.".into()) }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn play_video(_: &Path, _: &Shared) -> Result<(), String> {
    Err("Fond vidéo non pris en charge sur Android : choisis une image ou un GIF.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fichiers produits par `tools/test_media.py` : haut rouge, bas bleu.
    #[test]
    #[ignore]
    fn plays_real_files() {
        let dir = std::env::var("MEDIA_DIR").expect("MEDIA_DIR");
        for name in ["a.mp4", "a.mkv", "a.avi", "a.gif", "a.webp", "a.png", "a.jpg"] {
            let bg = Background::open(&Path::new(&dir).join(name));
            let animated = !matches!(name, "a.png" | "a.jpg" | "a.webp");
            let (mut frames, mut size, t0) = (0, [0, 0], Instant::now());
            while t0.elapsed() < Duration::from_millis(if animated { 3500 } else { 700 }) {
                if let Some(img) = bg.shared.frame.lock().unwrap().take() {
                    frames += 1;
                    size = img.size;
                    let top = img.pixels[size[0] * (size[1] / 8) + size[0] / 2];
                    let bottom = img.pixels[size[0] * (size[1] * 7 / 8) + size[0] / 2];
                    assert!(top.r() > 180 && top.b() < 80, "{name} haut {top:?}");
                    assert!(bottom.b() > 180 && bottom.r() < 80, "{name} bas {bottom:?}");
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            assert_eq!(bg.take_error(), None, "{name}");
            println!("{name}: {frames} images, {size:?}");
            // Les fichiers durent 2 s : au-delà, c'est que la boucle fonctionne.
            assert!(if animated { frames > 55 } else { frames == 1 }, "{name}: {frames}");
        }
        std::fs::write(Path::new(&dir).join("faux.mp4"), b"rien").unwrap();
        let bg = Background::open(&Path::new(&dir).join("faux.mp4"));
        std::thread::sleep(Duration::from_millis(800));
        println!("{:?}", bg.take_error().expect("erreur attendue"));
    }
}
