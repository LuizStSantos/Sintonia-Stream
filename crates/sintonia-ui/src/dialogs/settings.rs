//! Janela Configurações: menu lateral com páginas (como o vMix).

use egui::{ComboBox, CornerRadius, Grid, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::core::loudness::{LoudnessMode, LoudnessStandard, format_db};
use sintonia_engine::core::settings::{AudioSettings, InterfaceSettings, Settings};
use sintonia_engine::core::{TransitionConfig, TransitionKind, VideoFormat};

use super::{choice_card, field_label, primary_button, secondary_button, section};
use crate::app::SintoniaApp;
use crate::theme::{self, color};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    Geral,
    Video,
    Audio,
    Transicoes,
    Saidas,
    Atalhos,
    Diagnostico,
    Sobre,
}

impl SettingsPage {
    const ALL: [Self; 8] = [
        Self::Geral,
        Self::Video,
        Self::Audio,
        Self::Transicoes,
        Self::Saidas,
        Self::Atalhos,
        Self::Diagnostico,
        Self::Sobre,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Geral => "Geral",
            Self::Video => "Vídeo",
            Self::Audio => "Áudio",
            Self::Transicoes => "Transições",
            Self::Saidas => "Saídas e encoders",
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
    audio: AudioSettings,
    interface: InterfaceSettings,
    devices: Vec<String>,
}

impl SettingsDialog {
    pub(crate) fn new(settings: &Settings, page: SettingsPage, devices: Vec<String>) -> Self {
        Self {
            page,
            video: settings.video,
            quick_play: settings.quick_play,
            transitions: settings.transitions,
            ftb_ms: settings.ftb_duration_ms,
            audio: settings.audio.clone(),
            interface: settings.interface.clone(),
            devices,
        }
    }

    fn save(&self, app: &mut SintoniaApp) -> bool {
        let (video, qp, tr, ftb) = (self.video, self.quick_play, self.transitions, self.ftb_ms);
        let audio = self.audio.clone();
        let interface = self.interface.clone();
        let restart = video != app.engine.format();
        app.light_theme = interface.light_theme;
        app.show_audio_mixer = interface.show_audio_mixer;
        app.mixer_collapsed = interface.audio_mixer_collapsed;
        match app.engine.update_settings(|s| {
            s.video = video;
            s.quick_play = qp;
            s.transitions = tr;
            s.ftb_duration_ms = ftb;
            s.audio = audio;
            s.interface = interface;
        }) {
            Ok(()) => {
                if restart {
                    app.toasts
                        .info("O novo formato de vídeo vale ao reiniciar o Sintonia Stream.");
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
        egui::Window::new(
            RichText::new("Configurações")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-configuracoes"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([
            960.0,
            (ctx.content_rect().height() - 120.0).clamp(480.0, 680.0),
        ])
        .show(ctx, |ui| {
            egui::Panel::bottom("settings_footer")
                .frame(egui::Frame::new().inner_margin(super::FOOTER_MARGIN))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("As mudanças de áudio valem na hora, sem reiniciar.")
                                .color(color::text_dim()),
                        );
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
                            ui.add_space(2.0);
                            match self.page {
                                SettingsPage::Geral => self.page_general(ui),
                                SettingsPage::Video => self.page_video(ui, app),
                                SettingsPage::Audio => self.page_audio(ui, app),
                                SettingsPage::Transicoes => self.page_transitions(ui),
                                SettingsPage::Saidas => page_outputs(ui, app),
                                SettingsPage::Atalhos => page_shortcuts(ui),
                                SettingsPage::Diagnostico => page_diagnostics(ui, app),
                                SettingsPage::Sobre => page_about(ui, app),
                            }
                        });
                });
        });
        open && keep
    }

    fn nav(&mut self, ui: &mut Ui) {
        for page in SettingsPage::ALL {
            let selected = self.page == page;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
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
                    .width(220.0)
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
                RichText::new("O novo formato será aplicado ao reiniciar o Sintonia Stream.")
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
    }

    fn page_audio(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        Self::title(ui, "Áudio", "saída master · loudness · monitor");
        section(ui, "PADRÃO DE LOUDNESS DO MASTER");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = (ui.available_width() - 24.0) / 4.0;
            for std in LoudnessStandard::ALL {
                let t = std.target(self.audio.custom_target);
                let value = format!("{} {}", format_db(Some(t.integrated_lufs)), std.unit());
                if choice_card(
                    ui,
                    vec2(w, 86.0),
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
        ui.add_space(8.0);
        let target = self
            .audio
            .loudness_standard
            .target(self.audio.custom_target);
        let custom = self.audio.loudness_standard == LoudnessStandard::Custom;
        Grid::new("loudness_values")
            .num_columns(6)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                field_label(ui, "Alvo integrado");
                if custom {
                    ui.add(
                        egui::DragValue::new(&mut self.audio.custom_target.integrated_lufs)
                            .range(-36.0..=-8.0)
                            .speed(0.1)
                            .suffix(" LUFS"),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            format_db(Some(target.integrated_lufs)),
                            self.audio.loudness_standard.unit()
                        ))
                        .monospace(),
                    );
                }
                field_label(ui, "Pico real máximo");
                if custom {
                    ui.add(
                        egui::DragValue::new(&mut self.audio.custom_target.true_peak_dbtp)
                            .range(-9.0..=0.0)
                            .speed(0.1)
                            .suffix(" dBTP"),
                    );
                } else {
                    ui.label(
                        RichText::new(format!("{} dBTP", format_db(Some(target.true_peak_dbtp))))
                            .monospace(),
                    );
                }
                field_label(ui, "Tolerância");
                if custom {
                    ui.add(
                        egui::DragValue::new(&mut self.audio.custom_target.tolerance_lu)
                            .range(0.5..=5.0)
                            .speed(0.1)
                            .prefix("±")
                            .suffix(" LU"),
                    );
                } else {
                    ui.label(RichText::new(format!("±{:.0} LU", target.tolerance_lu)).monospace());
                }
                ui.end_row();
            });
        ui.label(
            RichText::new("Medição integrada com gate (ITU-R BS.1770-4).")
                .small()
                .color(color::text_dim()),
        );

        ui.add_space(10.0);
        section(ui, "O QUE FAZER COM O ÁUDIO");
        for mode in LoudnessMode::ALL {
            let selected = self.audio.loudness_mode == mode;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
            let painter = ui.painter_at(rect.expand(1.0));
            painter.rect_filled(
                rect,
                CornerRadius::same(9),
                if selected {
                    color::panel_2()
                } else {
                    color::panel()
                },
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(9),
                Stroke::new(
                    1.0,
                    if selected {
                        color::program()
                    } else {
                        color::border()
                    },
                ),
                StrokeKind::Inside,
            );
            let c = pos2(rect.min.x + 18.0, rect.center().y);
            painter.circle_stroke(
                c,
                7.0,
                Stroke::new(
                    2.0,
                    if selected {
                        color::program()
                    } else {
                        color::text_faint()
                    },
                ),
            );
            if selected {
                painter.circle_filled(c, 3.5, color::program());
            }
            painter.text(
                pos2(rect.min.x + 36.0, rect.min.y + 14.0),
                egui::Align2::LEFT_CENTER,
                mode.label(),
                theme::forte(13.5),
                color::text(),
            );
            painter.text(
                pos2(rect.min.x + 36.0, rect.min.y + 32.0),
                egui::Align2::LEFT_CENTER,
                mode.description(),
                egui::FontId::proportional(12.0),
                color::text_dim(),
            );
            if response.clicked() {
                self.audio.loudness_mode = mode;
            }
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Medidor do master:").color(color::text_dim()));
            crate::widgets::radio_value(
                ui,
                &mut self.audio.master_meter_lufs,
                true,
                "LUFS + pico real",
            );
            crate::widgets::radio_value(
                ui,
                &mut self.audio.master_meter_lufs,
                false,
                "Só pico (dBFS)",
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("48 kHz").monospace());
                ui.label(RichText::new("Taxa de amostragem:").color(color::text_dim()));
            });
        });

        ui.add_space(12.0);
        section(ui, "OUVIR NO COMPUTADOR (FONES / CAIXAS)");
        let monitor = &mut self.audio.monitor;
        Grid::new("monitor_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                field_label(ui, "Monitor");
                crate::widgets::checkbox(ui, &mut monitor.enabled, "Tocar o master no computador");
                ui.end_row();
                field_label(ui, "Dispositivo");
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
                ui.end_row();
                field_label(ui, "Volume do monitor");
                ui.add(egui::Slider::new(&mut monitor.volume, 0.0..=2.0).show_value(false));
                ui.end_row();
            });
        if let Some(err) = &app.snapshot.monitor.error {
            ui.label(
                RichText::new(format!("Problema na saída de áudio: {err}")).color(color::warning()),
            );
        }
    }

    fn page_transitions(&mut self, ui: &mut Ui) {
        Self::title(ui, "Transições", "Quick Play, botões 1–4 e FTB");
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
                    field_label(ui, &format!("Botão {}", i + 1));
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

fn page_outputs(ui: &mut Ui, app: &SintoniaApp) {
    SettingsDialog::title(
        ui,
        "Saídas e encoders",
        "o que este computador consegue codificar",
    );
    let d = app.engine.diagnostics();
    section(ui, "ENCODERS DE VÍDEO (H.264)");
    for (label, factory, hw) in &d.video_encoder_choices {
        ui.horizontal(|ui| {
            let tag = if *hw { "hardware" } else { "software" };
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
        RichText::new("Escolha o encoder de cada saída nas janelas Transmissão e Gravação.")
            .color(color::text_dim()),
    );
}

fn page_shortcuts(ui: &mut Ui) {
    SettingsDialog::title(ui, "Atalhos", "teclado");
    Grid::new("shortcuts")
        .num_columns(2)
        .spacing([24.0, 8.0])
        .striped(true)
        .show(ui, |ui| {
            for (key, action) in [
                ("1 … 9", "Coloca a entrada N no Preview"),
                ("Espaço", "Quick Play (transição padrão)"),
                ("Enter", "Cut"),
                ("F", "Fade To Black"),
                ("P", "Play/Pause da entrada no Preview"),
                (
                    if cfg!(target_os = "macos") {
                        "Cmd+O"
                    } else {
                        "Ctrl+O"
                    },
                    "Adicionar entrada",
                ),
                (
                    if cfg!(target_os = "macos") {
                        "Cmd+,"
                    } else {
                        "Ctrl+,"
                    },
                    "Configurações",
                ),
                (
                    if cfg!(target_os = "macos") {
                        "Cmd+S"
                    } else {
                        "Ctrl+S"
                    },
                    "Salvar preset",
                ),
                (
                    if cfg!(target_os = "macos") {
                        "Cmd+Shift+S"
                    } else {
                        "Ctrl+Shift+S"
                    },
                    "Salvar preset como",
                ),
                (
                    if cfg!(target_os = "macos") {
                        "Cmd+Shift+O"
                    } else {
                        "Ctrl+Shift+O"
                    },
                    "Abrir preset",
                ),
                ("F11", "Tela cheia"),
                ("Esc", "Fecha a janela aberta"),
                ("Duplo clique no Preview", "Quick Play"),
                ("Arrastar arquivos", "Adiciona entradas"),
            ] {
                ui.label(RichText::new(key).monospace().strong());
                ui.label(action);
                ui.end_row();
            }
        });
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
            ui.label(format!(
                "{:.0} fps · {:.1} ms por quadro · {} perdidos",
                stats.fps, stats.render_time_ms, stats.dropped_frames
            ));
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
    ui.label(
        RichText::new(
            "Fontes IBM Plex e Space Grotesk (SIL Open Font License). GStreamer (LGPL); \
             o pacote do Windows inclui plugins GPL (x264).",
        )
        .small()
        .color(color::text_dim()),
    );
}
