//! Formato do projeto: a pergunta da primeira vez no computador (como no
//! vMix) e o "reabrir agora" depois de trocar o formato em Configurações →
//! Vídeo. O formato só vale ao abrir o programa, então trocar = reabrir.

use std::sync::atomic::Ordering;

use egui::{ComboBox, RichText, vec2};
use sintonia_engine::core::VideoFormat;

use super::{choice_card, primary_button, secondary_button};
use crate::app::SintoniaApp;
use crate::theme::{self, color};

/// Os formatos mais usados, com o "para quê" de cada um.
const CHOICES: [(VideoFormat, &str, &str); 6] = [
    (
        VideoFormat::FHD_1080P30,
        "Full HD 30p",
        "O mais usado: YouTube, Facebook, Instagram ao vivo e Twitch.",
    ),
    (
        VideoFormat::FHD_1080P60,
        "Full HD 60p",
        "Movimento mais suave (esporte, games); pede mais do computador.",
    ),
    (
        VideoFormat::FHD_1080P2997,
        "Full HD 29,97p",
        "Padrão de TV no Brasil (emissoras, SDI para switchers e gravadores).",
    ),
    (
        VideoFormat::HD_720P30,
        "HD 720p 30p",
        "Computador mais simples ou internet de upload fraca.",
    ),
    (
        VideoFormat::UHD_2160P30,
        "4K 30p",
        "Máxima definição; exige computador e placa de vídeo fortes.",
    ),
    (
        VideoFormat::VERTICAL_1080X1920_30,
        "Vertical 9:16",
        "Projeto em pé: Reels, TikTok e Shorts.",
    ),
];

impl SintoniaApp {
    /// Pede para fechar e abrir de novo (o `main` reabre o programa depois de
    /// fechar tudo direitinho). Sem confirmação: quem chama já perguntou.
    fn close_and_reopen(&mut self, ctx: &egui::Context) {
        self.relaunch.store(true, Ordering::SeqCst);
        self.close_confirmed = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Primeira vez no computador: qual o formato do projeto?
    pub(crate) fn first_run_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut choice) = self.first_run else {
            return;
        };
        let current = self.engine.format();
        let mut done = false;
        egui::Modal::new(egui::Id::unique("primeira-vez-formato")).show(ctx, |ui| {
            ui.set_width(580.0);
            ui.label(
                RichText::new("Bem-vindo ao Sintonia Stream")
                    .font(theme::titulo(18.0))
                    .color(color::text()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Qual o formato do projeto? Todas as entradas são convertidas para \
                     ele, e é nele que você grava e transmite. Dá para mudar depois em \
                     Configurações → Vídeo.",
                )
                .color(color::text_dim()),
            );
            ui.add_space(12.0);
            // Altura do cartão pelo texto mais longo (nada sai da caixa): margem
            // de cima, nome, formato, descrição quebrada e folga embaixo.
            let card_w = (ui.available_width() - 8.0) / 2.0;
            let hint_h = CHOICES
                .iter()
                .map(|(_, _, hint)| {
                    ui.painter()
                        .layout(
                            (*hint).to_owned(),
                            egui::FontId::proportional(11.0),
                            color::text_dim(),
                            card_w - 24.0,
                        )
                        .size()
                        .y
                })
                .fold(0.0, f32::max);
            let card = vec2(card_w, 9.0 + 19.0 + 18.0 + hint_h + 12.0);
            for pair in CHOICES.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (format, title, hint) in pair {
                        let label = format.label();
                        if choice_card(
                            ui,
                            card,
                            title,
                            Some(&label),
                            hint,
                            choice == *format,
                            color::accent(),
                        )
                        .clicked()
                        {
                            choice = *format;
                        }
                    }
                });
                ui.add_space(8.0);
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Outro formato:").color(color::text_dim()));
                ComboBox::from_id_salt("primeira-vez-outro-formato")
                    .width(240.0)
                    .selected_text(choice.label())
                    .show_ui(ui, |ui| {
                        for f in VideoFormat::PRESETS {
                            ui.selectable_value(&mut choice, f, f.label());
                        }
                    });
            });
            ui.add_space(10.0);
            if choice != current {
                ui.label(
                    RichText::new(
                        "O Sintonia Stream reabre sozinho no formato escolhido \
                         (leva alguns segundos).",
                    )
                    .size(12.0)
                    .color(color::text_faint()),
                );
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "Começar").clicked() {
                        done = true;
                    }
                });
            });
            // Enter = Começar (com a lista de formatos fechada).
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !egui::Popup::is_any_open(ctx) {
                done = true;
            }
        });
        if !done {
            self.first_run = Some(choice);
            return;
        }
        self.first_run = None;
        // Grava já: a pergunta não volta, mesmo que nada mais seja mudado.
        if let Err(e) = self.engine.update_settings(|s| s.video = choice) {
            self.toasts
                .error(format!("Não deu para salvar o formato do projeto: {e}"));
            return;
        }
        if choice == current {
            self.toasts
                .info(format!("Formato do projeto: {}", choice.label()));
        } else {
            tracing::info!(formato = %choice.label(), "primeira vez: reabrindo no formato escolhido");
            self.close_and_reopen(ctx);
        }
    }

    /// O formato mudou em Configurações → Vídeo: reabrir agora ou depois.
    pub(crate) fn reopen_dialog(&mut self, ctx: &egui::Context) {
        if !self.reopen_prompt {
            return;
        }
        let live = self.snapshot.recording.state.is_active()
            || self.snapshot.streams.iter().any(|s| s.state.is_active());
        let saved = self.engine.settings().video;
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("reabrir-formato")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(
                RichText::new("Reabrir no novo formato?")
                    .font(theme::titulo(17.0))
                    .color(color::text()),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "O formato do projeto ({}) vale ao abrir o Sintonia Stream. Reabrir \
                     agora leva alguns segundos; as entradas voltam se o preset abre \
                     sozinho ao iniciar.",
                    saved.label()
                ))
                .color(color::text_dim()),
            );
            if live {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Há transmissão e/ou gravação no ar: elas serão encerradas e os \
                         arquivos finalizados antes de reabrir.",
                    )
                    .color(color::warning()),
                );
            }
            if let Some(name) = self.preset_label() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "Mudanças não salvas no preset \"{name}\" se perdem (Ctrl+S salva)."
                    ))
                    .size(12.0)
                    .color(color::text_faint()),
                );
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "Reabrir agora").clicked() {
                        answer = Some(true);
                    }
                    if secondary_button(ui, "Depois").clicked() {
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
                self.reopen_prompt = false;
                tracing::info!(formato = %saved.label(), "reabrindo no novo formato");
                self.close_and_reopen(ctx);
            }
            Some(false) => {
                self.reopen_prompt = false;
                self.toasts
                    .info("O novo formato de vídeo vale ao reabrir o Sintonia Stream.");
            }
            None => {}
        }
    }
}
