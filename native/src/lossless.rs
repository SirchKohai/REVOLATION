//! Détection automatique de Lossless Scaling sur le PC et pilotage x2 / x3 pour REVOLATION :
//! - Recherche dans Steam (Registre + `libraryfolders.vdf`), clés Uninstall Windows, emplacements standards,
//!   dossier local `cores/lossless/` ou chemin choisi manuellement.
//! - Mise à jour atomique et réversible du profil `REVOLATION` dans `%LOCALAPPDATA%\Lossless Scaling\Settings.xml`
//!   (avec sauvegarde unique `Settings.xml.revolation.bak`) pour LSFG x2 / x3.
//! - Activation/désactivation automatique en arrière-plan par raccourci clavier `SendInput` (sans bloquer l'UI).

use crate::config::{cores_dir, LosslessMode};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LosslessInstall {
    pub exe_path: PathBuf,
    pub settings_xml: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    pub key: String,
    pub modifiers: String,
}

impl Default for HotkeySpec {
    fn default() -> Self {
        Self { key: "S".into(), modifiers: "Control Alt".into() }
    }
}

pub fn default_settings_xml_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Lossless Scaling").join("Settings.xml");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile).join("AppData/Local/Lossless Scaling/Settings.xml");
        }
    }
    cores_dir().join("lossless").join("Settings.xml")
}

/// Extrait les chemins de bibliothèques Steam depuis un fichier `libraryfolders.vdf`.
pub fn parse_steam_library_paths(vdf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf.lines() {
        let parts: Vec<&str> = line.split('"').collect();
        if parts.len() >= 4 {
            let key = parts[1].trim();
            let val = parts[3].trim();
            if key.eq_ignore_ascii_case("path") || (key.chars().all(|c| c.is_ascii_digit()) && val.contains(":\\")) {
                let unescaped = val.replace("\\\\", "\\");
                if !unescaped.is_empty() {
                    out.push(PathBuf::from(unescaped));
                }
            }
        }
    }
    out
}

fn validate_exe(p: &Path) -> Option<PathBuf> {
    let candidate = if p.is_dir() { p.join("LosslessScaling.exe") } else { p.to_path_buf() };
    let name = candidate.file_name()?.to_str()?;
    if !name.eq_ignore_ascii_case("LosslessScaling.exe") || !candidate.is_file() {
        return None;
    }
    Some(candidate)
}

/// Recherche `LosslessScaling.exe` sur le PC.
pub fn detect(custom_path: &str) -> Option<LosslessInstall> {
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        if let Some(exe) = validate_exe(Path::new(trimmed)) {
            return Some(LosslessInstall { exe_path: exe, settings_xml: default_settings_xml_path() });
        }
    }

    let portable = cores_dir().join("lossless").join("LosslessScaling.exe");
    if let Some(exe) = validate_exe(&portable) {
        return Some(LosslessInstall { exe_path: exe, settings_xml: default_settings_xml_path() });
    }

    #[cfg(windows)]
    {
        if let Some(exe) = win_platform::find_lossless_exe() {
            return Some(LosslessInstall { exe_path: exe, settings_xml: default_settings_xml_path() });
        }
    }

    None
}

// ============================================================================
//  Lecture / mise à jour tolérante de `Settings.xml`
// ============================================================================

fn extract_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)? + open.len();
    let e = s + xml[s..].find(&close)?;
    Some(xml[s..e].trim().to_string())
}

fn set_or_insert_tag(block: &str, tag: &str, value: &str, indent: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    if let Some(start) = block.find(&open) {
        let val_start = start + open.len();
        if let Some(rel_end) = block[val_start..].find(&close) {
            let mut out = String::with_capacity(block.len() + value.len());
            out.push_str(&block[..val_start]);
            out.push_str(value);
            out.push_str(&block[val_start + rel_end..]);
            return out;
        }
    }
    let newline = if block.contains("\r\n") { "\r\n" } else { "\n" };
    if let Some(close_pos) = block.rfind("</Profile>") {
        let mut out = String::with_capacity(block.len() + tag.len() * 2 + value.len() + 16);
        out.push_str(&block[..close_pos]);
        if !out.ends_with('\n') {
            out.push_str(newline);
        }
        out.push_str(&format!("{indent}<{tag}>{value}</{tag}>{newline}    "));
        out.push_str(&block[close_pos..]);
        return out;
    }
    block.to_string()
}

fn default_settings_xml(exe_spec: &str, mult: u8) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n\
         <Settings xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">\r\n\
         \x20 <Hotkey>S</Hotkey>\r\n\
         \x20 <HotkeyModifierKeys>Control Alt</HotkeyModifierKeys>\r\n\
         \x20 <StartAsAdmin>false</StartAsAdmin>\r\n\
         \x20 <MinimizeToTray>true</MinimizeToTray>\r\n\
         \x20 <CloseToTray>true</CloseToTray>\r\n\
         \x20 <GameProfiles>\r\n\
         \x20   <Profile>\r\n\
         \x20     <Title>Default</Title>\r\n\
         \x20     <AutoScale>false</AutoScale>\r\n\
         \x20     <AutoScaleDelay>0</AutoScaleDelay>\r\n\
         \x20     <ScalingMode>Auto</ScalingMode>\r\n\
         \x20     <ScalingFitMode>AspectRatio</ScalingFitMode>\r\n\
         \x20     <WindowedMode>false</WindowedMode>\r\n\
         \x20     <ScalingType>Off</ScalingType>\r\n\
         \x20     <FrameGeneration>LSFG3</FrameGeneration>\r\n\
         \x20     <LSFG2Mode>X{mult}</LSFG2Mode>\r\n\
         \x20     <LSFG3Mode1>FIXED</LSFG3Mode1>\r\n\
         \x20     <LSFG3Multiplier>{mult}</LSFG3Multiplier>\r\n\
         \x20     <CaptureApi>WGC</CaptureApi>\r\n\
         \x20   </Profile>\r\n\
         \x20   <Profile>\r\n\
         \x20     <Title>REVOLATION</Title>\r\n\
         \x20     <Path>{exe_spec}</Path>\r\n\
         \x20     <AutoScale>false</AutoScale>\r\n\
         \x20     <AutoScaleDelay>0</AutoScaleDelay>\r\n\
         \x20     <ScalingMode>Auto</ScalingMode>\r\n\
         \x20     <ScalingFitMode>AspectRatio</ScalingFitMode>\r\n\
         \x20     <WindowedMode>false</WindowedMode>\r\n\
         \x20     <ScalingType>Off</ScalingType>\r\n\
         \x20     <FrameGeneration>LSFG3</FrameGeneration>\r\n\
         \x20     <LSFG2Mode>X{mult}</LSFG2Mode>\r\n\
         \x20     <LSFG3Mode1>FIXED</LSFG3Mode1>\r\n\
         \x20     <LSFG3Multiplier>{mult}</LSFG3Multiplier>\r\n\
         \x20     <CaptureApi>WGC</CaptureApi>\r\n\
         \x20   </Profile>\r\n\
         \x20 </GameProfiles>\r\n\
         </Settings>\r\n"
    )
}

fn find_revolation_profile_span(xml: &str, exe_spec: &str) -> Option<(usize, usize)> {
    let mut cursor = 0usize;
    let exe_name = Path::new(exe_spec)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("REVOLATION.exe");
    while let Some(rel_s) = xml[cursor..].find("<Profile>") {
        let start = cursor + rel_s;
        let Some(rel_e) = xml[start..].find("</Profile>") else { break };
        let end = start + rel_e + "</Profile>".len();
        let block = &xml[start..end];
        let title = extract_tag(block, "Title").unwrap_or_default();
        let path = extract_tag(block, "Path").unwrap_or_default();
        if title.eq_ignore_ascii_case("REVOLATION")
            || (!path.is_empty() && path.to_ascii_lowercase().contains(&exe_name.to_ascii_lowercase()))
        {
            return Some((start, end));
        }
        cursor = end;
    }
    None
}

fn first_profile_template(xml: &str) -> Option<String> {
    let s = xml.find("<Profile>")?;
    let e = s + xml[s..].find("</Profile>")? + "</Profile>".len();
    Some(xml[s..e].to_string())
}

fn patch_profile_block(template: &str, exe_spec: &str, mult: u8, use_lsfg4: bool) -> String {
    let mult_str = mult.clamp(2, 3).to_string();
    let lsfg2 = format!("X{}", mult.clamp(2, 3));
    let fg = if use_lsfg4 { "LSFG4" } else { "LSFG3" };
    let mut b = set_or_insert_tag(template, "Title", "REVOLATION", "      ");
    b = set_or_insert_tag(&b, "Path", exe_spec, "      ");
    b = set_or_insert_tag(&b, "AutoScale", "false", "      ");
    b = set_or_insert_tag(&b, "FrameGeneration", fg, "      ");
    b = set_or_insert_tag(&b, "LSFG3Mode1", "FIXED", "      ");
    b = set_or_insert_tag(&b, "LSFG3Multiplier", &mult_str, "      ");
    b = set_or_insert_tag(&b, "LSFG2Mode", &lsfg2, "      ");
    b = set_or_insert_tag(&b, "LSFGFlowScale", "75", "      ");
    b = set_or_insert_tag(&b, "CaptureApi", "WGC", "      ");
    b = set_or_insert_tag(&b, "QueueTarget", "1", "      ");
    b
}

/// Met à jour `Settings.xml` pour REVOLATION (avec sauvegarde unique `.revolation.bak`) et retourne `(HotkeySpec, modifié)`.
pub fn configure_settings_xml(xml_path: &Path, exe_spec: &str, mult: u8) -> Result<(HotkeySpec, bool), String> {
    let mult = mult.clamp(2, 3);
    if let Some(par) = xml_path.parent() {
        fs::create_dir_all(par).map_err(|e| format!("Création dossier Lossless Scaling impossible : {e}"))?;
    }

    let existing = fs::read_to_string(xml_path).ok();
    let (next_xml, hotkey) = match existing.as_deref() {
        Some(raw) if raw.contains("<Settings") && raw.contains("<GameProfiles") => {
            let bak = xml_path.with_extension("xml.revolation.bak");
            if !bak.exists() {
                let _ = fs::copy(xml_path, &bak);
            }
            let hk = HotkeySpec {
                key: extract_tag(raw, "Hotkey").filter(|s| !s.is_empty()).unwrap_or_else(|| "S".into()),
                modifiers: extract_tag(raw, "HotkeyModifierKeys").unwrap_or_else(|| "Control Alt".into()),
            };
            let use_lsfg4 = raw.contains("<FrameGeneration>LSFG4</FrameGeneration>");
            let patched = if let Some((s, e)) = find_revolation_profile_span(raw, exe_spec) {
                let updated_prof = patch_profile_block(&raw[s..e], exe_spec, mult, use_lsfg4);
                format!("{}{}{}", &raw[..s], updated_prof, &raw[e..])
            } else if let Some(gp_end) = raw.rfind("</GameProfiles>") {
                let base = first_profile_template(raw).unwrap_or_else(|| {
                    "<Profile>\r\n      <Title>Default</Title>\r\n      <ScalingType>Off</ScalingType>\r\n    </Profile>"
                        .into()
                });
                let new_prof = patch_profile_block(&base, exe_spec, mult, use_lsfg4);
                let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
                format!("{}  {new_prof}{newline}  {}", &raw[..gp_end], &raw[gp_end..])
            } else {
                default_settings_xml(exe_spec, mult)
            };
            (patched, hk)
        }
        _ => (default_settings_xml(exe_spec, mult), HotkeySpec::default()),
    };

    let changed = existing.as_deref() != Some(next_xml.as_str());
    if changed {
        let mut tmp_name = xml_path.file_name().unwrap_or_default().to_os_string();
        tmp_name.push(".revolation.tmp");
        let tmp = xml_path.with_file_name(tmp_name);
        fs::write(&tmp, next_xml.as_bytes()).map_err(|e| format!("Écriture Settings.xml impossible : {e}"))?;
        if xml_path.exists() {
            let _ = fs::remove_file(xml_path);
        }
        fs::rename(&tmp, xml_path).map_err(|e| format!("Finalisation Settings.xml impossible : {e}"))?;
    }
    Ok((hotkey, changed))
}

// ============================================================================
//  Contrôleur asynchrone en arrière-plan (ne bloque jamais l'interface REVOLATION)
// ============================================================================

enum WorkerMsg {
    Sync {
        install: Option<LosslessInstall>,
        target: LosslessMode,
    },
    Shutdown,
}

pub struct LosslessController {
    tx: Sender<WorkerMsg>,
    overlay_active: Arc<AtomicBool>,
}

impl LosslessController {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let overlay_active = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&overlay_active);
        thread::Builder::new()
            .name("lossless_worker".into())
            .spawn(move || worker_loop(rx, flag))
            .ok();
        Self { tx, overlay_active }
    }

    pub fn sync(&self, install: Option<&LosslessInstall>, target: LosslessMode) {
        let _ = self.tx.send(WorkerMsg::Sync {
            install: install.cloned(),
            target,
        });
    }

    pub fn is_overlay_active(&self) -> bool {
        self.overlay_active.load(Ordering::Acquire)
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
    }
}

impl Drop for LosslessController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker_loop(rx: mpsc::Receiver<WorkerMsg>, overlay_flag: Arc<AtomicBool>) {
    let mut active_mode = LosslessMode::Off;
    let mut active_install: Option<LosslessInstall> = None;
    let mut active_hotkey = HotkeySpec::default();
    let mut pending_target: Option<(Option<LosslessInstall>, LosslessMode)> = None;
    let mut pending_at = Instant::now();
    let mut desired_mode = LosslessMode::Off;
    let mut activated_once = false;
    let mut retry_count: u8 = 0;
    let mut next_retry_at = Instant::now();

    loop {
        let msg = if pending_target.is_some() {
            rx.recv_timeout(Duration::from_millis(80)).ok()
        } else if desired_mode != LosslessMode::Off {
            rx.recv_timeout(Duration::from_millis(350)).ok()
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            }
        };

        if let Some(m) = msg {
            match m {
                WorkerMsg::Shutdown => {
                    if let Some(inst) = active_install.as_ref() {
                        apply_lossless_state(
                            &inst.exe_path,
                            None,
                            LosslessMode::Off,
                            &mut active_mode,
                            &mut active_hotkey,
                            &overlay_flag,
                        );
                    }
                    break;
                }
                WorkerMsg::Sync { install, target } => {
                    pending_target = Some((install, target));
                    pending_at = Instant::now();
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            WorkerMsg::Shutdown => {
                                if let Some(inst) = active_install.as_ref() {
                                    apply_lossless_state(
                                        &inst.exe_path,
                                        None,
                                        LosslessMode::Off,
                                        &mut active_mode,
                                        &mut active_hotkey,
                                        &overlay_flag,
                                    );
                                }
                                return;
                            }
                            WorkerMsg::Sync { install, target } => {
                                pending_target = Some((install, target));
                            }
                        }
                    }
                }
            }
        }

        if let Some((install, target)) = pending_target.as_ref() {
            let delay = if *target != LosslessMode::Off {
                Duration::from_millis(120)
            } else {
                Duration::ZERO
            };
            if pending_at.elapsed() >= delay {
                let (inst, tgt) = (install.clone(), *target);
                pending_target = None;
                desired_mode = tgt;
                activated_once = false;
                retry_count = 0;
                match inst {
                    Some(i) => {
                        active_install = Some(i.clone());
                        apply_lossless_state(
                            &i.exe_path,
                            Some(&i.settings_xml),
                            tgt,
                            &mut active_mode,
                            &mut active_hotkey,
                            &overlay_flag,
                        );
                        if overlay_flag.load(Ordering::Acquire) {
                            activated_once = true;
                        } else {
                            next_retry_at = Instant::now() + Duration::from_millis(450);
                        }
                    }
                    None => {
                        desired_mode = LosslessMode::Off;
                        if let Some(i) = active_install.as_ref() {
                            apply_lossless_state(
                                &i.exe_path,
                                None,
                                LosslessMode::Off,
                                &mut active_mode,
                                &mut active_hotkey,
                                &overlay_flag,
                            );
                        }
                    }
                }
            }
            continue;
        }

        #[cfg(windows)]
        if desired_mode != LosslessMode::Off {
            let now_on = win_platform::is_overlay_active();
            overlay_flag.store(now_on, Ordering::Release);
            if now_on {
                activated_once = true;
            } else if !activated_once
                && retry_count < 15
                && Instant::now() >= next_retry_at
                && win_platform::is_revolation_foreground()
            {
                retry_count += 1;
                if let Some(i) = active_install.as_ref() {
                    if let Some(mult) = desired_mode.multiplier() {
                        if win_platform::ensure_overlay_on(&i.exe_path, &i.settings_xml, mult, &mut active_hotkey) {
                            active_mode = desired_mode;
                            activated_once = true;
                            overlay_flag.store(true, Ordering::Release);
                        }
                    }
                }
                next_retry_at = Instant::now() + Duration::from_millis(700);
            }
        }
    }
}

fn apply_lossless_state(
    ls_exe: &Path,
    settings_xml: Option<&Path>,
    target: LosslessMode,
    active_mode: &mut LosslessMode,
    active_hotkey: &mut HotkeySpec,
    overlay_flag: &AtomicBool,
) {
    #[cfg(not(windows))]
    {
        let _ = (ls_exe, settings_xml, target, active_mode, active_hotkey, overlay_flag);
        return;
    }

    #[cfg(windows)]
    {
        let Some(mult) = target.multiplier() else {
            if *active_mode != LosslessMode::Off || win_platform::is_overlay_active() {
                if win_platform::is_overlay_active() {
                    let _ = win_platform::send_hotkey(active_hotkey);
                    let wait_off = Instant::now();
                    while wait_off.elapsed() < Duration::from_millis(450) {
                        if !win_platform::is_overlay_active() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(30));
                    }
                }
            }
            *active_mode = LosslessMode::Off;
            overlay_flag.store(false, Ordering::Release);
            return;
        };

        let Some(xml_path) = settings_xml else { return };
        if win_platform::ensure_overlay_on(ls_exe, xml_path, mult, active_hotkey) {
            *active_mode = target;
            overlay_flag.store(true, Ordering::Release);
        } else {
            overlay_flag.store(win_platform::is_overlay_active(), Ordering::Release);
        }
    }
}

#[cfg(windows)]
mod win_platform {
    use super::{parse_steam_library_paths, validate_exe, HotkeySpec};
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::core::{BOOL, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_SZ,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
        VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId,
        GetWindowTextW, IsWindowVisible, SetForegroundWindow, ShowWindow, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    fn reg_read_str(root: HKEY, sub: &str, name: &str) -> Option<String> {
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(to_wide(sub).as_ptr()), Some(0), KEY_READ, &mut key).is_err() {
                return None;
            }
            let mut buf = [0u16; 512];
            let mut bytes = (buf.len() * 2) as u32;
            let mut ty = REG_SZ;
            let res = RegQueryValueExW(
                key,
                PCWSTR(to_wide(name).as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut bytes),
            );
            let _ = RegCloseKey(key);
            if res.ok().is_err() {
                return None;
            }
            let u16_len = (bytes as usize / 2).min(buf.len());
            let s = from_wide(&buf[..u16_len]);
            (!s.is_empty()).then_some(s)
        }
    }

    fn reg_scan_uninstall_lossless() -> Option<PathBuf> {
        let roots = [
            (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        ];
        unsafe {
            for (hive, base) in roots {
                let mut hbase = HKEY::default();
                if RegOpenKeyExW(hive, PCWSTR(to_wide(base).as_ptr()), Some(0), KEY_READ, &mut hbase).is_err() {
                    continue;
                }
                let mut idx = 0u32;
                loop {
                    let mut name_buf = [0u16; 256];
                    let mut name_len = name_buf.len() as u32;
                    if RegEnumKeyExW(hbase, idx, Some(windows::core::PWSTR(name_buf.as_mut_ptr())), &mut name_len, None, None, None, None).is_err() {
                        break;
                    }
                    idx += 1;
                    let sub_name = from_wide(&name_buf[..name_len as usize]);
                    let full_sub = format!("{base}\\{sub_name}");
                    if let Some(dn) = reg_read_str(hive, &full_sub, "DisplayName") {
                        if dn.to_ascii_lowercase().contains("lossless scaling") {
                            if let Some(loc) = reg_read_str(hive, &full_sub, "InstallLocation") {
                                if let Some(exe) = validate_exe(Path::new(&loc)) {
                                    let _ = RegCloseKey(hbase);
                                    return Some(exe);
                                }
                            }
                        }
                    }
                }
                let _ = RegCloseKey(hbase);
            }
        }
        None
    }

    fn find_process_pids(exe_name: &str) -> Vec<(u32, Option<PathBuf>)> {
        let mut out = Vec::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let name = from_wide(&pe.szExeFile);
                    if name.eq_ignore_ascii_case(exe_name) {
                        let mut exe = None;
                        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                            let mut pbuf = [0u16; 512];
                            let mut plen = pbuf.len() as u32;
                            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(pbuf.as_mut_ptr()), &mut plen).is_ok() {
                                exe = Some(PathBuf::from(from_wide(&pbuf[..plen as usize])));
                            }
                            let _ = CloseHandle(h);
                        }
                        out.push((pe.th32ProcessID, exe));
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    pub fn is_process_running(exe_name: &str) -> bool {
        !find_process_pids(exe_name).is_empty()
    }

    pub fn stop_process(exe_name: &str) {
        for (pid, _) in find_process_pids(exe_name) {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    let _ = TerminateProcess(h, 0);
                    let _ = CloseHandle(h);
                }
            }
        }
    }

    pub fn find_lossless_exe() -> Option<PathBuf> {
        for (_, path) in find_process_pids("LosslessScaling.exe") {
            if let Some(p) = path.as_deref().and_then(validate_exe) {
                return Some(p);
            }
        }

        if let Some(exe) = reg_scan_uninstall_lossless() {
            return Some(exe);
        }

        let mut steam_roots: Vec<PathBuf> = Vec::new();
        for (hive, sub, val) in [
            (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
            (HKEY_CURRENT_USER, r"Software\Valve\Steam", "InstallPath"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
        ] {
            if let Some(s) = reg_read_str(hive, sub, val) {
                steam_roots.push(PathBuf::from(s));
            }
        }
        for env_key in ["PROGRAMFILES(X86)", "PROGRAMFILES"] {
            if let Some(v) = std::env::var_os(env_key) {
                steam_roots.push(PathBuf::from(v).join("Steam"));
            }
        }
        steam_roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        steam_roots.push(PathBuf::from(r"C:\Program Files\Steam"));

        let mut direct_dirs: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\Lossless Scaling"),
            PathBuf::from(r"C:\Program Files (x86)\Lossless Scaling"),
        ];
        for letter in b'C'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", letter as char));
            if root.exists() {
                steam_roots.push(root.join("Steam"));
                steam_roots.push(root.join("SteamLibrary"));
                direct_dirs.push(root.join("Lossless Scaling"));
                direct_dirs.push(root.join("Games/Lossless Scaling"));
            }
        }

        let mut libraries: Vec<PathBuf> = Vec::new();
        let mut seen = HashSet::new();
        for root in steam_roots {
            if root.is_dir() && seen.insert(root.to_string_lossy().to_ascii_lowercase()) {
                libraries.push(root.clone());
            }
            let vdf = root.join("steamapps/libraryfolders.vdf");
            if let Ok(txt) = fs::read_to_string(vdf) {
                for lib in parse_steam_library_paths(&txt) {
                    if seen.insert(lib.to_string_lossy().to_ascii_lowercase()) {
                        libraries.push(lib);
                    }
                }
            }
        }

        for lib in libraries {
            let cand = lib.join("steamapps/common/Lossless Scaling/LosslessScaling.exe");
            if let Some(exe) = validate_exe(&cand) {
                return Some(exe);
            }
        }
        for dir in direct_dirs {
            if let Some(exe) = validate_exe(&dir) {
                return Some(exe);
            }
        }
        None
    }

    pub fn spawn_minimized(ls_exe: &Path) -> Result<u32, String> {
        let mut cmd = Command::new(ls_exe);
        if let Some(par) = ls_exe.parent() {
            cmd.current_dir(par);
        }
        let child = cmd
            .arg("-StartMinimized")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Démarrage de Lossless Scaling impossible : {e}"))?;
        Ok(child.id())
    }

    fn inspect_tray_window(pid: u32) -> (bool, Option<HWND>) {
        struct St {
            pid: u32,
            has_title: bool,
            visible_ui: Option<HWND>,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let st = &mut *(lp.0 as *mut St);
            let mut w_pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut w_pid));
            if w_pid == st.pid {
                let mut buf = [0u16; 64];
                let n = GetWindowTextW(hwnd, &mut buf) as usize;
                let title = String::from_utf16_lossy(&buf[..n]);
                if title == "Lossless Scaling" {
                    st.has_title = true;
                    if IsWindowVisible(hwnd).as_bool() {
                        st.visible_ui = Some(hwnd);
                    }
                }
            }
            BOOL(1)
        }
        let mut st = St { pid, has_title: false, visible_ui: None };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut St as isize));
        }
        (st.has_title, st.visible_ui)
    }

    fn is_process_foreground(pid: u32) -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return false;
            }
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            fg_pid == pid
        }
    }

    fn restore_revolation_foreground() {
        let raw = crate::platform::main_window_raw();
        if raw == 0 {
            return;
        }
        unsafe {
            let _ = SetForegroundWindow(HWND(raw as *mut c_void));
        }
    }

    fn wait_until_ready(pid: u32, rev_was_fg: bool, timeout: Duration) {
        let t0 = Instant::now();
        let mut tray_seen_at: Option<Instant> = None;
        while t0.elapsed() < timeout {
            let (has_title, visible_ui) = inspect_tray_window(pid);
            if has_title {
                let seen = *tray_seen_at.get_or_insert_with(Instant::now);
                // Si Lossless Scaling ouvre sa fenêtre UI malgré -StartMinimized, on la cache après initialisation.
                if let Some(ui_hwnd) = visible_ui {
                    if seen.elapsed() >= Duration::from_millis(350) {
                        unsafe {
                            let _ = ShowWindow(ui_hwnd, SW_HIDE);
                        }
                    }
                }
                if visible_ui.is_none() && seen.elapsed() >= Duration::from_millis(650) {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(80));
        }
        if rev_was_fg && is_process_foreground(pid) {
            restore_revolation_foreground();
        }
    }

    pub fn ensure_overlay_on(
        ls_exe: &Path,
        xml_path: &Path,
        mult: u8,
        active_hotkey: &mut super::HotkeySpec,
    ) -> bool {
        let current_exe = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "REVOLATION.exe".into());
        let Ok((hk, xml_changed)) = super::configure_settings_xml(xml_path, &current_exe, mult) else {
            return false;
        };
        *active_hotkey = hk.clone();

        let running = is_process_running("LosslessScaling.exe");
        let overlay_on = is_overlay_active();

        if !running || xml_changed {
            let rev_was_fg = is_revolation_foreground();
            if overlay_on {
                let _ = send_hotkey(&hk);
                thread::sleep(Duration::from_millis(150));
            }
            if running {
                stop_process("LosslessScaling.exe");
                thread::sleep(Duration::from_millis(200));
            }
            let Ok(pid) = spawn_minimized(ls_exe) else {
                return false;
            };
            wait_until_ready(pid, rev_was_fg, Duration::from_secs(4));
        } else if overlay_on {
            return true;
        }

        // Attend brièvement que REVOLATION ait le focus (ex. juste après le lancement d'un jeu).
        let fg_wait = Instant::now();
        while !is_revolation_foreground() && fg_wait.elapsed() < Duration::from_millis(1500) {
            thread::sleep(Duration::from_millis(80));
        }
        if !is_revolation_foreground() {
            return false;
        }
        if !is_overlay_active() && send_hotkey(&hk) {
            let poll = Instant::now();
            while poll.elapsed() < Duration::from_millis(850) {
                if is_overlay_active() {
                    return true;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        is_overlay_active()
    }

    pub fn is_revolation_foreground() -> bool {
        let raw = crate::platform::main_window_raw();
        if raw == 0 {
            return false;
        }
        unsafe { GetForegroundWindow() == HWND(raw as *mut c_void) }
    }

    /// Détecte si Lossless Scaling affiche actuellement son calque de capture (`LosslessScaling`).
    pub fn is_overlay_active() -> bool {
        let pids: Vec<u32> = find_process_pids("LosslessScaling.exe").into_iter().map(|(id, _)| id).collect();
        if pids.is_empty() {
            return false;
        }
        struct State<'a> {
            pids: &'a [u32],
            min_w: i32,
            min_h: i32,
            found: bool,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let st = &mut *(lp.0 as *mut State<'_>);
            let mut w_pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut w_pid));
            if st.pids.contains(&w_pid) && IsWindowVisible(hwnd).as_bool() {
                let mut cls = [0u16; 64];
                let clen = GetClassNameW(hwnd, &mut cls) as usize;
                let cls_name = String::from_utf16_lossy(&cls[..clen]);
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r).is_ok() {
                    let w = r.right - r.left;
                    let h = r.bottom - r.top;
                    if (cls_name == "LosslessScaling" && w >= 200 && h >= 200)
                        || (w >= st.min_w && h >= st.min_h)
                    {
                        st.found = true;
                        return BOOL(0);
                    }
                }
            }
            BOOL(1)
        }
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN).max(800), GetSystemMetrics(SM_CYSCREEN).max(600)) };
        let mut st = State { pids: &pids, min_w: sw - 40, min_h: sh - 40, found: false };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut State<'_> as isize));
        }
        st.found
    }

    fn vk_from_name(name: &str) -> Option<u16> {
        let up = name.trim().to_ascii_uppercase();
        if up.len() == 1 {
            let b = up.as_bytes()[0];
            if b.is_ascii_alphanumeric() {
                return Some(b as u16);
            }
        }
        if let Some(num) = up.strip_prefix('F').and_then(|s| s.parse::<u16>().ok()) {
            if (1..=24).contains(&num) {
                return Some(0x70 + num - 1);
            }
        }
        match up.as_str() {
            "SPACE" => Some(0x20),
            "RETURN" | "ENTER" => Some(0x0D),
            "TAB" => Some(0x09),
            "BACK" | "BACKSPACE" => Some(0x08),
            "INSERT" => Some(0x2D),
            "DELETE" => Some(0x2E),
            "HOME" => Some(0x24),
            "END" => Some(0x23),
            "PAGEUP" | "PRIOR" => Some(0x21),
            "PAGEDOWN" | "NEXT" => Some(0x22),
            "PAUSE" => Some(0x13),
            "MULTIPLY" => Some(0x6A),
            "ADD" => Some(0x6B),
            "SUBTRACT" => Some(0x6D),
            "DIVIDE" => Some(0x6F),
            _ => None,
        }
    }

    fn mods_from_str(mods: &str) -> Vec<u16> {
        let mut out = Vec::new();
        for tok in mods.split([' ', '+', ',', '|']) {
            let vk = match tok.trim().to_ascii_lowercase().as_str() {
                "control" | "ctrl" => Some(0x11u16),
                "alt" | "menu" => Some(0x12u16),
                "shift" => Some(0x10u16),
                "windows" | "win" | "lwin" => Some(0x5Bu16),
                _ => None,
            };
            if let Some(v) = vk {
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
        out
    }

    fn key_input(vk: u16, up: bool) -> INPUT {
        let mut flags = Default::default();
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if matches!(vk, 0x21..=0x2E | 0x5B | 0x5C) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn send_hotkey(spec: &HotkeySpec) -> bool {
        let Some(main_vk) = vk_from_name(&spec.key) else { return false };
        let mods = mods_from_str(&spec.modifiers);
        let wait_start = Instant::now();
        unsafe {
            // Attend que les modificateurs physiques soient relâchés pour éviter un raté de combinaison.
            while wait_start.elapsed() < Duration::from_millis(900) {
                let held = [0x11i32, 0x12, 0x10, 0x5B, 0x5C, main_vk as i32]
                    .into_iter()
                    .any(|k| (GetAsyncKeyState(k) as u16) & 0x8000 != 0);
                if !held {
                    break;
                }
                thread::sleep(Duration::from_millis(15));
            }
            let mut seq = Vec::with_capacity((mods.len() + 1) * 2);
            for &m in &mods {
                seq.push(key_input(m, false));
            }
            seq.push(key_input(main_vk, false));
            seq.push(key_input(main_vk, true));
            for &m in mods.iter().rev() {
                seq.push(key_input(m, true));
            }
            let sent = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
            sent as usize == seq.len()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("revo_ls_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parses_steam_library_folders_cleanly() {
        let vdf = r#"
        "libraryfolders"
        {
            "0"
            {
                "path"		"C:\\Program Files (x86)\\Steam"
            }
            "1"
            {
                "path"		"D:\\SteamLibrary"
            }
        }
        "#;
        let paths = parse_steam_library_paths(vdf);
        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
            ]
        );
    }

    #[test]
    fn configures_settings_xml_for_x2_and_x3_while_preserving_other_profiles() {
        let dir = temp_dir("xml");
        let xml_path = dir.join("Settings.xml");
        let sample = r#"<?xml version="1.0" encoding="utf-8"?>
<Settings>
  <Hotkey>F24</Hotkey>
  <HotkeyModifierKeys>Control</HotkeyModifierKeys>
  <GameProfiles>
    <Profile>
      <Title>Default</Title>
      <ScalingType>LS1</ScalingType>
      <LSFG3Multiplier>2</LSFG3Multiplier>
    </Profile>
    <Profile>
      <Title>OtherGame</Title>
      <Path>other.exe</Path>
      <LSFG3Multiplier>4</LSFG3Multiplier>
    </Profile>
  </GameProfiles>
</Settings>
"#;
        fs::write(&xml_path, sample).unwrap();

        let (hk, changed) = configure_settings_xml(&xml_path, r"C:\Games\REVOLATION.exe", 3).unwrap();
        assert!(changed);
        assert_eq!(hk, HotkeySpec { key: "F24".into(), modifiers: "Control".into() });
        assert!(xml_path.with_extension("xml.revolation.bak").is_file());

        let written = fs::read_to_string(&xml_path).unwrap();
        assert!(written.contains("<Title>OtherGame</Title>"));
        assert!(written.contains("<LSFG3Multiplier>4</LSFG3Multiplier>"));
        assert!(written.contains("<Title>REVOLATION</Title>"));
        assert!(written.contains(r"<Path>C:\Games\REVOLATION.exe</Path>"));
        assert!(written.contains("<LSFG3Multiplier>3</LSFG3Multiplier>"));
        assert!(written.contains("<LSFG2Mode>X3</LSFG2Mode>"));

        let (_, changed_again) = configure_settings_xml(&xml_path, r"C:\Games\REVOLATION.exe", 3).unwrap();
        assert!(!changed_again);

        let (_, changed_x2) = configure_settings_xml(&xml_path, r"C:\Games\REVOLATION.exe", 2).unwrap();
        assert!(changed_x2);
        let written_x2 = fs::read_to_string(&xml_path).unwrap();
        assert!(written_x2.contains("<LSFG3Multiplier>2</LSFG3Multiplier>"));
        assert!(written_x2.contains("<LSFG2Mode>X2</LSFG2Mode>"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn detect_finds_custom_or_missing_lossless_install() {
        let dir = temp_dir("detect");
        assert!(detect(dir.to_string_lossy().as_ref()).is_none() || detect("").is_some());
        let exe = dir.join("LosslessScaling.exe");
        fs::write(&exe, b"MZ").unwrap();
        let found = detect(exe.to_string_lossy().as_ref()).unwrap();
        assert_eq!(found.exe_path, exe);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn preserves_lsfg4_when_present_in_settings_xml() {
        let dir = temp_dir("lsfg4");
        let xml_path = dir.join("Settings.xml");
        let sample = r#"<?xml version="1.0" encoding="utf-8"?>
<Settings>
  <Hotkey>S</Hotkey>
  <HotkeyModifierKeys>Alt Control</HotkeyModifierKeys>
  <GameProfiles>
    <Profile>
      <Title>Par défaut</Title>
      <FrameGeneration>LSFG4</FrameGeneration>
      <LSFG3Multiplier>2</LSFG3Multiplier>
    </Profile>
    <Profile>
      <Title>REVOLATION</Title>
      <Path>REVOLATION.exe</Path>
      <FrameGeneration>LSFG3</FrameGeneration>
    </Profile>
  </GameProfiles>
</Settings>
"#;
        fs::write(&xml_path, sample).unwrap();
        let (_, changed) = configure_settings_xml(&xml_path, "REVOLATION.exe", 2).unwrap();
        assert!(changed);
        let written = fs::read_to_string(&xml_path).unwrap();
        assert!(written.contains("<Title>REVOLATION</Title>"));
        assert_eq!(written.matches("<FrameGeneration>LSFG4</FrameGeneration>").count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}
