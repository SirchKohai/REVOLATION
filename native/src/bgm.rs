use crate::config::music_dir;
use rand::seq::SliceRandom;
use rodio::buffer::SamplesBuffer;
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const SFX_MOUSEOVER_OGG: &[u8] = include_bytes!("../assets/sfx_mouseover.ogg");
const SFX_PRESS_OGG: &[u8] = include_bytes!("../assets/sfx_press.ogg");

#[derive(Clone, Debug)]
pub struct BgmTrack {
    pub file_name: String,
    pub display_name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct BgmSnapshot {
    pub tracks: Vec<BgmTrack>,
    pub current_idx: usize,
    pub current_name: String,
    pub playing: bool,
    pub paused_by_game: bool,
    pub enabled: bool,
    pub available: bool,
}

enum BgmCmd {
    SetEnabled(bool),
    SetVolume(f32),
    SetSfxEnabled(bool),
    SetSfxVolume(f32),
    SetInGame(bool),
    SelectTrack(String), // "auto" ou file_name
    Next,
    Prev,
    TogglePlay,
    ReloadTracks,
    FadeOutForExit,
    PlayHover,
    PlayPress,
    SetSource(Vec<PathBuf>),
    SetSfxFiles(Option<PathBuf>, Option<PathBuf>),
    SetOutputDevice(String),
}

pub struct MenuBgmPlayer {
    tx: Sender<BgmCmd>,
    state: Arc<Mutex<BgmSnapshot>>,
    last_hover_at: Mutex<Instant>,
}

impl MenuBgmPlayer {
    #[allow(dead_code)]
    pub fn new(enabled: bool, volume: f32, track_pref: String, sfx_enabled: bool, sfx_volume: f32) -> Self {
        Self::new_with_device(enabled, volume, track_pref, sfx_enabled, sfx_volume, String::new())
    }

    pub fn new_with_device(
        enabled: bool,
        volume: f32,
        track_pref: String,
        sfx_enabled: bool,
        sfx_volume: f32,
        device_pref: String,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<BgmCmd>();
        let initial_tracks = scan_music_tracks();
        let state = Arc::new(Mutex::new(BgmSnapshot {
            tracks: initial_tracks.clone(),
            current_idx: 0,
            current_name: initial_tracks.first().map(|t| t.display_name.clone()).unwrap_or_default(),
            playing: false,
            paused_by_game: false,
            enabled,
            available: false,
        }));

        let st_thread = Arc::clone(&state);
        thread::spawn(move || {
            bgm_worker_loop(rx, st_thread, enabled, volume, track_pref, sfx_enabled, sfx_volume, device_pref);
        });

        Self {
            tx,
            state,
            last_hover_at: Mutex::new(Instant::now() - Duration::from_secs(1)),
        }
    }

    pub fn snapshot(&self) -> BgmSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_enabled(&self, enabled: bool) {
        let _ = self.tx.send(BgmCmd::SetEnabled(enabled));
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.tx.send(BgmCmd::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn set_sfx_enabled(&self, enabled: bool) {
        let _ = self.tx.send(BgmCmd::SetSfxEnabled(enabled));
    }

    pub fn set_sfx_volume(&self, volume: f32) {
        let _ = self.tx.send(BgmCmd::SetSfxVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn set_in_game(&self, in_game: bool) {
        let _ = self.tx.send(BgmCmd::SetInGame(in_game));
    }

    pub fn select_track(&self, track: String) {
        let _ = self.tx.send(BgmCmd::SelectTrack(track));
    }

    pub fn next_track(&self) {
        let _ = self.tx.send(BgmCmd::Next);
    }

    pub fn prev_track(&self) {
        let _ = self.tx.send(BgmCmd::Prev);
    }

    pub fn toggle_play(&self) {
        let _ = self.tx.send(BgmCmd::TogglePlay);
    }

    /// Musiques du thème actif (liste vide : dossier Musique).
    pub fn set_source(&self, files: Vec<PathBuf>) {
        let _ = self.tx.send(BgmCmd::SetSource(files));
    }

    /// Sons de l'interface du thème actif (`None` : sons d'origine).
    pub fn set_sfx_files(&self, hover: Option<PathBuf>, press: Option<PathBuf>) {
        let _ = self.tx.send(BgmCmd::SetSfxFiles(hover, press));
    }

    pub fn reload_tracks(&self) {
        let _ = self.tx.send(BgmCmd::ReloadTracks);
    }

    /// Fondu de sortie doux avant la fermeture de l'emulateur.
    pub fn fade_out_for_exit(&self) {
        let _ = self.tx.send(BgmCmd::FadeOutForExit);
    }

    pub fn set_output_device(&self, device_name: String) {
        let _ = self.tx.send(BgmCmd::SetOutputDevice(device_name));
    }

    /// Joue le son de navigation `mouseover.ogg` (avec anti-spam 90 ms).
    pub fn play_hover(&self) {
        if let Ok(mut last) = self.last_hover_at.lock() {
            if last.elapsed() < Duration::from_millis(90) {
                return;
            }
            *last = Instant::now();
        }
        let _ = self.tx.send(BgmCmd::PlayHover);
    }

    /// Joue le son de selection/validation `press.ogg`.
    pub fn play_press(&self) {
        let _ = self.tx.send(BgmCmd::PlayPress);
    }
}

struct PredecodedSfx {
    channels: u16,
    sample_rate: u32,
    samples: Vec<f32>,
}

/// Durée maximale d'un son d'interface choisi par le joueur.
const SFX_MAX_SECS: usize = 5;

fn load_sfx(file: Option<&PathBuf>, default: &'static [u8]) -> Option<PredecodedSfx> {
    file.and_then(|p| fs::read(p).ok())
        .and_then(decode_ogg_to_ram)
        .or_else(|| decode_ogg_to_ram(default))
}

fn decode_ogg_to_ram<B>(bytes: B) -> Option<PredecodedSfx>
where
    B: AsRef<[u8]> + Clone + Send + Sync + 'static,
{
    let dec = Decoder::new(Cursor::new(bytes)).ok()?;
    let channels = dec.channels();
    let sample_rate = dec.sample_rate();
    let samples: Vec<f32> = dec
        .convert_samples::<f32>()
        .take(SFX_MAX_SECS * channels as usize * sample_rate as usize)
        .collect();
    if samples.is_empty() {
        return None;
    }
    Some(PredecodedSfx {
        channels,
        sample_rate,
        samples,
    })
}

fn pretty_track_name(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    if lower.contains("shopchannelwii") {
        return "Wii Shop Channel".into();
    }
    if lower.contains("eshop3ds") {
        return "Nintendo 3DS eShop".into();
    }
    if lower.contains("album3ds") {
        return "Nintendo 3DS Album".into();
    }
    if lower.contains("miiverse") {
        return "Miiverse Theme".into();
    }
    let stem = file_name.rsplit_once('.').map(|(s, _)| s).unwrap_or(file_name);
    stem.replace(" - ", " · ").replace('_', " ").replace('-', " ")
}

fn scan_music_tracks() -> Vec<BgmTrack> {
    let dir = music_dir();
    let _ = fs::create_dir_all(&dir);
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let Some(ext) = p.extension().and_then(|s| s.to_str()) else { continue; };
            if !matches!(ext.to_ascii_lowercase().as_str(), "mp3" | "ogg" | "wav" | "flac") {
                continue;
            }
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            if fname.eq_ignore_ascii_case("setup.mp3") {
                continue;
            }
            let display_name = pretty_track_name(&fname);
            out.push(BgmTrack {
                file_name: fname,
                display_name,
                path: p,
            });
        }
    }
    out.sort_by(|a, b| a.file_name.to_ascii_lowercase().cmp(&b.file_name.to_ascii_lowercase()));
    out
}

fn load_tracks(source: &[PathBuf]) -> Vec<BgmTrack> {
    if source.is_empty() {
        return scan_music_tracks();
    }
    source
        .iter()
        .filter(|p| p.is_file())
        .map(|p| {
            let file_name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            BgmTrack { display_name: pretty_track_name(&file_name), file_name, path: p.clone() }
        })
        .collect()
}

fn enqueue_track(sink: &Sink, track: &BgmTrack) -> bool {
    let Ok(file) = File::open(&track.path) else { return false; };
    let Ok(source) = Decoder::new(BufReader::new(file)) else { return false; };
    sink.append(source);
    true
}

fn build_shuffle_order(len: usize, avoid_first: Option<usize>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    if len <= 1 {
        return order;
    }
    let mut rng = rand::thread_rng();
    order.shuffle(&mut rng);
    if let Some(last) = avoid_first {
        if order[0] == last {
            let swap_pos = 1 + (rand::random::<usize>() % (len - 1));
            order.swap(0, swap_pos);
        }
    }
    order
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingFadeAction {
    None,
    Pause,
    SwitchTrack(usize),
}

fn open_bgm_stream(preferred: &str) -> Option<(OutputStream, OutputStreamHandle)> {
    let pref = preferred.trim();
    if !pref.is_empty() {
        let host = rodio::cpal::default_host();
        if let Ok(mut devs) = host.output_devices() {
            if let Some(dev) = devs.find(|d| d.name().ok().is_some_and(|n| n.trim() == pref)) {
                if let Ok(pair) = OutputStream::try_from_device(&dev) {
                    return Some(pair);
                }
            }
        }
    }
    OutputStream::try_default().ok()
}

fn bgm_worker_loop(
    rx: mpsc::Receiver<BgmCmd>,
    state: Arc<Mutex<BgmSnapshot>>,
    mut enabled: bool,
    mut volume: f32,
    mut track_pref: String,
    mut sfx_enabled: bool,
    mut sfx_volume: f32,
    device_pref: String,
) {
    let Some((mut _stream, mut stream_handle)) = open_bgm_stream(&device_pref) else {
        return;
    };
    let Ok(mut sink) = Sink::try_new(&stream_handle) else {
        return;
    };

    // Pre-decoder mouseover.ogg et press.ogg une seule fois en RAM -> latence 0 ms !
    let mut sfx_hover = decode_ogg_to_ram(SFX_MOUSEOVER_OGG);
    let mut sfx_press = decode_ogg_to_ram(SFX_PRESS_OGG);
    let mut source: Vec<PathBuf> = Vec::new();

    let mut tracks = scan_music_tracks();
    let mut shuffle_order = build_shuffle_order(tracks.len(), None);
    let mut shuffle_pos: usize = 0;

    let mut current_idx: usize = if track_pref != "auto" {
        tracks
            .iter()
            .position(|t| t.file_name.eq_ignore_ascii_case(&track_pref))
            .unwrap_or_else(|| shuffle_order.first().copied().unwrap_or(0))
    } else {
        shuffle_order.first().copied().unwrap_or(0)
    };
    if let Some(pos) = shuffle_order.iter().position(|&i| i == current_idx) {
        shuffle_pos = pos;
    }

    let mut in_game = false;
    let mut user_paused = false;
    let mut exiting = false;

    // Moteur de fondu (fade-in / fade-out doux)
    let mut current_gain: f32 = 0.0;
    let mut target_gain: f32 = 0.0;
    let mut fade_rate: f32 = 0.65; // unites de gain / seconde
    let mut pending_action = PendingFadeAction::None;
    let mut last_tick = Instant::now();

    sink.set_volume(0.0);
    if enabled && !tracks.is_empty() {
        let _ = enqueue_track(&sink, &tracks[current_idx]);
        sink.play();
        target_gain = volume.clamp(0.0, 1.0);
        fade_rate = (target_gain / 1.4).max(0.20); // Fondu d'entree doux au demarrage (~1.4s)
    }

    let sync_state = |tracks: &[BgmTrack], current_idx: usize, enabled: bool, in_game: bool, user_paused: bool, sink: &Sink| {
        if let Ok(mut g) = state.lock() {
            g.tracks = tracks.to_vec();
            g.current_idx = current_idx;
            g.current_name = tracks.get(current_idx).map(|t| t.display_name.clone()).unwrap_or_default();
            g.enabled = enabled;
            g.paused_by_game = in_game;
            g.available = true;
            g.playing = enabled && !in_game && !user_paused && !sink.empty();
        }
    };
    sync_state(&tracks, current_idx, enabled, in_game, user_paused, &sink);

    let next_random_idx = |tracks_len: usize, order: &mut Vec<usize>, pos: &mut usize, cur: usize| -> usize {
        if tracks_len <= 1 {
            return 0;
        }
        *pos += 1;
        if *pos >= order.len() {
            *order = build_shuffle_order(tracks_len, Some(cur));
            *pos = 0;
        }
        order[*pos]
    };

    let prev_random_idx = |tracks_len: usize, order: &mut Vec<usize>, pos: &mut usize| -> usize {
        if tracks_len <= 1 {
            return 0;
        }
        if order.len() != tracks_len {
            *order = build_shuffle_order(tracks_len, None);
            *pos = 0;
        } else if *pos == 0 {
            *pos = order.len() - 1;
        } else {
            *pos -= 1;
        }
        order[*pos]
    };

    let mut away = false;
    loop {
        // Application en arrière-plan (Android) : silence jusqu'au retour.
        if crate::platform::in_background() != away {
            away = !away;
            if away {
                sink.pause();
            } else if enabled && !in_game && !user_paused {
                sink.play();
            }
        }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(cmd) => {
                match cmd {
                    BgmCmd::PlayHover => {
                        if sfx_enabled && !in_game && !exiting && sfx_volume > 0.005 {
                            if let Some(ref sfx) = sfx_hover {
                                if let Ok(sfx_sink) = Sink::try_new(&stream_handle) {
                                    let buf = SamplesBuffer::new(sfx.channels, sfx.sample_rate, sfx.samples.clone());
                                    let eff = sfx_volume.clamp(0.0, 1.0).powf(1.6);
                                    sfx_sink.set_volume((eff * 0.32).clamp(0.0, 1.0));
                                    sfx_sink.append(buf);
                                    sfx_sink.detach();
                                }
                            }
                        }
                        continue;
                    }
                    BgmCmd::PlayPress => {
                        if sfx_enabled && sfx_volume > 0.005 {
                            if let Some(ref sfx) = sfx_press {
                                if let Ok(sfx_sink) = Sink::try_new(&stream_handle) {
                                    let buf = SamplesBuffer::new(sfx.channels, sfx.sample_rate, sfx.samples.clone());
                                    let eff = sfx_volume.clamp(0.0, 1.0).powf(1.6);
                                    sfx_sink.set_volume((eff * 0.48).clamp(0.0, 1.0));
                                    sfx_sink.append(buf);
                                    sfx_sink.detach();
                                }
                            }
                        }
                        continue;
                    }
                    BgmCmd::SetSfxFiles(hover, press) => {
                        sfx_hover = load_sfx(hover.as_ref(), SFX_MOUSEOVER_OGG);
                        sfx_press = load_sfx(press.as_ref(), SFX_PRESS_OGG);
                        continue;
                    }
                    BgmCmd::SetOutputDevice(pref) => {
                        sink.stop();
                        drop(sink);
                        drop(_stream);
                        let Some((new_stream, new_handle)) = open_bgm_stream(&pref) else {
                            return;
                        };
                        let Ok(new_sink) = Sink::try_new(&new_handle) else {
                            return;
                        };
                        _stream = new_stream;
                        stream_handle = new_handle;
                        sink = new_sink;
                        sink.set_volume(current_gain.clamp(0.0, 1.0));
                        if !tracks.is_empty() {
                            let _ = enqueue_track(&sink, &tracks[current_idx]);
                        }
                        if enabled && !in_game && !user_paused && !exiting && !away {
                            sink.play();
                        } else {
                            sink.pause();
                        }
                        sync_state(&tracks, current_idx, enabled, in_game, user_paused, &sink);
                        continue;
                    }
                    BgmCmd::SetSource(files) => {
                        if files == source {
                            continue;
                        }
                        source = files;
                        tracks = load_tracks(&source);
                        shuffle_order = build_shuffle_order(tracks.len(), None);
                        shuffle_pos = 0;
                        // La piste choisie ne concerne que le dossier Musique.
                        let next_i = tracks
                            .iter()
                            .position(|t| t.file_name.eq_ignore_ascii_case(&track_pref))
                            .unwrap_or_else(|| shuffle_order.first().copied().unwrap_or(0));
                        user_paused = false;
                        if tracks.is_empty() {
                            sink.clear();
                            current_idx = 0;
                        } else {
                            target_gain = 0.0;
                            fade_rate = (current_gain / 0.3).max(1.4);
                            pending_action = PendingFadeAction::SwitchTrack(next_i);
                        }
                    }
                    BgmCmd::SetSfxEnabled(en) => {
                        sfx_enabled = en;
                        continue;
                    }
                    BgmCmd::SetSfxVolume(v) => {
                        sfx_volume = v.clamp(0.0, 1.0);
                        continue;
                    }
                    BgmCmd::FadeOutForExit => {
                        exiting = true;
                        target_gain = 0.0;
                        fade_rate = (current_gain / 1.15).max(0.32);
                        pending_action = PendingFadeAction::Pause;
                    }
                    BgmCmd::SetEnabled(en) => {
                        enabled = en;
                        if !enabled {
                            target_gain = 0.0;
                            fade_rate = (current_gain / 0.35).max(0.9);
                            pending_action = PendingFadeAction::Pause;
                        } else if !in_game && !user_paused && !exiting {
                            if sink.empty() && !tracks.is_empty() {
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                            }
                            pending_action = PendingFadeAction::None;
                            sink.play();
                            target_gain = volume.clamp(0.0, 1.0);
                            fade_rate = (target_gain / 0.85).max(0.35);
                        }
                    }
                    BgmCmd::SetVolume(v) => {
                        volume = v.clamp(0.0, 1.0);
                        if enabled && !in_game && !user_paused && !exiting && pending_action == PendingFadeAction::None {
                            target_gain = volume;
                            fade_rate = 2.4;
                        }
                    }
                    BgmCmd::SetInGame(ig) => {
                        in_game = ig;
                        if in_game {
                            target_gain = 0.0;
                            fade_rate = (current_gain / 0.45).max(0.85);
                            pending_action = PendingFadeAction::Pause;
                        } else if enabled && !user_paused && !exiting {
                            if sink.empty() && !tracks.is_empty() {
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                            }
                            pending_action = PendingFadeAction::None;
                            sink.play();
                            target_gain = volume.clamp(0.0, 1.0);
                            fade_rate = (target_gain / 0.90).max(0.30);
                        }
                    }
                    BgmCmd::SelectTrack(pref) => {
                        track_pref = pref;
                        if !tracks.is_empty() {
                            let next_i = if track_pref != "auto" {
                                tracks
                                    .iter()
                                    .position(|t| t.file_name.eq_ignore_ascii_case(&track_pref))
                                    .unwrap_or(current_idx)
                            } else {
                                shuffle_order = build_shuffle_order(tracks.len(), Some(current_idx));
                                shuffle_pos = 0;
                                shuffle_order[0]
                            };
                            user_paused = false;
                            if current_gain > 0.02 && enabled && !in_game {
                                target_gain = 0.0;
                                fade_rate = (current_gain / 0.25).max(1.4);
                                pending_action = PendingFadeAction::SwitchTrack(next_i);
                            } else {
                                current_idx = next_i;
                                sink.clear();
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                                current_gain = 0.0;
                                sink.set_volume(0.0);
                                if enabled && !in_game && !exiting {
                                    sink.play();
                                    target_gain = volume.clamp(0.0, 1.0);
                                    fade_rate = (target_gain / 0.85).max(0.35);
                                } else {
                                    sink.pause();
                                }
                            }
                        }
                    }
                    BgmCmd::Next => {
                        if !tracks.is_empty() {
                            let next_i = next_random_idx(tracks.len(), &mut shuffle_order, &mut shuffle_pos, current_idx);
                            user_paused = false;
                            if current_gain > 0.02 && enabled && !in_game {
                                target_gain = 0.0;
                                fade_rate = (current_gain / 0.24).max(1.4);
                                pending_action = PendingFadeAction::SwitchTrack(next_i);
                            } else {
                                current_idx = next_i;
                                sink.clear();
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                                current_gain = 0.0;
                                sink.set_volume(0.0);
                                if enabled && !in_game && !exiting {
                                    sink.play();
                                    target_gain = volume.clamp(0.0, 1.0);
                                    fade_rate = (target_gain / 0.80).max(0.35);
                                } else {
                                    sink.pause();
                                }
                            }
                        }
                    }
                    BgmCmd::Prev => {
                        if !tracks.is_empty() {
                            let prev_i = prev_random_idx(tracks.len(), &mut shuffle_order, &mut shuffle_pos);
                            user_paused = false;
                            if current_gain > 0.02 && enabled && !in_game {
                                target_gain = 0.0;
                                fade_rate = (current_gain / 0.24).max(1.4);
                                pending_action = PendingFadeAction::SwitchTrack(prev_i);
                            } else {
                                current_idx = prev_i;
                                sink.clear();
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                                current_gain = 0.0;
                                sink.set_volume(0.0);
                                if enabled && !in_game && !exiting {
                                    sink.play();
                                    target_gain = volume.clamp(0.0, 1.0);
                                    fade_rate = (target_gain / 0.80).max(0.35);
                                } else {
                                    sink.pause();
                                }
                            }
                        }
                    }
                    BgmCmd::TogglePlay => {
                        if !enabled {
                            enabled = true;
                            user_paused = false;
                            if sink.empty() && !tracks.is_empty() {
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                            }
                            if !in_game && !exiting {
                                pending_action = PendingFadeAction::None;
                                sink.play();
                                target_gain = volume.clamp(0.0, 1.0);
                                fade_rate = (target_gain / 0.65).max(0.40);
                            }
                        } else if user_paused {
                            user_paused = false;
                            if sink.empty() && !tracks.is_empty() {
                                let _ = enqueue_track(&sink, &tracks[current_idx]);
                            }
                            if !in_game && !exiting {
                                pending_action = PendingFadeAction::None;
                                sink.play();
                                target_gain = volume.clamp(0.0, 1.0);
                                fade_rate = (target_gain / 0.65).max(0.40);
                            }
                        } else {
                            user_paused = true;
                            target_gain = 0.0;
                            fade_rate = (current_gain / 0.32).max(1.0);
                            pending_action = PendingFadeAction::Pause;
                        }
                    }
                    BgmCmd::ReloadTracks => {
                        tracks = load_tracks(&source);
                        shuffle_order = build_shuffle_order(tracks.len(), None);
                        shuffle_pos = 0;
                        if current_idx >= tracks.len() {
                            current_idx = shuffle_order.first().copied().unwrap_or(0);
                        }
                        if enabled && !in_game && !user_paused && !exiting && sink.empty() && !tracks.is_empty() {
                            let _ = enqueue_track(&sink, &tracks[current_idx]);
                            current_gain = 0.0;
                            sink.set_volume(0.0);
                            sink.play();
                            target_gain = volume.clamp(0.0, 1.0);
                            fade_rate = (target_gain / 0.90).max(0.35);
                        }
                    }
                }
                sync_state(&tracks, current_idx, enabled, in_game, user_paused, &sink);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // Tick du fondu audio (40 Hz fluide)
        let dt = last_tick.elapsed().as_secs_f32().clamp(0.001, 0.12);
        last_tick = Instant::now();
        if (current_gain - target_gain).abs() > 0.0005 {
            let step = fade_rate * dt;
            if current_gain < target_gain {
                current_gain = (current_gain + step).min(target_gain);
            } else {
                current_gain = (current_gain - step).max(target_gain);
            }
            sink.set_volume(current_gain.clamp(0.0, 1.0));
        } else if pending_action != PendingFadeAction::None {
            let act = pending_action;
            pending_action = PendingFadeAction::None;
            match act {
                PendingFadeAction::None => {}
                PendingFadeAction::Pause => {
                    current_gain = 0.0;
                    sink.set_volume(0.0);
                    sink.pause();
                    sync_state(&tracks, current_idx, enabled, in_game, user_paused, &sink);
                }
                PendingFadeAction::SwitchTrack(next_i) => {
                    if !tracks.is_empty() {
                        current_idx = next_i.min(tracks.len() - 1);
                        sink.clear();
                        let _ = enqueue_track(&sink, &tracks[current_idx]);
                        current_gain = 0.0;
                        sink.set_volume(0.0);
                        if enabled && !in_game && !user_paused && !exiting {
                            sink.play();
                            target_gain = volume.clamp(0.0, 1.0);
                            fade_rate = (target_gain / 0.85).max(0.35);
                        } else {
                            sink.pause();
                        }
                        sync_state(&tracks, current_idx, enabled, in_game, user_paused, &sink);
                    }
                }
            }
        }

        // Enchainement aleatoire en boucle infinie avec fondu d'entree doux !
        if enabled && !in_game && !user_paused && !exiting && pending_action == PendingFadeAction::None && !tracks.is_empty() && sink.empty() {
            if track_pref == "auto" {
                current_idx = next_random_idx(tracks.len(), &mut shuffle_order, &mut shuffle_pos, current_idx);
            }
            let _ = enqueue_track(&sink, &tracks[current_idx]);
            current_gain = 0.0;
            sink.set_volume(0.0);
            sink.play();
            target_gain = volume.clamp(0.0, 1.0);
            fade_rate = (target_gain / 1.15).max(0.25);
            sync_state(&tracks, current_idx, enabled, in_game, user_paused, &sink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ui_sfx_ogg_decode() {
        if let Err(e) = Decoder::new_vorbis(Cursor::new(SFX_MOUSEOVER_OGG)) {
            panic!("Decoder::new_vorbis mouseover.ogg failed: {:?}", e);
        }
        let h = decode_ogg_to_ram(SFX_MOUSEOVER_OGG).expect("mouseover.ogg doit se decoder !");
        let p = decode_ogg_to_ram(SFX_PRESS_OGG).expect("press.ogg doit se decoder !");
        println!(
            "HOVER: {} ch @ {} Hz, {} samples | PRESS: {} ch @ {} Hz, {} samples",
            h.channels, h.sample_rate, h.samples.len(),
            p.channels, p.sample_rate, p.samples.len()
        );
        assert!(h.samples.len() > 1000);
        assert!(p.samples.len() > 1000);
    }

    #[test]
    fn test_shuffle_avoids_immediate_repeat() {
        for _ in 0..30 {
            let ord = build_shuffle_order(4, Some(2));
            assert_eq!(ord.len(), 4);
            assert_ne!(ord[0], 2);
        }
    }

    #[test]
    fn test_all_installed_bgm_tracks_decode() {
        let tracks = scan_music_tracks();
        assert!(!tracks.is_empty(), "Aucune piste dans Musique/");
        assert!(
            !tracks.iter().any(|t| t.file_name.eq_ignore_ascii_case("Main Menu - Nintendo Wii Music Collection.mp3")),
            "La piste Wii Main Menu doit rester uniquement dans le theme Wii !"
        );
        for tr in &tracks {
            let f = File::open(&tr.path).expect("open mp3");
            Decoder::new(BufReader::new(f)).unwrap_or_else(|e| panic!("Decodage KO pour {}: {e}", tr.file_name));
        }
        let wii_track = crate::config::themes_dir().join("chaines").join("Main Menu - Nintendo Wii Music Collection.mp3");
        if wii_track.is_file() {
            let f = File::open(&wii_track).expect("open wii theme track");
            Decoder::new(BufReader::new(f)).expect("Decodage piste theme Wii KO");
        }
    }
}
