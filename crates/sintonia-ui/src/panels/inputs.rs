//! Lista de entradas (caixas com miniatura, tally e botões rápidos).

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, pos2, vec2,
};
use sintonia_engine::core::InputId;
use sintonia_engine::core::state::{InputInfo, InputKind, PlaybackState};
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::menu::{MenuItem, menu_header, menu_spacing, menu_toggle};
use crate::theme::color;
use crate::widgets::{icon_button, paint_frame, paint_horizontal_meter};

/// Largura padrão da caixa de entrada; encolhe até `MIN_BOX_W` para caber sem rolar.
const BOX_W: f32 = 214.0;
const MIN_BOX_W: f32 = 172.0;
const BOX_GAP: f32 = 6.0;
const HEADER_H: f32 = 20.0;
const BUTTONS_H: f32 = 24.0;

fn box_height(w: f32) -> f32 {
    HEADER_H + w * 9.0 / 16.0 + BUTTONS_H + 4.0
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
        } else if self.show_audio_mixer {
            egui::Panel::right("audio_mixer")
                .resizable(true)
                .default_size(430.0)
                .size_range(200.0..=900.0)
                .show_separator_line(false)
                .frame(mixer_frame)
                .show(ui, |ui| self.audio_mixer(ui));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.locked {
                ui.disable();
            }
            let inputs = self.snapshot.inputs.clone();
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
                            self.input_box(ui, info, box_w);
                        }
                    });
                });
        });
    }

    fn input_box(&mut self, ui: &mut Ui, info: &InputInfo, box_w: f32) {
        let thumb_h = box_w * 9.0 / 16.0;
        let size = vec2(box_w, box_height(box_w));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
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
        if header_response
            .on_hover_text("Duplo clique para renomear")
            .double_clicked()
        {
            self.renaming = Some((info.id, info.title.clone()));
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
        let response = ui.interact(
            thumb,
            ui.scope_id().with(("thumb", info.id.raw())),
            Sense::click(),
        );
        // Só áudio (arquivo de música, microfone, tom): ícone no lugar da imagem.
        let audio_only = matches!(info.kind, InputKind::Audio | InputKind::AudioDevice)
            || (info.kind == InputKind::Generator && info.has_audio && !info.has_video);
        if audio_only {
            painter.rect_filled(
                thumb,
                CornerRadius::ZERO,
                Color32::from_rgb(0x10, 0x14, 0x1c),
            );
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
        if response.clicked() {
            self.engine.set_preview(Some(info.id));
        }
        if response.double_clicked() {
            let _ = self.engine.toggle_play(info.id);
        }
        let origin = match &info.device {
            Some(device) => format!("{} — {device}", info.kind.label()),
            None => info.path.display().to_string(),
        };
        let audio_note = match info.audio_from.and_then(|id| self.input_title(id)) {
            Some(t) => format!("\nÁudio de: {t}"),
            None => String::new(),
        };
        let gestures = if info.kind.is_live() {
            "Clique: Preview • Botão direito: opções"
        } else {
            "Clique: Preview • Duplo clique: Play/Pause • Botão direito: opções"
        };
        response
            .on_hover_text(format!("{origin}{audio_note}\n{gestures}"))
            .context_menu(|ui| self.input_context_menu(ui, info));

        // ---- botões rápidos
        let buttons = Rect::from_min_max(
            pos2(rect.min.x + 3.0, thumb.max.y + 3.0),
            pos2(rect.max.x - 3.0, rect.max.y - 2.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(buttons)
                .layout(Layout::left_to_right(Align::Center)),
        );
        // Nada dos botões pode vazar para a caixa vizinha.
        child.set_clip_rect(buttons.intersect(ui.clip_rect()));
        // Os botões cabem certinho na largura padrão; menor que ela, "Quick Play" vira "QP".
        let compact = box_w < BOX_W;
        {
            let ui = &mut child;
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding = vec2(4.0, 1.0);
            let small = |text: &str| RichText::new(text).size(11.5);
            if icon_button(ui, Icon::Close, "Fechar entrada", None).clicked() {
                self.engine.remove_input(info.id);
            }
            let (qp, qp_w) = if compact {
                ("QP", 28.0)
            } else {
                ("Quick Play", 66.0)
            };
            let cut_w = if compact { 30.0 } else { 34.0 };
            let toggle_w = if compact { 22.0 } else { 24.0 };
            if ui
                .add(egui::Button::new(small(qp)).min_size(vec2(qp_w, 20.0)))
                .on_hover_text("Quick Play: transição desta entrada para o Output")
                .clicked()
            {
                self.engine.quick_play_input(info.id);
            }
            if ui
                .add(egui::Button::new(small("Cut")).min_size(vec2(cut_w, 20.0)))
                .on_hover_text("Corta esta entrada direto para o Output")
                .clicked()
            {
                self.engine.cut_input(info.id);
            }
            let toggle = |ui: &mut Ui, text: &str, on: bool, fill: Color32, tip: &str| {
                let mut b = egui::Button::new(small(text)).min_size(vec2(toggle_w, 20.0));
                if on {
                    b = b.fill(fill);
                }
                ui.add(b).on_hover_text(tip).clicked()
            };
            if info.kind.has_timeline()
                && icon_button(
                    ui,
                    Icon::Loop,
                    "Repetir (loop)",
                    info.looping.then(color::accent),
                )
                .clicked()
            {
                let _ = self.engine.set_looping(info.id, !info.looping);
            }
            if let Some(user) = info.audio_used_by {
                // O som desta entrada sai pelo canal de outra: M/A ficam lá.
                let text = format!("áudio → {}", self.input_title(user).unwrap_or_default());
                ui.add(
                    egui::Label::new(RichText::new(text).size(11.0).color(color::text_dim()))
                        .truncate(),
                );
            } else if info.has_audio {
                if toggle(ui, "M", info.muted, color::program(), "Silenciar (mute)") {
                    let _ = self.engine.set_muted(info.id, !info.muted);
                }
                if toggle(
                    ui,
                    "A",
                    info.audio_follow_video,
                    color::preview().gamma_multiply(0.8),
                    "Áudio automático: só toca quando a entrada está no Output",
                ) {
                    let _ = self
                        .engine
                        .set_audio_follow_video(info.id, !info.audio_follow_video);
                }
            }
        }

        // ---- moldura com tally
        let border = match tally {
            Some(c) => Stroke::new(2.0, c),
            None => Stroke::new(1.0, color::border()),
        };
        painter.rect_stroke(rect, CornerRadius::same(2), border, StrokeKind::Outside);
    }

    fn thumb_overlays(&self, ui: &Ui, thumb: Rect, info: &InputInfo) {
        let painter = ui.painter_at(thumb);
        // Estado (canto superior esquerdo).
        let light = Color32::from_rgb(0xF0, 0xF1, 0xF3);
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
        if let (Some(pos), Some(dur)) = (info.position, info.duration)
            && info.kind.has_timeline()
        {
            let remaining = dur.saturating_sub(pos);
            let text = format!("-{}", format_hms(remaining));
            let galley = painter.layout_no_wrap(text, FontId::monospace(11.0), color::on_color());
            let r = Rect::from_min_size(
                thumb.max - galley.size() - vec2(10.0, 12.0),
                galley.size() + vec2(6.0, 2.0),
            );
            painter.rect_filled(r, CornerRadius::same(4), Color32::from_black_alpha(170));
            painter.galley(r.min + vec2(3.0, 1.0), galley, color::on_color());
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
        if info.kind.has_timeline() {
            ui.separator();
            let playing = matches!(info.state, PlaybackState::Playing);
            let (icon, text) = if playing {
                (Icon::Pause, "Pausar")
            } else {
                (Icon::Play, "Reproduzir")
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
        if info.has_audio && info.audio_used_by.is_none() {
            let mut follow = info.audio_follow_video;
            if menu_toggle(ui, &mut follow, "Áudio automático (segue o vídeo)").changed() {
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
        if let Some(user) = info.audio_used_by.and_then(|id| self.input_title(id)) {
            ui.separator();
            menu_header(ui, &format!("Áudio usado por {user}"));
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
        if MenuItem::new("Fechar entrada")
            .icon(Icon::Close)
            .danger()
            .show(ui)
            .clicked()
        {
            ui.close();
            self.engine.remove_input(info.id);
        }
    }

    /// Escolha do áudio de uma entrada de vídeo: o próprio ou o de outra entrada
    /// (ex.: câmera USB + microfone P2).
    fn audio_source_menu(&mut self, ui: &mut Ui, info: &InputInfo) {
        let candidates: Vec<(InputId, String)> = self
            .snapshot
            .inputs
            .iter()
            // Só entradas de áudio (microfone, música, tom): é o som que a câmera "pega".
            .filter(|o| {
                o.id != info.id
                    && o.has_audio
                    && !o.has_video
                    && o.audio_from.is_none()
                    && o.audio_used_by.is_none_or(|u| u == info.id)
            })
            .map(|o| (o.id, format!("{} · {}", o.number, o.title)))
            .collect();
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
