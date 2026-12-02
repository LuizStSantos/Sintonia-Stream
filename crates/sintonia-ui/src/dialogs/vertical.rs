//! Janela "Saída vertical (9:16)": liga a vertical, escolhe o modelo (Recorte,
//! Fundo desfocado, Fundo da marca, Esticar), os ajustes, as camadas de overlay
//! e a gravação junto. As mudanças aparecem na hora na prévia; Salvar guarda,
//! Cancelar (ou fechar) volta ao que estava.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Grid, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::core::vertical::{VerticalModel, VerticalPosition, VerticalSettings};

use super::{field_label, primary_button, secondary_button, section};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{checkbox, labeled_button, paint_frame};

/// Miniaturas dos modelos: tamanho e de quanto em quanto tempo atualizam.
const THUMB: (u32, u32) = (72, 128);
const THUMB_EVERY: Duration = Duration::from_millis(500);
const PREVIEW_W: f32 = 270.0;

pub(crate) struct VerticalDialog {
    /// Como estava ao abrir (Cancelar volta a isto).
    saved: VerticalSettings,
    draft: VerticalSettings,
    /// Último rascunho mandado para a prévia.
    shown: Option<VerticalSettings>,
    thumbs_at: Option<Instant>,
    thumbs_seq: u64,
    picker: crate::picker::Picker,
}

impl VerticalDialog {
    pub(crate) fn new(saved: VerticalSettings) -> Self {
        Self {
            draft: saved.clone(),
            saved,
            shown: None,
            thumbs_at: None,
            thumbs_seq: 0,
            picker: crate::picker::Picker::default(),
        }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        self.live_preview(app);
        self.refresh_thumbs(ctx, app);
        egui::Window::new(
            RichText::new("Saída vertical (9:16)")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-vertical"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([940.0, 0.0])
        .show(ctx, |ui| {
            // Altura do miolo pela tela (cabe em 1366×768): os ajustes rolam e a
            // prévia encolhe.
            let body_h = (ctx.content_rect().height() - 170.0).clamp(360.0, 760.0);
            let preview_h = (body_h - 50.0).min(PREVIEW_W * 16.0 / 9.0);
            let preview_w = preview_h * 9.0 / 16.0;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - PREVIEW_W - 24.0);
                    egui::ScrollArea::vertical()
                        .id_salt("vertical-ajustes-rolagem")
                        .max_height(body_h)
                        .min_scrolled_height(body_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| self.body(ui, app));
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(PREVIEW_W);
                    section(ui, "COMO FICA");
                    let (slot, _) =
                        ui.allocate_exact_size(vec2(PREVIEW_W, preview_h), Sense::hover());
                    let rect =
                        egui::Rect::from_center_size(slot.center(), vec2(preview_w, preview_h));
                    paint_frame(ui, rect, app.textures.vertical());
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, color::border()),
                        StrokeKind::Outside,
                    );
                    if app.textures.vertical().is_none() {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "Ligue a saída vertical\npara ver a prévia",
                            egui::FontId::proportional(13.0),
                            color::text_dim(),
                        );
                    }
                    ui.add_space(6.0);
                    let f = app.engine.vertical_format();
                    ui.label(
                        RichText::new(format!("Prévia ao vivo · {}×{}", f.width, f.height))
                            .size(12.0)
                            .color(color::text_dim()),
                    );
                });
            });
            super::divider(ui);
            self.footer(ui, app, &mut keep);
        });
        if !open || !keep {
            // Fechar sem salvar volta ao que estava.
            if self.shown.is_some() && self.draft != self.saved {
                let _ = app.engine.try_vertical(&app.engine.vertical());
            }
            return false;
        }
        true
    }

    /// Mostra o rascunho na prévia (sem salvar).
    fn live_preview(&mut self, app: &mut SintoniaApp) {
        if self.shown.as_ref() == Some(&self.draft) {
            return;
        }
        if let Err(e) = app.engine.try_vertical(&self.draft) {
            app.toasts.error(format!("Saída vertical: {e}"));
        }
        self.shown = Some(self.draft.clone());
    }

    fn refresh_thumbs(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) {
        if self.thumbs_at.is_some_and(|t| t.elapsed() < THUMB_EVERY) {
            return;
        }
        self.thumbs_at = Some(Instant::now());
        if let Some(frames) = app.engine.vertical_samples(&self.draft, THUMB.0, THUMB.1) {
            self.thumbs_seq += 1;
            app.textures
                .update_vertical_models(ctx, self.thumbs_seq, frames);
        }
        ctx.request_repaint_after(THUMB_EVERY);
    }

    fn body(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        checkbox(ui, &mut self.draft.enabled, "Ligar a saída vertical");
        ui.label(
            RichText::new(
                "Um 2º Output em pé, feito do mesmo Output, para Instagram, TikTok, YouTube \
                 Shorts e Kwai. Acompanha sozinho cada corte e transição.",
            )
            .size(12.0)
            .color(color::text_dim()),
        );
        if !self.draft.enabled && app.engine.is_vertical_busy() {
            ui.label(
                RichText::new("Ao salvar desligada, os destinos 9:16 e a gravação vertical param.")
                    .size(12.0)
                    .color(color::warning()),
            );
        }

        super::divider(ui);
        section(ui, "MODELO");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = (ui.available_width() - 24.0) / 4.0;
            for (i, model) in VerticalModel::ALL.into_iter().enumerate() {
                if model_card(ui, app, i, model, w, self.draft.model == model).clicked() {
                    self.draft.model = model;
                }
            }
        });

        super::divider(ui);
        section(ui, "AJUSTES DO MODELO");
        self.adjustments(ui);

        super::divider(ui);
        section(ui, "CAMADAS DE OVERLAY NA VERTICAL");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, on) in self.draft.overlays.iter_mut().enumerate() {
                let icon = if *on { Icon::Check } else { Icon::Close };
                if labeled_button(
                    ui,
                    Some(icon),
                    &format!("Camada {}", i + 1),
                    vec2(112.0, 30.0),
                    on.then(color::info),
                    true,
                )
                .on_hover_text(if *on {
                    "Aparece na vertical — clique para tirar desta saída"
                } else {
                    "Fora da vertical — clique para mostrar"
                })
                .clicked()
                {
                    *on = !*on;
                }
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Igual à gravação limpa: desmarque uma camada para ela não aparecer na \
                 vertical (ex.: um título muito largo).",
            )
            .size(12.0)
            .color(color::text_dim()),
        );

        super::divider(ui);
        section(ui, "ONDE VAI");
        let settings = app.engine.settings();
        let vertical: Vec<String> = settings
            .stream
            .destinations
            .iter()
            .enumerate()
            .filter(|(_, d)| d.format.is_vertical())
            .map(|(i, d)| d.label(i))
            .collect();
        let f = app.engine.vertical_format();
        Grid::new("vertical-onde")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(130.0)
            .show(ui, |ui| {
                field_label(ui, "Tamanho");
                ui.label(format!(
                    "{}×{} (segue o formato do projeto)",
                    f.width, f.height
                ));
                ui.end_row();
                field_label(ui, "Destinos 9:16");
                if vertical.is_empty() {
                    ui.label(
                        RichText::new(
                            "nenhum — em Transmissão, escolha Formato: Vertical 9:16 no destino",
                        )
                        .color(color::text_dim()),
                    );
                } else {
                    ui.label(vertical.join(", "));
                }
                ui.end_row();
                field_label(ui, "Gravação");
                checkbox(
                    ui,
                    &mut self.draft.record,
                    "Gravar também a vertical (2º arquivo “… vertical”)",
                );
                ui.end_row();
                field_label(ui, "Tela");
                checkbox(
                    ui,
                    &mut self.draft.monitor,
                    "Mostrar o monitor vertical ao lado do Output",
                );
                ui.end_row();
            });
    }

    fn adjustments(&mut self, ui: &mut Ui) {
        let d = &mut self.draft;
        Grid::new("vertical-ajustes")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(130.0)
            .show(ui, |ui| match d.model {
                VerticalModel::Recorte => {
                    field_label(ui, "Posição do recorte");
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("esquerda")
                                .size(12.0)
                                .color(color::text_dim()),
                        );
                        ui.add(egui::Slider::new(&mut d.crop_center, 0..=100).show_value(false));
                        ui.label(RichText::new("direita").size(12.0).color(color::text_dim()));
                        if ui.small_button("Meio").clicked() {
                            d.crop_center = 50;
                        }
                    });
                    ui.end_row();
                }
                VerticalModel::FundoDesfocado | VerticalModel::FundoDaMarca => {
                    if d.model == VerticalModel::FundoDesfocado {
                        field_label(ui, "Desfoque do fundo");
                        ui.add(egui::Slider::new(&mut d.blur, 0..=100).suffix("%"));
                        ui.end_row();
                    } else {
                        field_label(ui, "Imagem de fundo");
                        ui.horizontal(|ui| {
                            if let Some(img) = self.picker.take().and_then(|f| f.into_iter().next())
                            {
                                d.background = Some(img);
                            }
                            let name = d
                                .background
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "nenhuma (usa a cor)".into());
                            ui.label(RichText::new(name).monospace().size(12.0));
                            if ui
                                .add_enabled(!self.picker.busy(), egui::Button::new("Procurar…"))
                                .on_hover_text("O ideal é uma arte em pé de 1080×1920 (PNG ou JPG)")
                                .clicked()
                            {
                                self.picker.pick_image(ui.ctx());
                            }
                            if d.background.is_some() && ui.button("Tirar").clicked() {
                                d.background = None::<PathBuf>;
                            }
                        });
                        ui.end_row();
                        field_label(ui, "Cor (sem imagem)");
                        ui.color_edit_button_srgb(&mut d.background_color);
                        ui.end_row();
                    }
                    field_label(ui, "Escurecer o fundo");
                    ui.add(egui::Slider::new(&mut d.darken, 0..=100).suffix("%"));
                    ui.end_row();
                    field_label(ui, "Posição do vídeo");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for p in VerticalPosition::ALL {
                            if labeled_button(
                                ui,
                                None,
                                p.label(),
                                vec2(86.0, 26.0),
                                (d.position == p).then(color::program),
                                true,
                            )
                            .clicked()
                            {
                                d.position = p;
                            }
                        }
                    });
                    ui.end_row();
                }
                VerticalModel::Esticar => {
                    field_label(ui, "Sem ajustes");
                    ui.label(
                        RichText::new(
                            "O vídeo inteiro preenche a tela em pé (rostos e letras ficam finos).",
                        )
                        .color(color::text_dim()),
                    );
                    ui.end_row();
                }
            });
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(
                    "Cada destino 9:16 usa mais um encoder: com placa de vídeo quase não pesa; \
                     só no processador, conte uns 15 a 25% de CPU.",
                )
                .size(12.0)
                .color(color::text_dim()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() {
                    let draft = self.draft.clone();
                    match app.engine.update_settings(|s| s.vertical = draft) {
                        Ok(()) => {
                            self.saved = self.draft.clone();
                            app.toasts.info(if self.draft.enabled {
                                "Saída vertical salva."
                            } else {
                                "Saída vertical desligada."
                            });
                            *keep = false;
                        }
                        Err(e) => app.toasts.error(format!("Falha ao salvar: {e}")),
                    }
                }
                if secondary_button(ui, "Cancelar").clicked() {
                    *keep = false;
                }
            });
        });
    }
}

/// Cartão do modelo: miniatura com o Output de agora, nome e explicação.
fn model_card(
    ui: &mut Ui,
    app: &SintoniaApp,
    index: usize,
    model: VerticalModel,
    width: f32,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 196.0), Sense::click());
    let painter = ui.painter_at(rect.expand(1.0));
    let fill = if selected {
        color::program().gamma_multiply(0.16)
    } else if response.hovered() {
        color::border()
    } else {
        color::panel_2()
    };
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected {
                color::program()
            } else {
                color::border()
            },
        ),
        StrokeKind::Inside,
    );
    let thumb = egui::Rect::from_min_size(
        pos2(rect.center().x - THUMB.0 as f32 / 2.0, rect.min.y + 10.0),
        vec2(THUMB.0 as f32, THUMB.1 as f32),
    );
    match app.textures.vertical_model(index) {
        Some(tex) => {
            painter.image(
                tex.id(),
                thumb,
                egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            painter.rect_filled(thumb, CornerRadius::same(3), color::well());
        }
    }
    painter.text(
        pos2(rect.center().x, thumb.max.y + 14.0),
        egui::Align2::CENTER_CENTER,
        model.label(),
        theme::forte(13.0),
        color::text(),
    );
    let hint = painter.layout(
        model.hint().to_owned(),
        egui::FontId::proportional(11.0),
        color::text_dim(),
        width - 16.0,
    );
    let pos = pos2(rect.center().x - hint.size().x / 2.0, thumb.max.y + 25.0);
    painter.galley(pos, hint, color::text_dim());
    response
}
