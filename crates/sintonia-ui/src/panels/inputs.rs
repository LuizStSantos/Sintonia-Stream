//! Lista de entradas: caixas no modelo do vMix (miniatura, tally e duas fileiras
//! de botões: Fechar/Quick Play/Cut/Loop e camadas 1–4/Áudio/Monitor/Propriedades).

use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};
use sintonia_engine::core::InputId;
use sintonia_engine::core::overlay::OVERLAY_CHANNELS;
use sintonia_engine::core::state::{InputInfo, InputKind, PlaybackState};
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::menu::{MenuItem, menu_header, menu_spacing, menu_toggle};
use crate::theme::color;
use crate::widgets::{paint_frame, paint_horizontal_meter};

/// Largura padrão da caixa de entrada; encolhe até `MIN_BOX_W` para caber sem rolar.
/// Mixer de áudio ao lado das entradas: largura padrão, mínima e máxima.
const MIXER_DEFAULT_W: f32 = 430.0;
const MIXER_MIN_W: f32 = 200.0;
const MIXER_MAX_W: f32 = 900.0;
const BOX_W: f32 = 230.0;
const MIN_BOX_W: f32 = 190.0;
const BOX_GAP: f32 = 6.0;
const HEADER_H: f32 = 22.0;
/// Altura de cada fileira de botões, espaço entre eles e margem da caixa.
const ROW_H: f32 = 22.0;
const GAP: f32 = 2.0;
const PAD: f32 = 3.0;
const LAYER_W: f32 = 22.0;
const SMALL_W: f32 = 24.0;

fn box_height(w: f32) -> f32 {
    HEADER_H + w * 9.0 / 16.0 + PAD + ROW_H + GAP + ROW_H + PAD
}

/// Aparência de um botão da caixa.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Look {
    Normal,
    /// Ligado: preenchido com a cor.
    On(Color32),
    /// Sem efeito para esta entrada (ex.: Loop numa câmera).
    Disabled,
    /// Ligado, mas meio fosco e sem clique (camada de overlay travada).
    Faded(Color32),
}

/// O que aparece no botão: texto (com versão curta se não couber) ou ícone.
#[derive(Debug, Clone, Copy)]
enum Face<'a> {
    Text(&'a str, &'a str),
    Icon(Icon),
    /// Texto se couber; senão o ícone.
    TextOrIcon(&'a str, Icon),
}

/// Botão compacto desenhado na caixa (texto sempre cabe: troca pela versão curta).
fn tile_button(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    face: Face<'_>,
    look: Look,
) -> egui::Response {
    let inert = matches!(look, Look::Disabled | Look::Faded(_));
    let sense = if inert {
        Sense::hover()
    } else {
        Sense::click()
    };
    let response = ui.interact(rect, id, sense);
    let hovered = response.hovered() && !inert;
    let (fill, stroke, fg) = match look {
        Look::Faded(c) => (
            c.gamma_multiply(0.4),
            c.gamma_multiply(0.6),
            color::on_color().gamma_multiply(0.75),
        ),
        Look::On(c) => (
            if hovered { c.gamma_multiply(0.85) } else { c },
            c,
            color::on_color(),
        ),
        Look::Disabled => (color::button(), color::border(), color::text_faint()),
        Look::Normal => (
            if hovered {
                color::button_hover()
            } else {
                color::button()
            },
            color::border(),
            color::text(),
        ),
    };
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect(
        rect,
        CornerRadius::same(3),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let font = FontId::proportional(11.5);
    let avail = rect.width() - 6.0;
    let fits = |t: &str| {
        painter
            .layout_no_wrap(t.to_owned(), font.clone(), fg)
            .size()
            .x
            <= avail
    };
    let icon_rect = Rect::from_center_size(rect.center(), egui::Vec2::splat(13.0));
    match face {
        Face::Text(full, short) => {
            let text = if fits(full) { full } else { short };
            crate::widgets::paint_fit_text(
                &painter,
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                font,
                fg,
                avail,
            );
        }
        Face::TextOrIcon(text, icon) if fits(text) => {
            painter.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
            let _ = icon;
        }
        Face::TextOrIcon(_, icon) | Face::Icon(icon) => icon.paint(&painter, icon_rect, fg),
    }
    response
}

/// Maior largura de caixa (entre `MIN_BOX_W` e `BOX_W`) em que todas as entradas
/// cabem na área visível; se nem a mínima couber, a área rola.
fn fit_box_width(avail: egui::Vec2, n: usize) -> f32 {
    let mut w = BOX_W;
    while w > MIN_BOX_W {
        let cols = ((avail.x + BOX_GAP) / (w + BOX_GAP)).floor().max(1.0) as usize;
        let rows = n.div_ceil(cols);
        let h = rows as f32 * (box_height(w) + BOX_GAP) - BOX_GAP;
        if h <= avail.y {
            return w;
        }
        w -= 2.0;
    }
    MIN_BOX_W
}

impl SintoniaApp {
    pub(crate) fn inputs_area(&mut self, ui: &mut Ui) {
        let mixer_frame = egui::Frame::new()
            .fill(color::panel())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(6));
        if self.show_audio_mixer && self.mixer_collapsed {
            egui::Panel::right("audio_mixer_min")
                .exact_size(54.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(mixer_frame)
                .show(ui, |ui| self.audio_mixer_collapsed(ui));
        }
        let mut mixer_edge = None;
        if self.show_audio_mixer && !self.mixer_collapsed {
            // Janela estreita: o mixer não passa de 45% da área (as entradas
            // precisam de espaço). A largura escolhida fica guardada à parte e
            // volta quando a janela alarga (a do egui ficaria presa na cortada).
            let max = (ui.available_width() * 0.45).clamp(MIXER_MIN_W, MIXER_MAX_W);
            let w = self
                .mixer_width
                .unwrap_or(MIXER_DEFAULT_W)
                .clamp(MIXER_MIN_W, max);
            let panel = egui::Panel::right("audio_mixer")
                .exact_size(w)
                .resizable(false)
                .show_separator_line(false)
                .frame(mixer_frame)
                .show(ui, |ui| self.audio_mixer(ui));
            mixer_edge = Some((panel.response.rect, max));
        }
        // Categorias (como no vMix): Todas, as 6 cores e a busca.
        egui::Panel::left("categorias_entradas")
            .exact_size(super::categories::STRIP_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if self.locked {
                    ui.disable();
                }
                self.category_strip(ui);
            });
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.locked {
                ui.disable();
            }
            let all = self.snapshot.inputs.clone();
            let inputs: Vec<InputInfo> = all
                .iter()
                .filter(|i| self.input_filter.shows(i))
                .cloned()
                .collect();
            self.input_search_row(ui, inputs.len());
            if inputs.is_empty() && !all.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(self.empty_filter_text())
                            .color(color::text_dim())
                            .size(14.0),
                    );
                });
                return;
            }
            if inputs.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(
                            "Nenhuma entrada.\nClique em \"Adicionar Entrada\" ou arraste arquivos de vídeo, imagem ou áudio para cá.",
                        )
                        .color(color::text_dim())
                        .size(14.0),
                    );
                });
                return;
            }
            let box_w = fit_box_width(ui.available_size(), inputs.len());
            // Barra de rolagem sólida: quando há mais entradas do que cabem, a barra
            // fica visível (a flutuante só aparecia com o mouse em cima e a fileira
            // de baixo parecia cortada).
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(BOX_GAP, BOX_GAP);
                        for info in &inputs {
                            if info.collapsed {
                                self.collapsed_box(ui, info, box_w);
                            } else {
                                self.input_box(ui, info, box_w);
                            }
                        }
                    });
                });
        });
        // Depois das entradas, para a divisória ficar por cima delas.
        if let Some((rect, max)) = mixer_edge {
            self.mixer_splitter(ui, rect, max);
        }
    }

    /// Divisória entre as entradas e o mixer de áudio: arrastar muda a largura
    /// do mixer; duplo clique volta à padrão.
    fn mixer_splitter(&mut self, ui: &mut Ui, mixer: Rect, max: f32) {
        let x = mixer.left() - 3.0;
        let rect = Rect::from_x_y_ranges((x - 4.0)..=(x + 4.0), mixer.y_range());
        let response = ui
            .interact(
                rect,
                egui::Id::unique("divisoria-mixer"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text("Arraste para mudar a largura do mixer · duplo clique: padrão");
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            self.mixer_width = Some((mixer.right() - pointer.x).clamp(MIXER_MIN_W, max));
            self.mixer_dragging = true;
        }
        if response.drag_stopped() {
            self.mixer_dragging = false;
        }
        if response.double_clicked() {
            self.mixer_width = None;
        }
        if response.hovered() || response.dragged() {
            ui.painter().vline(
                x,
                mixer.y_range().shrink(6.0),
                Stroke::new(2.0, color::accent()),
            );
        }
    }

    /// Destino de arrastar: soltar outra entrada aqui a põe neste número (como
    /// no vMix). Marca a caixa enquanto uma entrada passa por cima.
    fn drop_target(&mut self, ui: &Ui, rect: Rect, target: &egui::Response, info: &InputInfo) {
        let dragging = egui::DragAndDrop::payload::<InputId>(ui.ctx()).map(|p| *p);
        if let Some(from) = dragging
            && from != info.id
            && target.contains_pointer()
        {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("arrastar-entrada"),
            ));
            painter.rect_stroke(
                rect.expand(3.0),
                CornerRadius::same(4),
                Stroke::new(2.5, color::accent()),
                StrokeKind::Outside,
            );
            painter.rect_filled(
                Rect::from_min_size(rect.min - vec2(5.0, 0.0), vec2(3.0, rect.height())),
                CornerRadius::same(2),
                color::accent(),
            );
        }
        if let Some(from) = target.dnd_release_payload::<InputId>()
            && *from != info.id
        {
            self.engine.move_input(*from, info.number.saturating_sub(1));
        }
    }

    /// Enquanto arrasta: o nome da entrada acompanha o mouse.
    pub(crate) fn drag_ghost(&self, ctx: &egui::Context) {
        let Some(id) = egui::DragAndDrop::payload::<InputId>(ctx).map(|p| *p) else {
            return;
        };
        let Some(pos) = ctx.pointer_latest_pos() else {
            return;
        };
        let label = self.input_label(Some(id));
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("arrastar-fantasma"),
        ));
        let galley = painter.layout_no_wrap(
            format!("Mover: {label}"),
            crate::theme::forte(13.0),
            color::on_color(),
        );
        let r = Rect::from_min_size(pos + vec2(14.0, 10.0), galley.size() + vec2(16.0, 10.0));
        painter.rect_filled(r, CornerRadius::same(6), color::accent());
        painter.galley(r.min + vec2(8.0, 5.0), galley, color::on_color());
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    /// Caixa recolhida (botão direito no título): estreita, só número, nome e áudio.
    fn collapsed_box(&mut self, ui: &mut Ui, info: &InputInfo, box_w: f32) {
        let w = (box_w * 0.42).max(88.0);
        let size = vec2(w, box_height(box_w));
        let (rect, target) = ui.allocate_exact_size(size, Sense::hover());
        let mixer = &self.snapshot.mixer;
        let tally = if mixer.program == Some(info.id) {
            Some(color::program())
        } else if mixer.preview == Some(info.id) {
            Some(color::preview())
        } else {
            None
        };
        let painter = ui.painter_at(rect.expand(2.0));
        painter.rect_filled(rect, CornerRadius::same(2), color::panel());
        let header = Rect::from_min_size(rect.min, vec2(w, HEADER_H));
        let header_response = ui.interact(
            header,
            ui.scope_id().with(("header", info.id.raw())),
            Sense::click(),
        );
        painter.rect_filled(
            header,
            CornerRadius::ZERO,
            tally.unwrap_or(color::panel_2()),
        );
        // Categoria: faixa da cor dela na esquerda da caixa.
        if let Some(c) = info.category {
            painter.rect_filled(
                Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                CornerRadius::ZERO,
                color::category(usize::from(c)),
            );
        }
        let fg = if tally.is_some() {
            color::on_color()
        } else {
            color::text()
        };
        painter.text(
            pos2(header.min.x + 8.0, header.center().y),
            Align2::LEFT_CENTER,
            info.number.to_string(),
            crate::theme::forte(13.0),
            fg,
        );
        let kind_icon = crate::icons::kind_icon(info.kind);
        kind_icon.paint(
            &painter,
            Rect::from_center_size(
                pos2(header.max.x - 13.0, header.center().y),
                egui::Vec2::splat(14.0),
            ),
            fg,
        );
        if header_response
            .on_hover_text("Botão direito: abrir a caixa")
            .secondary_clicked()
        {
            self.engine.set_input_collapsed(info.id, false);
        }
        // Corpo: clique = Preview; arrastar = mudar de lugar.
        let body = Rect::from_min_max(pos2(rect.min.x, header.max.y), rect.max);
        let response = ui.interact(
            body,
            ui.scope_id().with(("thumb", info.id.raw())),
            Sense::click_and_drag(),
        );
        response.dnd_set_drag_payload(info.id);
        kind_icon.paint(
            &painter,
            Rect::from_center_size(
                pos2(body.center().x, body.min.y + body.height() * 0.32),
                egui::Vec2::splat(30.0),
            ),
            color::text_dim(),
        );
        let title = crate::widgets::fit_text(
            &painter,
            info.title.clone(),
            FontId::proportional(12.0),
            color::text(),
            w - 10.0,
        );
        painter.galley(
            pos2(
                body.center().x - title.size().x / 2.0,
                body.min.y + body.height() * 0.55,
            ),
            title,
            color::text(),
        );
        if response.clicked()
            && let Err(e) = self.engine.click_input(info.id)
        {
            self.toasts.error(format!("Overlay: {e}"));
        }
        response
            .on_hover_text(format!(
                "{} (recolhida)\nClique: {} · Arrastar: mudar de lugar · Botão direito no \
                 título: abrir",
                info.title,
                click_hint(info)
            ))
            .context_menu(|ui| self.input_context_menu(ui, info));
        // Botão de áudio embaixo (o que mais se usa em entradas recolhidas).
        let btn = Rect::from_min_size(
            pos2(rect.min.x + PAD, rect.max.y - PAD - ROW_H),
            vec2(w - 2.0 * PAD, ROW_H),
        );
        let id = ui.scope_id().with(("recolhida", info.id.raw()));
        let (face, look) = if !info.has_audio {
            (Face::TextOrIcon("Áudio", Icon::Speaker), Look::Disabled)
        } else if info.muted {
            (
                Face::TextOrIcon("Mudo", Icon::SpeakerMute),
                Look::On(color::program()),
            )
        } else {
            (
                Face::TextOrIcon("Áudio", Icon::Speaker),
                Look::On(color::preview()),
            )
        };
        if tile_button(ui, btn, id, face, look).clicked() && info.has_audio {
            let _ = self.engine.set_muted(info.id, !info.muted);
        }
        let border = match tally {
            Some(c) => Stroke::new(2.0, c),
            None => Stroke::new(1.0, color::border()),
        };
        painter.rect_stroke(rect, CornerRadius::same(2), border, StrokeKind::Outside);
        self.drop_target(ui, rect, &target, info);
    }

    fn input_box(&mut self, ui: &mut Ui, info: &InputInfo, box_w: f32) {
        let thumb_h = box_w * 9.0 / 16.0;
        let size = vec2(box_w, box_height(box_w));
        let (rect, target) = ui.allocate_exact_size(size, Sense::hover());
        let mixer = &self.snapshot.mixer;
        let on_program = mixer.program == Some(info.id);
        let on_preview = mixer.preview == Some(info.id);
        let tally = if on_program {
            Some(color::program())
        } else if on_preview {
            Some(color::preview())
        } else {
            None
        };

        let painter = ui.painter_at(rect.expand(2.0));
        painter.rect_filled(rect, CornerRadius::same(2), color::panel());

        // ---- cabeçalho: número + título
        let header = Rect::from_min_size(rect.min, vec2(box_w, HEADER_H));
        let header_response = ui.interact(
            header,
            ui.scope_id().with(("header", info.id.raw())),
            Sense::click(),
        );
        let header_response =
            header_response.on_hover_text("Duplo clique: renomear · Botão direito: recolher");
        if header_response.double_clicked() {
            self.renaming = Some((info.id, info.title.clone()));
        }
        // Como no vMix: botão direito no título recolhe a caixa.
        if header_response.secondary_clicked() {
            self.engine.set_input_collapsed(info.id, true);
        }
        painter.rect_filled(
            header,
            CornerRadius::ZERO,
            tally.unwrap_or(color::panel_2()),
        );
        let num_rect = Rect::from_min_size(header.min, vec2(26.0, HEADER_H));
        painter.rect_filled(num_rect, CornerRadius::ZERO, Color32::from_black_alpha(70));
        painter.text(
            num_rect.center(),
            Align2::CENTER_CENTER,
            info.number.to_string(),
            crate::theme::forte(13.0),
            if tally.is_some() {
                color::on_color()
            } else {
                color::text()
            },
        );
        let kind_icon = crate::icons::kind_icon(info.kind);
        let header_fg = if tally.is_some() {
            color::on_color()
        } else {
            color::text()
        };
        kind_icon.paint(
            &painter,
            Rect::from_center_size(
                pos2(header.max.x - 13.0, header.center().y),
                egui::Vec2::splat(14.0),
            ),
            header_fg,
        );
        // Título cortado com "…" antes do ícone do tipo (nunca por cima dele).
        let title_galley = crate::widgets::fit_text(
            &painter,
            info.title.clone(),
            FontId::proportional(12.5),
            header_fg,
            box_w - 26.0 - 6.0 - 28.0,
        );
        painter.galley(
            pos2(
                num_rect.max.x + 6.0,
                header.center().y - title_galley.size().y / 2.0,
            ),
            title_galley,
            header_fg,
        );

        // ---- miniatura
        let thumb = Rect::from_min_size(pos2(rect.min.x, header.max.y), vec2(box_w, thumb_h));
        // Clique = Preview; arrastar a imagem sobre outra entrada = trocar de lugar.
        let response = ui.interact(
            thumb,
            ui.scope_id().with(("thumb", info.id.raw())),
            Sense::click_and_drag(),
        );
        response.dnd_set_drag_payload(info.id);
        // Só áudio (arquivo de música, microfone, tom): ícone no lugar da imagem.
        let audio_only = matches!(info.kind, InputKind::Audio | InputKind::AudioDevice)
            || (info.kind == InputKind::Generator && info.has_audio && !info.has_video);
        if audio_only {
            painter.rect_filled(thumb, CornerRadius::ZERO, color::audio_only_thumb());
            let icon = if info.kind == InputKind::Generator {
                Icon::Music
            } else {
                kind_icon
            };
            icon.paint(
                &painter,
                Rect::from_center_size(thumb.center(), egui::Vec2::splat(52.0)),
                color::text_dim(),
            );
        } else {
            paint_frame(ui, thumb, self.textures.thumb(info.id));
        }
        self.thumb_overlays(ui, thumb, info);
        if response.hovered() {
            painter.rect_stroke(
                thumb,
                CornerRadius::ZERO,
                Stroke::new(1.0, Color32::from_white_alpha(90)),
                StrokeKind::Inside,
            );
        }
        if response.clicked()
            && let Err(e) = self.engine.click_input(info.id)
        {
            self.toasts.error(format!("Overlay: {e}"));
        }
        if response.double_clicked() {
            if info.kind == InputKind::Title {
                self.open_title_editor(info.id);
            } else {
                let _ = self.engine.toggle_play(info.id);
            }
        }
        let origin = match &info.device {
            Some(device) => format!("{} — {device}", info.kind.label()),
            None => info.path.display().to_string(),
        };
        let audio_note = match info.audio_from.and_then(|id| self.input_title(id)) {
            Some(t) => format!("\nÁudio de: {t}"),
            None if info.layers_audio => "\nSom: das entradas do modelo".to_owned(),
            None => String::new(),
        };
        let double = if info.kind == InputKind::Title {
            " · Duplo clique: Editor de título"
        } else if info.kind.is_live() {
            ""
        } else {
            " · Duplo clique: tocar/pausar"
        };
        let gestures = format!(
            "Clique: {}{double} · Arrastar: mudar de lugar · Botão direito: opções",
            click_hint(info)
        );
        response
            .on_hover_text(format!("{origin}{audio_note}\n{gestures}"))
            .context_menu(|ui| self.input_context_menu(ui, info));

        // ---- duas fileiras de botões (modelo do vMix)
        let id = ui.scope_id().with(("botoes", info.id.raw()));
        let row1 = Rect::from_min_size(
            pos2(rect.min.x + PAD, thumb.max.y + PAD),
            vec2(box_w - 2.0 * PAD, ROW_H),
        );
        let row2 = row1.translate(vec2(0.0, ROW_H + GAP));
        self.action_row(ui, row1, id, info);
        self.layer_row(ui, row2, id, info);

        // ---- moldura com tally
        let border = match tally {
            Some(c) => Stroke::new(2.0, c),
            None => Stroke::new(1.0, color::border()),
        };
        painter.rect_stroke(rect, CornerRadius::same(2), border, StrokeKind::Outside);
        self.drop_target(ui, rect, &target, info);
    }

    /// Fileira de cima: Fechar | Quick Play | Cut | Loop.
    fn action_row(&mut self, ui: &mut Ui, row: Rect, id: egui::Id, info: &InputInfo) {
        // "Quick Play" é o texto mais longo: ganha mais espaço que os outros.
        const WEIGHTS: [f32; 4] = [1.0, 1.5, 0.8, 0.9];
        let unit = (row.width() - 3.0 * GAP) / WEIGHTS.iter().sum::<f32>();
        let cell = |i: usize| {
            let x: f32 = WEIGHTS[..i].iter().map(|w| w * unit + GAP).sum();
            Rect::from_min_size(
                row.min + vec2(x, 0.0),
                vec2(WEIGHTS[i] * unit, row.height()),
            )
        };
        if tile_button(
            ui,
            cell(0),
            id.with(0),
            Face::Text("Fechar", "X"),
            Look::Normal,
        )
        .on_hover_text("Fechar esta entrada")
        .clicked()
            && let Err(e) = self.engine.remove_input(info.id)
        {
            self.toasts.error(format!("Não fechou: {e}"));
        }
        if tile_button(
            ui,
            cell(1),
            id.with(1),
            Face::Text("Quick Play", "QP"),
            Look::Normal,
        )
        .on_hover_text("Quick Play: transição desta entrada para o Output")
        .clicked()
        {
            self.engine.quick_play_input(info.id);
        }
        if tile_button(
            ui,
            cell(2),
            id.with(2),
            Face::Text("Cut", "Cut"),
            Look::Normal,
        )
        .on_hover_text("Corta esta entrada direto para o Output")
        .clicked()
        {
            self.engine.cut_input(info.id);
        }
        let loop_look = if !info.kind.has_timeline() {
            Look::Disabled
        } else if info.looping {
            Look::On(color::warning())
        } else {
            Look::Normal
        };
        let loop_tip = if info.kind.has_timeline() {
            "Repetir (loop): volta ao início quando acaba"
        } else {
            "Loop não se aplica a esta entrada"
        };
        if tile_button(
            ui,
            cell(3),
            id.with(3),
            Face::Text("Loop", "Loop"),
            loop_look,
        )
        .on_hover_text(loop_tip)
        .clicked()
        {
            let _ = self.engine.set_looping(info.id, !info.looping);
        }
    }

    /// Fileira de baixo: camadas 1–4 | Áudio | Monitor | Propriedades.
    fn layer_row(&mut self, ui: &mut Ui, row: Rect, id: egui::Id, info: &InputInfo) {
        let mut x = row.min.x;
        let mut next = |w: f32| {
            let r = Rect::from_min_size(pos2(x, row.min.y), vec2(w, row.height()));
            x += w + GAP;
            r
        };
        let has_picture =
            info.has_video || !matches!(info.kind, InputKind::Audio | InputKind::AudioDevice);
        for ch in 0..OVERLAY_CHANNELS {
            let r = next(LAYER_W);
            let state = self.snapshot.mixer.overlays[ch];
            let on_output = state.input == Some(info.id);
            let on_preview = state.preview == Some(info.id);
            // Camada travada: o operador só olha (só a automação e a PlayList mexem).
            if state.locked {
                let (look, tip) = if on_output && has_picture {
                    (
                        Look::Faded(color::program()),
                        format!(
                            "No ar na camada {}, que está travada: só a automação ou a PlayList tira \
                             (destrave em Configurações → Camadas de overlay)",
                            ch + 1
                        ),
                    )
                } else {
                    (
                        Look::Disabled,
                        format!(
                            "Camada {} travada: só a automação põe ou tira \
                             (destrave em Configurações → Camadas de overlay)",
                            ch + 1
                        ),
                    )
                };
                let label = (ch + 1).to_string();
                let _ = tile_button(
                    ui,
                    r,
                    id.with(("camada", ch)),
                    Face::Text(&label, &label),
                    look,
                )
                .on_hover_text(tip);
                continue;
            }
            let look = if !has_picture {
                Look::Disabled
            } else if on_output && !state.leaving {
                Look::On(color::program())
            } else if on_output {
                Look::On(color::program().gamma_multiply(0.5))
            } else if on_preview {
                Look::On(color::preview())
            } else {
                Look::Normal
            };
            let label = (ch + 1).to_string();
            let tip = if on_output {
                format!("No ar na camada de overlay {} — clique para tirar", ch + 1)
            } else if on_preview {
                format!(
                    "Na camada {} só no Preview — vai ao Output na próxima transição \
                     (botão direito tira)",
                    ch + 1
                )
            } else {
                format!(
                    "Camada de overlay {}: clique coloca por cima do Output · botão direito \
                     mostra só no Preview",
                    ch + 1
                )
            };
            let resp = tile_button(
                ui,
                r,
                id.with(("camada", ch)),
                Face::Text(&label, &label),
                look,
            )
            .on_hover_text(tip);
            let result = if resp.clicked() {
                self.engine.overlay_toggle_input(ch, info.id)
            } else if resp.secondary_clicked() {
                self.engine.overlay_preview_toggle(ch, info.id)
            } else {
                Ok(())
            };
            if let Err(e) = result {
                self.toasts.error(format!("Overlay: {e}"));
            }
        }
        let fixed = 2.0 * (SMALL_W + GAP);
        let used = OVERLAY_CHANNELS as f32 * (LAYER_W + GAP);
        let audio_w = (row.width() - used - fixed).max(SMALL_W);
        let audio_rect = next(audio_w);
        if let Some(source) = info
            .audio_from
            .and_then(|from| self.snapshot.inputs.iter().find(|i| i.id == from))
            .cloned()
        {
            // Câmera com o áudio de outra entrada: o botão liga/silencia esse áudio
            // (o mesmo para todas as câmeras que o usam).
            let label = format!("Áudio {}", source.number);
            let look = if source.muted {
                Look::On(color::program())
            } else {
                Look::On(color::preview())
            };
            let others = source.audio_users.len().saturating_sub(1);
            let shared = if others > 0 {
                format!(
                    " (o mesmo de mais {})",
                    crate::widgets::plural(others, "entrada", "entradas")
                )
            } else {
                String::new()
            };
            let action = if source.muted {
                "silenciado — clique para ligar"
            } else {
                "ligado — clique para silenciar"
            };
            if tile_button(
                ui,
                audio_rect,
                id.with("audio"),
                Face::Text(&label, &label),
                look,
            )
            .on_hover_text(format!(
                "Usa o áudio da entrada {} · {}{shared}: {action}",
                source.number, source.title
            ))
            .clicked()
            {
                let _ = self.engine.set_muted(source.id, !source.muted);
            }
        } else if !info.has_audio {
            tile_button(
                ui,
                audio_rect,
                id.with("audio"),
                Face::TextOrIcon("Áudio", Icon::Speaker),
                Look::Disabled,
            )
            .on_hover_text("Esta entrada não tem áudio");
        } else {
            let (face, look, tip) = if info.muted {
                (
                    Face::TextOrIcon("Mudo", Icon::SpeakerMute),
                    Look::On(color::program()),
                    "Áudio silenciado — clique para ligar",
                )
            } else {
                (
                    Face::TextOrIcon("Áudio", Icon::Speaker),
                    Look::On(color::preview()),
                    "Áudio ligado — clique para silenciar",
                )
            };
            let tip = if info.audio_users.is_empty() {
                tip.to_owned()
            } else {
                format!(
                    "{tip}\nUsado pelas entradas {}: toca enquanto qualquer uma delas está \
                     no Output",
                    self.input_numbers(&info.audio_users)
                )
            };
            if tile_button(ui, audio_rect, id.with("audio"), face, look)
                .on_hover_text(tip)
                .clicked()
            {
                let _ = self.engine.set_muted(info.id, !info.muted);
            }
        }
        let monitor_open = self.input_monitors.contains(&info.id);
        let monitor_look = if !has_picture {
            Look::Disabled
        } else if monitor_open {
            Look::On(color::info())
        } else {
            Look::Normal
        };
        if tile_button(
            ui,
            next(SMALL_W),
            id.with("monitor"),
            Face::Icon(Icon::Monitor),
            monitor_look,
        )
        .on_hover_text("Ver esta entrada numa janela própria")
        .clicked()
        {
            if monitor_open {
                self.input_monitors.retain(|i| *i != info.id);
            } else {
                self.input_monitors.push(info.id);
            }
        }
        let props_open = self
            .input_props
            .as_ref()
            .is_some_and(|(i, _)| *i == info.id);
        let gear = next(SMALL_W);
        // Com categoria, a engrenagem fica da cor dela (como no vMix).
        let look = match (props_open, info.category) {
            (true, _) => Look::On(color::info()),
            (false, Some(c)) => Look::On(color::category(usize::from(c))),
            (false, None) => Look::Normal,
        };
        if tile_button(ui, gear, id.with("props"), Face::Icon(Icon::Gear), look)
            .on_hover_text("Propriedades da entrada")
            .clicked()
        {
            self.input_props = if props_open {
                None
            } else {
                Some((info.id, info.title.clone()))
            };
        }
    }

    fn thumb_overlays(&self, ui: &Ui, thumb: Rect, info: &InputInfo) {
        let painter = ui.painter_at(thumb);
        // Estado (canto superior esquerdo).
        // Sobre o vídeo: claro nos dois temas.
        let light = color::on_color();
        let state = match &info.state {
            PlaybackState::Playing => (Icon::Play, color::preview()),
            PlaybackState::Paused => (Icon::Pause, light),
            PlaybackState::Ended => (Icon::Stop, light),
            PlaybackState::Loading => (Icon::More, light),
            PlaybackState::Error(_) => (Icon::Warning, color::warning()),
        };
        // Fonte ao vivo está sempre rodando: o selo só aparece se algo der errado
        // (ou enquanto abre); arquivos mostram tocando/pausado/fim.
        let show_state = if info.kind.is_live() {
            !matches!(info.state, PlaybackState::Playing)
        } else {
            info.kind != InputKind::Image
        };
        if show_state {
            let r = Rect::from_min_size(thumb.min + vec2(4.0, 4.0), vec2(22.0, 18.0));
            painter.rect_filled(r, CornerRadius::same(4), Color32::from_black_alpha(170));
            state.0.paint(&painter, r.shrink(4.0), state.1);
        }
        if let PlaybackState::Error(msg) = &info.state {
            let msg = if info.kind.is_live() {
                format!("{msg} · reconectando…")
            } else {
                msg.clone()
            };
            crate::widgets::paint_fit_text(
                &painter,
                thumb.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(11.0),
                color::warning(),
                thumb.width() - 16.0,
            );
        }
        // Tempo restante (canto inferior direito), como nos switchers.
        if let Some(remaining) = info.remaining()
            && info.kind.has_timeline()
        {
            let text = format!("-{}", format_hms(remaining));
            let galley = painter.layout_no_wrap(text, FontId::monospace(11.0), color::on_color());
            let r = Rect::from_min_size(
                thumb.max - galley.size() - vec2(10.0, 12.0),
                galley.size() + vec2(6.0, 2.0),
            );
            painter.rect_filled(r, CornerRadius::same(4), Color32::from_black_alpha(170));
            painter.galley(r.min + vec2(3.0, 1.0), galley, color::on_color());
        }
        // Clique que vai direto ao ar (canto inferior esquerdo): o operador vê
        // antes de clicar que esta caixa não passa pelo Preview.
        if info.click.goes_on_air() {
            let text = format!("Clique: {}", info.click.label());
            let galley =
                painter.layout_no_wrap(text, FontId::proportional(10.5), color::on_color());
            let r = Rect::from_min_size(
                pos2(thumb.min.x + 4.0, thumb.max.y - galley.size().y - 12.0),
                galley.size() + vec2(8.0, 2.0),
            );
            painter.rect_filled(
                r,
                CornerRadius::same(4),
                color::program().gamma_multiply(0.85),
            );
            painter.galley(r.min + vec2(4.0, 1.0), galley, color::on_color());
        }
        // Medidor de áudio (rodapé da miniatura).
        if info.has_audio {
            let meter = Rect::from_min_max(pos2(thumb.min.x, thumb.max.y - 5.0), thumb.max);
            paint_horizontal_meter(ui, meter, info.levels);
        }
    }

    /// "N · Título" de uma entrada.
    pub(crate) fn input_title(&self, id: InputId) -> Option<String> {
        self.snapshot
            .inputs
            .iter()
            .find(|i| i.id == id)
            .map(|i| format!("{} · {}", i.number, i.title))
    }

    fn input_context_menu(&mut self, ui: &mut Ui, info: &InputInfo) {
        menu_spacing(ui);
        menu_header(ui, &format!("{} · {}", info.number, info.title));
        ui.separator();
        let mut preview = MenuItem::new("Enviar para o Preview").icon(Icon::Eye);
        if info.number <= 9 {
            preview = preview.shortcut(info.number.to_string());
        }
        if preview.show(ui).clicked() {
            ui.close();
            self.engine.set_preview(Some(info.id));
        }
        if MenuItem::new("Quick Play").show(ui).clicked() {
            ui.close();
            self.engine.quick_play_input(info.id);
        }
        if MenuItem::new("Cut para o Output").show(ui).clicked() {
            ui.close();
            self.engine.cut_input(info.id);
        }
        if info.kind == InputKind::Browser {
            ui.separator();
            if MenuItem::new("Interagir…")
                .icon(Icon::Globe)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_browser_window(info.id);
            }
        }
        if info.kind == InputKind::Title {
            ui.separator();
            if MenuItem::new("Editor de título…")
                .icon(Icon::TextT)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_title_editor(info.id);
            }
        }
        if info.kind.has_timeline() {
            ui.separator();
            let playing = matches!(info.state, PlaybackState::Playing);
            let (icon, text) = if playing {
                (Icon::Pause, "Pausar")
            } else {
                (Icon::Play, "Tocar")
            };
            if MenuItem::new(text).icon(icon).show(ui).clicked() {
                ui.close();
                let _ = self.engine.toggle_play(info.id);
            }
            if MenuItem::new("Voltar ao início")
                .icon(Icon::SkipBack)
                .show(ui)
                .clicked()
            {
                ui.close();
                let _ = self.engine.restart(info.id);
            }
            let mut looping = info.looping;
            if menu_toggle(ui, &mut looping, "Repetir (loop)").changed() {
                let _ = self.engine.set_looping(info.id, looping);
            }
        }
        if info.has_audio && info.audio_from.is_none() && info.audio_users.is_empty() {
            let mut follow = info.audio_follow_video;
            if menu_toggle(ui, &mut follow, "Áudio automático (só toca no ar)").changed() {
                let _ = self.engine.set_audio_follow_video(info.id, follow);
            }
        }
        if info.has_video
            || matches!(
                info.kind,
                InputKind::Camera | InputKind::Blackmagic | InputKind::Ndi
            )
        {
            self.audio_source_menu(ui, info);
        }
        if !info.audio_users.is_empty() {
            ui.separator();
            menu_header(
                ui,
                &format!(
                    "Áudio usado pelas entradas {}",
                    self.input_numbers(&info.audio_users)
                ),
            );
        }
        ui.separator();
        if !info.kind.is_live()
            && MenuItem::new("Mostrar arquivo na pasta")
                .icon(Icon::Folder)
                .show(ui)
                .clicked()
        {
            ui.close();
            if let Some(dir) = info.path.parent() {
                crate::platform::open_folder(dir);
            }
        }
        if MenuItem::new("Renomear…").show(ui).clicked() {
            ui.close();
            self.renaming = Some((info.id, info.title.clone()));
        }
        crate::menu::submenu(ui, "Categoria", |ui| {
            menu_spacing(ui);
            self.category_menu(ui, info);
        });
        let label = if info.collapsed {
            "Abrir a caixa"
        } else {
            "Recolher a caixa"
        };
        if MenuItem::new(label).show(ui).clicked() {
            ui.close();
            self.engine.set_input_collapsed(info.id, !info.collapsed);
        }
        if MenuItem::new("Fechar entrada")
            .icon(Icon::Close)
            .danger()
            .show(ui)
            .clicked()
        {
            ui.close();
            if let Err(e) = self.engine.remove_input(info.id) {
                self.toasts.error(format!("Não fechou: {e}"));
            }
        }
    }

    /// Itens "Nenhuma" e as 6 cores (com o nome dado a cada uma).
    fn category_menu(&mut self, ui: &mut Ui, info: &InputInfo) {
        let names = self.engine.categories();
        if MenuItem::new("Nenhuma")
            .selected(info.category.is_none())
            .show(ui)
            .clicked()
        {
            ui.close();
            self.engine.set_input_category(info.id, None);
        }
        for c in 0..sintonia_engine::core::category::CATEGORY_COUNT {
            let label = names.label(c);
            if MenuItem::new(&label)
                .swatch(color::category(c), info.category == Some(c as u8))
                .show(ui)
                .clicked()
            {
                ui.close();
                self.engine.set_input_category(info.id, Some(c as u8));
            }
        }
    }

    /// Escolha do áudio de uma entrada de vídeo: o próprio ou o de outra entrada
    /// (câmera USB + microfone P2, NDI + placa de captura).
    fn audio_source_menu(&mut self, ui: &mut Ui, info: &InputInfo) {
        let candidates = self.audio_candidates(info);
        // Quem dá o áudio para outras entradas não pode usar o de outra.
        if !info.audio_users.is_empty() {
            return;
        }
        ui.separator();
        menu_header(ui, "Áudio desta entrada");
        if MenuItem::new("Próprio")
            .selected(info.audio_from.is_none())
            .show(ui)
            .clicked()
        {
            ui.close();
            if let Err(e) = self.engine.set_audio_source(info.id, None) {
                self.toasts.error(format!("Áudio: {e}"));
            }
        }
        for (id, title) in candidates {
            if MenuItem::new(&format!("Usar o áudio de {title}"))
                .selected(info.audio_from == Some(id))
                .show(ui)
                .clicked()
            {
                ui.close();
                if let Err(e) = self.engine.set_audio_source(info.id, Some(id)) {
                    self.toasts.error(format!("Áudio: {e}"));
                }
            }
        }
    }
}

/// O que o clique na caixa faz, para as dicas ("Preview", "Cut para o Output"…).
fn click_hint(info: &InputInfo) -> String {
    use sintonia_engine::core::transition::ClickAction;
    match info.click {
        ClickAction::Preview => "Preview".to_owned(),
        ClickAction::Overlay(n) => format!("liga/tira no Overlay {n}"),
        other => format!("{} para o Output", other.label()),
    }
}
