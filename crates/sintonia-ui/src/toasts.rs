//! Notificações temporárias no canto da tela.

use std::time::{Duration, Instant};

use egui::{Align2, Frame, Margin, RichText, Stroke};

use crate::theme::color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToastKind {
    Info,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    until: Instant,
}

#[derive(Default)]
pub(crate) struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub(crate) fn info(&mut self, text: impl Into<String>) {
        self.push(text.into(), ToastKind::Info, Duration::from_secs(4));
    }

    /// Informação que não pode passar batido (ex.: dada logo ao abrir o
    /// programa, quando o operador ainda está olhando para outro lugar).
    pub(crate) fn notice(&mut self, text: impl Into<String>) {
        let text = text.into();
        tracing::info!("{text}");
        self.push(text, ToastKind::Info, Duration::from_secs(8));
    }

    pub(crate) fn error(&mut self, text: impl Into<String>) {
        let text = text.into();
        tracing::warn!("{text}");
        self.push(text, ToastKind::Error, Duration::from_secs(8));
    }

    fn push(&mut self, text: String, kind: ToastKind, ttl: Duration) {
        self.items.retain(|t| t.text != text);
        self.items.push(Toast {
            text,
            kind,
            until: Instant::now() + ttl,
        });
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.items.retain(|t| t.until > now);
        if self.items.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("sintonia-toasts"))
            .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -56.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                for toast in &self.items {
                    let accent = match toast.kind {
                        ToastKind::Info => color::preview(),
                        ToastKind::Error => color::program(),
                    };
                    // Fundo do tema (no claro, o fundo escuro fixo deixava o
                    // texto escuro ilegível).
                    Frame::new()
                        .fill(color::panel_2())
                        .stroke(Stroke::new(1.0, accent))
                        .inner_margin(Margin::symmetric(10, 6))
                        .corner_radius(3)
                        .show(ui, |ui| {
                            ui.label(RichText::new(&toast.text).color(color::text()));
                        });
                    ui.add_space(4.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}
