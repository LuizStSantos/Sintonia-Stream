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
    fn brand_mark(&self, ui: &mut Ui, size: f32, name: bool) {
        ui.horizontal(|ui| {
            if let Some(texture) = &self.brand {
                ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::Vec2::splat(size))
                        .corner_radius(size * 0.22),
                );
            }
            if !name {
                return;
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
        let fit = self.top_bar_fit(ui);
        ui.horizontal(|ui| {
            self.brand_mark(ui, 34.0, fit < TopFit::Brand);
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.on_air_indicators(ui, fit);
                ui.add_space(if fit < TopFit::Compact { 14.0 } else { 8.0 });
                self.fullscreen_button(ui, fit < TopFit::Compact);
                ui.add_space(12.0);
                if fit == TopFit::Full {
                    self.preset_chip(ui);
                }
                // MenuBar de verdade: com um menu aberto, passar o mouse troca de menu.
                egui::MenuBar::new()
                    .style(|style: &mut egui::Style| {
                        egui::containers::menu::menu_style(style);
                        style.spacing.button_padding = egui::vec2(10.0, 5.0);
                        style.spacing.item_spacing.x = 2.0;
                    })
                    .ui(ui, |ui| {
                        let start = ui.cursor().min.x;
                        self.menus(ui);
                        self.menus_width = ui.cursor().min.x - start;
                    });
            });
        });
    }

    /// Quanto do canto direito cabe ao lado dos menus. Janela estreita (monitor
    /// em pé, tela pequena): primeiro some o nome do preset, depois a Tela cheia
    /// vira só ícone e o formato sai, depois a marca fica só com o ícone e, por
    /// fim, AO VIVO/REC ficam só com a luz.
    fn top_bar_fit(&self, ui: &Ui) -> TopFit {
        let painter = ui.painter();
        let width = |text: &str, font: egui::FontId| {
            painter
                .layout_no_wrap(text.to_owned(), font, color::text())
                .size()
                .x
        };
        let light = egui::FontId::proportional(12.5);
        let auto = self.engine.automation_status().enabled;
        let lights = if auto { 3.0 } else { 2.0 };
        // Luz (12) + 5 de folga, com 10 entre elas.
        let dots = lights * 17.0 + (lights - 1.0) * 10.0;
        let mut labels = width("REC", light.clone()) + width("AO VIVO", light.clone());
        if auto {
            labels += width("AUTO", light);
        }
        let format = 12.0
            + width(
                &self.engine.format().label(),
                egui::TextStyle::Small.resolve(ui.style()),
            );
        let spacing = ui.spacing().item_spacing.x;
        // Tela cheia: seta (26) + botão (118 com texto, 34 só ícone).
        let full_screen = 26.0 + spacing + 118.0;
        let full_screen_icon = 26.0 + spacing + 34.0;
        let preset = if self.preset_label().is_some() {
            230.0 + spacing
        } else {
            0.0
        };
        let brand_name = {
            let title = width("Sintonia", crate::theme::titulo(34.0 * 0.48));
            title + spacing
        };
        let room = ui.available_width() - 34.0 - 10.0 - self.menus_width - 8.0;
        let need_full = dots + labels + format + 14.0 + full_screen + 12.0 + preset;
        let need_no_preset = need_full - preset;
        let need_compact = dots + labels + 8.0 + full_screen_icon + 12.0;
        let with_name = room - brand_name;
        if with_name >= need_full {
            TopFit::Full
        } else if with_name >= need_no_preset {
            TopFit::NoPreset
        } else if with_name >= need_compact {
            TopFit::Compact
        } else if room >= need_compact {
            TopFit::Brand
        } else {
            TopFit::Dots
        }
    }

    fn menus(&mut self, ui: &mut Ui) {
        ui.menu_button("Presets", |ui| {
            menu_spacing(ui);
            self.preset_menu(ui);
        });
        // Sem submenu: um clique abre Configurações → Geral (as outras páginas,
        // inclusive a Saída vertical, ficam na lateral da janela).
        if ui
            .button("Configurações")
            .on_hover_text("Configurações gerais, vídeo, áudio, saída vertical, transições…")
            .clicked()
        {
            self.open_settings(SettingsPage::Geral);
        }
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
            if MenuItem::new("Composer")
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
            let busy = self
                .snapshot
                .mixer
                .overlays
                .iter()
                .any(|o| o.is_busy() && !o.locked);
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
            if MenuItem::new("Esta janela em tela cheia")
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
            if let Some(dir) = self.logs_dir.clone()
                && MenuItem::new("Abrir pasta de logs")
                    .icon(Icon::Folder)
                    .show(ui)
                    .on_hover_text("Registros de cada dia e relatórios de travamento")
                    .clicked()
            {
                ui.close();
                let _ = std::fs::create_dir_all(&dir);
                crate::platform::open_folder(&dir);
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
        // Nome e pasta em linhas separadas (o caminho inteiro numa linha só
        // passava da tela); pasta comprida mostra só o fim.
        let (file, folder) = self
            .engine
            .current_preset()
            .map(|p| {
                let file = p
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let folder = p.parent().map(|d| short_path(d, 56)).unwrap_or_default();
                (file, folder)
            })
            .unwrap_or_default();
        ui.allocate_ui(egui::vec2(220.0, 24.0), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(
                    egui::Label::new(RichText::new(name).size(12.5).color(color::text_dim()))
                        .truncate(),
                )
                .on_hover_text(format!(
                    "Preset em uso: {file}\nPasta: {folder}\n{} salva as mudanças nele",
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
    fn fullscreen_button(&mut self, ui: &mut Ui, label: bool) {
        use crate::screens::ScreenSource;
        let full = self.screens.full.clone();
        let caret = crate::widgets::icon_button(
            ui,
            Icon::ChevronDown,
            "O que mostrar e em qual tela",
            None,
        );
        let fill = full.open.then(color::info);
        let (text, size) = if label {
            ("Tela cheia", egui::vec2(118.0, 28.0))
        } else {
            ("", egui::vec2(34.0, 28.0))
        };
        if crate::widgets::labeled_button(ui, Some(Icon::Monitor), text, size, fill, true)
        .on_hover_text("Tela cheia: manda o Output (ou o Preview, o MultiView, uma entrada) para outro monitor, projetor ou TV")
        .clicked()
        {
            self.screens.full.open = !full.open;
        }
        let inputs: Vec<(InputId, String)> = self
            .snapshot
            .inputs
            .iter()
            .filter(|i| i.has_video || i.kind == InputKind::Title)
            .map(|i| {
                // Nome comprido não alarga o menu além da tela.
                let title: String = if i.title.chars().count() > 40 {
                    i.title.chars().take(39).chain(['…']).collect()
                } else {
                    i.title.clone()
                };
                (i.id, format!("Entrada {} · {title}", i.number))
            })
            .collect();
        let vertical = self.snapshot.vertical.is_some();
        let place = self.screens.place_label();
        egui::Popup::menu(&caret)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                menu_spacing(ui);
                crate::menu::menu_header(ui, "Mostrar");
                let mut picked = None;
                let mut pick = |ui: &mut Ui, text: &str, src: ScreenSource| {
                    if MenuItem::new(text)
                        .selected(full.source == src)
                        .show(ui)
                        .clicked()
                    {
                        picked = Some(src);
                        ui.close();
                    }
                };
                pick(ui, "Output", ScreenSource::Output);
                pick(ui, "Preview", ScreenSource::Preview);
                pick(ui, "MultiView", ScreenSource::MultiView);
                if vertical {
                    pick(ui, "Vertical 9:16", ScreenSource::Vertical);
                }
                // Muitas entradas: a lista rola, para "Onde" continuar à vista.
                let max_h = (ui.ctx().content_rect().height() - 260.0).max(150.0);
                egui::ScrollArea::vertical()
                    .id_salt("tela-cheia-entradas")
                    .max_height(max_h)
                    .show(ui, |ui| {
                        for (id, label) in &inputs {
                            pick(ui, label, ScreenSource::Input(*id));
                        }
                    });
                if let Some(src) = picked {
                    self.screens.full.source = src;
                    self.screens.full.open = true;
                }
                ui.separator();
                crate::menu::menu_header(ui, "Onde");
                if MenuItem::new(&place)
                    .icon(Icon::Gear)
                    .show(ui)
                    .on_hover_text(
                        "Escolher o monitor e abrir sozinha ao iniciar: Configurações → Tela cheia",
                    )
                    .clicked()
                {
                    ui.close();
                    self.open_settings(crate::dialogs::SettingsPage::TelaCheia);
                }
            });
    }

    /// Formato de vídeo e luzes de AO VIVO / REC (layout da direita para a esquerda).
    fn on_air_indicators(&mut self, ui: &mut Ui, fit: TopFit) {
        let labels = fit < TopFit::Dots;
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
        let light = |ui: &mut Ui, name: &str, active: bool| {
            let text = if labels { name } else { "" };
            let resp = indicator(ui, text, on_air(active), text_color(active));
            if !labels {
                resp.on_hover_text(name);
            }
        };
        light(ui, "REC", recording);
        ui.add_space(10.0);
        self.automation_indicator(ui, labels);
        light(ui, "AO VIVO", streaming);
        if fit < TopFit::Compact {
            ui.add_space(12.0);
            ui.label(
                RichText::new(self.engine.format().label())
                    .color(color::text_dim())
                    .small(),
            );
        }
    }
}

/// O que cabe no canto direito da barra de cima (do mais completo ao mais
/// enxuto); ver `top_bar_fit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TopFit {
    /// Tudo, com o nome do preset.
    Full,
    /// Sem o nome do preset.
    NoPreset,
    /// Tela cheia só com o ícone e sem o formato.
    Compact,
    /// A marca também fica só com o ícone.
    Brand,
    /// AO VIVO/REC também ficam só com a luz.
    Dots,
}

/// Caminho curto para dicas: as últimas pastas que cabem em `max` letras,
/// com "…" no começo ("…/Projetos/Jornal da Noite").
fn short_path(dir: &std::path::Path, max: usize) -> String {
    let full = dir.display().to_string();
    if full.chars().count() <= max {
        return full;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let mut parts: Vec<String> = Vec::new();
    let mut len = 1;
    for c in dir.components().rev() {
        let name = c.as_os_str().to_string_lossy().into_owned();
        let add = name.chars().count() + 1;
        if !parts.is_empty() && len + add > max {
            break;
        }
        len += add;
        parts.push(name);
    }
    parts.reverse();
    format!("…{sep}{}", parts.join(&sep.to_string()))
}

#[cfg(test)]
mod tests {
    use super::short_path;

    #[test]
    fn long_folders_keep_the_end() {
        let short = std::path::Path::new("/home/op/Presets");
        assert_eq!(short_path(short, 56), "/home/op/Presets");
        let long = std::path::Path::new(
            "/home/operador/Documentos/Emissora/Produção/2026/Dezembro/Jornal da Noite",
        );
        let text = short_path(long, 40);
        assert!(text.starts_with('…'), "{text}");
        assert!(text.ends_with("Jornal da Noite"), "{text}");
        assert!(text.chars().count() <= 41, "{text}");
    }
}
