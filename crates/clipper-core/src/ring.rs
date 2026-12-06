use crate::{atomic_json, config::env_path, now_ms, private_directory};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use uuid::Uuid;

pub const LEASE_MS: u64 = 30 * 60 * 1000;
pub const HARD_CAP: usize = 12;
const SOFT_UNLEASED: usize = 5;
const SOFT_BYTES: u64 = 50_000_000;
const ORPHAN_AGE_MS: u64 = 60 * 60 * 1000;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Clip {
    pub clip_id: String,
    pub mp4_path: PathBuf,
    pub poster_path: PathBuf,
    pub created_at_ms: u64,
    pub last_accessed_at_ms: u64,
    pub expires_at_ms: u64,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub fps: u8,
    pub size_bytes: u64,
    pub has_audio: bool,
    #[serde(default)]
    pub has_keystrokes: bool,
    #[serde(default)]
    pub keystroke_count: usize,
    #[serde(default)]
    pub has_mouse_events: bool,
    #[serde(default)]
    pub mouse_event_count: usize,
    #[serde(default)]
    pub annotation_count: usize,
    #[serde(default)]
    pub banner_height_px: u32,
    pub saved_path: Option<PathBuf>,
    pub clipboard_seq: Option<u64>,
}

impl Clip {
    /// Height of the captured screen region excluding any bottom keylog banner padding.
    pub fn region_height(&self) -> u32 {
        self.height.saturating_sub(self.banner_height_px)
    }
}

pub fn companion_events_path(mp4_path: &Path) -> Option<PathBuf> {
    let events = mp4_path.with_extension("events.json");
    if events.is_file() {
        return Some(events);
    }
    let legacy = mp4_path.with_extension("keys.json");
    legacy.is_file().then_some(legacy)
}

#[derive(Clone, Debug)]
pub struct Ring {
    root: PathBuf,
}

pub fn ring_path() -> io::Result<PathBuf> {
    #[cfg(windows)]
    let base = env_path("LOCALAPPDATA")?;
    #[cfg(target_os = "macos")]
    let base = env_path("HOME")?.join("Library/Caches");
    #[cfg(target_os = "linux")]
    let base = env_path("XDG_RUNTIME_DIR")
        .or_else(|_| env_path("HOME").map(|home| home.join(".cache")))?;
    Ok(base.join("llm-clipper").join("ring"))
}

impl Ring {
    pub fn open(root: PathBuf) -> io::Result<Self> {
        if let Some(parent) = root
            .parent()
            .filter(|path| path.file_name().is_some_and(|name| name == "llm-clipper"))
        {
            private_directory(parent)?;
        }
        private_directory(&root)?;
        Ok(Self { root })
    }

    pub fn read_only(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn new_id() -> String {
        Uuid::new_v4().to_string()
    }

    pub fn path(&self, id: &str, extension: &str) -> PathBuf {
        self.root.join(format!("{id}.{extension}"))
    }

    pub fn get(&self, id: &str) -> io::Result<Clip> {
        if Uuid::parse_str(id)
            .ok()
            .is_none_or(|uuid| uuid.to_string() != id)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid clip ID",
            ));
        }
        let mut clip: Clip = serde_json::from_reader(fs::File::open(self.path(id, "json"))?)?;
        if clip.clip_id != id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "clip ID does not match metadata",
            ));
        }
        clip.mp4_path = self.path(id, "mp4");
        clip.poster_path = self.path(id, "jpg");
        if !fs::symlink_metadata(&clip.mp4_path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "clip file is unavailable",
            ));
        }
        Ok(clip)
    }

    pub fn list(&self) -> io::Result<Vec<Clip>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut clips: Vec<_> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension()? != "json" {
                    return None;
                }
                self.get(path.file_stem()?.to_str()?).ok()
            })
            .collect();
        clips.sort_unstable_by(|a, b| {
            (b.created_at_ms, &b.clip_id).cmp(&(a.created_at_ms, &a.clip_id))
        });
        Ok(clips)
    }

    pub fn publish(&self, clip: &Clip) -> io::Result<()> {
        let id = &clip.clip_id;
        atomic_json(clip, &self.path(id, "json"))?;
        if let Err(error) = fs::rename(self.path(id, "part.mp4"), self.path(id, "mp4")) {
            let _ = fs::remove_file(self.path(id, "json"));
            return Err(error);
        }
        Ok(())
    }

    pub fn update(&self, clip: &Clip) -> io::Result<()> {
        atomic_json(clip, &self.path(&clip.clip_id, "json"))
    }

    pub fn touch_lease(&self, id: &str) -> io::Result<Clip> {
        let mut clip = self.get(id)?;
        clip.last_accessed_at_ms = now_ms();
        clip.expires_at_ms = clip.last_accessed_at_ms.saturating_add(LEASE_MS);
        self.update(&clip)?;
        Ok(clip)
    }

    pub fn gc(&self, now: u64, clipboard_seq: Option<u64>, purge: bool) -> io::Result<usize> {
        self.collect(now, clipboard_seq, purge, HARD_CAP)
    }

    pub fn make_room(&self, now: u64, clipboard_seq: Option<u64>) -> io::Result<bool> {
        self.collect(now, clipboard_seq, false, HARD_CAP - 1)?;
        Ok(self.list()?.len() < HARD_CAP)
    }

    fn collect(
        &self,
        now: u64,
        clipboard_seq: Option<u64>,
        purge: bool,
        cap: usize,
    ) -> io::Result<usize> {
        let clips = self.list()?;
        let mut count = clips.len();
        let mut bytes = clips
            .iter()
            .fold(0u64, |bytes, clip| bytes.saturating_add(clip.size_bytes));
        let eligible = |clip: &&Clip| {
            now >= clip.expires_at_ms
                && (clipboard_seq.is_none() || clip.clipboard_seq != clipboard_seq)
        };
        let mut unleased = clips.iter().skip(1).filter(eligible).count();
        let mut removed = 0;
        for clip in clips.iter().skip(1).filter(eligible).rev() {
            if !purge && count <= cap && unleased <= SOFT_UNLEASED && bytes <= SOFT_BYTES {
                break;
            }
            fs::remove_file(&clip.mp4_path)?;
            for extension in ["json", "jpg", "events.json", "keys.json"] {
                match fs::remove_file(self.path(&clip.clip_id, extension)) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            unleased -= 1;
            count -= 1;
            bytes = bytes.saturating_sub(clip.size_bytes);
            removed += 1;
        }
        self.sweep_orphans(now)?;
        Ok(removed)
    }

    fn sweep_orphans(&self, now: u64) -> io::Result<()> {
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let filename = entry.file_name();
            let Some(filename) = filename.to_str() else {
                continue;
            };
            let Some((id, ext)) = filename.split_once('.') else {
                continue;
            };
            if Uuid::parse_str(id).is_err() || !entry.file_type()?.is_file() {
                continue;
            }
            let orphan = matches!(ext, "part.mkv" | "part.mp4")
                || (matches!(ext, "json" | "jpg" | "events.json" | "keys.json")
                    && !self.path(id, "mp4").is_file());
            if orphan {
                let modified = entry
                    .metadata()?
                    .modified()?
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                if now.saturating_sub(modified) > ORPHAN_AGE_MS {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(())
    }
}

pub fn save_clip_to_path(clip: &Clip, target: &Path) -> io::Result<PathBuf> {
    let target = if target.is_dir() {
        target.join(format!("{}.mp4", clip.clip_id))
    } else {
        target.to_owned()
    };
    if !target.is_absolute()
        || !target
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "choose an existing folder or an absolute .mp4 path",
        ));
    }
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "missing destination directory")
    })?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut fs::File::open(&clip.mp4_path)?, &mut temp)?;
    temp.as_file().sync_all()?;
    let timestamp = now_ms();
    let mut path = target.clone();
    for attempt in 0..100 {
        match temp.persist_noclobber(&path) {
            Ok(_) => {
                copy_companion(&clip.mp4_path, &path, parent, "events.json");
                copy_companion(&clip.mp4_path, &path, parent, "keys.json");
                return Ok(path);
            }
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                temp = error.file;
                let mut stem = target.file_stem().unwrap_or_default().to_os_string();
                stem.push(format!("_{timestamp}_{attempt}.mp4"));
                path = parent.join(stem);
            }
            Err(error) => return Err(error.error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free filename",
    ))
}

fn copy_companion(src_mp4: &Path, dst_mp4: &Path, parent: &Path, ext: &str) {
    let src = src_mp4.with_extension(ext);
    if !src.is_file() {
        return;
    }
    let dst = dst_mp4.with_extension(ext);
    if let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent) {
        if fs::File::open(&src)
            .and_then(|mut reader| io::copy(&mut reader, &mut temp))
            .is_ok()
        {
            let _ = temp.as_file().sync_all();
            let _ = temp.persist_noclobber(&dst);
        }
    }
}
