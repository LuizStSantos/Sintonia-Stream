//! Configurações da entrada (como as *Input Settings* do vMix), numa janela
//! grande como a do Composer: abas à esquerda (Geral, Áudio, Cor, Chroma key,
//! Posição), a prévia grande no centro — sobre um xadrez, que é o que ficou
//! transparente — e os controles à direita. Na aba Posição dá para arrastar a
//! imagem na prévia e usar a roda do mouse para o zoom. Entrada só de som
//! (microfone, música) tem só Geral e Áudio, com o medidor grande no centro.
//!
//! Os ajustes são aplicados pela própria entrada (thread do GStreamer); aqui só
//! se lê e se grava o [`InputLook`] pela engine — nada pesado na interface.

use egui::{
    Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Shape, Stroke, StrokeKind,
    Ui, UiBuilder, pos2, vec2,
};
use sintonia_engine::core::InputId;
use sintonia_engine::core::look::{InputLook, KeyMode, KeySettings, Position};
use sintonia_engine::core::state::{InputInfo, InputKind};

use crate::app::SintoniaApp;
use crate::dialogs::secondary_button;
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{checkbox, fit_aspect, paint_fit_text, radio_value};

/// Largura da coluna das abas (esquerda) e dos controles (direita).
const TABS_W: f32 = 176.0;
const PANEL_W: f32 = 330.0;

/// Aba da janela de propriedades da entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PropsTab {
    #[default]
    Geral,
    Audio,
    Cor,
    Key,
    Posicao,
}

impl PropsTab {
    const ALL: [Self; 5] = [
        Self::Geral,
        Self::Audio,
        Self::Cor,
        Self::Key,
        Self::Posicao,
    ];

    /// As abas de cor, key e posição só existem para quem tem imagem.
    const fn is_image(self) -> bool {
        matches!(self, Self::Cor | Self::Key | Self::Posicao)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Geral => "Geral",
            Self::Audio => "Áudio",
            Self::Cor => "Cor",
            Self::Key => "Chroma key",
            Self::Posicao => "Posição",
        }
    }

    const fn subtitle(self, title: bool) -> &'static str {
        match self {
            Self::Geral if title => "Nome, categoria, textos",
            Self::Audio if title => "Som que vai junto no ar",
            Self::Geral => "Nome, categoria, clique, Mark In/Out",
            Self::Audio => "Volume, ganho, canais",
            Self::Cor => "Brilho, contraste, saturação",
            Self::Key => "Fundo verde, azul ou escuro",
            Self::Posicao => "Canto, zoom, girar, recortar",
        }
    }
}

impl SintoniaApp {
    /// Janela grande de propriedades de uma entrada (vídeo, som ou título).
    /// Devolve `false` quando o operador fechou.
    pub(crate) fn input_settings_window(
        &mut self,
        ctx: &egui::Context,
        info: &InputInfo,
        name: &mut String,
    ) -> bool {
        let id = info.id;
        let image = has_image(info);
        let title_input = info.kind == InputKind::Title;
        // Título: cor, key e posição se ajustam no Composer; só Geral e Áudio.
        let look_tabs = image && !title_input;
        if !look_tabs && self.input_props_tab.is_image() {
            self.input_props_tab = PropsTab::Geral;
        }
        let mut open = true;
        let mut close = false;
        let title = RichText::new(format!("Entrada {} · {}", info.number, info.title))
            .font(theme::titulo(16.0))
            .color(color::text());
        let screen = ctx.content_rect();
        let window = if self.input_props_expanded {
            // Ocupa a tela toda do programa (como maximizar).
            egui::Window::new(title)
                .id(egui::Id::unique(("entrada-expandida", id.raw())))
                .fixed_rect(screen.shrink(8.0))
                .resizable(false)
        } else {
            // Cabe em telas baixas (1366×768): nada fica escondido embaixo.
            egui::Window::new(title)
                .default_size([
                    1120.0_f32.min(screen.width() - 24.0),
                    660.0_f32.min(screen.height() - 170.0),
                ])
                .min_size([880.0, 420.0])
                .centered(
                    ctx,
                    egui::Id::unique(("entrada-grande", id.raw())),
                    screen.center(),
                )
                .resizable(true)
        };
        window.collapsible(false).open(&mut open).show(ctx, |ui| {
            if self.locked {
                ui.disable();
            }
            // Nunca mais alta que a tela (1366×768 inclusive).
            let h = ui
                .available_height()
                .min(screen.height() - 120.0)
                .max(400.0);
            // A janela usa exatamente esta área: se uma coluna passasse de `h`,
            // a janela cresceria um pouco a cada quadro até sair da tela.
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            let mut row_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(row)
                    .layout(Layout::left_to_right(Align::Min)),
            );
            row_ui.set_clip_rect(row.expand(4.0).intersect(ui.clip_rect()));
            {
                let ui = &mut row_ui;
                let (rect, _) = ui.allocate_exact_size(vec2(TABS_W, h), Sense::hover());
                let mut column = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                column.set_clip_rect(rect.expand(2.0).intersect(ui.clip_rect()));
                self.settings_side(&mut column, id, look_tabs, title_input);
                ui.separator();
                let gaps = ui.spacing().item_spacing.x * 3.0 + 12.0;
                let center_w = (ui.available_width() - PANEL_W - gaps).max(320.0);
                ui.allocate_ui_with_layout(vec2(center_w, h), Layout::top_down(Align::Min), |ui| {
                    if image {
                        self.look_stage(ui, id, vec2(center_w, h), title_input);
                    } else {
                        audio_stage(ui, info, vec2(center_w, h));
                    }
                });
                ui.separator();
                let (rect, _) = ui.allocate_exact_size(vec2(PANEL_W, h), Sense::hover());
                let mut panel = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                close = self.settings_panel(&mut panel, info, name, h);
            }
        });
        open && !close
    }

    /// Coluna da esquerda: as abas e, embaixo, Copiar de / Restaurar tudo /
    /// Expandir.
    fn settings_side(&mut self, ui: &mut Ui, id: InputId, look_tabs: bool, title_input: bool) {
        ui.add_space(2.0);
        for tab in PropsTab::ALL
            .into_iter()
            .filter(|t| look_tabs || !t.is_image())
        {
            let selected = self.input_props_tab == tab;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
            let painter = ui.painter_at(rect);
            if selected || response.hovered() {
                painter.rect_filled(rect, CornerRadius::same(4), color::panel_2());
            }
            if selected {
                painter.rect_filled(
                    Rect::from_min_size(rect.min, vec2(2.5, rect.height())),
                    CornerRadius::ZERO,
                    color::program(),
                );
            }
            let font = if selected {
                theme::forte(14.0)
            } else {
                egui::FontId::proportional(14.0)
            };
            let c = if selected {
                color::text()
            } else {
                color::text_dim()
            };
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 14.0, rect.min.y + 17.0),
                Align2::LEFT_CENTER,
                tab.label(),
                font,
                c,
                rect.width() - 20.0,
            );
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 14.0, rect.min.y + 35.0),
                Align2::LEFT_CENTER,
                tab.subtitle(title_input),
                egui::FontId::proportional(11.0),
                color::text_faint(),
                rect.width() - 20.0,
            );
            if response.clicked() {
                self.input_props_tab = tab;
                if tab != PropsTab::Key {
                    self.look_eyedropper = false;
                }
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(2.0);
            let full = vec2(ui.available_width(), 28.0);
            let expand = if self.input_props_expanded {
                "Reduzir a janela"
            } else {
                "Expandir a janela"
            };
            if ui.add(egui::Button::new(expand).min_size(full)).clicked() {
                self.input_props_expanded = !self.input_props_expanded;
            }
            if !look_tabs {
                return;
            }
            let Ok(before) = self.engine.input_look(id) else {
                return;
            };
            let mut look = before;
            if ui
                .add_enabled(
                    !before.is_neutral(),
                    egui::Button::new("Restaurar tudo").min_size(full),
                )
                .on_hover_text("Tira todos os ajustes de cor, key e posição.")
                .on_disabled_hover_text("Nada a restaurar: cor, key e posição estão no padrão.")
                .clicked()
            {
                look = InputLook::default();
                self.look_eyedropper = false;
            }
            let others: Vec<(InputId, String)> = self
                .snapshot
                .inputs
                .iter()
                .filter(|i| i.id != id && i.has_video)
                .map(|i| (i.id, format!("{} · {}", i.number, i.title)))
                .collect();
            let mut copy: Option<InputId> = None;
            ui.add_enabled_ui(!others.is_empty(), |ui| {
                egui::ComboBox::from_id_salt(("copiar-ajustes", id.raw()))
                    .width(full.x)
                    .selected_text("Copiar de…")
                    .show_ui(ui, |ui| {
                        for (other, title) in &others {
                            if ui.selectable_label(false, title).clicked() {
                                copy = Some(*other);
                            }
                        }
                    })
                    .response
                    .on_hover_text("Usa a cor, o key e a posição de outra entrada.");
            });
            if let Some(other) = copy
                && let Ok(l) = self.engine.input_look(other)
            {
                look = l;
            }
            self.store_look(id, before, look);
        });
    }

    /// Centro: a prévia grande. Conta-gotas (Chroma key) e arrastar/zoom
    /// (Posição) acontecem aqui.
    fn look_stage(&mut self, ui: &mut Ui, id: InputId, size: egui::Vec2, title_input: bool) {
        let Ok(before) = self.engine.input_look(id) else {
            return;
        };
        let mut look = before;
        let tab = self.input_props_tab;
        let hint_h = 34.0;
        let format = self.engine.format();
        let aspect = format.width as f32 / format.height.max(1) as f32;
        // Do tamanho exato da imagem: sem faixas nem margem preta em volta.
        let max_h = (size.y - hint_h).max(120.0);
        let stage = vec2(size.x, size.x / aspect);
        let stage = if stage.y > max_h {
            vec2(max_h * aspect, max_h)
        } else {
            stage
        };
        let (area, response) = ui.allocate_exact_size(stage, Sense::click_and_drag());
        let img = fit_aspect(area, aspect);
        let painter = ui.painter_at(area.expand(3.0));
        paint_checker(&painter, img);
        let texture = self
            .textures
            .monitor(id)
            .or_else(|| self.textures.thumb(id));
        if let Some(tex) = texture {
            painter.image(
                tex.id(),
                img,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            img,
            CornerRadius::ZERO,
            Stroke::new(1.0, color::border()),
            StrokeKind::Outside,
        );
        let dropper = self.look_eyedropper && tab == PropsTab::Key;
        if dropper {
            painter.rect_stroke(
                img,
                CornerRadius::ZERO,
                Stroke::new(2.0, color::selected()),
                StrokeKind::Outside,
            );
        }
        if tab == PropsTab::Posicao {
            paint_placement(&painter, img, &look.position);
        }

        // Interação.
        let hint = match tab {
            PropsTab::Key if dropper => {
                let r = response
                    .clone()
                    .on_hover_cursor(egui::CursorIcon::Crosshair);
                if r.clicked()
                    && let Some(pos) = r.interact_pointer_pos()
                {
                    let fx = ((pos.x - img.min.x) / img.width().max(1.0)).clamp(0.0, 1.0);
                    let fy = ((pos.y - img.min.y) / img.height().max(1.0)).clamp(0.0, 1.0);
                    if let Some(c) = self.engine.input_sample_color(id, fx, fy) {
                        look.key.color = c;
                        look.key.mode = KeyMode::Chroma;
                        self.look_eyedropper = false;
                    }
                }
                "Clique no fundo (verde ou azul) para pegar a cor."
            }
            PropsTab::Posicao => {
                let p = &mut look.position;
                if response.dragged() {
                    let d = response.drag_delta();
                    p.pan_x += d.x / img.width().max(1.0);
                    p.pan_y += d.y / img.height().max(1.0);
                }
                if response.hovered() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll != 0.0 {
                        p.zoom *= (scroll * 0.002).exp();
                    }
                }
                if response.double_clicked() {
                    p.zoom = 1.0;
                    p.pan_x = 0.0;
                    p.pan_y = 0.0;
                }
                let _ = response.on_hover_cursor(egui::CursorIcon::Grab);
                "Arraste a imagem para mover · roda do mouse: zoom · duplo clique: volta ao centro."
            }
            _ if title_input => {
                "Prévia ao vivo do título. O xadrez é o que fica transparente (no \
                 overlay, aparece o que está embaixo). Posição e cores: no Composer."
            }
            _ => "A prévia já mostra os ajustes. O xadrez é o que ficou transparente.",
        };
        ui.add_space(6.0);
        ui.label(RichText::new(hint).size(12.0).color(color::text_dim()));
        self.store_look(id, before, look);
    }

    /// Direita: os controles da aba e, embaixo, Restaurar e Fechar. Devolve
    /// `true` no Fechar.
    fn settings_panel(&mut self, ui: &mut Ui, info: &InputInfo, name: &mut String, h: f32) -> bool {
        let id = info.id;
        let tab = self.input_props_tab;
        let footer = 46.0;
        let mut open_other = false;
        egui::ScrollArea::vertical()
            .id_salt(("controles-entrada", id.raw()))
            .max_height(h - footer)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(
                    RichText::new(tab.label())
                        .font(theme::titulo(17.0))
                        .color(color::text()),
                );
                ui.add_space(2.0);
                if tab == PropsTab::Geral {
                    open_other = self.general_tab(ui, info, name);
                } else if tab == PropsTab::Audio {
                    self.audio_tab(ui, info);
                } else {
                    let Ok(before) = self.engine.input_look(id) else {
                        return;
                    };
                    let mut look = before;
                    match tab {
                        PropsTab::Cor => colour_tab(ui, &mut look),
                        PropsTab::Key => self.key_tab(ui, id, &mut look),
                        PropsTab::Posicao => position_tab(ui, &mut look),
                        PropsTab::Geral | PropsTab::Audio => {}
                    }
                    self.store_look(id, before, look);
                }
            });
        let mut close = open_other;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if tab.is_image()
                && let Ok(before) = self.engine.input_look(id)
                && secondary_button(ui, "Restaurar aba")
                    .on_hover_text("Volta esta aba ao padrão.")
                    .clicked()
            {
                let mut look = before;
                match tab {
                    PropsTab::Cor => look.colour = Default::default(),
                    PropsTab::Key => {
                        look.key = Default::default();
                        self.look_eyedropper = false;
                    }
                    PropsTab::Posicao => look.position = Position::default(),
                    PropsTab::Geral | PropsTab::Audio => {}
                }
                self.store_look(id, before, look);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, "Fechar").clicked() {
                    close = true;
                }
            });
        });
        close
    }

    /// Grava os ajustes se mudaram.
    fn store_look(&mut self, id: InputId, before: InputLook, look: InputLook) {
        if look != before
            && let Err(e) = self.engine.set_input_look(id, look)
        {
            self.toasts.error(format!("Configurações da entrada: {e}"));
        }
    }

    fn key_tab(&mut self, ui: &mut Ui, id: InputId, look: &mut InputLook) {
        let key = &mut look.key;
        ui.horizontal(|ui| {
            for mode in KeyMode::ALL {
                radio_value(ui, &mut key.mode, mode, mode.label());
            }
        });
        match key.mode {
            KeyMode::Desligado => {
                self.look_eyedropper = false;
                hint(
                    ui,
                    "Chroma key tira o fundo verde ou azul; Luma key tira o que é escuro \
                     (ex.: letras brancas sobre fundo preto).",
                );
            }
            KeyMode::Chroma => {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cor do fundo").color(color::text_dim()));
                    egui::color_picker::color_edit_button_srgb(ui, &mut key.color);
                    if ui.small_button("Verde").clicked() {
                        key.color = KeySettings::GREEN;
                    }
                    if ui.small_button("Azul").clicked() {
                        key.color = KeySettings::BLUE;
                    }
                });
                ui.horizontal(|ui| {
                    let auto = ui
                        .small_button("Automático")
                        .on_hover_text("Acha a cor do fundo pelas bordas da imagem.");
                    if auto.clicked() {
                        match self.engine.input_auto_key_color(id) {
                            Some(c) => key.color = c,
                            None => self.toasts.error(
                                "Nenhum fundo verde ou azul nas bordas da imagem: \
                                     use o Conta-gotas para escolher a cor.",
                            ),
                        }
                    }
                    let dropper = ui
                        .add(
                            egui::Button::new("Conta-gotas")
                                .small()
                                .selected(self.look_eyedropper),
                        )
                        .on_hover_text("Clique no fundo, na prévia, para pegar a cor.");
                    if dropper.clicked() {
                        self.look_eyedropper = !self.look_eyedropper;
                    }
                });
                look_slider(
                    ui,
                    "Tolerância",
                    &mut key.tolerance,
                    0.0..=1.0,
                    100.0,
                    " %",
                    0.45,
                );
                look_slider(
                    ui,
                    "Suavidade",
                    &mut key.softness,
                    0.0..=1.0,
                    100.0,
                    " %",
                    0.15,
                );
                look_slider(
                    ui,
                    "Tirar reflexo",
                    &mut key.spill,
                    0.0..=1.0,
                    100.0,
                    " %",
                    0.5,
                );
                hint(
                    ui,
                    "Sem o fundo, numa camada de overlay aparece o que está embaixo \
                     (sozinha no Output, fica preto).",
                );
            }
            KeyMode::Luma => {
                self.look_eyedropper = false;
                look_slider(
                    ui,
                    "Limiar",
                    &mut key.luma_threshold,
                    0.0..=1.0,
                    100.0,
                    " %",
                    0.1,
                );
                look_slider(
                    ui,
                    "Suavidade",
                    &mut key.luma_softness,
                    0.0..=1.0,
                    100.0,
                    " %",
                    0.1,
                );
                hint(ui, "Some tudo o que for mais escuro que o limiar.");
            }
        }
    }
}

fn colour_tab(ui: &mut Ui, look: &mut InputLook) {
    let c = &mut look.colour;
    look_slider(
        ui,
        "Brilho",
        &mut c.brightness,
        -1.0..=1.0,
        100.0,
        " %",
        0.0,
    );
    look_slider(
        ui,
        "Contraste",
        &mut c.contrast,
        0.0..=2.0,
        100.0,
        " %",
        1.0,
    );
    look_slider(ui, "Gama", &mut c.gamma, 0.2..=3.0, 100.0, " %", 1.0);
    look_slider(
        ui,
        "Saturação",
        &mut c.saturation,
        0.0..=2.0,
        100.0,
        " %",
        1.0,
    );
    ui.add_space(2.0);
    look_slider(ui, "Vermelho", &mut c.red, 0.0..=2.0, 100.0, " %", 1.0);
    look_slider(ui, "Verde", &mut c.green, 0.0..=2.0, 100.0, " %", 1.0);
    look_slider(ui, "Azul", &mut c.blue, 0.0..=2.0, 100.0, " %", 1.0);
    ui.add_space(2.0);
    look_slider(ui, "Opacidade", &mut c.opacity, 0.0..=1.0, 100.0, " %", 1.0);
    hint(ui, "Duplo clique no nome volta aquele valor ao padrão.");
}

fn position_tab(ui: &mut Ui, look: &mut InputLook) {
    let p = &mut look.position;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Num canto").color(color::text_dim()));
        for corner in 0..4u8 {
            let tip = match corner {
                0 => "Em cima, à esquerda",
                1 => "Em cima, à direita",
                2 => "Embaixo, à esquerda",
                _ => "Embaixo, à direita",
            };
            if pip_button(ui, Some(corner)).on_hover_text(tip).clicked() {
                let keep = (p.crop, p.mirror, p.rotate);
                *p = Position::picture_in_picture(corner);
                (p.crop, p.mirror, p.rotate) = keep;
            }
        }
        if pip_button(ui, None)
            .on_hover_text("Tela inteira (sem zoom e sem mover)")
            .clicked()
        {
            p.zoom = 1.0;
            p.pan_x = 0.0;
            p.pan_y = 0.0;
        }
    });
    ui.add_space(2.0);
    look_slider(ui, "Zoom", &mut p.zoom, 0.05..=5.0, 100.0, " %", 1.0);
    look_slider(ui, "Mover X", &mut p.pan_x, -1.0..=1.0, 100.0, " %", 0.0);
    look_slider(ui, "Mover Y", &mut p.pan_y, -1.0..=1.0, 100.0, " %", 0.0);
    look_slider(ui, "Girar", &mut p.rotate, -180.0..=180.0, 1.0, "°", 0.0);
    ui.add_space(2.0);
    let cropped = p.crop.iter().any(|c| *c > 0.0);
    let title = if cropped {
        "Recortar (ligado)"
    } else {
        "Recortar"
    };
    egui::CollapsingHeader::new(RichText::new(title).color(color::text_dim()))
        .id_salt("recortar-entrada")
        .default_open(cropped)
        .show(ui, |ui| {
            let [left, right, top, bottom] = &mut p.crop;
            look_slider(ui, "Esquerda", left, 0.0..=0.98, 100.0, " %", 0.0);
            look_slider(ui, "Direita", right, 0.0..=0.98, 100.0, " %", 0.0);
            look_slider(ui, "Em cima", top, 0.0..=0.98, 100.0, " %", 0.0);
            look_slider(ui, "Embaixo", bottom, 0.0..=0.98, 100.0, " %", 0.0);
        });
    ui.add_space(2.0);
    checkbox(ui, &mut p.mirror, "Espelhar (inverter na horizontal)");
}

/// Linha "nome — régua — valor". `scale` converte para o que aparece (100 =
/// porcentagem). Duplo clique no nome volta ao `default`.
fn look_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    scale: f32,
    suffix: &str,
    default: f32,
) {
    ui.horizontal(|ui| {
        let (name_rect, name) = ui.allocate_exact_size(vec2(86.0, 18.0), Sense::click());
        ui.painter().text(
            pos2(name_rect.min.x, name_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.5),
            if *value == default {
                color::text_dim()
            } else {
                color::text()
            },
        );
        if name.double_clicked() {
            *value = default;
        }
        let mut shown = *value * scale;
        // Caixa do valor com largura fixa: as réguas ficam alinhadas e a
        // janela não alarga quando o valor muda de "0 %" para "100 %".
        const VALUE_W: f32 = 58.0;
        ui.spacing_mut().interact_size.x = VALUE_W;
        let gap = ui.spacing().item_spacing.x;
        ui.spacing_mut().slider_width = (ui.available_width() - VALUE_W - gap - 2.0).max(60.0);
        let slider = egui::Slider::new(&mut shown, (range.start() * scale)..=(range.end() * scale))
            .suffix(suffix)
            .fixed_decimals(0)
            .clamping(egui::SliderClamping::Always);
        if ui.add(slider).changed() {
            *value = shown / scale;
        }
    });
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(color::text_dim()));
}

/// Botão com o desenho de onde a imagem fica: num canto (`Some(0..4)`) ou
/// ocupando tudo (`None`).
fn pip_button(ui: &mut Ui, corner: Option<u8>) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 20.0), Sense::click());
    let painter = ui.painter_at(rect);
    let frame = if response.hovered() {
        color::text()
    } else {
        color::text_dim()
    };
    painter.rect_stroke(
        rect.shrink(1.0),
        CornerRadius::same(2),
        Stroke::new(1.2, frame),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(4.0);
    let small = match corner {
        None => inner,
        Some(c) => {
            let size = vec2(inner.width() * 0.42, inner.height() * 0.42);
            let x = if c % 2 == 0 {
                inner.min.x
            } else {
                inner.max.x - size.x
            };
            let y = if c < 2 {
                inner.min.y
            } else {
                inner.max.y - size.y
            };
            Rect::from_min_size(pos2(x, y), size)
        }
    };
    painter.rect_filled(small, CornerRadius::same(1), color::selected());
    response
}

/// Xadrez atrás da prévia: o que ficou transparente aparece como xadrez.
fn paint_checker(painter: &egui::Painter, rect: Rect) {
    const CELL: f32 = 10.0;
    painter.rect_filled(rect, CornerRadius::ZERO, color::checker_dark());
    let cols = (rect.width() / CELL).ceil() as usize;
    let rows = (rect.height() / CELL).ceil() as usize;
    for row in 0..rows {
        for col in (row % 2..cols).step_by(2) {
            let min = pos2(
                rect.min.x + col as f32 * CELL,
                rect.min.y + row as f32 * CELL,
            );
            let cell = Rect::from_min_size(min, vec2(CELL, CELL)).intersect(rect);
            painter.rect_filled(cell, CornerRadius::ZERO, color::checker_light());
        }
    }
}

/// Na aba Posição: contorno de onde o quadro da entrada foi parar (com zoom,
/// mover e girar), para arrastar sabendo o que se move.
fn paint_placement(painter: &egui::Painter, img: Rect, p: &Position) {
    let p = p.clamped();
    if p.is_identity_geometry() {
        return;
    }
    let center = img.center() + vec2(p.pan_x * img.width(), p.pan_y * img.height());
    let (half_w, half_h) = (img.width() * p.zoom / 2.0, img.height() * p.zoom / 2.0);
    let (sin, cos) = p.rotate.to_radians().sin_cos();
    let corners: Vec<egui::Pos2> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .map(|(sx, sy)| {
            let (x, y) = (sx * half_w, sy * half_h);
            center + vec2(x * cos - y * sin, x * sin + y * cos)
        })
        .collect();
    painter.add(Shape::closed_line(
        corners,
        Stroke::new(1.5, color::selected()),
    ));
}

/// Entrada com imagem (arquivo de vídeo/foto, câmera, Blackmagic, NDI…)?
pub(crate) fn has_image(info: &InputInfo) -> bool {
    info.has_video
        || matches!(
            info.kind,
            InputKind::Camera | InputKind::Blackmagic | InputKind::Ndi
        )
}

/// Centro da janela de uma entrada só de som: o medidor grande, em dB.
fn audio_stage(ui: &mut Ui, info: &InputInfo, size: egui::Vec2) {
    // Mesma conta da prévia de imagem: a área + a dica nunca passam de `h`
    // (senão a janela cresce um pouco a cada quadro).
    let (area, _) =
        ui.allocate_exact_size(vec2(size.x, (size.y - 34.0).max(160.0)), Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, CornerRadius::same(6), color::panel_2());
    let meter_h = (area.height() - 90.0).max(120.0);
    let meter = Rect::from_center_size(area.center() - vec2(0.0, 14.0), vec2(56.0, meter_h));
    crate::widgets::paint_vertical_meter(ui, meter, info.levels);
    // Escala em dB ao lado (0, -6, -12, -20, -30, -40, -60).
    for db in [0.0_f32, -6.0, -12.0, -20.0, -30.0, -40.0, -60.0] {
        let y = meter.bottom() - meter.height() * ((db + 60.0) / 60.0);
        painter.text(
            pos2(meter.right() + 8.0, y),
            Align2::LEFT_CENTER,
            format!("{db:.0}").replace('-', "−"),
            egui::FontId::monospace(11.0),
            color::text_faint(),
        );
    }
    let peak = info.levels[0].max(info.levels[1]);
    let text = if info.muted {
        "Mudo".to_owned()
    } else if peak <= 0.0001 {
        "Sem som agora".to_owned()
    } else {
        crate::widgets::decimal_br(format!("{:.1} dB", 20.0 * peak.log10()))
    };
    painter.text(
        pos2(area.center().x, meter.bottom() + 24.0),
        Align2::CENTER_CENTER,
        text,
        theme::forte(15.0),
        if info.muted {
            color::program()
        } else {
            color::text()
        },
    );
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Esta entrada é só de som: o medidor mostra o nível depois do ganho e do volume.",
        )
        .size(12.0)
        .color(color::text_dim()),
    );
}
