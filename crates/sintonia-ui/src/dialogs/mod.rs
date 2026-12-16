//! Janelas: Transmissão, Gravação, Configurações e Loudness do master.

mod add_input;
mod api;
pub(crate) mod camera_format;
mod external;
mod fullscreen;
mod gpu;
mod loudness;
mod multicorder;
mod project_format;
mod recording;
mod settings;
mod stream;
pub(crate) mod unsaved;
mod vertical;

use egui::{
    Color32, ComboBox, CornerRadius, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use sintonia_engine::core::VideoFormat;
use sintonia_engine::core::settings::{EncoderPreset, EncoderSettings, QualityPreset};

use crate::app::SintoniaApp;
use crate::theme::{self, color};

pub(crate) use add_input::{AddInputDialog, AddTab};
pub(crate) use external::ExternalDialog;
pub(crate) use multicorder::MultiCorderDialog;
pub(crate) use recording::RecordingDialog;
pub(crate) use settings::{SettingsDialog, SettingsPage};
pub(crate) use stream::{StreamDialog, status_line as stream_status_line};

/// Janelas abertas (cada uma guarda um rascunho editável das configurações).
#[derive(Default)]
pub(crate) struct Dialogs {
    pub add_input: Option<AddInputDialog>,
    /// Última aba usada na janela Adicionar Entrada (na sessão).
    pub last_add_tab: Option<AddTab>,
    pub stream: Option<StreamDialog>,
    pub recording: Option<RecordingDialog>,
    pub multicorder: Option<MultiCorderDialog>,
    pub external: Option<ExternalDialog>,
    pub settings: Option<SettingsDialog>,
    /// Janela de loudness do master.
    pub loudness: bool,
}

impl SintoniaApp {
    /// Só uma janela de edição por vez (Transmissão, Gravação ou Configurações):
    /// abrir uma fecha as outras, para nunca ficarem empilhadas umas sobre as outras.
    fn close_editing_dialogs(&mut self) {
        self.dialogs.add_input = None;
        self.dialogs.stream = None;
        self.dialogs.recording = None;
        self.dialogs.multicorder = None;
        self.dialogs.external = None;
        // A página da vertical mostra o rascunho ao vivo: fechar sem salvar volta ao salvo.
        if let Some(d) = self.dialogs.settings.take() {
            d.discard(self);
        }
    }

    /// Configurações → Saída vertical (também pela engrenagem do monitor vertical).
    pub(crate) fn open_vertical_window(&mut self) {
        self.open_settings(SettingsPage::Vertical);
    }

    pub(crate) fn open_external_dialog(&mut self) {
        self.close_editing_dialogs();
        self.engine.refresh_sdi_devices();
        self.dialogs.external = Some(ExternalDialog::new(self.engine.settings().external));
    }

    pub(crate) fn open_multicorder_dialog(&mut self) {
        self.close_editing_dialogs();
        self.dialogs.multicorder = Some(MultiCorderDialog::new(self.engine.settings().multicorder));
    }

    /// Janela Adicionar Entrada (na última aba usada; na primeira vez, Câmera).
    pub(crate) fn open_add_input(&mut self) {
        let tab = self.dialogs.last_add_tab.unwrap_or(AddTab::Camera);
        self.close_editing_dialogs();
        self.dialogs.add_input = Some(AddInputDialog::new(tab));
    }

    pub(crate) fn open_stream_dialog(&mut self) {
        self.close_editing_dialogs();
        let s = self.engine.settings();
        self.dialogs.stream = Some(StreamDialog::new(s.stream, s.recording.start_with_stream));
    }

    pub(crate) fn open_recording_dialog(&mut self) {
        self.close_editing_dialogs();
        let s = self.engine.settings();
        self.dialogs.recording = Some(RecordingDialog::new(s.recording, s.vertical.record));
    }

    pub(crate) fn open_settings(&mut self, page: SettingsPage) {
        self.close_editing_dialogs();
        let devices = self.engine.audio_output_devices();
        self.dialogs.settings = Some(SettingsDialog::new(&self.engine.settings(), page, devices));
    }

    /// Ao abrir depois de a última execução não ter fechado normalmente.
    fn crash_notice_dialog(&mut self, ctx: &egui::Context) {
        if !self.crash_notice {
            return;
        }
        let mut close = false;
        egui::Modal::new(egui::Id::unique("aviso-fechou-sozinho")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(
                RichText::new("O Sintonia Stream fechou sem querer da última vez")
                    .font(theme::titulo(16.0))
                    .color(color::text()),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "O que aconteceu antes de fechar ficou registrado na pasta de logs. \
                     Se for mandar para o suporte, envie o arquivo do dia e o \
                     \"travamento-…\" se houver.",
                )
                .color(color::text_dim()),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "OK").clicked() {
                        close = true;
                    }
                    if let Some(dir) = self.logs_dir.clone()
                        && secondary_button(ui, "Abrir pasta de logs").clicked()
                    {
                        let _ = std::fs::create_dir_all(&dir);
                        crate::platform::open_folder(&dir);
                        close = true;
                    }
                });
            });
        });
        if close {
            self.crash_notice = false;
        }
    }

    /// Janelinha "Renomear entrada" (Enter confirma, Esc cancela).
    fn rename_dialog(&mut self, ctx: &egui::Context) {
        let Some((id, mut text)) = self.renaming.take() else {
            return;
        };
        let mut keep = true;
        let mut confirm = false;
        egui::Modal::new(egui::Id::unique("renomear-entrada")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(
                RichText::new("Renomear entrada")
                    .font(theme::titulo(16.0))
                    .color(color::text()),
            );
            ui.add_space(8.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .desired_width(f32::INFINITY)
                    .char_limit(80),
            );
            if ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                confirm = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                keep = false;
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "Renomear").clicked() {
                        confirm = true;
                    }
                    if secondary_button(ui, "Cancelar").clicked() {
                        keep = false;
                    }
                });
            });
        });
        if confirm {
            match self.engine.rename_input(id, &text) {
                Ok(()) => keep = false,
                Err(e) => self.toasts.error(format!("Renomear: {e}")),
            }
        }
        if keep {
            self.renaming = Some((id, text));
        }
    }

    pub(crate) fn show_dialogs(&mut self, ctx: &egui::Context) {
        self.rename_dialog(ctx);
        self.crash_notice_dialog(ctx);
        self.first_run_dialog(ctx);
        self.reopen_dialog(ctx);
        // Esc fecha a janela aberta (como Cancelar), a não ser que um menu/lista
        // esteja aberto ou um campo de texto esteja em edição — aí o Esc é deles.
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && !egui::Popup::is_any_open(ctx)
            && !ctx.egui_wants_keyboard_input()
            // Uma pergunta aberta (Salvar as mudanças?, Fechar?): o Esc é dela.
            && ctx.memory(|m| m.top_modal_layer()).is_none();
        if escape {
            let editing = self.dialogs.add_input.is_some()
                || self.dialogs.stream.is_some()
                || self.dialogs.recording.is_some()
                || self.dialogs.multicorder.is_some()
                || self.dialogs.external.is_some()
                || self.dialogs.settings.is_some();
            if editing {
                self.close_editing_dialogs();
            } else if self.look_eyedropper {
                // Conta-gotas ligado: o primeiro Esc só desliga o conta-gotas.
                self.look_eyedropper = false;
            } else if self.input_props.is_some() {
                // Janelas sem rascunho (o que muda vale na hora): o Esc só fecha.
                self.input_props = None;
                self.look_eyedropper = false;
            } else if self.playlist_open {
                self.playlist_open = false;
            } else if self.overlay.channels_open {
                self.overlay.channels_open = false;
            } else {
                self.dialogs.loudness = false;
            }
        }
        if let Some(mut d) = self.dialogs.add_input.take() {
            let keep = d.show(ctx, self);
            self.dialogs.last_add_tab = Some(d.tab());
            if keep && self.dialogs.add_input.is_none() {
                self.dialogs.add_input = Some(d);
            }
        }
        if let Some(mut d) = self.dialogs.stream.take()
            && d.show(ctx, self)
        {
            self.dialogs.stream = Some(d);
        }
        if let Some(mut d) = self.dialogs.recording.take()
            && d.show(ctx, self)
        {
            self.dialogs.recording = Some(d);
        }
        if let Some(mut d) = self.dialogs.external.take()
            && d.show(ctx, self)
        {
            self.dialogs.external = Some(d);
        }
        if let Some(mut d) = self.dialogs.multicorder.take()
            && d.show(ctx, self)
        {
            self.dialogs.multicorder = Some(d);
        }
        if let Some(mut d) = self.dialogs.settings.take()
            && d.show(ctx, self)
            && self.dialogs.settings.is_none()
        {
            self.dialogs.settings = Some(d);
        }
        if self.dialogs.loudness {
            let mut open = true;
            loudness::show(ctx, self, &mut open);
            self.dialogs.loudness = open;
        }
    }
}

// ---------------------------------------------------------------------------
// Componentes compartilhados pelas janelas
// ---------------------------------------------------------------------------

/// Rótulo de seção em caixa alta ("QUALIDADE").
/// Linha divisória entre seções, com folga igual acima e abaixo.
pub(crate) fn divider(ui: &mut Ui) {
    ui.add_space(10.0);
    ui.add(egui::Separator::default().spacing(0.0));
    ui.add_space(10.0);
}

/// Margem do painel de conteúdo ao lado da navegação/lista (afasta da linha vertical).
pub(crate) const CONTENT_MARGIN: egui::Margin = egui::Margin {
    left: 22,
    right: 2,
    top: 2,
    bottom: 0,
};

/// Margem do rodapé (afasta os botões da linha horizontal acima deles).
pub(crate) const FOOTER_MARGIN: egui::Margin = egui::Margin {
    left: 0,
    right: 0,
    top: 14,
    bottom: 0,
};

pub(crate) fn section(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(11.0)
            .strong()
            .color(color::text_dim()),
    );
}

/// Rótulo da coluna esquerda dos formulários.
pub(crate) fn field_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(color::text_dim()));
}

/// Botão principal (vermelho do Sintonia).
/// Qualidade da recepção de uma entrada NDI (alta/baixa, como o "Low
/// Bandwidth" do vMix). `true` se mudou.
pub(crate) fn ndi_quality_combo(
    ui: &mut Ui,
    id: &str,
    quality: &mut sintonia_engine::core::ndi::NdiQuality,
) -> bool {
    use sintonia_engine::core::ndi::NdiQuality;
    let before = *quality;
    egui::ComboBox::from_id_salt(id)
        .width(240.0)
        .selected_text(quality.label())
        .show_ui(ui, |ui| {
            for q in NdiQuality::ALL {
                ui.selectable_value(quality, q, q.label());
            }
        })
        .response
        .on_hover_text(
            "Baixa: o transmissor manda a versão de prévia (bem menor). Boa para \
             retornos, multiview e redes de 100 Mbit/s ou Wi-Fi.",
        );
    *quality != before
}

pub(crate) fn primary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).strong().color(color::on_color()))
            .fill(color::program())
            .min_size(vec2(96.0, 30.0)),
    )
}

/// Botão comum de rodapé.
pub(crate) fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(text).min_size(vec2(96.0, 30.0)))
}

/// Cartão selecionável com título, valor e descrição (padrões de loudness,
/// formatos de gravação...). Retorna a resposta do clique.
pub(crate) fn choice_card(
    ui: &mut Ui,
    size: egui::Vec2,
    title: &str,
    value: Option<&str>,
    hint: &str,
    selected: bool,
    accent: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect.expand(1.0));
    let fill = if selected {
        accent.gamma_multiply(0.18)
    } else if response.hovered() {
        color::border()
    } else {
        color::panel_2()
    };
    painter.rect_filled(rect, CornerRadius::same(9), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected { accent } else { color::border() },
        ),
        StrokeKind::Inside,
    );
    let mut y = rect.min.y + 9.0;
    let x = rect.min.x + 12.0;
    let g = painter.layout_no_wrap(title.to_owned(), theme::forte(13.5), color::text());
    let h = g.size().y;
    painter.galley(pos2(x, y), g, color::text());
    y += h + 2.0;
    if let Some(v) = value {
        let c = if selected { accent } else { color::text_dim() };
        let g = painter.layout_no_wrap(v.to_owned(), egui::FontId::monospace(12.5), c);
        let h = g.size().y;
        painter.galley(pos2(x, y), g, c);
        y += h + 2.0;
    }
    let g = painter.layout(
        hint.to_owned(),
        egui::FontId::proportional(11.0),
        color::text_dim(),
        rect.width() - 24.0,
    );
    painter.galley(pos2(x, y), g, color::text_dim());
    response
}

/// Bolinha de status (vermelho = no ar, âmbar = reconectando/erro, cinza = parado).
pub(crate) fn status_dot(ui: &Ui, center: egui::Pos2, c: Color32) {
    ui.painter().circle_filled(center, 5.0, c);
}

/// Escolha da predefinição de qualidade + botão de engrenagem (avançado).
/// Retorna verdadeiro se o usuário clicou na engrenagem.
pub(crate) fn quality_combo(
    ui: &mut Ui,
    id: &str,
    enc: &mut EncoderSettings,
    presets: &[QualityPreset],
    format: &VideoFormat,
    width: f32,
) -> bool {
    let mut gear = false;
    ui.horizontal(|ui| {
        let current = presets.iter().find(|p| enc.matches(p)).map_or_else(
            || format!("Personalizada · {}", enc.describe(format)),
            |_| enc.describe(format),
        );
        ComboBox::from_id_salt(id)
            .width(width - 40.0)
            .selected_text(current)
            .show_ui(ui, |ui| {
                for p in presets {
                    if ui.selectable_label(enc.matches(p), p.label).clicked() {
                        enc.apply_preset(p);
                    }
                }
            });
        gear =
            crate::widgets::icon_button(ui, crate::icons::Icon::Gear, "Qualidade avançada", None)
                .clicked();
    });
    gear
}

/// Campos avançados de qualidade (painel de largura toda, fora de grades).
pub(crate) fn advanced_quality(ui: &mut Ui, id: &str, enc: &mut EncoderSettings) {
    egui::Frame::new()
        .fill(color::bg())
        .stroke(Stroke::new(1.0, color::border()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("QUALIDADE AVANÇADA")
                    .size(11.0)
                    .color(color::text_dim()),
            );
            ui.add_space(6.0);
            let label = |ui: &mut Ui, text: &str| {
                ui.allocate_ui_with_layout(
                    vec2(84.0, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(84.0);
                        ui.label(RichText::new(text).color(color::text_dim()));
                    },
                );
            };
            ui.horizontal(|ui| {
                label(ui, "Vídeo");
                ui.add_sized(
                    vec2(110.0, 24.0),
                    egui::DragValue::new(&mut enc.video_bitrate_kbps)
                        .range(300..=100_000)
                        .speed(50)
                        .suffix(" kbps"),
                );
                ui.add_space(24.0);
                label(ui, "Áudio");
                ComboBox::from_id_salt((id, "abitrate"))
                    .width(110.0)
                    .selected_text(format!("{} kbps", enc.audio_bitrate_kbps))
                    .show_ui(ui, |ui| {
                        for b in [96, 128, 160, 192, 256, 320] {
                            ui.selectable_value(
                                &mut enc.audio_bitrate_kbps,
                                b,
                                format!("{b} kbps"),
                            );
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                label(ui, "Resolução");
                let current = enc
                    .output_height
                    .map_or("Igual ao projeto".to_owned(), |h| format!("{h}p"));
                ComboBox::from_id_salt((id, "height"))
                    .width(110.0)
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut enc.output_height, None, "Igual ao projeto");
                        for h in [2160u32, 1440, 1080, 720, 540, 480, 360] {
                            ui.selectable_value(&mut enc.output_height, Some(h), format!("{h}p"));
                        }
                    });
                ui.add_space(24.0);
                label(ui, "Keyframe");
                ui.add_sized(
                    vec2(110.0, 24.0),
                    egui::DragValue::new(&mut enc.keyframe_interval_s)
                        .range(1..=10)
                        .suffix(" s"),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                label(ui, "Preset x264");
                ComboBox::from_id_salt((id, "preset"))
                    .width(110.0)
                    .selected_text(enc.preset.x264_name())
                    .show_ui(ui, |ui| {
                        for p in EncoderPreset::ALL {
                            ui.selectable_value(&mut enc.preset, p, p.x264_name());
                        }
                    });
                ui.label(
                    RichText::new("só vale no encoder do processador (x264)")
                        .size(11.5)
                        .color(color::text_faint()),
                );
            });
        });
}

/// Escolha do encoder de vídeo: automático (software/hardware) ou um específico.
pub(crate) fn encoder_combo(
    ui: &mut Ui,
    id: &str,
    enc: &mut EncoderSettings,
    choices: &[(String, String, bool)],
    width: f32,
) {
    let current = match &enc.preferred_encoder {
        Some(f) => choices
            .iter()
            .find(|(_, factory, _)| factory == f)
            .map_or_else(
                || format!("{f} (não encontrado)"),
                |(label, _, hw)| format!("{label}{}", if *hw { " · placa de vídeo" } else { "" }),
            ),
        None if enc.hardware => "Automático — placa de vídeo se houver".to_owned(),
        None => "Automático — processador (x264)".to_owned(),
    };
    ui.vertical(|ui| {
        encoder_combo_box(ui, id, enc, choices, width, current);
        software_hint(ui, enc, choices, width);
    });
}

/// Codificando no processador num computador com encoder de placa de vídeo:
/// avisa (o x264 em 1080p ocupa vários núcleos) e oferece trocar num clique.
fn software_hint(
    ui: &mut Ui,
    enc: &mut EncoderSettings,
    choices: &[(String, String, bool)],
    width: f32,
) {
    let on_cpu = match &enc.preferred_encoder {
        Some(f) => choices.iter().any(|(_, factory, hw)| factory == f && !hw),
        None => !enc.hardware,
    };
    let Some((label, _, _)) = choices.iter().find(|(_, _, hw)| *hw) else {
        return;
    };
    if !on_cpu {
        return;
    }
    ui.add_space(2.0);
    ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(format!(
                    "Codificando no processador. Este computador tem {label}:"
                ))
                .size(11.5)
                .color(color::warning()),
            );
            if ui
                .link(RichText::new("usar a placa de vídeo").size(11.5))
                .on_hover_text(
                    "Passa para \"Automático — placa de vídeo se houver\": a transmissão quase não \
                     usa o processador (se a placa falhar, volta sozinho para o x264).",
                )
                .clicked()
            {
                enc.preferred_encoder = None;
                enc.hardware = true;
            }
        });
    });
}

fn encoder_combo_box(
    ui: &mut Ui,
    id: &str,
    enc: &mut EncoderSettings,
    choices: &[(String, String, bool)],
    width: f32,
    current: String,
) {
    ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(current)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    enc.preferred_encoder.is_none() && !enc.hardware,
                    "Automático — processador (x264)",
                )
                .clicked()
            {
                enc.preferred_encoder = None;
                enc.hardware = false;
            }
            if ui
                .selectable_label(
                    enc.preferred_encoder.is_none() && enc.hardware,
                    "Automático — placa de vídeo se houver",
                )
                .clicked()
            {
                enc.preferred_encoder = None;
                enc.hardware = true;
            }
            ui.separator();
            for (label, factory, hw) in choices {
                let text = format!("{label}{}", if *hw { " · placa de vídeo" } else { "" });
                if ui
                    .selectable_label(enc.preferred_encoder.as_deref() == Some(factory), text)
                    .clicked()
                {
                    enc.preferred_encoder = Some(factory.clone());
                    enc.hardware = *hw;
                }
            }
        });
}

/// Moldura de painel de status (fundo escuro com borda).
pub(crate) fn status_frame<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(color::bg())
        .stroke(Stroke::new(1.0, color::border()))
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, add)
        .inner
}

/// Pinta uma barra vertical de loudness (−40..0 LUFS) com a faixa do alvo.
pub(crate) fn paint_loudness_bar(
    ui: &Ui,
    rect: Rect,
    value: Option<f32>,
    target: Option<(f32, f32)>,
) {
    let painter = ui.painter_at(rect.expand(3.0));
    painter.rect_filled(rect, CornerRadius::ZERO, color::well());
    let y_of = |lufs: f32| rect.max.y - rect.height() * ((lufs + 40.0) / 40.0).clamp(0.0, 1.0);
    if let Some((t, tol)) = target {
        let band = Rect::from_min_max(
            pos2(rect.min.x, y_of(t + tol)),
            pos2(rect.max.x, y_of(t - tol)),
        );
        painter.rect_filled(
            band,
            CornerRadius::ZERO,
            color::preview().gamma_multiply(0.25),
        );
    }
    if let Some(v) = value {
        let top = y_of(v);
        painter.rect_filled(
            Rect::from_min_max(
                pos2(rect.min.x + 2.0, top),
                pos2(rect.max.x - 2.0, rect.max.y),
            ),
            CornerRadius::ZERO,
            color::info(),
        );
    }
    if let Some((t, _)) = target {
        let y = y_of(t);
        painter.line_segment(
            [pos2(rect.min.x - 3.0, y), pos2(rect.max.x + 3.0, y)],
            Stroke::new(2.0, color::text()),
        );
    }
}

/// Cor do valor integrado: verde no alvo, âmbar fora, cinza sem medição.
pub(crate) fn loudness_color(in_target: Option<bool>) -> Color32 {
    match in_target {
        Some(true) => color::preview(),
        Some(false) => color::warning(),
        None => color::text_dim(),
    }
}
