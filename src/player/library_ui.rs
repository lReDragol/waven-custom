use super::*;

enum Action {
    Play(usize),
    Select(usize, bool),
    Remove,
    Move(bool),
    Copy(String, Option<usize>),
    Add,
    AddFolder,
    Import,
    Save,
    Export,
    Rename,
    Delete,
}

impl Player {
    pub(super) fn library(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut action = None;
        ui.horizontal(|ui| {
            ui.heading("Медиатека");
            ui.add_space(6.);
            if ui.button("Новый плейлист").clicked() {
                self.edit_name = Some((PlaylistEdit::New, String::new()));
            }
            if ui
                .button("Импорт")
                .on_hover_text("Импортировать M3U, M3U8 или PLS")
                .clicked()
            {
                action = Some(Action::Import);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(165.)
                        .hint_text("Поиск по трекам"),
                );
            });
        });
        ui.add_space(8.);
        let width = ui.available_width();
        let height = ui.available_height().max(85.);
        ui.horizontal_top(|ui| {
            let navigation_width = (width * 0.26).clamp(115., 186.);
            ui.allocate_ui_with_layout(
                Vec2::new(navigation_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(navigation_width);
                    egui::ScrollArea::vertical()
                        .id_salt("saved_lists")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let queue = ui.add_sized(
                                [navigation_width, 29.],
                                egui::Button::selectable(
                                    self.selected_list.is_none(),
                                    "Текущая очередь",
                                ),
                            );
                            if queue.clicked() {
                                self.selected_list = None;
                                self.selected_rows.clear();
                            }
                            for list in &self.state.playlists {
                                let selected = self.selected_list.as_deref() == Some(&list.id);
                                let response = ui.add_sized(
                                    [navigation_width, 27.],
                                    egui::Button::selectable(selected, &list.name).truncate(),
                                );
                                if response.clicked() {
                                    self.selected_list = Some(list.id.clone());
                                    self.selected_rows.clear();
                                }
                                response.on_hover_text(format!(
                                    "{} · {} треков",
                                    list.name,
                                    list.tracks.len()
                                ));
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width((width - navigation_width - 27.).max(60.));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Файлы").on_hover_text("Добавить файлы").clicked()
                    {
                        action = Some(Action::Add);
                    }
                    if ui.button("Папка").on_hover_text("Добавить папку").clicked()
                    {
                        action = Some(Action::AddFolder);
                    }
                    if ui.button("Экспорт").clicked() {
                        action = Some(Action::Export);
                    }
                    if self.selected_list.is_none() {
                        if ui.button("Сохранить очередь").clicked() {
                            action = Some(Action::Save);
                        }
                    } else {
                        ui.menu_button("Плейлист", |ui| {
                            for (label, item) in [
                                ("Переименовать", Action::Rename),
                                ("Удалить", Action::Delete),
                            ] {
                                if ui.button(label).clicked() {
                                    action = Some(item);
                                    ui.close();
                                }
                            }
                        });
                    }
                    if !self.selected_rows.is_empty() {
                        if ui.button("↑").on_hover_text("Переместить выше").clicked()
                        {
                            action = Some(Action::Move(false));
                        }
                        if ui.button("↓").on_hover_text("Переместить ниже").clicked()
                        {
                            action = Some(Action::Move(true));
                        }
                        if ui
                            .button("Убрать")
                            .on_hover_text("Убрать из списка")
                            .clicked()
                        {
                            action = Some(Action::Remove);
                        }
                    }
                });
                ui.separator();

                let tracks = self.list_tracks();
                let query = self.query.trim().to_lowercase();
                let matching = tracks
                    .iter()
                    .enumerate()
                    .filter(|(_, path)| {
                        query.is_empty()
                            || self.searchable.get(*path).map_or_else(
                                || path.to_string_lossy().to_lowercase().contains(&query),
                                |text| text.contains(&query),
                            )
                    })
                    .collect::<Vec<_>>();
                let remaining = (height - 44.).max(45.);
                if tracks.is_empty() {
                    ui.add_space(14.);
                    ui.label("Добавьте аудиофайлы или перетащите их сюда");
                } else if matching.is_empty() {
                    ui.label(if self.filter_pending {
                        "Читаю теги…"
                    } else {
                        "Совпадений нет"
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("track_rows")
                        .max_height(remaining)
                        .auto_shrink([false, true])
                        .show_rows(ui, 29., matching.len(), |ui, range| {
                            for row in range {
                                let (index, path) = matching[row];
                                let current = if self.selected_list.is_none() {
                                    self.state.index == index as i64
                                } else {
                                    self.state.current() == Some(path.as_path())
                                };
                                let selected = self.selected_rows.contains(&index);
                                let label = path.file_stem().unwrap_or_default().to_string_lossy();
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 29.),
                                    Sense::click(),
                                );
                                let painter = ui.painter_at(rect);
                                if selected || current || response.hovered() {
                                    painter.rect_filled(
                                        rect.shrink(0.5),
                                        5.,
                                        if selected || current {
                                            Color32::from_rgb(35, 62, 65)
                                        } else {
                                            Color32::from_rgb(32, 42, 59)
                                        },
                                    );
                                }
                                painter.text(
                                    rect.left_center() + Vec2::new(8., 0.),
                                    Align2::LEFT_CENTER,
                                    if current {
                                        "▶".to_owned()
                                    } else {
                                        format!("{:02}", index + 1)
                                    },
                                    FontId::monospace(11.),
                                    if current {
                                        Color32::from_rgb(157, 235, 202)
                                    } else {
                                        Color32::from_rgb(151, 168, 193)
                                    },
                                );
                                super::label(
                                    &painter,
                                    rect.with_min_x(rect.left() + 42.)
                                        .with_max_x(rect.right() - 12.),
                                    &label,
                                    Color32::from_rgb(228, 234, 245),
                                    13.,
                                    false,
                                );
                                if response.double_clicked() {
                                    action = Some(Action::Play(index));
                                } else if response.clicked() {
                                    action =
                                        Some(Action::Select(index, ui.input(|i| i.modifiers.ctrl)));
                                }
                                response.context_menu(|ui| {
                                    if ui.button("Воспроизвести").clicked() {
                                        action = Some(Action::Play(index));
                                        ui.close();
                                    }
                                    if !self.state.playlists.is_empty() {
                                        ui.menu_button(
                                            "Копировать в плейлист",
                                            |ui| {
                                                for list in &self.state.playlists {
                                                    if self.selected_list.as_deref()
                                                        != Some(&list.id)
                                                        && ui.button(&list.name).clicked()
                                                    {
                                                        action = Some(Action::Copy(
                                                            list.id.clone(),
                                                            (!selected).then_some(index),
                                                        ));
                                                        ui.close();
                                                    }
                                                }
                                            },
                                        );
                                    }
                                    if ui.button("Скопировать путь").clicked() {
                                        ctx.copy_text(path.display().to_string());
                                        ui.close();
                                    }
                                });
                                response.on_hover_text(path.display().to_string());
                            }
                        });
                }
            });
        });
        if let Some(action) = action {
            self.library_action(&ctx, action);
        }
        if !self.query.trim().is_empty() && !self.filter_pending {
            let chunk: Vec<_> = self
                .list_tracks()
                .iter()
                .filter(|path| !self.searchable.contains_key(*path))
                .take(250)
                .cloned()
                .collect();
            if !chunk.is_empty() {
                self.filter_pending = true;
                let sender = self.filter_out.clone();
                std::thread::spawn(move || {
                    let result = chunk
                        .into_iter()
                        .map(|path| {
                            let text = search_text(&path, &Metadata::read(&path, false));
                            (path, text)
                        })
                        .collect();
                    let _ = sender.send(result);
                    ctx.request_repaint();
                });
            }
        }
        self.name_dialog(ui.ctx());
    }

    fn list_tracks(&self) -> &[PathBuf] {
        self.selected_list
            .as_ref()
            .and_then(|id| self.state.playlists.iter().find(|list| &list.id == id))
            .map_or(&self.state.queue, |list| &list.tracks)
    }

    fn edit_tracks(&mut self) -> &mut Vec<PathBuf> {
        self.selected_list
            .as_ref()
            .and_then(|id| self.state.playlists.iter_mut().find(|list| &list.id == id))
            .map_or(&mut self.state.queue, |list| &mut list.tracks)
    }

    fn library_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Select(index, additive) => {
                if !additive {
                    self.selected_rows.clear();
                }
                if !self.selected_rows.insert(index) {
                    self.selected_rows.remove(&index);
                }
            }
            Action::Play(index) => {
                if let Some(id) = &self.selected_list {
                    self.state.source = id.clone();
                    self.state.queue = self.list_tracks().to_owned();
                }
                self.nav = Navigation::default();
                if self.state.queue.get(index).is_some() {
                    self.select(ctx, index, true);
                }
            }
            Action::Add | Action::AddFolder => {
                let paths = if matches!(action, Action::AddFolder) {
                    rfd::FileDialog::new().pick_folder().map(|path| vec![path])
                } else {
                    rfd::FileDialog::new()
                        .add_filter("Аудиофайлы", library::AUDIO)
                        .pick_files()
                };
                if let Some(paths) = paths {
                    self.append(ctx, &paths);
                }
            }
            Action::Import => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Плейлист", library::PLAYLISTS)
                    .pick_file()
                {
                    match library::read_playlist(&path) {
                        Ok(paths) => {
                            self.selected_list = Some(self.state.add_playlist(
                                &path.file_stem().unwrap_or_default().to_string_lossy(),
                                paths,
                            ));
                            self.selected_rows.clear();
                            self.dirty = true;
                        }
                        Err(error) => self.warning = Some(format!("Ошибка импорта. {error}")),
                    }
                }
            }
            Action::Export => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("M3U8", &["m3u8"])
                    .set_file_name("Waven.m3u8")
                    .save_file()
                {
                    if let Err(error) = library::write_playlist(&path, self.list_tracks()) {
                        self.warning = Some(format!("Ошибка экспорта. {error}"));
                    }
                }
            }
            Action::Save => {
                self.edit_name = Some((PlaylistEdit::SaveQueue, "Текущая очередь".into()))
            }
            Action::Rename => {
                if let Some(list) = self
                    .state
                    .playlists
                    .iter()
                    .find(|list| Some(&list.id) == self.selected_list.as_ref())
                {
                    self.edit_name =
                        Some((PlaylistEdit::Rename(list.id.clone()), list.name.clone()));
                }
            }
            Action::Delete => {
                if let Some(id) = self.selected_list.take() {
                    self.state.playlists.retain(|list| list.id != id);
                    if self.state.source == id {
                        self.state.source.clear();
                    }
                    self.selected_rows.clear();
                    self.dirty = true;
                }
            }
            Action::Copy(id, row) => {
                let items = self
                    .list_tracks()
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| {
                        row.map_or(self.selected_rows.contains(index), |row| row == *index)
                    })
                    .map(|(_, path)| path.clone())
                    .collect::<Vec<_>>();
                if let Some(list) = self.state.playlists.iter_mut().find(|list| list.id == id) {
                    list.tracks.extend(items);
                    list.tracks = library::unique(std::mem::take(&mut list.tracks));
                    self.dirty = true;
                }
            }
            Action::Remove | Action::Move(_) => {
                let current = self.state.current().map(Path::to_owned);
                let old_index = self.state.index.max(0) as usize;
                let mut selected = std::mem::take(&mut self.selected_rows);
                let tracks = self.edit_tracks();
                if let Action::Move(down) = action {
                    let count = tracks.len();
                    let order: Box<dyn Iterator<Item = usize>> = if down {
                        Box::new((0..count).rev())
                    } else {
                        Box::new(0..count)
                    };
                    for index in order {
                        let neighbor = if down {
                            index.checked_add(1).filter(|i| *i < count)
                        } else {
                            index.checked_sub(1)
                        };
                        if let Some(neighbor) = neighbor {
                            if selected.contains(&index) && !selected.contains(&neighbor) {
                                tracks.swap(index, neighbor);
                                selected.remove(&index);
                                selected.insert(neighbor);
                            }
                        }
                    }
                } else {
                    let mut index = 0;
                    tracks.retain(|_| {
                        let keep = !selected.contains(&index);
                        index += 1;
                        keep
                    });
                    selected.clear();
                }
                self.selected_rows = selected;
                if self.selected_list.is_none() {
                    self.nav = Navigation::default();
                    if let Some(index) = self
                        .state
                        .queue
                        .iter()
                        .position(|path| Some(path.as_path()) == current.as_deref())
                    {
                        self.state.index = index as i64;
                    } else if !self.state.queue.is_empty() {
                        self.select(
                            ctx,
                            old_index.min(self.state.queue.len() - 1),
                            self.audio.active(),
                        );
                    } else {
                        self.state.index = -1;
                        self.state.position = 0.;
                        self.audio.stop();
                        self.load_metadata(ctx);
                    }
                }
                self.dirty = true;
            }
        }
    }

    fn name_dialog(&mut self, ctx: &egui::Context) {
        if let Some((edit, name)) = &mut self.edit_name {
            let mut ok = false;
            let mut cancel = false;
            let title = if matches!(edit, PlaylistEdit::Rename(_)) {
                "Переименовать плейлист"
            } else {
                "Новый плейлист"
            };
            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let response = ui.text_edit_singleline(name);
                    ok = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        ok |= ui
                            .add_enabled(!name.trim().is_empty(), egui::Button::new("Сохранить"))
                            .clicked();
                        cancel = ui.button("Отмена").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape));
                    });
                });
            if cancel {
                self.edit_name = None;
            } else if ok && !name.trim().is_empty() {
                let (edit, name) = self.edit_name.take().unwrap();
                if let PlaylistEdit::Rename(id) = edit {
                    if let Some(list) = self.state.playlists.iter_mut().find(|list| list.id == id) {
                        list.name = name.trim().into();
                    }
                } else {
                    let items = if matches!(edit, PlaylistEdit::SaveQueue) {
                        self.state.queue.clone()
                    } else {
                        vec![]
                    };
                    self.selected_list = Some(self.state.add_playlist(&name, items));
                    self.selected_rows.clear();
                }
                self.dirty = true;
            }
        }
    }
}
