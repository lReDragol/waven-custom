use std::collections::BTreeMap;
use std::path::Path;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

pub const PARTS: &[(&str, &str, [f32; 4])] = &[
    ("cover", "Обложка", [18., 18., 132., 132.]),
    ("logo", "Логотип", [166., 20., 150., 16.]),
    ("title", "Название", [166., 40., 332., 32.]),
    ("artist", "Исполнитель", [166., 76., 332., 18.]),
    ("album", "Альбом", [166., 99., 332., 16.]),
    ("format", "Формат", [166., 122., 332., 16.]),
    ("visualizer", "Визуализатор", [514., 20., 226., 108.]),
    ("meter_left", "Канал L", [514., 137., 109., 4.]),
    ("meter_right", "Канал R", [631., 137., 109., 4.]),
    ("progress", "Прогресс", [18., 160., 722., 20.]),
    ("time", "Время", [18., 184., 145., 16.]),
    ("previous", "Назад", [218., 194., 36., 33.]),
    ("play", "Пуск / пауза", [263., 188., 56., 44.]),
    ("next", "Вперёд", [328., 194., 36., 33.]),
    ("stop", "Стоп", [374., 194., 36., 33.]),
    ("volume", "Громкость", [606., 191., 134., 37.]),
    ("playlist", "Плейлисты", [18., 211., 58., 22.]),
    ("info", "Информация", [82., 211., 31., 22.]),
    ("visual", "Эффекты", [118., 211., 34., 22.]),
    ("skin", "Оформление", [157., 211., 43., 22.]),
    ("options", "Настройки", [538., 194., 49., 33.]),
    ("mode", "Режим", [433., 194., 96., 33.]),
    ("exit", "Закрыть", [736., 2., 18., 16.]),
];

pub const PALETTE: &[(&str, &str, &str)] = &[
    ("background_top", "Верх фона", "#181d2b"),
    ("background_bottom", "Низ фона", "#10141e"),
    ("border", "Рамка", "#343d50"),
    ("text", "Название", "#f4f4f5"),
    ("artist", "Исполнитель", "#bdc9df"),
    ("album", "Альбом", "#9dacbf"),
    ("accent", "Акцент", "#9debca"),
    ("button", "Кнопки", "#283345"),
    ("stop", "Стоп", "#283345"),
    ("small_button", "Панель", "#202a3a"),
    ("wave", "Цвет волны", "#9debca"),
    ("wave_edge", "Край волны", "#9eaafb"),
    ("meter", "Стерео", "#9debca"),
    ("track", "Дорожка", "#38465c"),
    ("play_background", "Пуск", "#9debca"),
    ("play_text", "Текст кнопки пуска", "#102b28"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub window_width: f32,
    pub window_height: f32,
    pub font_size: f32,
    pub colors: BTreeMap<String, String>,
    pub elements: BTreeMap<String, [f32; 4]>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "Полночь".into(),
            width: 758.,
            height: 246.,
            window_width: 758.,
            window_height: 246.,
            font_size: 10.,
            colors: PALETTE
                .iter()
                .map(|(key, _, value)| ((*key).into(), (*value).into()))
                .collect(),
            elements: PARTS
                .iter()
                .map(|(key, _, bounds)| ((*key).into(), *bounds))
                .collect(),
        }
    }
}

pub fn deserialize_optional<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Theme, D::Error> {
    Ok(Option::<Theme>::deserialize(decoder)?.unwrap_or_default())
}

impl Theme {
    pub fn migrate_stock_theme(&mut self) {
        let stock =
            serde_json::from_str::<Self>(include_str!("../assets/legacy-default-theme.json"))
                .expect("valid stock theme");
        if *self == stock {
            *self = Self::default();
        }
    }

    pub fn validate(&mut self) {
        self.width = self.width.clamp(400., 2400.);
        self.height = self.height.clamp(180., 1600.);
        self.window_width = self.window_width.clamp(500., 2000.);
        self.window_height = self.window_height.clamp(205., 1200.);
        self.font_size = self.font_size.clamp(7., 28.);
        for (key, _, value) in PALETTE {
            let item = self.colors.entry((*key).into()).or_default();
            if parse_color(item).is_none() {
                *item = (*value).into();
            }
        }
        for (key, _, bounds) in PARTS {
            let [x, y, w, h] = self.elements.entry((*key).into()).or_insert(*bounds);
            *w = w.clamp(4., self.width);
            *h = h.clamp(4., self.height);
            *x = x.clamp(0., self.width - *w);
            *y = y.clamp(0., self.height - *h);
        }
    }

    pub fn window_size(&self) -> [f32; 2] {
        [self.window_width, self.window_height]
    }

    pub fn area(&self, key: &str, surface: Rect) -> Rect {
        let [x, y, w, h] = self.elements[key];
        let scale = Vec2::new(surface.width() / self.width, surface.height() / self.height);
        Rect::from_min_size(
            surface.min + Vec2::new(x * scale.x, y * scale.y),
            Vec2::new(w * scale.x, h * scale.y),
        )
    }

    pub fn color(&self, key: &str) -> Color32 {
        self.colors
            .get(key)
            .and_then(|value| parse_color(value))
            .unwrap_or(Color32::WHITE)
    }
}

pub fn parse_color(value: &str) -> Option<Color32> {
    let value = value.strip_prefix('#')?;
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let raw = u32::from_str_radix(value, 16).ok()?;
    Some(Color32::from_rgb(
        (raw >> 16) as u8,
        (raw >> 8) as u8,
        raw as u8,
    ))
}

pub fn hex(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

pub fn legible(bg: Color32, fg: Color32) -> Color32 {
    fn lum(c: Color32) -> f32 {
        fn linear(x: u8) -> f32 {
            let x = f32::from(x) / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        }
        linear(c.r()) * 0.2126 + linear(c.g()) * 0.7152 + linear(c.b()) * 0.0722
    }
    let contrast = |color| {
        let a = lum(bg);
        let b = lum(color);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    if contrast(fg) >= 4.5 {
        fg
    } else if contrast(Color32::WHITE) >= contrast(Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

pub fn blend(a: Color32, b: Color32, amount: f32) -> Color32 {
    let t = amount.clamp(0., 1.);
    let mix = |x, y| (f32::from(x) * (1. - t) + f32::from(y) * t) as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

pub fn import(path: &Path) -> Result<Theme, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let data = crate::library::strip_bom(&bytes);
    let mut theme: Theme = if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
    {
        serde_json::from_slice(data).map_err(|e| e.to_string())?
    } else {
        let mut theme = Theme::default();
        let text = std::str::from_utf8(data).map_err(|e| e.to_string())?;
        let document = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
        let root = document.root_element();
        if root.tag_name().name() != "WavenUIConfig" {
            return Err("Ожидается XML WavenUIConfig.".into());
        }
        theme.name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        for element in root.children().filter(|child| child.is_element()) {
            let number = |name, default| {
                element
                    .attribute(name)
                    .and_then(|s| s.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(default)
            };
            let name = element.tag_name().name();
            let rgb = |names: [&str; 3]| {
                names.map(|key| {
                    element
                        .attribute(key)
                        .and_then(|v| v.parse::<i32>().ok())
                        .map(|v| v.clamp(0, 255) as u8)
                })
            };
            if name == "Design" {
                theme.width = number("W", 800.);
                theme.height = number("H", 250.);
                theme.window_width = theme.width * 0.75;
                theme.window_height = theme.height * 0.75;
                for (key, names) in [
                    ("background_top", ["R1", "G1", "B1"]),
                    ("background_bottom", ["R2", "G2", "B2"]),
                ] {
                    if let [Some(r), Some(g), Some(b)] = rgb(names) {
                        theme
                            .colors
                            .insert(key.into(), hex(Color32::from_rgb(r, g, b)));
                    }
                }
            }
            let key = match (name, element.attribute("Name")) {
                ("Logo", _) => "logo",
                ("AlbumArt", _) => "cover",
                ("TextTitle", _) => "title",
                ("TextArtist", _) => "artist",
                ("TextAlbum", _) => "album",
                ("TextFormat", _) => "format",
                ("Visualizer", _) => "visualizer",
                ("VUMeterLeft", _) => "meter_left",
                ("VUMeterRight", _) => "meter_right",
                ("ProgressBar", _) => "progress",
                ("VolumeSlider", _) => "volume",
                ("TimeText", _) => "time",
                ("Button", Some("Prev")) => "previous",
                ("Button", Some("Next")) => "next",
                ("Button", Some("Play")) => "play",
                ("Button", Some("Stop")) => "stop",
                ("Button", Some("Playlist")) => "playlist",
                ("Button", Some("Lyric")) => "info",
                ("Button", Some("Visual")) => "visual",
                ("Button", Some("Skin")) => "skin",
                ("Button", Some("DSP")) => "options",
                ("Button", Some("Exit")) => "exit",
                _ => continue,
            };
            let [x, y, w, h] = theme.elements[key];
            let size = |name, fallback| number(name, number("Size", fallback));
            theme.elements.insert(
                key.into(),
                [number("X", x), number("Y", y), size("W", w), size("H", h)],
            );
            let color_key = match key {
                "title" => "text",
                "play" => "play_background",
                "previous" => "button",
                "playlist" => "small_button",
                _ => key,
            };
            if theme.colors.contains_key(color_key) {
                if let [Some(r), Some(g), Some(b)] = rgb(["R", "G", "B"]) {
                    theme
                        .colors
                        .insert(color_key.into(), hex(Color32::from_rgb(r, g, b)));
                }
            }
        }
        if theme.elements["previous"][0] > theme.elements["next"][0] {
            let previous = theme.elements["previous"];
            let next = theme.elements["next"];
            theme.elements.insert("previous".into(), next);
            theme.elements.insert("next".into(), previous);
        }
        theme
    };
    theme.validate();
    Ok(theme)
}

pub struct Editor {
    selected: String,
    draft: Theme,
    undo: Vec<Theme>,
    redo: Vec<Theme>,
    zoom: f32,
    drag_origin: Option<(Theme, bool)>,
    pub error: String,
}

impl Editor {
    pub fn new(theme: &Theme) -> Self {
        Self {
            selected: "cover".into(),
            draft: theme.clone(),
            undo: vec![],
            redo: vec![],
            zoom: 1.,
            drag_origin: None,
            error: String::new(),
        }
    }

    fn record(&mut self, before: Theme) {
        if before == self.draft {
            return;
        }
        if self.undo.len() >= 70 {
            self.undo.remove(0);
        }
        self.undo.push(before);
        self.redo.clear();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Theme> {
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if (ui.button("Отменить").clicked()
                || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Z)))
                && !self.undo.is_empty()
            {
                self.redo
                    .push(std::mem::replace(&mut self.draft, self.undo.pop().unwrap()));
            }
            if (ui.button("Повторить").clicked()
                || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Y)))
                && !self.redo.is_empty()
            {
                self.undo
                    .push(std::mem::replace(&mut self.draft, self.redo.pop().unwrap()));
            }
            if ui.button("Импорт").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Тема", &["json", "xml"])
                    .pick_file()
                {
                    match import(&path) {
                        Ok(theme) => {
                            let previous = std::mem::replace(&mut self.draft, theme);
                            self.record(previous);
                            self.error.clear();
                        }
                        Err(e) => self.error = e,
                    }
                }
            }
            if ui.button("Экспорт JSON").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Тема", &["json"])
                    .set_file_name("Waven-theme.json")
                    .save_file()
                {
                    if let Err(e) = serde_json::to_vec_pretty(&self.draft)
                        .map_err(|e| e.to_string())
                        .and_then(|data| std::fs::write(path, data).map_err(|e| e.to_string()))
                    {
                        self.error = e;
                    }
                }
            }
            apply = ui.button("Применить").clicked()
                || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S));
        });
        if !self.error.is_empty() {
            ui.colored_label(Color32::LIGHT_RED, &self.error);
        }
        ui.add_space(5.);
        let before = self.draft.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Тема");
            ui.add(egui::TextEdit::singleline(&mut self.draft.name).desired_width(145.));
            if ui.button("Полночь").clicked() {
                self.draft.colors = Theme::default().colors;
            }
            if ui.button("Графит").clicked() {
                for (key, value) in [
                    ("background_top", "#262832"),
                    ("background_bottom", "#16171c"),
                    ("accent", "#f7c88d"),
                    ("play_background", "#f7c88d"),
                ] {
                    self.draft.colors.insert(key.into(), value.into());
                }
            }
            if ui.button("Светлая").clicked() {
                for (key, value) in [
                    ("background_top", "#ecf1f8"),
                    ("background_bottom", "#dce6f3"),
                    ("text", "#142437"),
                    ("artist", "#26394e"),
                    ("album", "#394b62"),
                    ("button", "#ccd8e7"),
                    ("small_button", "#cfdae9"),
                    ("track", "#a3b3c5"),
                    ("border", "#7e91a8"),
                    ("stop", "#ccd8e7"),
                ] {
                    self.draft.colors.insert(key.into(), value.into());
                }
            }
        });
        egui::CollapsingHeader::new("Размер холста, окна и шрифта").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.draft.width)
                        .range(400.0..=2400.0)
                        .prefix("Холст "),
                );
                ui.add(egui::DragValue::new(&mut self.draft.height).range(180.0..=1600.0));
                ui.add(
                    egui::DragValue::new(&mut self.draft.window_width)
                        .range(500.0..=2000.0)
                        .prefix("Окно "),
                );
                ui.add(egui::DragValue::new(&mut self.draft.window_height).range(205.0..=1200.0));
                ui.add(
                    egui::DragValue::new(&mut self.draft.font_size)
                        .range(7.0..=28.0)
                        .prefix("Шрифт "),
                );
            });
        });
        egui::CollapsingHeader::new("Палитра").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (key, label, _) in PALETTE {
                    let mut color = self.draft.color(key);
                    if ui.color_edit_button_srgba(&mut color).changed() {
                        self.draft.colors.insert((*key).into(), hex(color));
                    }
                    ui.label(*label);
                }
            });
        });
        self.draft.validate();
        self.record(before);

        ui.horizontal_wrapped(|ui| {
            let chosen = PARTS
                .iter()
                .find(|(k, _, _)| *k == self.selected)
                .map(|p| p.1)
                .unwrap_or("Элемент");
            egui::ComboBox::from_id_salt("theme-part")
                .selected_text(chosen)
                .show_ui(ui, |ui| {
                    for (key, label, _) in PARTS {
                        ui.selectable_value(&mut self.selected, (*key).into(), *label);
                    }
                });
            ui.add(egui::Slider::new(&mut self.zoom, 0.5..=1.5).text("Масштаб холста"));
        });
        let before = self.draft.clone();
        let bounds = self.draft.elements.get_mut(&self.selected).unwrap();
        ui.horizontal_wrapped(|ui| {
            for (value, axis) in bounds.iter_mut().zip(["X ", "Y ", "Ш ", "В "]) {
                ui.add(
                    egui::DragValue::new(value)
                        .speed(1.)
                        .fixed_decimals(0)
                        .prefix(axis),
                );
            }
            if ui.button("Слева").clicked() {
                bounds[0] = 0.;
            }
            if ui.button("По центру").clicked() {
                bounds[0] = (self.draft.width - bounds[2]) / 2.;
            }
            if ui.button("Справа").clicked() {
                bounds[0] = self.draft.width - bounds[2];
            }
        });
        self.draft.validate();
        self.record(before);
        let width = ui.available_width() * self.zoom;
        let size = Vec2::new(
            width,
            (width * self.draft.height / self.draft.width).min(500.),
        );
        egui::ScrollArea::horizontal()
            .id_salt("theme-canvas")
            .show(ui, |ui| {
                let (response, painter) = ui.allocate_painter(size, egui::Sense::click_and_drag());
                let canvas = response.rect;
                painter.rect_filled(canvas, 7., self.draft.color("background_bottom"));
                for (key, label, _) in PARTS {
                    let rect = self.draft.area(key, canvas);
                    let selected = *key == self.selected;
                    let stroke = if selected {
                        self.draft.color("accent")
                    } else {
                        self.draft.color("border")
                    };
                    if rect.width() >= 30. && rect.height() >= 12. {
                        painter.with_clip_rect(rect).text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            *label,
                            egui::FontId::proportional(10.),
                            self.draft.color("text"),
                        );
                    }
                    painter.rect_stroke(
                        rect,
                        3.,
                        egui::Stroke::new(1.0_f32, stroke),
                        egui::StrokeKind::Inside,
                    );
                    if selected {
                        painter.circle_filled(rect.max - Vec2::splat(3.), 3., stroke);
                    }
                }
                if response.clicked() || response.drag_started() {
                    if let Some(point) = ui
                        .input(|i| i.pointer.press_origin())
                        .or_else(|| response.interact_pointer_pos())
                    {
                        let current = self.draft.area(&self.selected, canvas);
                        let resize = point.distance(current.max) < 12.;
                        if !resize {
                            if let Some((key, _, _)) = PARTS
                                .iter()
                                .rev()
                                .find(|(key, _, _)| self.draft.area(key, canvas).contains(point))
                            {
                                self.selected = (*key).into();
                            }
                        }
                        if response.drag_started() {
                            self.drag_origin = Some((self.draft.clone(), resize));
                        }
                    }
                }
                if response.dragged() {
                    if let Some((origin, resize)) = &self.drag_origin {
                        let mut bounds = origin.elements[&self.selected];
                        let delta = response.drag_delta();
                        let axis = if *resize { 2 } else { 0 };
                        bounds[axis] += delta.x * self.draft.width / canvas.width();
                        bounds[axis + 1] += delta.y * self.draft.height / canvas.height();
                        self.draft.elements.insert(self.selected.clone(), bounds);
                        self.draft.validate();
                    }
                }
                if response.drag_stopped() {
                    if let Some((before, _)) = self.drag_origin.take() {
                        self.record(before);
                    }
                }
                let _ = Pos2::ZERO;
            });
        apply.then(|| self.draft.clone())
    }
}
