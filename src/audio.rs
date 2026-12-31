use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use rodio::source::SeekError;
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};

const FRAME_COUNT: usize = 1024;
const BATCH_SIZE: usize = 128;

#[derive(Clone)]
pub struct Samples {
    ring: [[f32; 2]; FRAME_COUNT],
    cursor: usize,
    pub sample_rate: u32,
}

impl Default for Samples {
    fn default() -> Self {
        Self {
            ring: [[0.; 2]; FRAME_COUNT],
            cursor: 0,
            sample_rate: 48000,
        }
    }
}

impl Samples {
    fn append(&mut self, frames: &[[f32; 2]], sample_rate: u32) {
        self.sample_rate = sample_rate;
        for &frame in frames {
            self.ring[self.cursor] = frame;
            self.cursor = (self.cursor + 1) % FRAME_COUNT;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.ring[self.cursor..]
            .iter()
            .chain(&self.ring[..self.cursor])
            .copied()
    }
}

struct Tap<S> {
    source: S,
    meter: Arc<Mutex<Samples>>,
    frames: [[f32; 2]; BATCH_SIZE],
    count: usize,
    lane: u16,
    frame: [f32; 2],
}

impl<S: Source> Tap<S> {
    fn new(source: S, meter: Arc<Mutex<Samples>>) -> Self {
        Self {
            source,
            meter,
            frames: [[0.; 2]; BATCH_SIZE],
            count: 0,
            lane: 0,
            frame: [0.; 2],
        }
    }
}

impl<S: Source> Iterator for Tap<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let sample = self.source.next()?;
        if self.lane < 2 {
            self.frame[self.lane as usize] = sample;
        }
        self.lane += 1;
        let channels = self.source.channels().max(1);
        if self.lane >= channels {
            if channels == 1 {
                self.frame[1] = self.frame[0];
            }
            self.frames[self.count] = self.frame;
            self.count += 1;
            self.lane = 0;
            if self.count == BATCH_SIZE {
                if let Ok(mut meter) = self.meter.try_lock() {
                    meter.append(&self.frames, self.source.sample_rate());
                }
                self.count = 0;
            }
        }
        Some(sample)
    }
}

impl<S: Source> Source for Tap<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.source.current_span_len()
    }
    fn channels(&self) -> u16 {
        self.source.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.source.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.source.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.source.try_seek(pos)?;
        self.lane = 0;
        self.count = 0;
        Ok(())
    }
}

#[derive(Default)]
pub struct Audio {
    sink: Option<Sink>,
    stream: Option<OutputStream>,
    meter: Arc<Mutex<Samples>>,
    duration: f64,
    offset: f64,
    alternate_decoder: bool,
}

impl Audio {
    pub fn load(
        &mut self,
        path: &Path,
        time: f64,
        volume: f32,
        paused: bool,
    ) -> Result<(), String> {
        self.stop();
        let file = File::open(path).map_err(|error| error.to_string())?;
        let source = Decoder::try_from(file);
        if self.stream.is_none() {
            self.stream = Some(
                OutputStreamBuilder::open_default_stream()
                    .map_err(|error| format!("Устройство вывода звука недоступно. {error}"))?,
            );
        }
        let sink = Sink::connect_new(self.stream.as_ref().unwrap().mixer());
        sink.set_volume(volume / 100.);
        if paused {
            sink.pause();
        }
        self.alternate_decoder = source.is_err()
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("opus"));
        if self.alternate_decoder {
            let duration = probe_duration(path);
            let source = Ffmpeg::open(path, time).map_err(|error| {
                format!(
                    "Формат не удалось открыть. Для дополнительных кодеков нужен FFmpeg. {error}"
                )
            })?;
            self.duration = duration.unwrap_or_default();
            self.offset = time;
            sink.append(Tap::new(source, self.meter.clone()));
        } else {
            let mut source = source.map_err(|error| error.to_string())?;
            self.duration = source
                .total_duration()
                .map(|value| value.as_secs_f64())
                .unwrap_or_default();
            let time = time.min(if self.duration > 0. {
                self.duration
            } else {
                time
            });
            if time > 0. && source.try_seek(Duration::from_secs_f64(time)).is_ok() {
                self.offset = time;
            }
            sink.append(Tap::new(source, self.meter.clone()));
        }
        self.sink = Some(sink);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.meter = Arc::default();
        self.duration = 0.;
        self.offset = 0.;
    }

    pub fn toggle(&self) {
        if let Some(sink) = &self.sink {
            if sink.is_paused() {
                sink.play();
            } else {
                sink.pause();
            }
        }
    }

    pub fn loaded(&self) -> bool {
        self.sink.is_some()
    }
    pub fn active(&self) -> bool {
        self.sink
            .as_ref()
            .is_some_and(|sink| !sink.is_paused() && !sink.empty())
    }
    pub fn ended(&self) -> bool {
        self.sink.as_ref().is_some_and(Sink::empty)
    }
    pub fn position(&self) -> f64 {
        self.sink
            .as_ref()
            .map(|sink| sink.get_pos().as_secs_f64() + self.offset)
            .unwrap_or_default()
    }
    pub fn duration(&self) -> f64 {
        self.duration
    }
    pub fn set_volume(&self, volume: f32) {
        if let Some(sink) = &self.sink {
            sink.set_volume(volume / 100.);
        }
    }

    pub fn seek(&mut self, path: &Path, time: f64, volume: f32) -> Result<(), String> {
        let paused = !self.active();
        // Direct seeking is relative to the original source. After starting at a
        // saved position, rebuild the source to reset rodio's elapsed-time clock.
        if !self.alternate_decoder && self.offset == 0. && !paused {
            if let Some(sink) = &self.sink {
                if sink.try_seek(Duration::from_secs_f64(time)).is_ok() {
                    return Ok(());
                }
            }
        }
        self.load(path, time, volume, paused)?;
        if time > 0. && self.offset == 0. {
            return Err("Для этого файла перемотка недоступна".into());
        }
        Ok(())
    }

    pub fn samples(&self) -> Option<Samples> {
        self.active()
            .then(|| self.meter.try_lock().ok().map(|samples| samples.clone()))
            .flatten()
    }
}

fn command(program: &str) -> std::process::Command {
    let binary = if program == "ffmpeg" {
        std::env::var_os("WAVEN_FFMPEG").unwrap_or_else(|| program.into())
    } else {
        std::env::var_os("WAVEN_FFMPEG")
            .map(|p| {
                Path::new(&p)
                    .with_file_name(if cfg!(windows) {
                        "ffprobe.exe"
                    } else {
                        "ffprobe"
                    })
                    .into_os_string()
            })
            .unwrap_or_else(|| program.into())
    };
    let mut command = std::process::Command::new(binary);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.stdin(std::process::Stdio::null());
    command
}

fn probe_duration(path: &Path) -> Option<f64> {
    let output = command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.)
}

struct Ffmpeg {
    child: std::process::Child,
    reader: BufReader<std::process::ChildStdout>,
}

impl Ffmpeg {
    fn open(path: &Path, position: f64) -> std::io::Result<Self> {
        let mut child = command("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-ss",
                &format!("{position:.3}"),
                "-i",
            ])
            .arg(path)
            .args([
                "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1",
            ])
            .stderr(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let reader = BufReader::with_capacity(65536, child.stdout.take().unwrap());
        Ok(Self { child, reader })
    }
}

impl Drop for Ffmpeg {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Iterator for Ffmpeg {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let mut bytes = [0; 4];
        self.reader.read_exact(&mut bytes).ok()?;
        Some(f32::from_le_bytes(bytes))
    }
}

impl Source for Ffmpeg {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        48000
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[derive(Default)]
pub struct Metadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub specs: String,
    pub cover: Option<egui::ColorImage>,
}

impl Metadata {
    pub fn read(path: &Path, cover: bool) -> Self {
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        let mut metadata = Self {
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            specs: ext,
            ..Self::default()
        };
        if let Ok(tagged) = Probe::open(path).and_then(|probe| probe.read()) {
            let properties = tagged.properties();
            metadata.duration = properties.duration().as_secs_f64();
            let mut specs = vec![metadata.specs.clone()];
            if let Some(rate) = properties.sample_rate() {
                specs.push(format!("{} кГц", rate as f32 / 1000.));
            }
            if let Some(bitrate) = properties.audio_bitrate() {
                specs.push(format!("{bitrate} кбит/с"));
            }
            if let Some(channels) = properties.channels() {
                specs.push(format!("{channels} кан."));
            }
            metadata.specs = specs.join("  ·  ");
            if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
                if let Some(title) = tag.title().filter(|s| !s.trim().is_empty()) {
                    metadata.title = title.into_owned();
                }
                metadata.artist = tag.artist().unwrap_or_default().into_owned();
                metadata.album = tag.album().unwrap_or_default().into_owned();
                if cover {
                    metadata.cover = tag
                        .pictures()
                        .iter()
                        .find_map(|picture| image(picture.data()));
                }
            }
        }
        if cover && metadata.cover.is_none() {
            if let Some(dir) = path.parent() {
                metadata.cover = [
                    "cover.jpg",
                    "cover.png",
                    "folder.jpg",
                    "folder.png",
                    "front.jpg",
                    "front.png",
                ]
                .into_iter()
                .find_map(|filename| {
                    let file = File::open(dir.join(filename)).ok()?;
                    if file.metadata().ok()?.len() > 16 * 1024 * 1024 {
                        return None;
                    }
                    let mut bytes = Vec::new();
                    file.take(16 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
                    image(&bytes)
                });
            }
        }
        metadata
    }
}

fn image(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.len() > 16 * 1024 * 1024 {
        return None;
    }
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    decoder.limits(limits);
    let image = decoder.decode().ok()?.thumbnail(512, 512).into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}
