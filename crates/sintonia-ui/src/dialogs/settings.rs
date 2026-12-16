//! Janela Configurações: menu lateral com páginas (como o vMix).

use egui::{ComboBox, CornerRadius, Grid, RichText, Sense, Ui, pos2, vec2};
use sintonia_engine::core::center_column::{ColumnClock, MAX_CLOCKS};
use sintonia_engine::core::gpu::GpuSettings;
use sintonia_engine::core::loudness::{LoudnessMode, LoudnessStandard, format_db};
use sintonia_engine::core::overlay::OVERLAY_CHANNELS;
use sintonia_engine::core::settings::{
    AudioSettings, EncoderSettings, InterfaceSettings, Settings,
};
use sintonia_engine::core::{TransitionConfig, TransitionKind, VideoFormat};

use super::{choice_card, field_label, primary_button, secondary_button, section};
use crate::app::SintoniaApp;
use crate::theme::{self, color};
use crate::widgets::{CenteredWindow, VirgulaDecimal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    Geral,
    Video,
    Audio,
    Vertical,
    TelaCheia,
    Transicoes,
    Coluna,
    Overlay,
    PlacaVideo,
    Saidas,
    Api,
    Atalhos,
    Diagnostico,
    Sobre,
}

impl SettingsPage {
    const ALL: [Self; 14] = [
        Self::Geral,
        Self::Video,
        Self::Audio,
        Self::Vertical,
        Self::TelaCheia,
        Self::Transicoes,
        Self::Coluna,
        Self::Overlay,
        Self::PlacaVideo,
        Self::Saidas,
        Self::Api,
        Self::Atalhos,
        Self::Diagnostico,
        Self::Sobre,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Geral => "Geral",
            Self::Video => "Vídeo",
            Self::Audio => "Áudio",
            Self::Vertical => "Saída vertical",
            Self::TelaCheia => "Tela cheia",
            Self::Transicoes => "Transições",
            Self::Coluna => "Coluna central",
            Self::Overlay => "Camadas de overlay",
            Self::PlacaVideo => "Placa de vídeo",
            Self::Saidas => "Saídas e encoders",
            Self::Api => "Controle remoto (API)",
            Self::Atalhos => "Atalhos",
            Self::Diagnostico => "Diagnóstico",
            Self::Sobre => "Sobre",
        }
    }
}

pub(crate) struct SettingsDialog {
    page: SettingsPage,
    video: VideoFormat,
    quick_play: TransitionConfig,
    transitions: [TransitionConfig; 4],
    ftb_ms: u32,
    /// Camadas de overlay 1–4 travadas (só a automação põe e tira; a PlayList tira).
    overlay_locks: [bool; OVERLAY_CHANNELS],
    audio: AudioSettings,
    interface: InterfaceSettings,
    devices: Vec<String>,
    /// Página "Saída vertical" (prévia ao vivo do rascunho).
    vertical: super::vertical::VerticalPanel,
    /// Página "Controle remoto (API)".
    api: super::api::ApiPanel,
    /// Página "Placa de vídeo".
    gpu: GpuSettings,
    /// Como estava ao abrir (para saber se há mudanças no X).
    initial: Settings,
    /// Pergunta "Salvar as mudanças?" aberta.
    asking: bool,
}

impl SettingsDialog {
    pub(crate) fn new(settings: &Settings, page: SettingsPage, devices: Vec<String>) -> Self {
        Self {
            page,
            video: settings.video,
            quick_play: settings.quick_play,
            transitions: settings.transitions,
            ftb_ms: settings.ftb_duration_ms,
            overlay_locks: settings.overlays.channels.map(|c| c.locked),
            audio: settings.audio.clone(),
            interface: settings.interface.clone(),
            devices,
            vertical: super::vertical::VerticalPanel::new(settings.vertical.clone()),
            api: super::api::ApiPanel::new(&settings.api),
            gpu: settings.gpu.clone(),
            initial: settings.clone(),
            asking: false,
        }
    }

    /// Põe o rascunho de todas as páginas em `s`.
    fn apply(&self, s: &mut Settings) {
        s.video = self.video;
        s.quick_play = self.quick_play;
        s.transitions = self.transitions;
        s.ftb_duration_ms = self.ftb_ms;
        for (c, locked) in s.overlays.channels.iter_mut().zip(self.overlay_locks) {
            c.locked = locked;
        }
        s.audio = self.audio.clone();
        // Divisórias (altura do Preview/Output, largura do mixer) mudam na tela
        // principal, não aqui: Salvar não volta ao que eram ao abrir.
        let (share, mixer_width) = (s.interface.production_share, s.interface.audio_mixer_width);
        s.interface = self.interface.clone();
        s.interface.production_share = share;
        s.interface.audio_mixer_width = mixer_width;
        s.vertical = self.vertical.draft().clone();
        s.api = self.api.draft.clone();
        s.gpu = self.gpu.clone();
    }

    /// Alguma página mudou desde que a janela abriu.
    fn changed(&self) -> bool {
        let mut s = self.initial.clone();
        self.apply(&mut s);
        s != self.initial
    }

    /// Fechou sem salvar: a vertical volta ao que estava salvo.
    pub(crate) fn discard(&self, app: &SintoniaApp) {
        self.vertical.revert(app);
    }

    fn save(&mut self, app: &mut SintoniaApp) -> bool {
        let restart = self.video != app.engine.format();
        app.light_theme = self.interface.light_theme;
        app.show_audio_mixer = self.interface.show_audio_mixer;
        app.mixer_collapsed = self.interface.audio_mixer_collapsed;
        match app.engine.update_settings(|s| self.apply(s)) {
            Ok(()) => {
                self.vertical.mark_saved();
                app.screens.apply_saved(&self.interface.fullscreen);
                if restart {
                    // O formato só vale ao abrir: pergunta se reabre agora.
                    app.reopen_prompt = true;
                } else {
                    app.toasts.info("Configurações salvas.");
                }
                true
            }
            Err(e) => {
                app.toasts.error(format!("Falha ao salvar: {e}"));
                false
            }
        }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        self.vertical
            .sync(ctx, app, self.page == SettingsPage::Vertical);
        egui::Window::new(
            RichText::new("Configurações")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .centered(
            ctx,
            egui::Id::unique("janela-configuracoes"),
            ctx.content_rect().center(),
        )
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([
            960.0,
            (ctx.content_rect().height() - 110.0).clamp(480.0, 760.0),
        ])
        .show(ctx, |ui| {
            egui::Panel::bottom("settings_footer")
                .frame(egui::Frame::new().inner_margin(super::FOOTER_MARGIN))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let note = match self.page {
                            SettingsPage::Vertical => {
                                "A prévia mostra as mudanças na hora; Salvar guarda."
                            }
                            SettingsPage::Video => {
                                "O formato do projeto vale ao reabrir o programa."
                            }
                            SettingsPage::Api => "Salvar liga, desliga ou muda a API na hora.",
                            SettingsPage::TelaCheia => {
                                "Salvar guarda; com a Tela cheia aberta, ela muda de lugar na hora."
                            }
                            SettingsPage::PlacaVideo => {
                                "O teste usa a placa marcada acima; Salvar guarda a escolha."
                            }
                            SettingsPage::Audio => {
                                "As mudanças de áudio valem na hora, sem reiniciar."
                            }
                            SettingsPage::Saidas => {
                                "Só consulta; os botões da placa de vídeo, quando aparecem, valem na hora."
                            }
                            SettingsPage::Atalhos
                            | SettingsPage::Diagnostico
                            | SettingsPage::Sobre => "Só consulta: nada nesta página muda.",
                            _ => "Salvar guarda as mudanças; Cancelar descarta.",
                        };
                        ui.label(RichText::new(note).color(color::text_dim()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_button(ui, "Salvar").clicked() && self.save(app) {
                                keep = false;
                            }
                            if secondary_button(ui, "Cancelar").clicked() {
                                keep = false;
                            }
                        });
                    });
                });
            egui::Panel::left("settings_nav")
                .exact_size(190.0)
                .resizable(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    left: 0,
                    right: 14,
                    top: 4,
                    bottom: 10,
                }))
                .show(ui, |ui| self.nav(ui));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().inner_margin(super::CONTENT_MARGIN))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Folga para a barra de rolagem não cobrir texto nem botões.
                            ui.set_max_width(ui.available_width() - 14.0);
                            ui.add_space(2.0);
                            match self.page {
                                SettingsPage::Geral => self.page_general(ui),
                                SettingsPage::Video => self.page_video(ui, app),
                                SettingsPage::Audio => self.page_audio(ui, app),
                                SettingsPage::Vertical => {
                                    Self::title(
                                        ui,
                                        "Saída vertical",
                                        "9:16 para Instagram, TikTok, Shorts e Kwai",
                                    );
                                    self.vertical.page(ui, app);
                                }
                                SettingsPage::TelaCheia => {
                                    Self::title(
                                        ui,
                                        "Tela cheia",
                                        "o Output num monitor, projetor ou TV",
                                    );
                                    super::fullscreen::page(
                                        ui,
                                        &mut self.interface.fullscreen,
                                        app,
                                    );
                                }
                                SettingsPage::Transicoes => self.page_transitions(ui),
                                SettingsPage::Coluna => self.page_column(ui),
                                SettingsPage::Overlay => self.page_overlay(ui, app),
                                SettingsPage::PlacaVideo => {
                                    Self::title(ui, "Placa de vídeo", "qual placa o programa usa");
                                    super::gpu::page(ui, &mut self.gpu, app);
                                }
                                SettingsPage::Saidas => page_outputs(ui, app),
                                SettingsPage::Api => {
                                    Self::title(
                                        ui,
                                        "Controle remoto (API)",
                                        "Companion, Stream Deck e sistemas próprios",
                                    );
                                    let saved = app.engine.settings().api;
                                    self.api.page(ui, &app.api.status(), &saved);
                                }
                                SettingsPage::Atalhos => page_shortcuts(ui),
                                SettingsPage::Diagnostico => page_diagnostics(ui, app),
                                SettingsPage::Sobre => page_about(ui, app),
                            }
                        });
                });
        });
        let changed = keep && self.changed();
        let step =
            super::unsaved::close_step(ctx, "Configurações", !open, changed, &mut self.asking);
        let saved = step == super::unsaved::CloseStep::Save && self.save(app);
        if !keep || saved || step == super::unsaved::CloseStep::Close {
            // Fechar sem salvar (depois de Salvar não há diferença): volta ao salvo.
            self.discard(app);
            return false;
        }
        true
    }

    fn nav(&mut self, ui: &mut Ui) {
        // Na janela baixa (tela pequena) as linhas encolhem para caber todas.
        let n = SettingsPage::ALL.len() as f32;
        let gap = ui.spacing().item_spacing.y;
        let row = ((ui.available_height() - gap * (n - 1.0)) / n).clamp(22.0, 34.0);
        for page in SettingsPage::ALL {
            let selected = self.page == page;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::click());
            let painter = ui.painter_at(rect);
            if selected || response.hovered() {
                painter.rect_filled(rect, CornerRadius::same(7), color::panel_2());
            }
            if selected {
                painter.rect_filled(
                    egui::Rect::from_min_size(rect.min, vec2(2.5, rect.height())),
                    CornerRadius::ZERO,
                    color::program(),
                );
            }
            let (font, c) = if selected {
                (theme::forte(13.5), color::text())
            } else {
                (egui::FontId::proportional(13.5), color::text_dim())
            };
            painter.text(
                pos2(rect.min.x + 14.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                page.label(),
                font,
                c,
            );
            if response.clicked() {
                self.page = page;
            }
        }
    }

    fn title(ui: &mut Ui, title: &str, subtitle: &str) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .font(theme::titulo(18.0))
                    .color(color::text()),
            );
            ui.label(RichText::new(subtitle).color(color::text_dim()));
        });
        ui.add_space(8.0);
    }

    fn page_general(&mut self, ui: &mut Ui) {
        Self::title(ui, "Geral", "aparência e comportamento");
        section(ui, "TEMA");
        ui.horizontal(|ui| {
            crate::widgets::radio_value(
                ui,
                &mut self.interface.light_theme,
                false,
                "Escuro (padrão do Sintonia)",
            );
            crate::widgets::radio_value(ui, &mut self.interface.light_theme, true, "Claro");
        });
        ui.add_space(10.0);
        section(ui, "JANELA");
        crate::widgets::checkbox(
            ui,
            &mut self.interface.show_audio_mixer,
            "Mostrar o mixer de áudio ao lado das entradas",
        );
        crate::widgets::checkbox(
            ui,
            &mut self.interface.audio_mixer_collapsed,
            "Começar com o mixer de áudio minimizado",
        );
        crate::widgets::checkbox(
            ui,
            &mut self.interface.confirm_close,
            "Perguntar antes de fechar o programa",
        );
        crate::widgets::checkbox(
            ui,
            &mut self.interface.confirm_close_when_live,
            "Perguntar sempre que houver transmissão ou gravação no ar",
        );
    }

    fn page_video(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        Self::title(ui, "Vídeo", "formato do projeto");
        Grid::new("video_grid")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .show(ui, |ui| {
                field_label(ui, "Formato do projeto");
                ComboBox::from_id_salt("video_format")
                    .width(280.0)
                    .selected_text(self.video.label())
                    .show_ui(ui, |ui| {
                        for f in VideoFormat::PRESETS {
                            ui.selectable_value(&mut self.video, f, f.label());
                        }
                    });
                ui.end_row();
            });
        ui.add_space(6.0);
        if self.video != app.engine.format() {
            ui.label(
                RichText::new(
                    "O formato vale ao abrir o programa: ao salvar, o Sintonia Stream \
                     pergunta se reabre agora.",
                )
                .color(color::warning()),
            );
        }
        ui.label(
            RichText::new(
                "Todas as entradas são convertidas para este formato. Transmissões podem \
                 usar uma resolução menor (Qualidade de cada destino).",
            )
            .color(color::text_dim()),
        );
        ui.add_space(6.0);
        let note = if self.video.is_portrait() {
            Some(
                "Projeto em pé: Preview e Output ficam verticais e você transmite direto \
                 para Instagram, TikTok e Shorts — sem precisar da Saída vertical.",
            )
        } else if self.video.width.min(self.video.height) >= 1440 {
            Some(
                "2K e 4K pedem um computador forte: prefira encoder de placa de vídeo \
                 (NVENC, Quick Sync, AMF) e transmita em 1080p (Qualidade de cada destino).",
            )
        } else {
            None
        };
        if let Some(note) = note {
            ui.label(RichText::new(note).color(color::info()));
        }
    }

    fn page_audio(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        Self::title(
            ui,
            "Áudio",
            "loudness do master e fones/caixas do computador",
        );

        // ---- Padrão de loudness
        section(ui, "PADRÃO DE LOUDNESS DO MASTER");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = (ui.available_width() - 24.0) / 4.0;
            for std in LoudnessStandard::ALL {
                let t = std.target(self.audio.custom_target);
                let value = format!("{} {}", format_db(Some(t.integrated_lufs)), std.unit());
                if choice_card(
                    ui,
                    vec2(w, 78.0),
                    std.label(),
                    Some(&value),
                    std.usage(),
                    self.audio.loudness_standard == std,
                    color::preview(),
                )
                .clicked()
                {
                    self.audio.loudness_standard = std;
                }
            }
        });
        ui.add_space(6.0);
        self.loudness_values(ui);

        // ---- O que fazer
        super::divider(ui);
        section(ui, "AJUSTE AUTOMÁTICO DO VOLUME");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = (ui.available_width() - 16.0) / 3.0;
            for (mode, title, hint) in [
                (
                    LoudnessMode::Measure,
                    "Só medir",
                    "mostra LUFS e pico real; não mexe no volume",
                ),
                (
                    LoudnessMode::Normalize,
                    "Normalizar",
                    "ajusta o volume devagar, sem \"bombar\", até o alvo",
                ),
                (
                    LoudnessMode::NormalizeAndLimit,
                    "Normalizar + limitador",
                    "e segura o pico real abaixo do máximo",
                ),
            ] {
                if choice_card(
                    ui,
                    vec2(w, 62.0),
                    title,
                    None,
                    hint,
                    self.audio.loudness_mode == mode,
                    color::program(),
                )
                .on_hover_text(mode.description())
                .clicked()
                {
                    self.audio.loudness_mode = mode;
                }
            }
        });
        ui.add_space(10.0);
        Grid::new("audio_meter")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(150.0)
            .show(ui, |ui| {
                field_label(ui, "Medidor do master");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (lufs, text) in [(true, "LUFS + pico real"), (false, "Só pico (dBFS)")] {
                        if crate::widgets::labeled_button(
                            ui,
                            None,
                            text,
                            vec2(140.0, 28.0),
                            (self.audio.master_meter_lufs == lufs).then(color::program),
                            true,
                        )
                        .clicked()
                        {
                            self.audio.master_meter_lufs = lufs;
                        }
                    }
                });
                ui.end_row();
            });

        // ---- Monitor
        super::divider(ui);
        section(ui, "OUVIR NO COMPUTADOR (FONES / CAIXAS)");
        let monitor = &mut self.audio.monitor;
        Grid::new("monitor_grid")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .min_col_width(150.0)
            .show(ui, |ui| {
                field_label(ui, "Monitor");
                crate::widgets::checkbox(ui, &mut monitor.enabled, "Tocar o master no computador");
                ui.end_row();
                let on = monitor.enabled;
                field_label(ui, "Dispositivo");
                ui.add_enabled_ui(on, |ui| {
                    let label = monitor
                        .device
                        .clone()
                        .unwrap_or_else(|| "Padrão do sistema".to_owned());
                    ComboBox::from_id_salt("monitor_device")
                        .width(360.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut monitor.device, None, "Padrão do sistema");
                            for d in &self.devices {
                                ui.selectable_value(&mut monitor.device, Some(d.clone()), d);
                            }
                        });
                });
                ui.end_row();
                field_label(ui, "Volume");
                ui.add_enabled_ui(on, |ui| {
                    let mut pct = (monitor.volume * 100.0).round();
                    if ui
                        .add(
                            egui::Slider::new(&mut pct, 0.0..=200.0)
                                .step_by(5.0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        monitor.volume = pct / 100.0;
                    }
                });
                ui.end_row();
            });
        ui.add_space(4.0);
        if let Some(err) = &app.snapshot.monitor.error {
            ui.label(
                RichText::new(
                    "Não foi possível abrir os fones/caixas escolhidos. Confira se o aparelho \
                     está ligado ou escolha outro dispositivo.",
                )
                .size(12.0)
                .color(color::warning()),
            )
            .on_hover_text(err.as_str());
        } else {
            ui.label(
                RichText::new(
                    "Só para você ouvir: não muda o volume da transmissão nem da gravação.",
                )
                .size(12.0)
                .color(color::text_dim()),
            );
        }
    }

    /// Alvo, pico e tolerância do padrão escolhido (editáveis no Personalizado).
    fn loudness_values(&mut self, ui: &mut Ui) {
        let target = self
            .audio
            .loudness_standard
            .target(self.audio.custom_target);
        if self.audio.loudness_standard != LoudnessStandard::Custom {
            ui.label(
                RichText::new(format!(
                    "Pico real máximo {} dBTP · tolerância ±{} LU · medição ITU-R \
                     BS.1770-4 em 48 kHz",
                    format_db(Some(target.true_peak_dbtp)),
                    crate::widgets::decimal_br(format!("{:.1}", target.tolerance_lu))
                ))
                .size(12.0)
                .color(color::text_dim()),
            );
            return;
        }
        let c = &mut self.audio.custom_target;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            field_label(ui, "Alvo");
            ui.add(
                egui::DragValue::new(&mut c.integrated_lufs)
                    .range(-36.0..=-8.0)
                    .speed(0.1)
                    .max_decimals(1)
                    .virgula()
                    .suffix(" LUFS"),
            );
            ui.add_space(12.0);
            field_label(ui, "Pico real máximo");
            ui.add(
                egui::DragValue::new(&mut c.true_peak_dbtp)
                    .range(-9.0..=0.0)
                    .speed(0.1)
                    .max_decimals(1)
                    .virgula()
                    .suffix(" dBTP"),
            );
            ui.add_space(12.0);
            field_label(ui, "Tolerância");
            ui.add(
                egui::DragValue::new(&mut c.tolerance_lu)
                    .range(0.5..=5.0)
                    .speed(0.1)
                    .max_decimals(1)
                    .virgula()
                    .prefix("±")
                    .suffix(" LU"),
            );
        });
    }

    /// Travar camadas de overlay: o operador (tela e API) não mexe; só a
    /// automação e a PlayList.
    fn page_overlay(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        Self::title(ui, "Camadas de overlay", "travar para só a automação mexer");
        section(ui, "CAMADAS TRAVADAS");
        ui.label(
            RichText::new(
                "Numa camada travada só a automação põe ou tira; a PlayList (opção de tirar \
                 os overlays ao começar) também tira. Na tela e \
                 pela API ninguém mexe nela: os botões 1–4 ficam apagados (acesos meio \
                 foscos quando ela está no ar), \"Tirar todas do ar\" passa por cima, os \
                 textos do título que está nela não mudam e a entrada que está nela não \
                 pode ser fechada. As saídas continuam iguais. Vai junto no preset.",
            )
            .color(color::text_dim()),
        );
        ui.add_space(8.0);
        for (ch, locked) in self.overlay_locks.iter_mut().enumerate() {
            let layer = app.snapshot.mixer.overlays[ch];
            ui.horizontal(|ui| {
                crate::widgets::checkbox(ui, locked, &format!("Travar a camada {}", ch + 1));
                let now = match (layer.input, layer.preview) {
                    (Some(id), _) => format!("no ar: {}", app.input_label(Some(id))),
                    (None, Some(id)) => format!("só no Preview: {}", app.input_label(Some(id))),
                    (None, None) => "vazia".to_owned(),
                };
                ui.label(RichText::new(now).size(12.0).color(color::text_dim()));
            });
        }
    }

    /// Coluna central (entre o Preview e o Output): o que aparece e os relógios.
    fn page_column(&mut self, ui: &mut Ui) {
        Self::title(ui, "Coluna central", "entre o Preview e o Output");
        let column = &mut self.interface.center_column;
        section(ui, "O QUE APARECE");
        ui.label(
            RichText::new(
                "Desmarque o que não usa para sobrar espaço na coluna. O que ficar \
                 escondido continua funcionando pelos atalhos de teclado, pela automação \
                 e pela API.",
            )
            .color(color::text_dim()),
        );
        ui.add_space(6.0);
        let check = crate::widgets::checkbox;
        check(ui, &mut column.quick_play, "Quick Play");
        check(ui, &mut column.cut, "Cut");
        for (i, on) in column.transitions.iter_mut().enumerate() {
            let kind = self.transitions[i].kind.label();
            check(ui, on, &format!("Transição {} ({kind})", i + 1));
        }
        check(ui, &mut column.ftb, "FTB (Fade To Black)");
        check(ui, &mut column.overlays, "Overlay 1–4");
        check(
            ui,
            &mut column.tbar,
            "T-bar (com a linha \"Pronto\" embaixo)",
        );

        ui.add_space(12.0);
        section(ui, "RELÓGIOS");
        ui.label(
            RichText::new(
                "Aparecem entre o Overlay e a T-bar, cada um no seu fuso (com horário de \
                 verão automático). Até 4. Em telas mais baixas ficam numa linha só (hora e \
                 nome) para a T-bar não perder curso; esconda acima o que não usa para \
                 sobrar espaço.",
            )
            .color(color::text_dim()),
        );
        ui.add_space(6.0);
        let now = chrono::Utc::now();
        let mut remove = None;
        for (i, clock) in column.clocks.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(color::panel_2())
                .stroke(egui::Stroke::new(1.0, color::border()))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(clock.time_text(now))
                                .font(egui::FontId::monospace(18.0))
                                .color(color::text()),
                        );
                        ui.label(RichText::new(clock.label()).color(color::text_dim()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, "Remover").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let automatic = ColumnClock {
                        name: String::new(),
                        ..clock.clone()
                    }
                    .label();
                    Grid::new(("relogio", i))
                        .num_columns(2)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            field_label(ui, "Nome");
                            ui.add(
                                egui::TextEdit::singleline(&mut clock.name)
                                    .desired_width(240.0)
                                    .char_limit(24)
                                    .hint_text(automatic),
                            );
                            ui.end_row();
                            field_label(ui, "Fuso");
                            crate::widgets::timezone_picker(
                                ui,
                                ("fuso-relogio", i),
                                &mut clock.timezone,
                            );
                            ui.end_row();
                            ui.label("");
                            crate::widgets::checkbox(ui, &mut clock.seconds, "Mostrar os segundos");
                            ui.end_row();
                        });
                });
            ui.add_space(6.0);
        }
        if let Some(i) = remove {
            column.clocks.remove(i);
        }
        if column.clocks.len() < MAX_CLOCKS && secondary_button(ui, "+ Adicionar relógio").clicked()
        {
            column.clocks.push(ColumnClock::default());
        }
        if !column.clocks.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn page_transitions(&mut self, ui: &mut Ui) {
        Self::title(ui, "Transições", "Quick Play, transições 1–4 e FTB");
        let kind_combo = |ui: &mut Ui, id: &str, cfg: &mut TransitionConfig| {
            ui.horizontal(|ui| {
                ComboBox::from_id_salt(id)
                    .width(140.0)
                    .selected_text(cfg.kind.label())
                    .show_ui(ui, |ui| {
                        for k in TransitionKind::ALL {
                            ui.selectable_value(&mut cfg.kind, k, k.label());
                        }
                    });
                ui.add(
                    egui::DragValue::new(&mut cfg.duration_ms)
                        .range(0..=10_000)
                        .speed(10)
                        .suffix(" ms"),
                );
            });
        };
        Grid::new("trans_grid")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .show(ui, |ui| {
                field_label(ui, "Quick Play");
                kind_combo(ui, "qp", &mut self.quick_play);
                ui.end_row();
                for (i, t) in self.transitions.iter_mut().enumerate() {
                    field_label(ui, &format!("Transição {}", i + 1));
                    kind_combo(ui, &format!("tr{i}"), t);
                    ui.end_row();
                }
                field_label(ui, "Fade To Black");
                ui.add(
                    egui::DragValue::new(&mut self.ftb_ms)
                        .range(0..=10_000)
                        .speed(10)
                        .suffix(" ms"),
                );
                ui.end_row();
            });
    }
}

/// O encoder escolhido roda na placa de vídeo? (`None` = processador.)
fn on_gpu(enc: &EncoderSettings, choices: &[(String, String, bool)]) -> bool {
    match &enc.preferred_encoder {
        Some(f) => choices.iter().any(|(_, factory, hw)| factory == f && *hw),
        None => enc.hardware,
    }
}

/// Placa de vídeo (como o "Graphics Adapter" do vMix): mostra onde cada saída
/// codifica e passa tudo para a placa (ou de volta para o processador) num clique.
fn gpu_section(ui: &mut Ui, app: &mut SintoniaApp) {
    let choices = app.engine.diagnostics().video_encoder_choices.clone();
    let gpu = choices
        .iter()
        .find(|(_, _, hw)| *hw)
        .map(|(l, ..)| l.clone());
    let s = app.engine.settings();
    let dests = &s.stream.destinations;
    let gpu_dests = dests
        .iter()
        .filter(|d| on_gpu(&d.encoder, &choices))
        .count();
    let stream = match gpu_dests {
        0 => "processador (x264)",
        n if n == dests.len() => "placa de vídeo",
        _ => "parte na placa, parte no processador",
    };
    let place = |enc: &EncoderSettings| {
        if on_gpu(enc, &choices) {
            "placa de vídeo"
        } else {
            "processador (x264)"
        }
    };
    let rows = [
        ("Transmissão", stream),
        ("Gravação", place(&s.recording.encoder)),
        ("MultiCorder", place(&s.multicorder.encoder)),
    ];
    let all_gpu = gpu_dests == dests.len()
        && on_gpu(&s.recording.encoder, &choices)
        && on_gpu(&s.multicorder.encoder, &choices);

    section(ui, "PLACA DE VÍDEO");
    match &gpu {
        Some(label) => ui.label(
            RichText::new(format!("Encoder da placa: {label}"))
                .strong()
                .color(color::text()),
        ),
        None => ui.label(
            RichText::new(
                "Nenhum encoder de placa de vídeo encontrado (NVIDIA, Intel ou AMD com o \
                 driver atualizado). Tudo codifica no processador.",
            )
            .color(color::warning()),
        ),
    };
    Grid::new("onde-codifica")
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for (what, place) in rows {
                field_label(ui, what);
                let c = if place == "placa de vídeo" {
                    color::preview()
                } else {
                    color::warning()
                };
                ui.label(RichText::new(place).color(c));
                ui.end_row();
            }
        });
    ui.add_space(4.0);
    let Some(label) = gpu else {
        return;
    };
    let set_all = |hardware: bool| {
        move |s: &mut Settings| {
            for d in &mut s.stream.destinations {
                d.encoder.preferred_encoder = None;
                d.encoder.hardware = hardware;
            }
            for enc in [&mut s.recording.encoder, &mut s.multicorder.encoder] {
                enc.preferred_encoder = None;
                enc.hardware = hardware;
            }
        }
    };
    if all_gpu {
        if secondary_button(ui, "Voltar tudo para o processador (x264)").clicked() {
            match app.engine.update_settings(set_all(false)) {
                Ok(()) => app
                    .toasts
                    .info("Transmissão e gravação codificam no processador."),
                Err(e) => app.toasts.error(format!("Não foi possível salvar: {e}")),
            }
        }
    } else {
        if primary_button(ui, &format!("Usar a placa de vídeo em tudo ({label})")).clicked() {
            match app.engine.update_settings(set_all(true)) {
                Ok(()) => app.toasts.info(
                    "Transmissão, gravação e MultiCorder agora codificam na placa de vídeo \
                     (vale na próxima vez que ligar).",
                ),
                Err(e) => app.toasts.error(format!("Não foi possível salvar: {e}")),
            }
        }
        ui.label(
            RichText::new(
                "Codificar 1080p no processador (x264) ocupa vários núcleos. Na placa de \
                 vídeo quase não pesa. Se a placa falhar, volta sozinho para o x264.",
            )
            .size(11.5)
            .color(color::text_faint()),
        );
    }
    ui.add_space(10.0);
}

fn page_outputs(ui: &mut Ui, app: &mut SintoniaApp) {
    SettingsDialog::title(
        ui,
        "Saídas e encoders",
        "o que este computador consegue codificar",
    );
    gpu_section(ui, app);
    let d = app.engine.diagnostics();
    section(ui, "ENCODERS DE VÍDEO (H.264)");
    for (label, factory, hw) in &d.video_encoder_choices {
        ui.horizontal(|ui| {
            let tag = if *hw { "placa" } else { "processador" };
            let c = if *hw {
                color::preview()
            } else {
                color::text_dim()
            };
            ui.label(RichText::new(tag).small().color(c));
            ui.label(label);
            ui.label(
                RichText::new(factory)
                    .monospace()
                    .color(color::text_faint()),
            );
        });
    }
    ui.add_space(8.0);
    section(ui, "ENCODERS DE ÁUDIO (AAC)");
    for e in &d.audio_encoders {
        ui.label(e);
    }
    ui.add_space(8.0);
    ui.label(
        RichText::new(
            "Escolha o encoder de cada saída nas janelas Transmissão, Gravação e MultiCorder.",
        )
        .color(color::text_dim()),
    );
}

fn page_shortcuts(ui: &mut Ui) {
    SettingsDialog::title(ui, "Atalhos", "teclado");
    // Ctrl no Windows e no Linux; Cmd no Mac.
    let command = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let ctrl = |k: &str| format!("{command}+{k}");
    let table = |ui: &mut Ui, id: &str, rows: &[(String, &str)]| {
        Grid::new(id)
            .num_columns(2)
            .spacing([24.0, 8.0])
            .striped(true)
            .show(ui, |ui| {
                for (key, action) in rows {
                    ui.label(RichText::new(key).monospace().strong());
                    ui.label(*action);
                    ui.end_row();
                }
            });
    };
    section(ui, "JANELA PRINCIPAL");
    table(
        ui,
        "atalhos-principal",
        &[
            ("1 … 9".into(), "Coloca a entrada N no Preview"),
            ("Espaço".into(), "Quick Play (transição padrão)"),
            ("Enter".into(), "Cut"),
            ("F".into(), "Fade To Black"),
            ("P".into(), "Tocar/pausar a entrada no Preview"),
            (ctrl("O"), "Adicionar entrada"),
            (ctrl(","), "Configurações"),
            (ctrl("S"), "Salvar preset"),
            (ctrl("Shift+S"), "Salvar preset como"),
            (ctrl("Shift+O"), "Abrir preset"),
            ("F11".into(), "Esta janela em tela cheia"),
            ("Esc".into(), "Fecha a janela aberta (sem salvar)"),
            ("Duplo clique no Preview".into(), "Quick Play"),
            ("Arrastar arquivos".into(), "Adiciona entradas"),
        ],
    );
    ui.add_space(14.0);
    section(ui, "COMPOSER (FORA DE UM CAMPO DE TEXTO)");
    table(
        ui,
        "atalhos-composer",
        &[
            (
                "Setas".into(),
                "Move as camadas escolhidas (com Shift, passo maior)",
            ),
            (ctrl("D"), "Duplica as camadas escolhidas"),
            (ctrl("G"), "Vincula as camadas escolhidas"),
            (ctrl("Shift+G"), "Desvincula"),
            ("Delete".into(), "Apaga as camadas escolhidas"),
            (ctrl("Z"), "Desfaz"),
            (format!("{} ou {}", ctrl("Y"), ctrl("Shift+Z")), "Refaz"),
            (
                format!("{command} ou Shift + clique"),
                "Soma camadas à escolha",
            ),
            (
                "Alt ao arrastar".into(),
                "Solta do ímã (não gruda nas guias)",
            ),
        ],
    );
}

fn page_diagnostics(ui: &mut Ui, app: &SintoniaApp) {
    SettingsDialog::title(ui, "Diagnóstico", "motor de vídeo e desempenho");
    let d = app.engine.diagnostics();
    let stats = app.snapshot.mixer.stats;
    Grid::new("diag")
        .num_columns(2)
        .spacing([18.0, 8.0])
        .show(ui, |ui| {
            field_label(ui, "GStreamer");
            ui.label(&d.gstreamer_version);
            ui.end_row();
            field_label(ui, "Plugins ausentes");
            if d.missing_elements.is_empty() {
                ui.label(RichText::new("nenhum").color(color::preview()));
            } else {
                ui.label(RichText::new(d.missing_elements.join(", ")).color(color::warning()));
            }
            ui.end_row();
            field_label(ui, "Render");
            ui.label(crate::widgets::decimal_br(format!(
                "{:.0} fps · {:.1} ms por quadro · {} perdidos",
                stats.fps, stats.render_time_ms, stats.dropped_frames
            )));
            ui.end_row();
            field_label(ui, "Saída de áudio");
            let m = &app.snapshot.monitor;
            let text = if !m.enabled {
                "desligada".to_owned()
            } else if let Some(e) = &m.error {
                format!("{} — {e}", m.device)
            } else {
                m.device.clone()
            };
            ui.label(text);
            ui.end_row();
            field_label(ui, "Encoders de vídeo");
            ui.label(d.video_encoders.join("\n"));
            ui.end_row();
            field_label(ui, "Encoders de áudio");
            ui.label(d.audio_encoders.join("\n"));
            ui.end_row();
            field_label(ui, "Captura");
            ui.vertical(|ui| {
                for (label, ok) in &d.capture_support {
                    let (mark, c) = if *ok {
                        ("sim", color::preview())
                    } else {
                        ("não", color::text_faint())
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(mark).monospace().color(c));
                        ui.label(label);
                    });
                }
            });
            ui.end_row();
        });
}

fn page_about(ui: &mut Ui, app: &SintoniaApp) {
    ui.horizontal(|ui| {
        if let Some(t) = &app.brand {
            ui.add(
                egui::Image::new(t)
                    .fit_to_exact_size(vec2(56.0, 56.0))
                    .corner_radius(12.0),
            );
        }
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Sintonia")
                    .font(theme::titulo(26.0))
                    .color(color::text()),
            );
            ui.label(RichText::new("Stream").color(color::text_faint()));
        });
    });
    ui.add_space(10.0);
    ui.label(format!("Versão {}", sintonia_engine::core::VERSION));
    ui.label("Software de produção de vídeo ao vivo — Rust + GStreamer.");
    ui.add_space(8.0);
    let repo = sintonia_engine::core::REPOSITORY;
    Grid::new("sobre_autor")
        .num_columns(2)
        .spacing(vec2(12.0, 6.0))
        .show(ui, |ui| {
            ui.label(RichText::new("Criado por").color(color::text_dim()));
            ui.label(RichText::new(sintonia_engine::core::AUTHOR).strong());
            ui.end_row();
            ui.label(RichText::new("GitHub").color(color::text_dim()));
            ui.hyperlink_to(repo.trim_start_matches("https://"), repo)
                .on_hover_text("Abrir a página do projeto no navegador");
            ui.end_row();
            ui.label(RichText::new("Versões").color(color::text_dim()));
            ui.hyperlink_to(
                "Baixar a versão mais recente",
                format!("{repo}/releases/latest"),
            )
            .on_hover_text("Windows, macOS e Linux");
            ui.end_row();
        });
    ui.add_space(8.0);
    ui.label(
        RichText::new(
            "Fontes IBM Plex e Space Grotesk (SIL Open Font License). GStreamer (LGPL); \
             o pacote do Windows inclui plugins GPL (x264).",
        )
        .small()
        .color(color::text_dim()),
    );
}
