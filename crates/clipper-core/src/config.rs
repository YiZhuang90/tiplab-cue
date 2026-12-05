use crate::{atomic_json, geometry::SelectionRect, private_directory};
use serde::{Deserialize, Serialize};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Zh,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    #[default]
    UltraLite,
    Interactive,
    Custom,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct CustomPreset {
    pub width: u32,
    pub height: u32,
    pub scale_percent: u8,
    pub fps: u8,
    pub max_bitrate_kbps: Option<u32>,
    pub crf: u8,
}

impl Default for CustomPreset {
    fn default() -> Self {
        Self {
            width: 960,
            height: 540,
            scale_percent: 100,
            fps: 5,
            max_bitrate_kbps: None,
            crf: 27,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub preset: Preset,
    pub custom: CustomPreset,
    pub mic_enabled: bool,
    pub mic_device: Option<String>,
    pub keylog_enabled: bool,
    pub mouselog_enabled: bool,
    pub language: Language,
    pub hotkey: String,
    pub auto_copy_clipboard: bool,
    pub save_enabled: bool,
    pub save_target_path: Option<PathBuf>,
    pub max_duration_sec: u32,
    pub last_region: Option<SelectionRect>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            preset: Preset::UltraLite,
            custom: CustomPreset::default(),
            mic_enabled: false,
            mic_device: None,
            keylog_enabled: false,
            mouselog_enabled: false,
            language: Language::En,
            hotkey: "Ctrl+Shift+Y".into(),
            auto_copy_clipboard: true,
            save_enabled: false,
            save_target_path: None,
            max_duration_sec: 180,
            last_region: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoding {
    pub fps: u8,
    pub crf: u8,
    pub max_edge: Option<u32>,
    pub scale_percent: u8,
    pub max_bitrate_kbps: Option<u32>,
}

impl Settings {
    pub fn encoding(&self) -> Encoding {
        let (fps, crf, max_edge, scale_percent, max_bitrate_kbps) = match self.preset {
            Preset::UltraLite => (2, 30, Some(1280), 100, None),
            Preset::Interactive => (5, 27, Some(1600), 100, None),
            Preset::Custom => (
                self.custom.fps,
                self.custom.crf,
                None,
                self.custom.scale_percent,
                self.custom.max_bitrate_kbps,
            ),
        };
        Encoding {
            fps,
            crf,
            max_edge,
            scale_percent,
            max_bitrate_kbps,
        }
    }

    pub fn validate(&self) -> io::Result<()> {
        let custom = &self.custom;
        if !(1..=30).contains(&custom.fps)
            || !(18..=36).contains(&custom.crf)
            || !matches!(custom.scale_percent, 50 | 75 | 100)
            || custom.width < 64
            || custom.height < 64
            || custom
                .max_bitrate_kbps
                .is_some_and(|rate| !(100..=5000).contains(&rate))
            || self.max_duration_sec == 0
            || self.hotkey.trim().is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid recording settings",
            ));
        }
        Ok(())
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let settings: Self = serde_json::from_reader(file)?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.validate()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            private_directory(parent)?;
        }
        atomic_json(self, path)
    }

    pub fn auto_save_target(&self) -> Option<&Path> {
        self.save_enabled
            .then_some(self.save_target_path.as_deref())
            .flatten()
    }
}

pub(crate) fn env_path(variable: &str) -> io::Result<PathBuf> {
    env::var_os(variable)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{variable} is unset")))
}

pub fn settings_path() -> io::Result<PathBuf> {
    #[cfg(windows)]
    let base = env_path("APPDATA")?;
    #[cfg(target_os = "macos")]
    let base = env_path("HOME")?.join("Library/Application Support");
    #[cfg(target_os = "linux")]
    let base = env_path("XDG_CONFIG_HOME")
        .or_else(|_| env_path("HOME").map(|home| home.join(".config")))?;
    Ok(base.join("llm-clipper").join("settings.json"))
}
