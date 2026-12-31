mod library_ui;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Pos2, Rect, Response, Sense, Stroke, TextureHandle, Vec2,
    ViewportCommand,
};

use crate::audio::{Audio, Metadata};
use crate::library::{self, Navigation, Repeat, State};
use crate::theme;
use crate::visual::{self, Signal};

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Library,
    Effects,
    Theme,
    Options,
    Info,
}

enum PlaylistEdit {
    New,
    SaveQueue,
    Rename(String),
}

pub struct Player {
    state: State,
    profile: PathBuf,
    receiver: Receiver<Vec<PathBuf>>,
    audio: Audio,
    nav: Navigation,
    signal: Signal,
    panel: Option<Panel>,
    editor: theme::Editor,
    metadata: Metadata,
    texture: Option<TextureHandle>,
    metadata_out: Sender<(PathBuf, Metadata)>,
    metadata_in: Receiver<(PathBuf, Metadata)>,
    filter_out: Sender<Vec<(PathBuf, String)>>,
    filter_in: Receiver<Vec<(PathBuf, String)>>,
    filter_pending: bool,
    searchable: HashMap<PathBuf, String>,
    selected_list: Option<String>,
    selected_rows: HashSet<usize>,
    query: String,
    edit_name: Option<(PlaylistEdit, String)>,
    warning: Option<String>,
    saving_enabled: bool,
    dirty: bool,
    last_save: Instant,
    last_update: Instant,
    saved_at: f64,
    seek_preview: Option<f64>,
}

impl Player {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: State,
        profile: PathBuf,
        warning: Option<String>,
        initial: Vec<PathBuf>,
        receiver: Receiver<Vec<PathBuf>>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        configure(ctx);
        let editor = theme::Editor::new(&state.theme);
        let saving_enabled = !warning
            .as_ref()
            .is_some_and(|warning| warning.contains("Сохранение отключено"));
        let (metadata_out, metadata_in) = mpsc::channel();
        let (filter_out, filter_in) = mpsc::channel();
        let mut player = Self {
            state,
            profile,
            receiver,
            panel: None,
            editor,
            metadata: Metadata::default(),
            texture: None,
            metadata_out,
            metadata_in,
            filter_out,
            filter_in,
            filter_pending: false,
            searchable: HashMap::new(),
            selected_list: None,
            selected_rows: HashSet::new(),
            query: String::new(),
            edit_name: None,
            warning,
            saving_enabled,
            dirty: false,
            last_save: Instant::now(),
            last_update: Instant::now(),
            saved_at: 0.,
            seek_preview: None,
            audio: Audio::default(),
            nav: Navigation::default(),
            signal: Signal::default(),
        };
        player.saved_at = player.state.position;
        if initial.is_empty() {
            player.load_metadata(ctx);
        } else {
            player.open(ctx, &initial, true);
        }
        player
    }

    fn load_metadata(&mut self, ctx: &egui::Context) {
        self.texture = None;
        self.metadata = Metadata::default();
        if let Some(path) = self.state.current().map(Path::to_owned) {
            self.metadata.title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let sender = self.metadata_out.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let info = Metadata::read(&path, true);
                let _ = sender.send((path, info));
                ctx.request_repaint();
            });
        }
    }

    fn select(&mut self, ctx: &egui::Context, index: usize, play: bool) {
        self.state.index = index as i64;
        self.state.position = 0.;
        self.seek_preview = None;
        self.audio.stop();
        self.load_metadata(ctx);
        if play {
            self.play_audio(0.);
        }
        self.dirty = true;
    }

    fn play_audio(&mut self, time: f64) {
        if let Some(path) = self.state.current() {
            if let Err(error) = self.audio.load(path, time, self.state.volume, false) {
                self.warning = Some(format!(
                    "{} · {error}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
        self.dirty = true;
    }

    fn toggle(&mut self, ctx: &egui::Context) {
        if self.audio.loaded() && !self.audio.ended() {
            self.audio.toggle();
        } else if self.state.current().is_some() {
            self.play_audio(self.state.position / 1000.);
        } else {
            self.pick(ctx, false);
        }
        self.dirty = true;
    }

    fn navigate(&mut self, ctx: &egui::Context, next: bool, automatic: bool) {
        if let Some(index) = self.nav.advance(&self.state, next, automatic) {
            self.select(ctx, index, true);
        } else if automatic {
            self.audio.stop();
            self.state.position = 0.;
            self.dirty = true;
        }
    }

    fn pick(&mut self, ctx: &egui::Context, folder: bool) {
        let dialog = rfd::FileDialog::new().set_title(if folder {
            "Открыть папку"
        } else {
            "Открыть музыку или плейлист"
        });
        let result = if folder {
            dialog.pick_folder().map(|path| vec![path])
        } else {
            let extensions = [library::AUDIO, library::PLAYLISTS].concat();
            dialog
                .add_filter("Аудиофайлы и плейлисты", &extensions)
                .pick_files()
        };
        if let Some(paths) = result {
            self.open(ctx, &paths, true);
        }
    }

    fn open(&mut self, ctx: &egui::Context, paths: &[PathBuf], include_neighbors: bool) {
        match library::open_selection(paths, include_neighbors) {
            Ok((tracks, index)) if !tracks.is_empty() => {
                self.state.source.clear();
                self.state.queue = tracks;
                self.selected_list = None;
                self.selected_rows.clear();
                self.nav = Navigation::default();
                self.select(ctx, index, true);
            }
            Ok(_) => self.warning = Some("В выбранных файлах и папках нет музыки".into()),
            Err(error) => self.warning = Some(format!("Не удалось открыть список. {error}")),
        }
    }

    fn append(&mut self, ctx: &egui::Context, paths: &[PathBuf]) {
        match library::open_selection(paths, false) {
            Ok((tracks, _)) if !tracks.is_empty() => {
                if let Some(id) = &self.selected_list {
                    if let Some(list) = self.state.playlists.iter_mut().find(|list| &list.id == id)
                    {
                        list.tracks.extend(tracks);
                        list.tracks = library::unique(std::mem::take(&mut list.tracks));
                    }
                } else {
                    let was_empty = self.state.queue.is_empty();
                    self.state.queue.extend(tracks);
                    self.state.queue = library::unique(std::mem::take(&mut self.state.queue));
                    self.nav = Navigation::default();
                    if was_empty {
                        self.select(ctx, 0, false);
                    }
                }
                self.dirty = true;
            }
            Ok(_) => self.warning = Some("В выбранных файлах и папках нет музыки".into()),
            Err(error) => self.warning = Some(format!("Не удалось добавить файлы. {error}")),
        }
    }

    fn seek(&mut self, seconds: f64) {
        if let Some(path) = self.state.current() {
            if self.audio.loaded() {
                if let Err(error) = self.audio.seek(path, seconds, self.state.volume) {
                    self.warning = Some(error);
                    return;
                }
            }
            self.state.position = seconds * 1000.;
            self.dirty = true;
        }
    }

    fn duration(&self) -> f64 {
        let current = self.audio.duration();
        if current > 0. {
            current
        } else {
            self.metadata.duration
        }
    }

    fn swap_panel(&mut self, ctx: &egui::Context, panel: Panel) {
        self.panel = (self.panel != Some(panel)).then_some(panel);
        self.resize(ctx);
    }

    fn resize(&self, ctx: &egui::Context) {
        let [w, h] = self.state.theme.window_size();
        let extra = match self.panel {
            Some(Panel::Theme) => 520.,
            Some(Panel::Library | Panel::Effects) => 336.,
            Some(Panel::Options | Panel::Info) => 232.,
            None => 0.,
        };
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
            w * self.state.window_scale,
            h * self.state.window_scale + extra,
        )));
    }

    fn save_profile(&mut self) {
        self.last_save = Instant::now();
        if self.saving_enabled {
            if let Err(error) = self.state.save(&self.profile) {
                self.warning = Some(format!("Не удалось сохранить библиотеку. {error}"));
                return;
            }
        }
        self.saved_at = self.state.position;
        self.dirty = false;
    }

    fn collect(&mut self, ctx: &egui::Context) {
        for paths in self.receiver.try_iter().collect::<Vec<_>>() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            if !paths.is_empty() {
                self.open(ctx, &paths, true);
            }
        }
        for (path, mut metadata) in self.metadata_in.try_iter() {
            self.searchable
                .insert(path.clone(), search_text(&path, &metadata));
            if self.state.current() == Some(path.as_path()) {
                self.texture = metadata
                    .cover
                    .take()
                    .map(|image| ctx.load_texture("album", image, egui::TextureOptions::LINEAR));
                self.metadata = metadata;
            }
        }
        for entries in self.filter_in.try_iter() {
            self.searchable.extend(entries);
            self.filter_pending = false;
        }
        if self.audio.ended() {
            self.navigate(ctx, true, true);
        }
        if self.audio.loaded() {
            let time = self.audio.position();
            let duration = self.duration();
            self.state.position = if duration > 0. {
                time.min(duration)
            } else {
                time
            } * 1000.;
        }
        let position = ctx.input(|i| i.viewport().outer_rect.map(|r| [r.min.x, r.min.y]));
        if position.is_some() && self.state.window_position != position {
            self.state.window_position = position;
            self.dirty = true;
        }
        let elapsed = self.last_save.elapsed().as_secs_f32();
        if (self.dirty && elapsed > 0.9)
            || ((self.state.position - self.saved_at).abs() >= 500. && elapsed > 5.)
        {
            self.save_profile();
        }
    }

    fn deck(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let theme = self.state.theme.clone();
        let painter = ui.painter_at(rect);
        let ctx = ui.ctx().clone();
        let area = |key| theme.area(key, rect);
        let text = theme.color("text");
        let accent = theme.color("accent");
        let muted = theme.color("album");
        let panel = theme.color("small_button");
        gradient(
            &painter,
            rect,
            theme.color("background_top"),
            theme.color("background_bottom"),
        );

        let cover = area("cover");
        painter.rect_filled(cover, 12., panel);
        if let Some(texture) = &self.texture {
            let [w, h] = texture.size();
            let aspect = cover.width() / cover.height().max(1.);
            let source = w as f32 / h.max(1) as f32;
            let (x, y) = if source > aspect {
                (aspect / source, 1.)
            } else {
                (1., source / aspect)
            };
            let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), Vec2::new(x, y));
            painter.image(texture.id(), cover, uv, Color32::WHITE);
        } else {
            artwork(&painter, cover, accent, panel);
        }
        if ui
            .interact(cover, ui.id().with("cover"), Sense::click())
            .on_hover_text("Открыть файл · Ctrl+O")
            .clicked()
        {
            self.pick(&ctx, false);
        }

        let scale = (rect.height() / theme.height).clamp(0.7, 1.65);
        label(
            &painter,
            area("logo"),
            "WAVEN CUSTOM",
            accent,
            (theme.font_size + 1.) * scale,
            true,
        );
        let title = if self.metadata.title.is_empty() {
            "Выбрать музыку"
        } else {
            self.metadata.title.as_str()
        };
        label(
            &painter,
            area("title"),
            title,
            text,
            (theme.font_size + 16.) * scale,
            false,
        );
        let artist = if self.state.queue.is_empty() {
            "Откройте файл или перетащите папку"
        } else if self.metadata.artist.is_empty() {
            "Исполнитель неизвестен"
        } else {
            &self.metadata.artist
        };
        label(
            &painter,
            area("artist"),
            artist,
            theme.color("artist"),
            (theme.font_size + 4.) * scale,
            false,
        );
        if !self.metadata.album.is_empty() {
            label(
                &painter,
                area("album"),
                &self.metadata.album,
                muted,
                (theme.font_size + 2.) * scale,
                false,
            );
        }
        label(
            &painter,
            area("format"),
            &self.metadata.specs,
            muted,
            (theme.font_size + 1.) * scale,
            true,
        );

        let now = ui.input(|input| input.time) as f32;
        let key = self.state.visual_preset.as_str();
        let effect = self
            .state
            .visual_settings
            .get(key)
            .cloned()
            .unwrap_or_else(|| visual::settings(key));
        let visualizer = area("visualizer");
        if key != "off" {
            painter.rect_filled(
                visualizer,
                10.,
                theme::blend(theme.color("background_bottom"), Color32::BLACK, 0.24),
            );
            for i in 1..4 {
                let y = visualizer.top() + i as f32 * visualizer.height() / 4.;
                painter.hline(
                    visualizer.x_range().shrink(7.),
                    y,
                    Stroke::new(1.0_f32, theme.color("border").gamma_multiply(0.35)),
                );
            }
            self.signal.paint(
                &painter,
                visualizer,
                key,
                &effect,
                now,
                !self.audio.active(),
            );
            painter.rect_stroke(
                visualizer,
                10.,
                Stroke::new(1.0_f32, theme.color("border")),
                egui::StrokeKind::Inside,
            );
            for (lane, key) in ["meter_left", "meter_right"].into_iter().enumerate() {
                let meter = area(key);
                painter.rect_filled(meter, 2., theme.color("track"));
                let filled = meter.with_max_x(
                    meter.left() + meter.width() * (self.signal.level[lane] * 1.95).clamp(0., 1.),
                );
                painter.rect_filled(filled, 2., theme.color("meter"));
            }
        }

        let duration = self.duration();
        let progress = area("progress");
        let progress_color = theme.color("track");
        if duration > 0. {
            let response = ui
                .interact(progress, ui.id().with("progress"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if (response.dragged() || response.clicked())
                && response.interact_pointer_pos().is_some()
            {
                let x = response.interact_pointer_pos().unwrap().x;
                self.seek_preview = Some(
                    ((x - progress.left()) / progress.width()).clamp(0., 1.) as f64 * duration,
                );
            }
            if response.clicked() || response.drag_stopped() {
                if let Some(time) = self.seek_preview.take() {
                    self.seek(time);
                }
            }
            if let Some(pointer) = response.hover_pos() {
                response.on_hover_text(clock(
                    ((pointer.x - progress.left()) / progress.width()).clamp(0., 1.) as f64
                        * duration,
                ));
            }
        }
        let time = self.seek_preview.unwrap_or(self.state.position / 1000.);
        let position = if duration > 0. {
            (time / duration).clamp(0., 1.) as f32
        } else {
            0.
        };
        slider(
            &painter,
            progress,
            position,
            progress_color,
            accent,
            duration > 0.,
        );
        label(
            &painter,
            area("time"),
            &format!("{}  /  {}", clock(time), clock(duration)),
            muted,
            11. * scale,
            true,
        );

        let play_symbol = if self.audio.active() { "pause" } else { "play" };
        if button(
            ui,
            area("play"),
            "play",
            play_symbol,
            if self.audio.active() {
                "Пауза · Пробел"
            } else {
                "Воспроизвести · Пробел"
            },
            theme.color("play_background"),
            theme::legible(theme.color("play_background"), theme.color("play_text")),
            false,
        )
        .clicked()
        {
            self.toggle(&ctx);
        }
        for (id, description) in [
            ("previous", "Предыдущий трек"),
            ("next", "Следующий трек"),
            ("stop", "Остановить"),
        ] {
            let background = if id == "stop" {
                theme.color("stop")
            } else {
                theme.color("button")
            };
            if button(ui, area(id), id, id, description, background, text, false).clicked() {
                if id == "stop" {
                    self.audio.stop();
                    self.state.position = 0.;
                    self.dirty = true;
                } else {
                    self.navigate(&ctx, id == "next", false);
                }
            }
        }
        let modes = area("mode");
        let split = modes.center().x;
        let shuffle = modes.with_max_x(split - 2.);
        let repeat = modes.with_min_x(split + 2.);
        if button(
            ui,
            shuffle,
            "shuffle",
            "shuffle",
            "Перемешать",
            panel,
            if self.state.shuffle { accent } else { muted },
            false,
        )
        .clicked()
        {
            self.state.shuffle = !self.state.shuffle;
            self.nav = Navigation::default();
            self.dirty = true;
        }
        let repeat_label = match self.state.repeat {
            Repeat::Off => "Повтор выключен",
            Repeat::All => "Повтор очереди",
            Repeat::One => "Повтор трека",
        };
        if button(
            ui,
            repeat,
            "repeat",
            if self.state.repeat == Repeat::One {
                "repeat_one"
            } else {
                "repeat"
            },
            repeat_label,
            panel,
            if self.state.repeat == Repeat::Off {
                muted
            } else {
                accent
            },
            false,
        )
        .clicked()
        {
            self.state.repeat = match self.state.repeat {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            };
            self.dirty = true;
        }
        for (id, symbol, hint, panel_view) in [
            ("playlist", "library", "Плейлисты и очередь", Panel::Library),
            ("info", "info", "О треке", Panel::Info),
            ("visual", "wave", "Визуализатор", Panel::Effects),
            ("skin", "skin", "Темы", Panel::Theme),
            ("options", "settings", "Настройки", Panel::Options),
        ] {
            let selected = self.panel == Some(panel_view);
            let ink = if selected {
                accent
            } else {
                theme.color("artist")
            };
            if button(ui, area(id), id, symbol, hint, panel, ink, selected).clicked() {
                self.swap_panel(&ctx, panel_view);
            }
        }
        let volume_area = area("volume");
        let icon_area = volume_area.with_max_x(volume_area.left() + volume_area.width().min(28.));
        if button(
            ui,
            icon_area,
            "mute",
            if self.state.volume == 0. {
                "muted"
            } else {
                "volume"
            },
            "Приглушить / вернуть громкость",
            panel,
            muted,
            false,
        )
        .clicked()
        {
            self.state.volume = if self.state.volume == 0. { 50. } else { 0. };
            self.audio.set_volume(self.state.volume);
            self.dirty = true;
        }
        let bar = volume_area.with_min_x((icon_area.right() + 6.).min(volume_area.right() - 1.));
        let response = ui.interact(bar, ui.id().with("volume"), Sense::click_and_drag());
        if (response.clicked() || response.dragged()) && response.interact_pointer_pos().is_some() {
            self.state.volume =
                ((response.interact_pointer_pos().unwrap().x - bar.left()) / bar.width() * 100.)
                    .clamp(0., 100.);
            self.audio.set_volume(self.state.volume);
            self.dirty = true;
        }
        slider(
            &painter,
            bar,
            self.state.volume / 100.,
            progress_color,
            accent,
            true,
        );
        response.on_hover_text(format!("Громкость · {:.0}%", self.state.volume));

        if button(
            ui,
            area("exit"),
            "exit",
            "close",
            "Закрыть плеер",
            Color32::TRANSPARENT,
            muted,
            false,
        )
        .clicked()
        {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn effects(&mut self, ui: &mut egui::Ui) {
        ui.heading("Визуализатор");
        ui.add_space(7.);
        ui.horizontal_wrapped(|ui| {
            for &(id, title, _) in visual::PRESETS {
                if ui
                    .selectable_label(self.state.visual_preset == id, title)
                    .clicked()
                {
                    self.state.visual_preset = id.into();
                    self.dirty = true;
                }
            }
        });
        let key = self.state.visual_preset.clone();
        if key == "off" {
            return;
        }
        ui.add_space(14.);
        let settings = self
            .state
            .visual_settings
            .entry(key.clone())
            .or_insert_with(|| visual::settings(&key));
        let mut changed = false;
        egui::Grid::new("effects")
            .num_columns(2)
            .spacing([12., 9.])
            .show(ui, |ui| {
                ui.label("Чувствительность");
                changed |= ui
                    .add(egui::Slider::new(&mut settings.sensitivity, 0.25..=4.))
                    .changed();
                ui.end_row();
                ui.label("Скорость");
                changed |= ui
                    .add(egui::Slider::new(&mut settings.speed, 0.0..=3.0))
                    .changed();
                ui.end_row();
                ui.label("Детализация");
                changed |= ui
                    .add(egui::Slider::new(&mut settings.detail, 12..=96))
                    .changed();
                ui.end_row();
                ui.label("Свечение");
                changed |= ui
                    .add(egui::Slider::new(&mut settings.glow, 0.0..=1.0))
                    .changed();
                ui.end_row();
                ui.label("Палитра");
                ui.horizontal(|ui| {
                    for value in &mut settings.colors {
                        let mut color = theme::parse_color(value).unwrap_or(Color32::WHITE);
                        if ui.color_edit_button_srgba(&mut color).changed() {
                            *value = theme::hex(color);
                            changed = true;
                        }
                    }
                    changed |= ui
                        .checkbox(&mut settings.color_motion, "Перелив цвета")
                        .changed();
                });
                ui.end_row();
            });
        ui.add_space(8.);
        if ui.button("Сбросить параметры эффекта").clicked() {
            *settings = visual::settings(&key);
            changed = true;
        }
        self.dirty |= changed;
    }

    fn options(&mut self, ui: &mut egui::Ui) {
        ui.heading("Настройки");
        ui.add_space(8.);
        if ui
            .checkbox(&mut self.state.always_on_top, "Поверх других окон")
            .changed()
        {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::WindowLevel(if self.state.always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                }));
            self.dirty = true;
        }
        if ui
            .add(egui::Slider::new(&mut self.state.window_scale, 0.7..=1.6).text("Масштаб плеера"))
            .changed()
        {
            self.resize(ui.ctx());
            self.dirty = true;
        }
        if ui.button("Приложения по умолчанию в Windows").clicked() {
            if let Err(error) = crate::register_windows() {
                self.warning = Some(error);
            }
        }
        ui.label("Ctrl+O — открыть файл. Ctrl+Shift+O — открыть папку.");
        ui.label("Пробел — пуск или пауза. ← / → — перемотка на 5 секунд.");
    }

    fn info(&self, ui: &mut egui::Ui) {
        ui.heading("О треке");
        ui.add_space(8.);
        if let Some(path) = self.state.current() {
            ui.strong(&self.metadata.title);
            if !self.metadata.artist.is_empty() {
                ui.label(&self.metadata.artist);
            }
            if !self.metadata.album.is_empty() {
                ui.label(&self.metadata.album);
            }
            ui.label(format!(
                "{}  ·  {}",
                self.metadata.specs,
                clock(self.duration())
            ));
            ui.add_space(8.);
            ui.label(path.display().to_string());
            if ui.button("Скопировать путь").clicked() {
                ui.ctx().copy_text(path.display().to_string());
            }
        } else {
            ui.label("Выберите аудиофайл");
        }
    }
}

impl eframe::App for Player {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.collect(ctx);
        let paths = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        if !paths.is_empty() {
            if self.panel == Some(Panel::Library) {
                self.append(ctx, &paths);
            } else {
                self.open(ctx, &paths, true);
            }
        }
        if !ctx.wants_keyboard_input() {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::O)) {
                self.pick(ctx, ctx.input(|i| i.modifiers.shift));
            }
            if ctx.input(|i| i.key_pressed(Key::Space)) {
                self.toggle(ctx);
            }
            let left = ctx.input(|i| i.key_pressed(Key::ArrowLeft));
            let right = ctx.input(|i| i.key_pressed(Key::ArrowRight));
            let duration = self.duration();
            if (left || right) && duration > 0. {
                let change = if left { -5. } else { 5. };
                self.seek((self.state.position / 1000. + change).clamp(0., duration));
            }
            if self.panel.is_some() && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.panel = None;
                self.resize(ctx);
            }
        }

        let preview = self.panel == Some(Panel::Effects) && !self.audio.active();
        if self.last_update.elapsed() >= Duration::from_millis(25) {
            let time = ctx.input(|input| input.time) as f32;
            self.signal
                .update(self.audio.samples(), preview.then_some(time));
            self.last_update = Instant::now();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(16, 20, 30)))
            .show(ctx, |ui| {
                let mut height = ui.available_height();
                if self.panel.is_some() {
                    height = height.min(self.state.theme.window_height * self.state.window_scale);
                }
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), height.max(0.)),
                    Sense::hover(),
                );
                self.deck(ui, rect);
                if let Some(panel) = self.panel {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(16, 20, 30))
                        .inner_margin(15)
                        .show(ui, |ui| match panel {
                            Panel::Library => self.library(ui),
                            _ => {
                                egui::ScrollArea::vertical().id_salt("detail_panel").show(
                                    ui,
                                    |ui| match panel {
                                        Panel::Effects => self.effects(ui),
                                        Panel::Theme => {
                                            if let Some(theme) = self.editor.ui(ui) {
                                                self.state.theme = theme;
                                                self.dirty = true;
                                                self.resize(ui.ctx());
                                            }
                                        }
                                        Panel::Options => self.options(ui),
                                        Panel::Info => self.info(ui),
                                        Panel::Library => unreachable!(),
                                    },
                                );
                            }
                        });
                }
            });
        if let Some(message) = self.warning.clone() {
            egui::Window::new("Waven Custom")
                .id(egui::Id::new("notice"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(345.)
                .show(ctx, |ui| {
                    ui.label(message);
                    if ui.button("Закрыть").clicked() {
                        self.warning = None;
                    }
                });
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_profile();
        }
        ctx.request_repaint_after(Duration::from_millis(
            if self.audio.active() || preview || self.signal.level[0] > 0.004 {
                30
            } else {
                160
            },
        ));
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if self.dirty || (self.saved_at - self.state.position).abs() >= 50. {
            self.save_profile();
        }
    }
}

fn configure(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(16, 20, 30);
    visuals.window_fill = Color32::from_rgb(26, 33, 48);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(33, 43, 62);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(47, 62, 82);
    visuals.widgets.active.bg_fill = Color32::from_rgb(56, 79, 93);
    visuals.selection.bg_fill = Color32::from_rgb(38, 72, 69);
    visuals.selection.stroke.color = Color32::from_rgb(207, 255, 234);
    ctx.set_visuals(visuals);
    #[cfg(windows)]
    if let Some(windows) = std::env::var_os("WINDIR") {
        if let Ok(bytes) = std::fs::read(PathBuf::from(windows).join("Fonts").join("segoeui.ttf")) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("segoe".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe".into());
            ctx.set_fonts(fonts);
        }
    }
    ctx.style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(7., 6.);
        style.spacing.button_padding = Vec2::new(8., 4.);
    });
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    let hours = seconds / 3600;
    let minutes = (seconds / 60) % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{:02}", seconds % 60)
    } else {
        format!("{minutes:02}:{:02}", seconds % 60)
    }
}

fn search_text(path: &Path, metadata: &Metadata) -> String {
    format!(
        "{} {} {} {}",
        path.display(),
        metadata.title,
        metadata.artist,
        metadata.album
    )
    .to_lowercase()
}

fn label(painter: &egui::Painter, rect: Rect, value: &str, color: Color32, size: f32, mono: bool) {
    let size = size.min(rect.height() * 0.88).max(4.);
    painter.with_clip_rect(rect).text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        value,
        if mono {
            FontId::monospace(size)
        } else {
            FontId::proportional(size)
        },
        color,
    );
}

fn gradient(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    for (point, color) in [
        (rect.left_top(), top),
        (rect.right_top(), top),
        (rect.right_bottom(), bottom),
        (rect.left_bottom(), bottom),
    ] {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn artwork(painter: &egui::Painter, rect: Rect, color: Color32, base: Color32) {
    let p = painter.with_clip_rect(rect.shrink(2.));
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.39;
    for index in 0..8 {
        let fraction = 1. - index as f32 / 10.;
        p.circle_stroke(
            center,
            radius * fraction,
            Stroke::new(1.0_f32, color.gamma_multiply(0.16 + 0.021 * index as f32)),
        );
    }
    p.circle_filled(center, radius * 0.31, theme::blend(base, color, 0.34));
    p.circle_stroke(
        center,
        radius * 0.31,
        Stroke::new(1.2_f32, color.gamma_multiply(0.65)),
    );
    p.circle_filled(center, radius * 0.058, color);
    let wave = (0..=48)
        .map(|i| {
            let x = i as f32 / 48.;
            let y = (x * std::f32::consts::TAU * 2.).sin() * (x * std::f32::consts::PI).sin();
            center + Vec2::new((x - 0.5) * 2. * radius, -0.51 * radius * y)
        })
        .collect();
    p.add(egui::Shape::line(
        wave,
        Stroke::new(1.7_f32, color.gamma_multiply(0.85)),
    ));
}

fn slider(
    painter: &egui::Painter,
    rect: Rect,
    value: f32,
    base: Color32,
    fill: Color32,
    thumb: bool,
) {
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 4.));
    painter.rect_filled(track, 2., base);
    let x = track.left() + track.width() * value;
    if value > 0. {
        painter.rect_filled(track.with_max_x(x), 2., fill);
    }
    if thumb {
        painter.circle_filled(Pos2::new(x, track.center().y), 4.1, fill);
    }
}

#[allow(clippy::too_many_arguments)]
fn button(
    ui: &egui::Ui,
    rect: Rect,
    id: &str,
    symbol: &str,
    tooltip: &str,
    background: Color32,
    color: Color32,
    selected: bool,
) -> Response {
    let response = ui
        .interact(rect, ui.id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if response.is_pointer_button_down_on() {
        background.gamma_multiply(0.75)
    } else if response.hovered() || selected {
        theme::blend(background, color, 0.16)
    } else {
        background
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 7., fill);
    let scale = (rect.width().min(rect.height()) / 23.).clamp(0.4, 1.2);
    icon(painter, rect.center(), scale, color, symbol);
    response.on_hover_text(tooltip)
}

fn icon(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32, kind: &str) {
    let p = |x, y| center + Vec2::new(x * scale, y * scale);
    let stroke = Stroke::new(1.5 * scale, color);
    let line = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    let triangle = |flip: f32, offset: f32| {
        painter.add(egui::Shape::convex_polygon(
            vec![
                p(offset - 4. * flip, -6.),
                p(offset + 6. * flip, 0.),
                p(offset - 4. * flip, 6.),
            ],
            color,
            Stroke::NONE,
        ));
    };
    match kind {
        "play" => triangle(1., 0.),
        "previous" => {
            triangle(-1., 2.);
            line(&[(-6., -6.), (-6., 6.)]);
        }
        "next" => {
            triangle(1., -2.);
            line(&[(6., -6.), (6., 6.)]);
        }
        "pause" => {
            painter.rect_filled(Rect::from_min_max(p(-5., -6.), p(-1., 6.)), 1., color);
            painter.rect_filled(Rect::from_min_max(p(1., -6.), p(5., 6.)), 1., color);
        }
        "stop" => {
            painter.rect_filled(Rect::from_min_max(p(-5., -5.), p(5., 5.)), 1., color);
        }
        "library" => {
            for y in [-5., 0., 5.] {
                line(&[(-7., y), (-6., y)]);
                line(&[(-3., y), (7., y)]);
            }
        }
        "info" => {
            painter.circle_stroke(center, 7. * scale, stroke);
            line(&[(0., -1.), (0., 4.)]);
            painter.circle_filled(p(0., -4.), scale, color);
        }
        "wave" => line(&[
            (-8., 1.),
            (-5., 1.),
            (-2., -6.),
            (1., 6.),
            (4., -3.),
            (6., 1.),
            (8., 1.),
        ]),
        "skin" => {
            line(&[(-7., 4.), (-7., -4.), (7., -4.), (7., 4.), (-7., 4.)]);
            line(&[(-3., -4.), (-3., 4.)]);
        }
        "settings" => {
            for i in 0..8 {
                let direction = Vec2::angled(i as f32 * std::f32::consts::TAU / 8.);
                painter.line_segment(
                    [
                        center + direction * 5. * scale,
                        center + direction * 7. * scale,
                    ],
                    stroke,
                );
            }
            painter.circle_stroke(center, 4.8 * scale, stroke);
            painter.circle_filled(center, 1.2 * scale, color);
        }
        "repeat" | "repeat_one" => {
            line(&[(-7., -1.), (-7., -5.), (6., -5.), (3., -8.)]);
            line(&[(6., -5.), (3., -2.)]);
            line(&[(7., 1.), (7., 5.), (-6., 5.), (-3., 8.)]);
            line(&[(-6., 5.), (-3., 2.)]);
            if kind == "repeat_one" {
                line(&[(-1., -1.), (1., -2.), (1., 2.)]);
            }
        }
        "shuffle" => {
            line(&[(-7., -5.), (-4., -5.), (2., 5.), (7., 5.), (4., 2.)]);
            line(&[(7., 5.), (4., 8.)]);
            line(&[(-7., 5.), (-4., 5.), (2., -5.), (7., -5.), (4., -8.)]);
            line(&[(7., -5.), (4., -2.)]);
        }
        "volume" | "muted" => {
            line(&[
                (-8., -2.),
                (-5., -2.),
                (-1., -6.),
                (-1., 6.),
                (-5., 2.),
                (-8., 2.),
                (-8., -2.),
            ]);
            if kind == "volume" {
                line(&[(2., -3.), (4., 0.), (2., 3.)]);
                line(&[(5., -5.), (8., 0.), (5., 5.)]);
            } else {
                line(&[(2., -2.), (7., 2.)]);
                line(&[(7., -2.), (2., 2.)]);
            }
        }
        "close" => {
            line(&[(-5., -5.), (5., 5.)]);
            line(&[(5., -5.), (-5., 5.)]);
        }
        _ => {}
    }
}
