use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::w;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockSide {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockSize {
    Default,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockBackdrop {
    Acrylic,
    Mica,
    MicaAlt,
    Transparent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockSection {
    Start,
    Center,
    End,
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetricKind {
    CpuCore,
    CpuAvg,
    GpuCore,
    CpuUsage,
    GpuUsage,
    Memory,
    Download,
    Upload,
    #[serde(other)]
    Unknown,
}

impl MetricKind {
    pub const ALL: [MetricKind; 8] = [
        MetricKind::CpuCore,
        MetricKind::CpuAvg,
        MetricKind::GpuCore,
        MetricKind::CpuUsage,
        MetricKind::GpuUsage,
        MetricKind::Memory,
        MetricKind::Download,
        MetricKind::Upload,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            MetricKind::CpuCore => "CPU Core",
            MetricKind::CpuAvg => "CPU Avg",
            MetricKind::GpuCore => "GPU Core",
            MetricKind::CpuUsage => "CPU Usage",
            MetricKind::GpuUsage => "GPU Usage",
            MetricKind::Memory => "RAM",
            MetricKind::Download => "Download",
            MetricKind::Upload => "Upload",
            MetricKind::Unknown => "Unknown",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            MetricKind::CpuCore | MetricKind::CpuAvg => "\u{E9D9}",
            MetricKind::GpuCore => "\u{E950}",
            MetricKind::CpuUsage | MetricKind::GpuUsage => "\u{E9D2}",
            MetricKind::Memory => "\u{E964}",
            MetricKind::Download => "\u{E896}",
            MetricKind::Upload => "\u{E898}",
            MetricKind::Unknown => "\u{E9CE}",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MetricPlacement {
    pub kind: MetricKind,
    #[serde(default = "default_section")]
    pub section: DockSection,
    #[serde(default)]
    pub order: i32,
    #[serde(default = "default_ratio")]
    pub free_position_ratio: f64,
    #[serde(default = "default_true")]
    pub visible: bool,
}

fn default_section() -> DockSection {
    DockSection::Center
}
fn default_ratio() -> f64 {
    0.5
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct DockSettings {
    #[serde(default = "default_side")]
    pub side: DockSide,
    #[serde(default = "default_size")]
    pub dock_size: DockSize,
    #[serde(default = "default_backdrop")]
    pub backdrop: DockBackdrop,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default)]
    pub auto_hide: bool,
    #[serde(default = "default_true")]
    pub show_subtitles: bool,
    #[serde(default)]
    pub monitor_index: Option<usize>,
    #[serde(default = "DockSettings::default_metrics")]
    pub metrics: Vec<MetricPlacement>,
}

fn default_side() -> DockSide {
    DockSide::Top
}
fn default_size() -> DockSize {
    DockSize::Default
}
fn default_backdrop() -> DockBackdrop {
    DockBackdrop::Acrylic
}

impl Default for DockSettings {
    fn default() -> Self {
        Self {
            side: DockSide::Top,
            dock_size: DockSize::Default,
            backdrop: DockBackdrop::Acrylic,
            always_on_top: true,
            auto_hide: false,
            show_subtitles: true,
            monitor_index: None,
            metrics: Self::default_metrics(),
        }
    }
}

impl DockSettings {
    pub fn default_metrics() -> Vec<MetricPlacement> {
        MetricKind::ALL
            .iter()
            .enumerate()
            .map(|(i, &kind)| MetricPlacement {
                kind,
                section: DockSection::Center,
                order: i as i32,
                free_position_ratio: 0.5,
                visible: true,
            })
            .collect()
    }

    pub fn ensure_all_metrics(&mut self) {
        self.metrics.retain(|m| m.kind != MetricKind::Unknown);
        for &kind in &MetricKind::ALL {
            if !self.metrics.iter().any(|m| m.kind == kind) {
                let order = self.metrics.len() as i32;
                self.metrics.push(MetricPlacement {
                    kind,
                    section: DockSection::Center,
                    order,
                    free_position_ratio: 0.5,
                    visible: true,
                });
            }
        }
    }

    fn settings_path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(|dir| PathBuf::from(dir).join("Thermo").join("settings.json"))
    }

    pub fn load() -> Self {
        let mut settings = Self::settings_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<DockSettings>(s.trim_start_matches('\u{FEFF}')).ok())
            .unwrap_or_default();
        settings.ensure_all_metrics();
        settings
    }

    pub fn save(&self) {
        if let Some(path) = Self::settings_path() {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = fs::write(path, json);
            }
        }
    }

    pub fn move_metric_to_section(&mut self, kind: MetricKind, target: DockSection, ensure_visible: bool) {
        let next_order = self.metrics.iter().filter(|m| m.section == target && m.kind != kind).count() as i32;
        if let Some(m) = self.metrics.iter_mut().find(|m| m.kind == kind) {
            if ensure_visible {
                m.visible = true;
            }
            m.section = target;
            m.order = next_order;
        }
        self.normalize_orders(target);
    }

    pub fn shift_metric_order(&mut self, kind: MetricKind, delta: i32) {
        let Some(cur) = self.metrics.iter().find(|m| m.kind == kind).cloned() else {
            return;
        };
        if cur.section == DockSection::Free {
            if let Some(m) = self.metrics.iter_mut().find(|m| m.kind == kind) {
                m.free_position_ratio = (m.free_position_ratio + delta as f64 * 0.05).clamp(0.0, 1.0);
            }
            return;
        }

        let sec = cur.section;
        self.normalize_orders(sec);
        let mut ordered: Vec<MetricKind> = self
            .metrics
            .iter()
            .filter(|m| m.section == sec && m.visible)
            .map(|m| (m.kind, m.order))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(k, _)| k)
            .collect();

        if let Some(pos) = ordered.iter().position(|&k| k == kind) {
            let new_pos = (pos as i32 + delta).clamp(0, ordered.len().saturating_sub(1) as i32) as usize;
            if pos != new_pos {
                let item = ordered.remove(pos);
                ordered.insert(new_pos, item);
                for (idx, k) in ordered.into_iter().enumerate() {
                    if let Some(m) = self.metrics.iter_mut().find(|m| m.kind == k) {
                        m.order = idx as i32;
                    }
                }
            }
        }
    }

    fn normalize_orders(&mut self, section: DockSection) {
        let mut list: Vec<(MetricKind, i32)> = self
            .metrics
            .iter()
            .filter(|m| m.section == section)
            .map(|m| (m.kind, m.order))
            .collect();
        list.sort_by_key(|x| x.1);
        for (idx, (k, _)) in list.into_iter().enumerate() {
            if let Some(m) = self.metrics.iter_mut().find(|m| m.kind == k) {
                m.order = idx as i32;
            }
        }
    }
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }

        let mut buf = [0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        let ok = RegGetValueW(
            hkey,
            None,
            w!("ThermoRust"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_startup_enabled(enable: bool) {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return;
        }

        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
                let _ = RegSetValueExW(hkey, w!("ThermoRust"), Some(0), REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, w!("ThermoRust"));
        }
        let _ = RegCloseKey(hkey);
    }
}
