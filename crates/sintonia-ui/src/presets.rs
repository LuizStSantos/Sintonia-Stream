//! Presets na interface (como o *Save/Open Preset* do vMix): itens do menu
//! Arquivo, atalhos (Ctrl+S, Ctrl+Shift+S, Ctrl+Shift+O), confirmação antes de
//! trocar a produção, progresso enquanto as entradas abrem e os avisos.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui, ViewportCommand, vec2};
use sintonia_engine::PresetEvent;
use sintonia_engine::core::preset::{default_dir, preset_name};

use crate::app::SintoniaApp;
use crate::dialogs::{primary_button, secondary_button};
use crate::icons::Icon;
use crate::kit;
use crate::menu::{MenuItem, command_shortcut, menu_header, menu_toggle};
use crate::picker::Picker;
use crate::theme::{self, color};

/// O que a janela de arquivos aberta vai fazer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    Open,
    Save,
}

/// Troca de produção esperando o "sim" do operador.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Open(PathBuf),
    New,
}

#[derive(Default)]
pub(crate) struct PresetUi {
    picker: Picker,
    picking: Option<Pick>,
    confirm: Option<Pending>,
    /// Entradas que não abriram no último preset: (nome do preset, problemas).
    problems: Option<(String, Vec<String>)>,
    /// Título da janela já enviado.
    window_title: String,
}

impl SintoniaApp {
    /// Pasta onde as janelas de preset começam.
    fn preset_dir(&self) -> PathBuf {
        self.engine
            .current_preset()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(default_dir)
            .unwrap_or_default()
    }

    /// Presets → Abrir preset… (Ctrl+Shift+O).
    pub(crate) fn preset_open_dialog(&mut self) {
        let ctx = self.egui_ctx.clone();
        let start = Some(self.preset_dir());
        self.presets.picker.pick_preset(&ctx, start);
        self.presets.picking = Some(Pick::Open);
    }

    /// Presets → Salvar preset (Ctrl+S): no preset em uso ou, sem ele, pergunta onde.
    pub(crate) fn preset_save(&mut self) {
        match self.engine.current_preset() {
            Some(path) => self.engine.request_save_preset(&path),
            None => self.preset_save_as(),
        }
    }

    /// Presets → Salvar preset como… (Ctrl+Shift+S).
    pub(crate) fn preset_save_as(&mut self) {
        let ctx = self.egui_ctx.clone();
        let name = self
            .engine
            .current_preset()
            .map(|p| preset_name(&p))
            .unwrap_or_else(|| "Minha produção".to_owned());
        let start = self.preset_dir();
        self.presets.picker.save_preset(&ctx, start, name);
        self.presets.picking = Some(Pick::Save);
    }

    /// Abre um preset (pergunta antes se há entradas que serão fechadas).
    pub(crate) fn preset_open(&mut self, path: PathBuf) {
        if self.snapshot.inputs.is_empty() {
            self.engine.request_open_preset(&path);
        } else {
            self.presets.confirm = Some(Pending::Open(path));
        }
    }

    /// Presets → Nova produção.
    pub(crate) fn preset_new(&mut self) {
        if self.snapshot.inputs.is_empty() {
            self.engine.new_production();
        } else {
            self.presets.confirm = Some(Pending::New);
        }
    }

    /// Itens de preset no menu Presets.
    pub(crate) fn preset_menu(&mut self, ui: &mut Ui) {
        let busy = self.engine.preset_progress().is_some();
        if MenuItem::new("Nova produção")
            .icon(Icon::Plus)
            .enabled(!busy)
            .show(ui)
            .clicked()
        {
            ui.close();
            self.preset_new();
        }
        if MenuItem::new("Abrir preset…")
            .icon(Icon::Folder)
            .shortcut(command_shortcut("Shift+O"))
            .enabled(!busy)
            .show(ui)
            .clicked()
        {
            ui.close();
            self.preset_open_dialog();
        }
        let settings = self.engine.settings().presets;
        let current = settings.current.clone();
        let recent: Vec<PathBuf> = settings
            .recent
            .iter()
            .filter(|p| Some(*p) != current.as_ref())
            .cloned()
            .collect();
        if !recent.is_empty() {
            crate::menu::submenu(ui, "Presets recentes", |ui| {
                menu_header(ui, "Abrir");
                for path in recent {
                    if MenuItem::new(&preset_name(&path))
                        .enabled(!busy)
                        .show(ui)
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        ui.close();
                        self.preset_open(path);
                    }
                }
            });
        }
        if MenuItem::new("Salvar preset")
            .icon(Icon::Disk)
            .shortcut(command_shortcut("S"))
            .enabled(!busy)
            .show(ui)
            .on_hover_text(match &current {
                Some(p) => format!("Grava em {}", p.display()),
                None => "Pergunta o nome e onde salvar".to_owned(),
            })
            .clicked()
        {
            ui.close();
            self.preset_save();
        }
        if MenuItem::new("Salvar preset como…")
            .shortcut(command_shortcut("Shift+S"))
            .enabled(!busy)
            .show(ui)
            .clicked()
        {
            ui.close();
            self.preset_save_as();
        }
        let mut on_start = settings.open_last_on_start;
        if menu_toggle(ui, &mut on_start, "Abrir o último preset ao iniciar").changed()
            && let Err(e) = self
                .engine
                .update_settings(|s| s.presets.open_last_on_start = on_start)
        {
            self.toasts.error(format!("Falha ao salvar: {e}"));
        }
    }

    /// Rotina de cada quadro: janelas de arquivo, resultados, progresso,
    /// confirmação, problemas e título da janela.
    pub(crate) fn preset_frame(&mut self, ctx: &egui::Context) {
        if let Some(paths) = self.presets.picker.take() {
            let pick = self.presets.picking.take();
            if let Some(path) = paths.into_iter().next() {
                match pick {
                    Some(Pick::Open) => self.preset_open(path),
                    Some(Pick::Save) => self.engine.request_save_preset(&path),
                    None => {}
                }
            }
        }
        for event in self.engine.take_preset_events() {
            match event {
                PresetEvent::Opened { name, problems } => {
                    if problems.is_empty() {
                        self.toasts.info(format!("Preset “{name}” aberto"));
                    } else {
                        self.presets.problems = Some((name, problems));
                    }
                }
                PresetEvent::OpenFailed { name, error } => self
                    .toasts
                    .error(format!("Não foi possível abrir o preset “{name}”: {error}")),
                PresetEvent::Saved { name } => {
                    self.toasts.info(format!("Preset “{name}” salvo"));
                }
                PresetEvent::SaveFailed { name, error } => self.toasts.error(format!(
                    "Não foi possível salvar o preset “{name}”: {error}"
                )),
            }
        }
        self.preset_progress_window(ctx);
        self.preset_confirm_window(ctx);
        self.preset_problems_window(ctx);

        // "Sintonia Stream — Culto de domingo" na barra da janela.
        let title = match self.engine.current_preset() {
            Some(p) => format!(
                "{} — {}",
                sintonia_engine::core::PRODUCT_NAME,
                preset_name(&p)
            ),
            None => sintonia_engine::core::PRODUCT_NAME.to_owned(),
        };
        if title != self.presets.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.presets.window_title = title;
        }
    }

    /// Nome do preset em uso, para a barra de menus.
    pub(crate) fn preset_label(&self) -> Option<String> {
        self.engine.current_preset().map(|p| preset_name(&p))
    }

    fn preset_progress_window(&mut self, ctx: &egui::Context) {
        let Some(p) = self.engine.preset_progress() else {
            return;
        };
        egui::Modal::new(egui::Id::unique("preset-abrindo")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(18.0).color(color::accent()));
                ui.label(
                    RichText::new(format!("Abrindo “{}”", p.name))
                        .font(theme::titulo(16.0))
                        .color(color::text()),
                );
            });
            ui.add_space(10.0);
            let (text, fraction) = if p.total == 0 {
                ("Lendo o arquivo e procurando câmeras…".to_owned(), 0.0)
            } else {
                (
                    format!("{} de {} entradas prontas", p.done, p.total),
                    p.done as f32 / p.total as f32,
                )
            };
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
            kit::progress(ui.painter(), rect, fraction, color::accent());
            ui.add_space(6.0);
            ui.label(RichText::new(text).color(color::text_dim()));
        });
        ctx.request_repaint();
    }

    fn preset_confirm_window(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.presets.confirm.clone() else {
            return;
        };
        let mut answer = None;
        let n = self.snapshot.inputs.len();
        let live = self.engine.is_streaming() || self.engine.is_recording();
        egui::Modal::new(egui::Id::unique("preset-confirmar")).show(ctx, |ui| {
            ui.set_width(420.0);
            let title = match &pending {
                Pending::Open(p) => format!("Abrir o preset “{}”?", preset_name(p)),
                Pending::New => "Começar uma produção nova?".to_owned(),
            };
            ui.label(
                RichText::new(title)
                    .font(theme::titulo(16.0))
                    .color(color::text()),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "{} Salve antes se quiser guardá-las (Presets → Salvar preset).",
                    if n == 1 {
                        "A entrada atual será fechada.".to_owned()
                    } else {
                        format!("As {n} entradas atuais serão fechadas.")
                    }
                ))
                .color(color::text_dim()),
            );
            if live {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Há transmissão ou gravação no ar: elas continuam, mas o Output vai mudar.",
                    )
                    .color(color::warning()),
                );
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = match &pending {
                        Pending::Open(_) => "Abrir",
                        Pending::New => "Nova produção",
                    };
                    if primary_button(ui, label).clicked() {
                        answer = Some(true);
                    }
                    if secondary_button(ui, "Cancelar").clicked() {
                        answer = Some(false);
                    }
                });
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                answer = Some(false);
            }
        });
        match answer {
            Some(true) => {
                self.presets.confirm = None;
                match pending {
                    Pending::Open(path) => self.engine.request_open_preset(&path),
                    Pending::New => self.engine.new_production(),
                }
            }
            Some(false) => self.presets.confirm = None,
            None => {}
        }
    }

    fn preset_problems_window(&mut self, ctx: &egui::Context) {
        let Some((name, problems)) = self.presets.problems.clone() else {
            return;
        };
        let mut close = false;
        egui::Modal::new(egui::Id::unique("preset-problemas")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(
                RichText::new(format!("Preset “{name}” aberto, com avisos"))
                    .font(theme::titulo(16.0))
                    .color(color::text()),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "O resto já está pronto. Para entradas que não abriram, ligue o aparelho \
                     ou procure o arquivo, adicione de novo e salve o preset.",
                )
                .color(color::text_dim()),
            );
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    for p in &problems {
                        ui.horizontal_top(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(vec2(14.0, 18.0), egui::Sense::hover());
                            Icon::Close.paint(
                                ui.painter(),
                                r.shrink2(vec2(0.0, 2.0)),
                                color::warning(),
                            );
                            ui.add(egui::Label::new(RichText::new(p).color(color::text())).wrap());
                        });
                    }
                });
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "OK").clicked() {
                    close = true;
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        });
        if close {
            self.presets.problems = None;
        }
    }
}
