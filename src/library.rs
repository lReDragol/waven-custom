use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use crate::theme::Theme;
use crate::visual::{self, EffectSettings};

pub const AUDIO: &[&str] = &[
    "mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma", "aiff", "aif", "mp4",
];
pub const PLAYLISTS: &[&str] = &["m3u", "m3u8", "pls"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Playlist {
    #[serde(default = "new_id")]
    pub id: String,
    pub name: String,
    pub tracks: Vec<PathBuf>,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub version: u8,
    pub playlists: Vec<Playlist>,
    pub queue: Vec<PathBuf>,
    pub index: i64,
    pub position: f64,
    pub volume: f32,
    pub repeat: Repeat,
    pub shuffle: bool,
    pub source: String,
    #[serde(deserialize_with = "crate::theme::deserialize_optional")]
    pub theme: Theme,
    pub visual_preset: String,
    pub visual_settings: BTreeMap<String, EffectSettings>,
    pub window_position: Option<[f32; 2]>,
    pub window_scale: f32,
    pub always_on_top: bool,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 1,
            playlists: Vec::new(),
            queue: Vec::new(),
            index: -1,
            position: 0.0,
            volume: 50.0,
            repeat: Repeat::Off,
            shuffle: false,
            source: String::new(),
            theme: Theme::default(),
            visual_preset: "aurora".into(),
            visual_settings: BTreeMap::new(),
            window_position: None,
            window_scale: 1.0,
            always_on_top: false,
            extra: BTreeMap::new(),
        }
    }
}

impl State {
    pub fn load(directory: &Path) -> (Self, Option<String>) {
        let path = directory.join("library.json");
        match std::fs::read(&path) {
            Ok(raw) => match serde_json::from_slice::<Self>(strip_bom(&raw)) {
                Ok(mut state) => {
                    state.index = if state.queue.is_empty() {
                        -1
                    } else {
                        state.index.clamp(0, state.queue.len() as i64 - 1)
                    };
                    state.volume = state.volume.clamp(0.0, 100.0);
                    state.window_scale = state.window_scale.clamp(0.5, 2.0);
                    state.position = state.position.max(0.0);
                    state.theme.migrate_stock_theme();
                    state.theme.validate();
                    let previous = state.visual_preset.clone();
                    state.visual_preset = visual::canonical(&previous).into();
                    if previous != state.visual_preset {
                        if let Some(settings) = state.visual_settings.get(&previous).cloned() {
                            state
                                .visual_settings
                                .entry(state.visual_preset.clone())
                                .or_insert(settings);
                        }
                    }
                    for effect in state.visual_settings.values_mut() {
                        effect.validate();
                    }
                    (state, None)
                }
                Err(error) => {
                    // Prefer a byte-for-byte recovery copy before autosave can replace the damaged file.
                    let backup = directory.join(format!("library.damaged.{}.json", new_id()));
                    match std::fs::write(&backup, raw) {
                        Ok(()) => (
                            Self::default(),
                            Some(format!(
                                "Библиотека повреждена. Сохранена копия: {}",
                                backup.display()
                            )),
                        ),
                        Err(_) => (
                            Self::default(),
                            Some(format!(
                                "Библиотека не прочитана. Сохранение отключено: {error}"
                            )),
                        ),
                    }
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Self::default(), None),
            Err(error) => (
                Self::default(),
                Some(format!(
                    "Библиотека не открывается. Сохранение отключено: {error}"
                )),
            ),
        }
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        std::fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(file.as_file_mut(), self).map_err(io::Error::other)?;
        file.as_file_mut().write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(directory.join("library.json"))
            .map_err(|error| error.error)?;
        Ok(())
    }

    pub fn add_playlist(&mut self, name: &str, paths: Vec<PathBuf>) -> String {
        let id = new_id();
        self.playlists.push(Playlist {
            id: id.clone(),
            name: if name.trim().is_empty() {
                "Новый плейлист".into()
            } else {
                name.trim().into()
            },
            tracks: unique(paths),
        });
        id
    }

    pub fn current(&self) -> Option<&Path> {
        self.queue.get(self.index as usize).map(PathBuf::as_path)
    }
}

pub fn profile_directory() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("WAVEN_CUSTOM_DATA") {
        return Ok(path.into());
    }
    let exe = std::env::current_exe()?;
    if exe.with_file_name("portable.flag").is_file() {
        return Ok(exe.with_file_name("Data"));
    }
    let root = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?);
    Ok(root.join("WavenCustom"))
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn key(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let text = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

pub fn unique(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut keys = HashSet::new();
    paths
        .into_iter()
        .filter(|path| keys.insert(key(path)))
        .collect()
}

fn natural_order(left: &Path, right: &Path) -> Ordering {
    let left = left
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let right = right
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let mut a = left.as_bytes();
    let mut b = right.as_bytes();
    while !a.is_empty() && !b.is_empty() {
        let result;
        if a[0].is_ascii_digit() && b[0].is_ascii_digit() {
            let n = a.iter().take_while(|digit| digit.is_ascii_digit()).count();
            let m = b.iter().take_while(|digit| digit.is_ascii_digit()).count();
            let x = &a[a[..n].iter().take_while(|&&x| x == b'0').count()..n];
            let y = &b[b[..m].iter().take_while(|&&x| x == b'0').count()..m];
            result = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            a = &a[n..];
            b = &b[m..];
        } else {
            result = a[0].cmp(&b[0]);
            a = &a[1..];
            b = &b[1..];
        }
        if result != Ordering::Equal {
            return result;
        }
    }
    a.len().cmp(&b.len()).then_with(|| left.cmp(&right))
}

pub fn folder_tracks(path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths: Vec<_> = std::fs::read_dir(path)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|file| file.is_file() && AUDIO.contains(&extension(file).as_str()))
        .collect();
    paths.sort_by(|left, right| natural_order(left, right));
    Ok(paths)
}

pub fn strip_bom(data: &[u8]) -> &[u8] {
    data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data)
}

pub fn read_playlist(path: &Path) -> io::Result<Vec<PathBuf>> {
    let bytes = std::fs::read(path)?;
    let raw = strip_bom(&bytes);
    let text = match std::str::from_utf8(raw) {
        Ok(text) => std::borrow::Cow::Borrowed(text),
        Err(_) => encoding_rs::WINDOWS_1251.decode(raw).0,
    };
    let folder = path.parent().unwrap_or(Path::new("."));
    let paths = if extension(path) == "pls" {
        let mut values: Vec<_> = text
            .lines()
            .filter_map(|line| {
                let (field, value) = line.split_once('=')?;
                let number = field.trim().to_ascii_lowercase();
                Some((number.strip_prefix("file")?.parse::<u64>().ok()?, value))
            })
            .collect();
        values.sort_by_key(|(index, _)| *index);
        values.into_iter().map(|(_, line)| line).collect::<Vec<_>>()
    } else {
        text.lines().collect()
    };
    Ok(unique(
        paths
            .into_iter()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.contains("://"))
            .map(|line| folder.join(line))
            .filter(|file| AUDIO.contains(&extension(file).as_str()))
            .map(|file| std::path::absolute(&file).unwrap_or(file))
            .collect(),
    ))
}

pub fn write_playlist(path: &Path, tracks: &[PathBuf]) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(&[0xef, 0xbb, 0xbf])?;
    writeln!(file, "#EXTM3U")?;
    let folder = path.parent().unwrap_or(Path::new("."));
    for track in tracks {
        writeln!(
            file,
            "{}",
            pathdiff::diff_paths(track, folder)
                .unwrap_or_else(|| track.clone())
                .display()
        )?;
    }
    Ok(())
}

pub fn open_selection(
    inputs: &[PathBuf],
    include_neighbors: bool,
) -> io::Result<(Vec<PathBuf>, usize)> {
    if include_neighbors
        && inputs.len() == 1
        && inputs[0].is_file()
        && AUDIO.contains(&extension(&inputs[0]).as_str())
    {
        let target = key(&inputs[0]);
        let tracks = folder_tracks(inputs[0].parent().unwrap_or(Path::new(".")))?;
        let index = tracks
            .iter()
            .position(|path| key(path) == target)
            .unwrap_or(0);
        return Ok((tracks, index));
    }
    let mut tracks = Vec::new();
    for path in inputs {
        if path.is_dir() {
            tracks.extend(folder_tracks(path)?);
        } else if path.is_file() {
            let ext = extension(path);
            if PLAYLISTS.contains(&ext.as_str()) {
                tracks.extend(read_playlist(path)?);
            }
            if AUDIO.contains(&ext.as_str()) {
                tracks.push(path.clone());
            }
        }
    }
    Ok((unique(tracks), 0))
}

#[derive(Default)]
pub struct Navigation {
    seen: HashSet<usize>,
    history: VecDeque<usize>,
}

impl Navigation {
    pub fn advance(&mut self, state: &State, next: bool, automatic: bool) -> Option<usize> {
        let count = state.queue.len();
        if count == 0 {
            return None;
        }
        let current = state.index.max(0) as usize;
        if automatic && state.repeat == Repeat::One && state.queue[current].is_file() {
            return Some(current);
        }
        if state.shuffle {
            if !next {
                while let Some(p) = self.history.pop_back() {
                    if state.queue.get(p).is_some_and(|path| path.is_file()) {
                        return Some(p);
                    }
                }
            } else {
                self.seen.insert(current);
                let mut candidates: Vec<usize> = (0..count)
                    .filter(|i| !self.seen.contains(i) && state.queue[*i].is_file())
                    .collect();
                if candidates.is_empty() && state.repeat == Repeat::All {
                    self.seen.clear();
                    self.seen.insert(current);
                    candidates
                        .extend((0..count).filter(|i| *i != current && state.queue[*i].is_file()));
                    if candidates.is_empty() && state.queue[current].is_file() {
                        return Some(current);
                    }
                }
                candidates.shuffle(&mut rand::rng());
                let index = candidates.pop()?;
                self.history.push_back(current);
                self.seen.insert(index);
                return Some(index);
            }
        }
        for step in 1..=count as i64 {
            let candidate = current as i64 + if next { step } else { -step };
            if state.repeat != Repeat::All && !(0..count as i64).contains(&candidate) {
                break;
            }
            let candidate = candidate.rem_euclid(count as i64) as usize;
            if state.queue[candidate].is_file() {
                return Some(candidate);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_stock_theme_and_boolean_glow_without_resetting_custom_theme() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("library.json");
        let legacy = include_str!("../assets/legacy-default-theme.json");
        let json = format!(
            r#"{{"theme":{legacy},"visual_preset":"violet","visual_settings":{{"violet":{{"glow":false}}}}}}"#
        );
        std::fs::write(&path, &json).unwrap();
        let (stock, warning) = State::load(root.path());
        assert!(warning.is_none());
        assert_eq!(stock.theme, Theme::default());
        assert_eq!(stock.visual_preset, "aurora");
        assert_eq!(stock.visual_settings["aurora"].glow, 0.);

        std::fs::write(path, json.replace("#0a0c0f", "#161c29")).unwrap();
        let (custom, warning) = State::load(root.path());
        assert!(warning.is_none());
        assert_eq!(custom.theme.colors["background_top"], "#161c29");
        assert_eq!(custom.theme.elements["cover"], [20., 20., 210., 210.]);
    }

    #[test]
    fn legacy_state_and_playlist_roundtrip() {
        let root = tempfile::tempdir().unwrap();
        let music = root.path().join("Музыка");
        std::fs::create_dir(&music).unwrap();
        for leaf in ["10.wav", "2.wav", "1.wav"] {
            std::fs::write(music.join(leaf), []).unwrap();
        }
        let (paths, selected) = open_selection(&[music.join("2.wav")], true).unwrap();
        assert_eq!(selected, 1);
        assert!(paths[2].ends_with("10.wav"));
        let path = root.path().join("list.m3u8");
        write_playlist(&path, &paths).unwrap();
        assert_eq!(
            read_playlist(&path)
                .unwrap()
                .iter()
                .map(|p| key(p))
                .collect::<Vec<_>>(),
            paths.iter().map(|p| key(p)).collect::<Vec<_>>()
        );
        std::fs::write(root.path().join("library.json"), r#"{"theme":null,"position":3450,"shuffle":true,"playlists":[{"name":"Тест","tracks":[]}],"custom":42}"#).unwrap();
        let (mut state, warning) = State::load(root.path());
        assert!(warning.is_none());
        assert!(state.shuffle && state.position == 3450.0);
        state.queue = paths;
        state.save(root.path()).unwrap();
        assert_eq!(State::load(root.path()).0.extra["custom"], 42);
    }
}
