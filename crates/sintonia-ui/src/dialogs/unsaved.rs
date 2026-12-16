//! "Salvar as mudanças?" — o mesmo comportamento no X de toda janela com
//! rascunho (Transmissão, Gravação, MultiCorder, Externa, Configurações,
//! Automação e Composer): sem mudanças fecha na hora; com mudanças pergunta.
//! O botão Cancelar e o Esc continuam descartando sem perguntar.

use egui::RichText;

use super::{primary_button, secondary_button};
use crate::theme::{self, color};

/// O que fazer depois do X (ou da resposta à pergunta).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseStep {
    /// Continua aberta.
    Open,
    /// Fecha sem salvar.
    Close,
    /// Salva e fecha (se salvar der certo).
    Save,
}

/// Cuida do X da janela `window` ("Transmissão"…). `x_clicked`: o X foi
/// clicado neste quadro; `changed`: o rascunho difere do salvo; `asking`:
/// a pergunta está aberta (guardado pela janela entre um quadro e outro).
pub(crate) fn close_step(
    ctx: &egui::Context,
    window: &str,
    x_clicked: bool,
    changed: bool,
    asking: &mut bool,
) -> CloseStep {
    if x_clicked {
        if !changed {
            return CloseStep::Close;
        }
        *asking = true;
    }
    if !*asking {
        return CloseStep::Open;
    }
    match ask(ctx, window) {
        Some(CloseStep::Save) => {
            *asking = false;
            CloseStep::Save
        }
        Some(CloseStep::Close) => {
            *asking = false;
            CloseStep::Close
        }
        Some(CloseStep::Open) => {
            *asking = false;
            CloseStep::Open
        }
        None => CloseStep::Open,
    }
}

fn ask(ctx: &egui::Context, window: &str) -> Option<CloseStep> {
    let mut answer = None;
    egui::Modal::new(egui::Id::unique(("salvar-mudancas", window))).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label(
            RichText::new("Salvar as mudanças?")
                .font(theme::titulo(17.0))
                .color(color::text()),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "{window}: há mudanças que ainda não foram salvas. Se fechar sem salvar, \
                 elas se perdem."
            ))
            .color(color::text_dim()),
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() {
                    answer = Some(CloseStep::Save);
                }
                if secondary_button(ui, "Não salvar").clicked() {
                    answer = Some(CloseStep::Close);
                }
                if secondary_button(ui, "Continuar editando").clicked() {
                    answer = Some(CloseStep::Open);
                }
            });
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(CloseStep::Open);
        }
    });
    answer
}
