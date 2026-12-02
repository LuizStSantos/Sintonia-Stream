//! Barra superior: marca, menus e indicadores de "no ar".

use egui::{RichText, Ui, ViewportCommand};

use sintonia_engine::core::InputId;
use sintonia_engine::core::state::InputKind;

use crate::app::SintoniaApp;
use crate::dialogs::SettingsPage;
use crate::icons::Icon;
use crate::menu::{MenuItem, command_shortcut, menu_spacing, menu_toggle};
use crate::theme::color;
use crate::widgets::indicator;

impl SintoniaApp {
    /// Marca do Sintonia: ícone + "Sintonia" em Space Grotesk + subtítulo,
    /// igual à do Sintonia Teleprompter.
    fn brand_mark(&self, ui: &mut Ui, size: f32) {
        ui.horizontal(|ui| {
            if let Some(texture) = &self.brand {
                ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::Vec2::splat(size))
                        .corner_radius(size * 0.22),
                );
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    RichText::new("Sintonia")
                        .font(crate::theme::titulo(size * 0.48))
                        .color(color::text()),
                );
                ui.label(
                    RichText::new("Stream")
                        .size(size * 0.32)
                        .color(color::text_faint()),
                );
            });
        });
    }

    pub(crate) fn menu_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            self.brand_mark(ui, 34.0);
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.on_air_indicators(ui);
                ui.add_space(14.0);
                self.fullscreen_button(ui);
                ui.add_space(12.0);
                self.preset_chip(ui);
                // MenuBar de verdade: com um menu aberto, passar o mouse troca de menu.
                egui::MenuBar::new()
                    .style(|style: &mut egui::Style| {
                        egui::containers::menu::menu_style(style);
                        style.spacing.button_padding = egui::vec2(10.0, 5.0);
                        style.spacing.item_spacing.x = 2.0;
                    })
                    .ui(ui, |ui| self.menus(ui));
            });
        });
    }

    fn menus(&mut self, ui: &mut Ui) {
        ui.menu_button("Arquivo", |ui| {
            menu_spacing(ui);
            self.preset_menu(ui);
            ui.separator();
            if MenuItem::new("Adicionar entrada…")
                .icon(Icon::Plus)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_add_input();
            }
            if MenuItem::new("Abrir arquivos…")
                .icon(Icon::Film)
                .shortcut(command_shortcut("O"))
                .show(ui)
                .clicked()
            {
                ui.close();
                self.pick_files();
            }
            if MenuItem::new("Abrir pasta de gravações")
                .icon(Icon::Folder)
                .show(ui)
                .clicked()
            {
                ui.close();
                let dir = self.engine.settings().recording.directory;
                let _ = std::fs::create_dir_all(&dir);
                crate::platform::open_folder(&dir);
            }
            ui.separator();
            if MenuItem::new("Sair").icon(Icon::Close).show(ui).clicked() {
                ui.close();
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
        ui.menu_button("Configurações", |ui| {
            menu_spacing(ui);
            let items = [
                (
                    Icon::Gear,
                    "Configurações gerais…",
                    Some(command_shortcut(",")),
                ),
                (Icon::Headphones, "Áudio e loudness…", None),
                (Icon::Broadcast, "Transmissão…", None),
                (Icon::Record, "Gravação…", None),
                (Icon::Portrait, "Saída vertical (9:16)…", None),
            ];
            for (i, (icon, text, shortcut)) in items.into_iter().enumerate() {
                let mut item = MenuItem::new(text).icon(icon);
                if let Some(s) = shortcut {
                    item = item.shortcut(s);
                }
                if item.show(ui).clicked() {
                    ui.close();
                    match i {
                        0 => self.open_settings(SettingsPage::Geral),
                        1 => self.open_settings(SettingsPage::Audio),
                        2 => self.open_stream_dialog(),
                        3 => self.open_recording_dialog(),
                        _ => self.open_vertical_window(),
                    }
                }
            }
        });
        ui.menu_button("Overlay", |ui| {
            menu_spacing(ui);
            if MenuItem::new("Camadas de overlay…")
                .icon(Icon::Layers)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.overlay.channels_open = true;
            }
            if MenuItem::new("Adicionar título…")
                .icon(Icon::Plus)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.dialogs.last_add_tab = Some(crate::dialogs::AddTab::Titulo);
                self.open_add_input();
            }
            if MenuItem::new("Composer (modelos)…")
                .icon(Icon::TextT)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_composer(None);
            }
            if MenuItem::new("Fontes de dados…")
                .icon(Icon::Database)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_sources();
            }
            ui.separator();
            let busy = self.snapshot.mixer.overlays.iter().any(|o| o.is_busy());
            if MenuItem::new("Tirar todos os overlays do ar")
                .show(ui)
                .clicked()
                && busy
            {
                ui.close();
                self.engine.overlay_out_all();
            }
        });
        ui.menu_button("Exibir", |ui| {
            menu_spacing(ui);
            menu_toggle(ui, &mut self.show_audio_mixer, "Mixer de áudio");
            menu_toggle(ui, &mut self.mixer_collapsed, "Mixer de áudio minimizado");
            menu_toggle(ui, &mut self.dialogs.loudness, "Loudness do master");
            ui.separator();
            menu_toggle(
                ui,
                &mut self.screens.full.open,
                "Tela cheia (Output em outro monitor)",
            );
            menu_toggle(ui, &mut self.screens.multiview, "MultiView");
            let mut vertical = self.snapshot.vertical.as_ref().is_some_and(|v| v.monitor);
            let on = self.snapshot.vertical.is_some();
            let item = MenuItem::new("Monitor vertical (9:16)").toggle(vertical);
            let response = ui
                .add_enabled_ui(on, |ui| item.show(ui))
                .inner
                .on_disabled_hover_text("Ligue a saída vertical em Configurações → Saída vertical");
            if response.clicked() {
                vertical = !vertical;
                if let Err(e) = self
                    .engine
                    .update_settings(|s| s.vertical.monitor = vertical)
                {
                    self.toasts.error(format!("Falha ao salvar: {e}"));
                }
            }
            ui.separator();
            menu_toggle(ui, &mut self.light_theme, "Tema claro");
            let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
            if MenuItem::new("Tela cheia")
                .toggle(fullscreen)
                .shortcut("F11")
                .show(ui)
                .clicked()
            {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
            }
        });
        ui.menu_button("Automação", |ui| {
            menu_spacing(ui);
            if MenuItem::new("Regras de automação…")
                .icon(Icon::Clock)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_automation();
            }
            let mut on = self.engine.automation().enabled;
            if menu_toggle(ui, &mut on, "Automação ligada").changed()
                && let Err(e) = self.engine.set_automation_enabled(on)
            {
                self.toasts.error(format!("Falha ao salvar: {e}"));
            }
        });
        ui.menu_button("Ajuda", |ui| {
            menu_spacing(ui);
            if MenuItem::new("Atalhos de teclado")
                .icon(Icon::Keyboard)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_settings(SettingsPage::Atalhos);
            }
            if MenuItem::new("Diagnóstico")
                .icon(Icon::Activity)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_settings(SettingsPage::Diagnostico);
            }
            ui.separator();
            if MenuItem::new("Sobre o Sintonia Stream")
                .icon(Icon::Info)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_settings(SettingsPage::Sobre);
            }
        });
    }

    /// Nome do preset em uso (Ctrl+S grava nele).
    fn preset_chip(&mut self, ui: &mut Ui) {
        let Some(name) = self.preset_label() else {
            return;
        };
        let path = self
            .engine
            .current_preset()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        ui.allocate_ui(egui::vec2(220.0, 24.0), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(
                    egui::Label::new(RichText::new(name).size(12.5).color(color::text_dim()))
                        .truncate(),
                )
                .on_hover_text(format!(
                    "Preset em uso: {path}\n{} salva as mudanças nele",
                    command_shortcut("S")
                ));
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                Icon::Disk.paint(ui.painter(), r, color::text_faint());
            });
        });
        ui.add_space(10.0);
    }

    /// "Tela cheia" (como no vMix): botão liga/desliga e seta com o que mostrar
    /// (Output, Preview, MultiView ou uma entrada) e onde (monitor ou janela).
    fn fullscreen_button(&mut self, ui: &mut Ui) {
        use crate::screens::ScreenSource;
        let full = self.screens.full;
        let caret = crate::widgets::icon_button(
            ui,
            Icon::ChevronDown,
            "O que mostrar e em qual tela",
            None,
        );
        let fill = full.open.then(color::info);
        if crate::widgets::labeled_button(
            ui,
            Some(Icon::Monitor),
            "Tela cheia",
            egui::vec2(118.0, 28.0),
            fill,
            true,
        )
        .on_hover_text("Manda o Output (ou o Preview, o MultiView, uma entrada) para outro monitor, projetor ou TV")
        .clicked()
        {
            self.screens.full.open = !full.open;
        }
        egui::Popup::menu(&caret)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                menu_spacing(ui);
                crate::menu::menu_header(ui, "Mostrar");
                let mut pick = |ui: &mut Ui, text: &str, src: ScreenSource| {
                    if MenuItem::new(text)
                        .selected(full.source == src)
                        .show(ui)
                        .clicked()
                    {
                        self.screens.full.source = src;
                        self.screens.full.open = true;
                        ui.close();
                    }
                };
                pick(ui, "Output", ScreenSource::Output);
                pick(ui, "Preview", ScreenSource::Preview);
                pick(ui, "MultiView", ScreenSource::MultiView);
                if self.snapshot.vertical.is_some() {
                    pick(ui, "Vertical 9:16", ScreenSource::Vertical);
                }
                let inputs: Vec<(InputId, String)> = self
                    .snapshot
                    .inputs
                    .iter()
                    .filter(|i| i.has_video || i.kind == InputKind::Title)
                    .map(|i| (i.id, format!("Entrada {} · {}", i.number, i.title)))
                    .collect();
                for (id, label) in inputs {
                    pick(ui, &label, ScreenSource::Input(id));
                }
                ui.separator();
                crate::menu::menu_header(ui, "Onde");
                let mut place = |ui: &mut Ui, text: &str, monitor: Option<usize>| {
                    if MenuItem::new(text)
                        .selected(full.monitor == monitor)
                        .show(ui)
                        .clicked()
                    {
                        self.screens.full.monitor = monitor;
                        ui.close();
                    }
                };
                place(ui, "Numa janela (duplo clique = tela cheia)", None);
                place(ui, "Monitor 1 (principal)", Some(0));
                place(ui, "Monitor 2", Some(1));
                place(ui, "Monitor 3", Some(2));
            });
    }

    /// Formato de vídeo e luzes de AO VIVO / REC (layout da direita para a esquerda).
    fn on_air_indicators(&mut self, ui: &mut Ui) {
        let recording = self.snapshot.recording.state.is_active();
        let streaming = self.snapshot.streams.iter().any(|s| s.state.is_active());
        let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
        let on_air = |active: bool| {
            if active && blink {
                color::program()
            } else if active {
                color::program().gamma_multiply(0.6)
            } else {
                color::text_faint()
            }
        };
        let text_color = |active: bool| {
            if active {
                color::text()
            } else {
                color::text_dim()
            }
        };
        indicator(ui, "REC", on_air(recording), text_color(recording));
        ui.add_space(10.0);
        self.automation_indicator(ui);
        ui.add_space(10.0);
        indicator(ui, "AO VIVO", on_air(streaming), text_color(streaming));
        ui.add_space(12.0);
        ui.label(
            RichText::new(self.engine.format().label())
                .color(color::text_dim())
                .small(),
        );
    }
}
