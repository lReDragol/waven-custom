use std::f32::consts::TAU;
use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use serde::{Deserialize, Serialize};

use crate::audio::Samples;
use crate::theme::{blend, parse_color};

pub const PRESETS: &[(&str, &str, [&str; 3])] = &[
    (
        "aurora",
        "Северное сияние",
        ["#a0edcd", "#99a8ff", "#5975bd"],
    ),
    ("gold", "Золото", ["#ffd889", "#f7a16d", "#d17381"]),
    (
        "green_bars",
        "Зелёный спектр",
        ["#a3edb1", "#59cda3", "#1a8179"],
    ),
    (
        "rainbow_bars",
        "Цветной спектр",
        ["#fcb47f", "#f873cd", "#8c9ffd"],
    ),
    ("petals", "Лепестки", ["#f6a5cb", "#c599fa", "#865ca0"]),
    ("orbit", "Орбита", ["#abf5c5", "#6db3fa", "#a48ff1"]),
    ("stereo_ice", "Стерео", ["#bcfbfb", "#91c5ff", "#9d9df1"]),
    ("cyan", "Осциллограф", ["#8bf7dd", "#70d6f1", "#4b8ac4"]),
    ("tunnel", "Тоннель", ["#d0b1fd", "#a387ff", "#69dece"]),
    (
        "vectorscope",
        "Вектороскоп",
        ["#b2ffbc", "#56c994", "#8fcbfc"],
    ),
    ("off", "Без визуализации", ["#a0edcd", "#99a8ff", "#5975bd"]),
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EffectSettings {
    pub colors: [String; 3],
    pub sensitivity: f32,
    pub speed: f32,
    pub detail: usize,
    #[serde(deserialize_with = "deserialize_glow")]
    pub glow: f32,
    pub color_motion: bool,
}

fn deserialize_glow<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<f32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Glow {
        Enabled(bool),
        Intensity(f32),
    }
    Ok(match Glow::deserialize(decoder)? {
        Glow::Enabled(true) => 0.45,
        Glow::Enabled(false) => 0.,
        Glow::Intensity(value) => value,
    })
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            colors: PRESETS[0].2.map(str::to_owned),
            sensitivity: 1.0,
            speed: 1.0,
            detail: 40,
            glow: 0.45,
            color_motion: true,
        }
    }
}

impl EffectSettings {
    pub fn validate(&mut self) {
        self.sensitivity = self.sensitivity.clamp(0.25, 4.);
        self.speed = self.speed.clamp(0., 3.);
        self.detail = self.detail.clamp(12, 96);
        self.glow = self.glow.clamp(0., 1.);
        for (index, color) in self.colors.iter_mut().enumerate() {
            if parse_color(color).is_none() {
                *color = PRESETS[0].2[index].into();
            }
        }
    }
}

pub fn canonical(key: &str) -> &'static str {
    match key {
        "violet" | "ocean" => "aurora",
        "purple" | "sunset" => "gold",
        "fire_bars" => "green_bars",
        "stereo_sunset" => "stereo_ice",
        _ => PRESETS
            .iter()
            .find(|preset| preset.0 == key)
            .map_or("aurora", |preset| preset.0),
    }
}

pub fn settings(key: &str) -> EffectSettings {
    let palette = PRESETS
        .iter()
        .find(|preset| preset.0 == canonical(key))
        .unwrap()
        .2;
    EffectSettings {
        colors: palette.map(str::to_owned),
        ..EffectSettings::default()
    }
}

pub struct Signal {
    fft: Arc<dyn Fft<f32>>,
    buffer: [Complex32; 1024],
    scratch: Vec<Complex32>,
    stereo: [[f32; 2]; 128],
    bands: [f32; 96],
    pub level: [f32; 2],
}

impl Default for Signal {
    fn default() -> Self {
        let fft = FftPlanner::new().plan_fft_forward(1024);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        Self {
            fft,
            buffer: [Complex32::default(); 1024],
            scratch,
            stereo: [[0.; 2]; 128],
            bands: [0.; 96],
            level: [0.; 2],
        }
    }
}

impl Signal {
    pub fn update(&mut self, samples: Option<Samples>, preview: Option<f32>) {
        if let Some(samples) = samples {
            let mut squares = [0.; 2];
            for (i, [left, right]) in samples.iter().enumerate() {
                if i % 8 == 0 {
                    self.stereo[i / 8] = [left, right];
                }
                squares[0] += left * left;
                squares[1] += right * right;
                let hann = 0.5 - 0.5 * (TAU * i as f32 / 1023.).cos();
                self.buffer[i] = Complex32::new(hann * left, hann * right);
            }
            self.level = squares.map(|square| (square / 1024.).sqrt());
            self.fft
                .process_with_scratch(&mut self.buffer, &mut self.scratch);
            for (i, band) in self.bands.iter_mut().enumerate() {
                let max_bin = (16000. * 1024. / samples.sample_rate.max(1) as f32).clamp(2., 511.);
                let bin = |index| max_bin.powf(index as f32 / 96.) as usize;
                let start = bin(i);
                let end = bin(i + 1).max(start + 1).min(512);
                // A complex FFT encodes both real channel transforms. Include
                // the mirrored bin's energy so out-of-phase channels still draw.
                let peak = (start..end)
                    .map(|k| {
                        ((self.buffer[k].norm_sqr() + self.buffer[1024 - k].norm_sqr()) * 0.5)
                            .sqrt()
                    })
                    .fold(0., f32::max);
                *band = (*band * 0.78).max((peak / 140.).sqrt().min(1.));
            }
        } else if let Some(time) = preview {
            for (i, band) in self.bands.iter_mut().enumerate() {
                let x = i as f32 / 96.;
                *band = (0.32
                    + 0.31 * (x * 19. - time * 2.8).sin()
                    + 0.08 * (x * 42. - time * 4.).cos())
                    * (1. - 0.63 * x);
            }
            for (i, frame) in self.stereo.iter_mut().enumerate() {
                let x = i as f32 / 128.;
                *frame = [
                    0.54 * (x * 19. + time * 3.).sin(),
                    0.42 * (x * 19. + time * 3. + 0.7).sin(),
                ];
            }
            self.level = [0.31 + 0.13 * time.sin(), 0.21 + 0.1 * (time * 1.6).cos()];
        } else {
            for band in &mut self.bands {
                *band *= 0.75;
            }
            for frame in &mut self.stereo {
                *frame = frame.map(|value| value * 0.7);
            }
            self.level = self.level.map(|value| value * 0.75);
        }
    }

    pub fn paint(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        key: &str,
        options: &EffectSettings,
        time: f32,
        idle: bool,
    ) {
        if key == "off" || rect.width() < 5. || rect.height() < 5. {
            return;
        }
        let painter = painter.with_clip_rect(rect);
        let rect = rect.shrink(5.);
        let center = rect.center();
        let phase = time * options.speed;
        let color = options
            .colors
            .each_ref()
            .map(|value| parse_color(value).unwrap_or(Color32::WHITE));
        let pen = |x: f32| {
            let motion = if options.color_motion {
                0.15 * (phase + x * 5.).sin()
            } else {
                0.
            };
            if x < 0.6 {
                blend(color[0], color[1], (x / 0.6 + motion).clamp(0., 1.))
            } else {
                blend(color[1], color[2], ((x - 0.6) / 0.4 + motion).clamp(0., 1.))
            }
        };
        let draw = |points: Vec<Pos2>, color: Color32| {
            if options.glow > 0. {
                painter.add(egui::Shape::line(
                    points.clone(),
                    Stroke::new(
                        1.5 + options.glow * 5.,
                        color.gamma_multiply(options.glow * 0.23),
                    ),
                ));
            }
            painter.add(egui::Shape::line(points, Stroke::new(1.4_f32, color)));
        };
        let count = options.detail;
        let strength = options.sensitivity;
        let level = |index: usize| (self.bands[index * 96 / count] * strength).clamp(0., 1.);
        let ratio = |index: usize| index as f32 / (count - 1) as f32;
        match key {
            "green_bars" | "rainbow_bars" => {
                let width = rect.width() / count as f32;
                for i in 0..count {
                    let x = rect.left() + width * i as f32;
                    let height = 2. + level(i) * (rect.height() - 3.);
                    let c = pen(ratio(i));
                    let bar = Rect::from_min_size(
                        Pos2::new(x, rect.bottom() - height),
                        Vec2::new((width - 1.4).max(0.8), height),
                    );
                    if options.glow > 0. {
                        painter.rect_filled(
                            bar.expand(1.5),
                            2.,
                            c.gamma_multiply(options.glow * 0.18),
                        );
                    }
                    painter.rect_filled(bar, 2., c);
                }
            }
            "orbit" | "petals" | "tunnel" => {
                let radius = rect.height().min(rect.width()) * 0.48;
                let rings = if key == "tunnel" {
                    6
                } else if key == "orbit" {
                    3
                } else {
                    2
                };
                for ring in 0..rings {
                    let fraction = (ring + 1) as f32 / rings as f32;
                    let points = (0..=count)
                        .map(|i| {
                            let j = i % count;
                            let angle = TAU * j as f32 / count as f32 + phase * (fraction - 0.3);
                            let petal = if key == "petals" {
                                (angle * 5.).cos() * (0.07 + level(j) * 0.18)
                            } else {
                                0.
                            };
                            let distance = radius * fraction * (0.58 + 0.25 * level(j) + petal);
                            center + Vec2::angled(angle) * distance
                        })
                        .collect();
                    draw(points, pen(fraction * 0.8));
                }
            }
            "vectorscope" => {
                painter.line_segment(
                    [
                        center - Vec2::new(0., rect.height() / 2.),
                        center + Vec2::new(0., rect.height() / 2.),
                    ],
                    Stroke::new(1.0_f32, color[2].gamma_multiply(0.38)),
                );
                painter.hline(
                    rect.x_range(),
                    center.y,
                    Stroke::new(1.0_f32, color[2].gamma_multiply(0.38)),
                );
                let radius = rect.height().min(rect.width()) * 0.34;
                draw(
                    self.stereo
                        .iter()
                        .map(|[left, right]| {
                            center
                                + Vec2::new(
                                    ((right - left) * strength).clamp(-1.3, 1.3),
                                    ((left + right) * strength).clamp(-1.3, 1.3),
                                ) * radius
                        })
                        .collect(),
                    color[0],
                );
            }
            _ => {
                let waves = match key {
                    "cyan" => 1,
                    "stereo_ice" => 2,
                    _ => 3,
                };
                for lane in (0..waves).rev() {
                    let offset = if key == "stereo_ice" {
                        (lane as f32 - 0.5) * rect.height() * 0.38
                    } else {
                        0.
                    };
                    let wave = (0..count)
                        .map(|i| {
                            let x = ratio(i);
                            let sample =
                                self.stereo[(i * 127 / (count - 1) + lane * 3).min(127)][lane % 2];
                            let envelope = (x * std::f32::consts::PI).sin();
                            let normalized = if key == "cyan" || key == "stereo_ice" {
                                sample * strength
                            } else {
                                let baseline = if idle { 0.13 } else { 0.06 };
                                (baseline + 0.75 * level(i))
                                    * (x * (9. + lane as f32 * 2.4) + phase + lane as f32 * 0.8)
                                        .sin()
                                    * envelope
                            };
                            let amplitude = if key == "stereo_ice" { 0.24 } else { 0.44 };
                            Pos2::new(
                                rect.left() + rect.width() * x,
                                center.y
                                    + offset
                                    + normalized.clamp(-1., 1.) * rect.height() * amplitude,
                            )
                        })
                        .collect();
                    draw(wave, pen(lane as f32 * 0.38));
                }
            }
        }
    }
}
