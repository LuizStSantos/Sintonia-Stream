//! Janela Externa (engrenagem ao lado do botão), no molde da Transmissão: à
//! esquerda a lista das saídas — NDI para a rede (vários nomes ao mesmo tempo)
//! e SDI/HDMI das placas Blackmagic DeckLink (uma por conector; Duo/Quad:
//! várias) — e à direita os ajustes da escolhida: nome, imagem (tamanho ou
//! formato, quadros por segundo, 8/10 bits) e o que ela mostra (o Output com as
//! camadas escolhidas e o som do master, ou uma entrada crua com o som dela).

use std::time::Duration;

use egui::{
    Align, Align2, ComboBox, CornerRadius, FontId, Grid, Label, Layout, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use sintonia_engine::core::VideoFormat;
use sintonia_engine::core::ndi::{MAX_NDI_OUTPUTS, NDI_HEIGHTS, NDI_RATES, NdiOutput, fps_label};
use sintonia_engine::core::overlay::OVERLAY_CHANNELS;
use sintonia_engine::core::sdi::{
    ExternalSource, SDI_RESOLUTIONS, SdiDevice, SdiOutput, sdi_mode, sdi_modes_of,
};
use sintonia_engine::core::settings::ExternalSettings;
use sintonia_engine::core::state::OutputState;
use sintonia_engine::core::time::format_hms;

use super::unsaved::CloseStep;
use super::{divider, field_label, primary_button, secondary_button, section, status_dot};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{icon_button, labeled_button, paint_fit_text};

/// Largura da lista de saídas (à esquerda).
const LIST_W: f32 = 280.0;
/// Saídas SDI que dá para criar (DeckLink 8K Pro / Quad 2 têm até 8 conectores).
const MAX_SDI: usize = 8;

/// A saída escolhida na lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selected {
    Ndi(usize),
    Sdi(usize),
}

/// Como uma saída está agora.
#[derive(Debug, Clone, PartialEq)]
enum Live {
    Parada,
    Ligando,
    NoAr(Duration),
    Problema(String),
}

impl Live {
    /// Pelo rótulo que a engine dá à saída ligada ("NDI · Retorno",
    /// "SDI · Telão"): o rótulo é o nome ou o nome seguido de " · detalhes".
    fn of(app: &SintoniaApp, name: &str) -> Self {
        let Some((_, info)) = app.snapshot.external.iter().find(|(label, _)| {
            label
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
        }) else {
            return Self::Parada;
        };
        match &info.state {
            OutputState::Running { since } => Self::NoAr(since.elapsed()),
            OutputState::Error(e) => Self::Problema(info.note.clone().unwrap_or_else(|| e.clone())),
            OutputState::Idle => Self::Parada,
            OutputState::Starting | OutputState::Stopping => Self::Ligando,
        }
    }

    /// Cor da bolinha na lista (nenhuma = saída desligada).
    fn dot(&self, enabled: bool) -> Option<egui::Color32> {
        match self {
            Self::NoAr(_) => Some(color::program()),
            Self::Ligando | Self::Problema(_) => Some(color::warning()),
            Self::Parada if enabled => Some(color::text_faint()),
            Self::Parada => None,
        }
    }
}

pub(crate) struct ExternalDialog {
    draft: ExternalSettings,
    selected: Selected,
    /// Como está salvo (para saber se há mudanças no X).
    saved: ExternalSettings,
    /// Pergunta "Salvar as mudanças?" aberta.
    asking: bool,
}

impl ExternalDialog {
    pub(crate) fn new(draft: ExternalSettings) -> Self {
        // Abre na primeira saída ligada (a que o operador mais deve querer ver).
        let selected = if let Some(i) = draft.ndi.iter().position(|o| o.enabled) {
            Selected::Ndi(i)
        } else if let Some(i) = draft.sdi.iter().position(|o| o.enabled) {
            Selected::Sdi(i)
        } else {
            Selected::Ndi(0)
        };
        Self {
            saved: draft.clone(),
            draft,
            selected,
            asking: false,
        }
    }

    fn save(&mut self, app: &mut SintoniaApp) -> bool {
        let draft = self.draft.clone();
        match app.engine.update_settings(|s| s.external = draft) {
            Ok(()) => {
                // "Salvar e ligar" deixa a janela aberta: o salvo passa a ser este.
                self.saved = self.draft.clone();
                true
            }
            Err(e) => {
                app.toasts.error(format!("Falha ao salvar: {e}"));
                false
            }
        }
    }

    /// Mantém a escolha dentro das listas (depois de tirar uma saída).
    fn clamp_selection(&mut self) {
        let (ndi, sdi) = (self.draft.ndi.len(), self.draft.sdi.len());
        self.selected = match self.selected {
            Selected::Ndi(i) if i < ndi => Selected::Ndi(i),
            Selected::Sdi(i) if i < sdi => Selected::Sdi(i),
            Selected::Ndi(_) if ndi > 0 => Selected::Ndi(ndi - 1),
            Selected::Sdi(_) if sdi > 0 => Selected::Sdi(sdi - 1),
            _ if ndi > 0 => Selected::Ndi(0),
            _ => Selected::Sdi(0),
        };
    }

    /// Desenha a janela. Retorna `false` quando deve fechar.
    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        self.clamp_selection();
        egui::Window::new(
            RichText::new("Saída Externa")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .centered(
            ctx,
            egui::Id::unique("janela-externa"),
            ctx.content_rect().center(),
        )
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([
            940.0,
            (ctx.content_rect().height() - 110.0).clamp(460.0, 620.0),
        ])
        .show(ctx, |ui| {
            egui::Panel::bottom("externa_rodape")
                .show_separator_line(true)
                .frame(egui::Frame::new().inner_margin(super::FOOTER_MARGIN))
                .show(ui, |ui| self.footer(ui, app, &mut keep));
            egui::Panel::left("externa_saidas")
                .exact_size(LIST_W)
                .resizable(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    left: 0,
                    right: 16,
                    top: 4,
                    bottom: 10,
                }))
                .show(ui, |ui| self.outputs_list(ui, app));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().inner_margin(super::CONTENT_MARGIN))
                .show(ui, |ui| match self.selected {
                    Selected::Ndi(i) => self.ndi_detail(ui, app, i),
                    Selected::Sdi(i) => self.sdi_detail(ui, app, i),
                });
        });
        let changed = self.draft != self.saved;
        match super::unsaved::close_step(ctx, "Saída Externa", !open, changed, &mut self.asking) {
            CloseStep::Close => return false,
            CloseStep::Save if self.save(app) => {
                app.toasts.info("Saída Externa salva.");
                return false;
            }
            CloseStep::Save | CloseStep::Open => {}
        }
        keep
    }

    // ------------------------------------------------------------ lista

    fn outputs_list(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let project = app.engine.format();
        let devices = app.engine.sdi_devices();
        ScrollArea::vertical()
            .id_salt("externa-lista")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let add = group_header(
                    ui,
                    "NDI · PELA REDE",
                    (self.draft.ndi.len() < MAX_NDI_OUTPUTS)
                        .then_some("Adicionar saída NDI (retorno, câmera crua, versão leve…)"),
                );
                if add {
                    self.draft.ndi.push(next_ndi_output(&self.draft.ndi));
                    self.selected = Selected::Ndi(self.draft.ndi.len() - 1);
                }
                ui.add_space(4.0);
                for (i, out) in self.draft.ndi.iter().enumerate() {
                    let title = out.title();
                    let row = Row {
                        icon: Icon::Ndi,
                        live: Live::of(app, &format!("NDI · {title}")),
                        name: title,
                        detail: format!(
                            "{} · {}",
                            out.quality_label(&project),
                            shows(out.source, &out.input)
                        ),
                        enabled: out.enabled,
                        selected: self.selected == Selected::Ndi(i),
                    };
                    if list_row(ui, row) {
                        self.selected = Selected::Ndi(i);
                    }
                    ui.add_space(4.0);
                }

                ui.add_space(12.0);
                let add = group_header(
                    ui,
                    "SDI / HDMI · BLACKMAGIC",
                    (self.draft.sdi.len() < MAX_SDI)
                        .then_some("Adicionar saída SDI (outro conector da DeckLink Duo, Quad…)"),
                );
                if add {
                    let mut out = next_output(&self.draft.sdi, devices.as_deref());
                    out.enabled = true;
                    self.draft.sdi.push(out);
                    self.selected = Selected::Sdi(self.draft.sdi.len() - 1);
                }
                ui.add_space(4.0);
                for (i, out) in self.draft.sdi.iter().enumerate() {
                    let title = out.title();
                    let row = Row {
                        icon: Icon::CaptureCard,
                        live: Live::of(app, &format!("SDI · {title}")),
                        name: title,
                        detail: format!(
                            "{} · {}",
                            out.resolved_mode(&project).label(),
                            shows(out.source, &out.input)
                        ),
                        enabled: out.enabled,
                        selected: self.selected == Selected::Sdi(i),
                    };
                    if list_row(ui, row) {
                        self.selected = Selected::Sdi(i);
                    }
                    ui.add_space(4.0);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Só as saídas Ligadas entram no ar quando você liga a Externa. Se uma \
                         falhar, as outras continuam.",
                    )
                    .size(11.5)
                    .color(color::text_dim()),
                );
            });
    }

    // ------------------------------------------------------------ detalhe

    /// Topo da saída escolhida: ícone, nome, estado, Ligada/Desligada e tirar.
    /// Retorna `true` se clicou em tirar.
    fn detail_header(ui: &mut Ui, head: Head<'_>, enabled: &mut bool) -> bool {
        let mut remove = false;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            head.icon.paint(
                ui.painter(),
                r,
                if *enabled {
                    color::text()
                } else {
                    color::text_faint()
                },
            );
            let name_w = (ui.available_width() - 330.0).max(80.0);
            ui.allocate_ui(vec2(name_w, 30.0), |ui| {
                ui.add(
                    Label::new(
                        RichText::new(head.title)
                            .font(theme::titulo(17.0))
                            .color(color::text()),
                    )
                    .truncate(),
                );
            });
            let (text, tone, blink) = match head.live {
                Live::NoAr(t) => (format!("NO AR {}", format_hms(*t)), color::program(), false),
                Live::Ligando => ("LIGANDO".to_owned(), color::warning(), true),
                Live::Problema(_) => ("COM PROBLEMA".to_owned(), color::warning(), true),
                Live::Parada if *enabled => ("PARADA".to_owned(), color::text_faint(), false),
                Live::Parada => ("DESLIGADA".to_owned(), color::text_faint(), false),
            };
            kit::status_pill(ui, &text, tone, blink);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if head.removable {
                    remove = icon_button(ui, Icon::Trash, "Tirar esta saída", None).clicked();
                }
                let (icon, text, fill) = if *enabled {
                    (Icon::Check, "Ligada", Some(color::info()))
                } else {
                    (Icon::Close, "Desligada", None)
                };
                if labeled_button(ui, Some(icon), text, vec2(118.0, 30.0), fill, true)
                    .on_hover_text(
                        "Ligada: entra no ar quando você liga a Externa.\nDesligada: fica \
                         guardada aqui, mas não sai.",
                    )
                    .clicked()
                {
                    *enabled = !*enabled;
                }
            });
        });
        if let Live::Problema(note) = head.live {
            ui.add_space(2.0);
            warn(ui, note);
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(head.about)
                .size(12.0)
                .color(color::text_dim()),
        );
        remove
    }

    fn ndi_detail(&mut self, ui: &mut Ui, app: &SintoniaApp, index: usize) {
        let project = app.engine.format();
        let inputs = video_inputs(app);
        let count = self.draft.ndi.len();
        let others: Vec<NdiOutput> = self
            .draft
            .ndi
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != index)
            .map(|(_, o)| o.clone())
            .collect();
        let Some(out) = self.draft.ndi.get_mut(index) else {
            return;
        };
        let title = out.title();
        let live = Live::of(app, &format!("NDI · {title}"));
        let remove = Self::detail_header(
            ui,
            Head {
                icon: Icon::Ndi,
                title: &title,
                live: &live,
                removable: count > 1,
                about: "Pela rede local, para OBS, vMix, TriCaster, monitores NDI e outras \
                        máquinas.",
            },
            &mut out.enabled,
        );
        ui.add_space(4.0);
        ScrollArea::vertical()
            .id_salt("externa-ndi-campos")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let field_w = ui.available_width() - 170.0;
                divider(ui);
                section(ui, "NA REDE");
                form_grid(("externa-ndi-rede", index)).show(ui, |ui| {
                    field_label(ui, "Nome na rede");
                    ui.vertical(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut out.name)
                                .id_salt(("externa-ndi-nome", index))
                                .desired_width(field_w)
                                .char_limit(60)
                                .hint_text("Sintonia Stream"),
                        );
                        if out.name.trim().is_empty() {
                            warn(
                                ui,
                                "Dê um nome: é por ele que os outros programas acham a saída.",
                            );
                        } else if out.enabled
                            && let Some(other) =
                                others.iter().find(|o| o.enabled && o.same_name(out))
                        {
                            warn(
                                ui,
                                &format!(
                                    "Outra saída já usa o nome \"{}\": escolha outro.",
                                    other.title()
                                ),
                            );
                        } else {
                            hint(
                                ui,
                                &format!(
                                    "Aparece nos outros programas como \"NOME-DO-PC ({})\".",
                                    out.title()
                                ),
                            );
                        }
                    });
                    ui.end_row();
                });

                divider(ui);
                section(ui, "IMAGEM");
                form_grid(("externa-ndi-imagem", index)).show(ui, |ui| {
                    field_label(ui, "Mostra");
                    source_picker(
                        ui,
                        ("externa-ndi-fonte", index),
                        &mut out.source,
                        &mut out.input,
                        &inputs,
                        field_w,
                    );
                    ui.end_row();
                    field_label(ui, "Tamanho");
                    ndi_size_combo(ui, index, out, &project, field_w);
                    ui.end_row();
                    field_label(ui, "Quadros por segundo");
                    ui.vertical(|ui| {
                        ndi_rate_combo(ui, index, out, &project, field_w);
                        if !out.is_full(&project) {
                            hint(
                                ui,
                                "Mais leve para a rede e para quem recebe (retorno, monitor, \
                                 gravação de segurança).",
                            );
                        }
                    });
                    ui.end_row();
                });

                divider(ui);
                section(ui, "OVERLAY E SOM");
                overlay_and_sound(
                    ui,
                    ("externa-ndi-som", index),
                    out.source,
                    &mut out.overlays,
                );

                ui.add_space(14.0);
                hint(
                    ui,
                    "Precisa do NDI Tools (ou do NDI Runtime) instalado neste computador.",
                );
                ui.add_space(8.0);
            });
        if remove {
            self.draft.ndi.remove(index);
            self.clamp_selection();
        }
    }

    fn sdi_detail(&mut self, ui: &mut Ui, app: &SintoniaApp, index: usize) {
        let project = app.engine.format();
        let inputs = video_inputs(app);
        let devices = app.engine.sdi_devices();
        let count = self.draft.sdi.len();
        let others: Vec<SdiOutput> = self
            .draft
            .sdi
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != index)
            .map(|(_, o)| o.clone())
            .collect();
        let Some(out) = self.draft.sdi.get_mut(index) else {
            return;
        };
        let title = out.title();
        let live = Live::of(app, &format!("SDI · {title}"));
        let remove = Self::detail_header(
            ui,
            Head {
                icon: Icon::CaptureCard,
                title: &title,
                live: &live,
                removable: count > 1,
                about: "Por um conector da placa Blackmagic, para telão, retorno de palco, \
                        gravador ou outra mesa.",
            },
            &mut out.enabled,
        );
        ui.add_space(4.0);
        ScrollArea::vertical()
            .id_salt("externa-sdi-campos")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let field_w = ui.available_width() - 170.0;
                divider(ui);
                section(ui, "PLACA");
                form_grid(("externa-sdi-placa", index)).show(ui, |ui| {
                    field_label(ui, "Nome");
                    ui.add(
                        egui::TextEdit::singleline(&mut out.name)
                            .id_salt(("externa-sdi-nome", index))
                            .desired_width(field_w)
                            .char_limit(40)
                            .hint_text("Telão, Retorno do palco…"),
                    );
                    ui.end_row();
                    field_label(ui, "Conector");
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            connector_combo(ui, index, out, devices.as_deref(), field_w - 34.0);
                            if icon_button(ui, Icon::Refresh, "Procurar as placas de novo", None)
                                .clicked()
                            {
                                app.engine.refresh_sdi_devices();
                            }
                        });
                        if out.enabled
                            && let Some(other) =
                                others.iter().find(|o| o.enabled && o.same_connector(out))
                        {
                            warn(
                                ui,
                                &format!(
                                    "É o mesmo conector de \"{}\": escolha outro.",
                                    other.title()
                                ),
                            );
                        } else {
                            hint(ui, &devices_found(devices.as_deref()));
                        }
                    });
                    ui.end_row();
                });

                divider(ui);
                section(ui, "FORMATO");
                form_grid(("externa-sdi-formato", index)).show(ui, |ui| {
                    sdi_format_rows(ui, index, out, &project, field_w);
                });

                divider(ui);
                section(ui, "IMAGEM E SOM");
                form_grid(("externa-sdi-imagem", index)).show(ui, |ui| {
                    field_label(ui, "Mostra");
                    source_picker(
                        ui,
                        ("externa-sdi-fonte", index),
                        &mut out.source,
                        &mut out.input,
                        &inputs,
                        field_w,
                    );
                    ui.end_row();
                });
                ui.add_space(10.0);
                overlay_and_sound(
                    ui,
                    ("externa-sdi-som", index),
                    out.source,
                    &mut out.overlays,
                );

                ui.add_space(14.0);
                hint(
                    ui,
                    "Precisa do Blackmagic Desktop Video. Duo/Quad: se um conector não aparecer, \
                     deixe-o como saída no Desktop Video Setup. 4K pede placa 6G/12G-SDI ou HDMI \
                     2.0 (ex.: DeckLink Mini Monitor 4K, 8K Pro); a Duo 2 e a Quad 2 vão até \
                     1080p60.",
                );
                ui.add_space(8.0);
            });
        if remove {
            self.draft.sdi.remove(index);
            self.clamp_selection();
        }
    }

    // ------------------------------------------------------------ rodapé

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            let running = !app.snapshot.external.is_empty();
            if running {
                if labeled_button(
                    ui,
                    Some(Icon::Stop),
                    "Desligar a Externa",
                    vec2(180.0, 30.0),
                    Some(color::program()),
                    true,
                )
                .clicked()
                {
                    app.engine.stop_external();
                }
            } else if labeled_button(
                ui,
                Some(Icon::Broadcast),
                "Salvar e ligar",
                vec2(160.0, 30.0),
                None,
                true,
            )
            .on_hover_text("Salva e põe no ar todas as saídas Ligadas")
            .clicked()
                && self.save(app)
                && let Err(e) = app.engine.start_external()
            {
                app.toasts.error(format!("Externa: {e}"));
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(if running {
                    "Nome, placa, formato e fonte valem ao religar; as camadas, na hora."
                } else {
                    "Também liga e desliga pelo botão Externa, embaixo."
                })
                .size(12.0)
                .color(color::text_dim()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() && self.save(app) {
                    app.toasts.info("Saída Externa salva.");
                    *keep = false;
                }
                if secondary_button(ui, "Cancelar").clicked() {
                    *keep = false;
                }
            });
        });
    }
}

/// O que o topo do detalhe mostra.
struct Head<'a> {
    icon: Icon,
    title: &'a str,
    live: &'a Live,
    removable: bool,
    about: &'a str,
}

/// Uma linha da lista de saídas.
struct Row {
    icon: Icon,
    name: String,
    detail: String,
    enabled: bool,
    live: Live,
    selected: bool,
}

/// Título de um grupo da lista com o "+" de adicionar à direita. `true` se
/// clicou no "+".
fn group_header(ui: &mut Ui, text: &str, add_tip: Option<&str>) -> bool {
    let mut add = false;
    ui.horizontal(|ui| {
        section(ui, text);
        if let Some(tip) = add_tip {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                add = icon_button(ui, Icon::Plus, tip, None).clicked();
            });
        }
    });
    add
}

/// Linha pintada da lista (como os destinos da Transmissão). `true` se clicou.
fn list_row(ui: &mut Ui, row: Row) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let painter = ui.painter_at(rect.expand(1.0));
    let fill = if row.selected {
        color::panel_2()
    } else if response.hovered() {
        color::border()
    } else {
        color::panel()
    };
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            if row.selected { 1.5 } else { 1.0 },
            if row.selected {
                color::program()
            } else {
                color::border()
            },
        ),
        StrokeKind::Inside,
    );
    let badge =
        egui::Rect::from_center_size(pos2(rect.min.x + 24.0, rect.center().y), vec2(30.0, 30.0));
    painter.rect_filled(badge, CornerRadius::same(7), color::bg());
    row.icon.paint(
        &painter,
        badge.shrink(7.0),
        if row.enabled {
            color::text()
        } else {
            color::text_faint()
        },
    );
    let top = rect.min.y + 17.0;
    let x = badge.max.x + 10.0;
    if let Some(dot) = row.live.dot(row.enabled) {
        status_dot(ui, pos2(rect.max.x - 14.0, top), dot);
    }
    paint_fit_text(
        &painter,
        pos2(x, top),
        Align2::LEFT_CENTER,
        row.name,
        theme::forte(13.5),
        if row.enabled {
            color::text()
        } else {
            color::text_dim()
        },
        rect.max.x - 28.0 - x,
    );
    let (detail, tone) = match &row.live {
        Live::Problema(_) => ("com problema".to_owned(), color::warning()),
        _ if !row.enabled => ("desligada".to_owned(), color::text_faint()),
        _ => (row.detail, color::text_dim()),
    };
    paint_fit_text(
        &painter,
        pos2(x, rect.max.y - 15.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::monospace(11.0),
        tone,
        rect.max.x - 12.0 - x,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Grade de 2 colunas dos ajustes (rótulo | campo), igual à da Transmissão.
fn form_grid(id: impl std::hash::Hash + std::fmt::Debug) -> Grid {
    Grid::new(id)
        .num_columns(2)
        .spacing([14.0, 10.0])
        .min_col_width(146.0)
}

/// Camadas de overlay que saem e de onde vem o som.
fn overlay_and_sound(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    source: ExternalSource,
    layers: &mut [bool; OVERLAY_CHANNELS],
) {
    form_grid(id).show(ui, |ui| {
        field_label(ui, "Camadas de overlay");
        match source {
            ExternalSource::Output => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (i, on) in layers.iter_mut().enumerate() {
                        let icon = if *on { Icon::Check } else { Icon::Close };
                        if labeled_button(
                            ui,
                            Some(icon),
                            &(i + 1).to_string(),
                            vec2(54.0, 28.0),
                            on.then(color::info),
                            true,
                        )
                        .on_hover_text(if *on {
                            "Sai nesta saída — clique para tirar só daqui"
                        } else {
                            "Não sai nesta saída — clique para incluir"
                        })
                        .clicked()
                        {
                            *on = !*on;
                        }
                    }
                });
            }
            ExternalSource::Entrada => {
                hint(
                    ui,
                    "Nenhuma: a entrada sai crua, sem transições nem overlays (como no \
                     MultiCorder).",
                );
            }
        }
        ui.end_row();
        field_label(ui, "Som");
        ui.label(
            RichText::new(match source {
                ExternalSource::Output => "O do Output (o master)",
                ExternalSource::Entrada => "O da própria entrada",
            })
            .color(color::text()),
        );
        ui.end_row();
    });
}

/// Entradas com imagem (as que uma saída pode mostrar crua).
fn video_inputs(app: &SintoniaApp) -> Vec<String> {
    app.snapshot
        .inputs
        .iter()
        .filter(|i| i.has_video)
        .map(|i| i.title.clone())
        .collect()
}

/// Tamanho da saída NDI (nunca maior que o projeto).
fn ndi_size_combo(ui: &mut Ui, index: usize, out: &mut NdiOutput, project: &VideoFormat, w: f32) {
    let (width, height) = out.size(project);
    let full = (width, height) == (project.width, project.height);
    let auto = format!("Igual ao projeto ({}×{})", project.width, project.height);
    ComboBox::from_id_salt(("externa-ndi-tamanho", index))
        .width(w)
        .truncate()
        .selected_text(if full {
            auto.clone()
        } else {
            format!("{width}×{height}")
        })
        .show_ui(ui, |ui| {
            if ui.selectable_label(full, &auto).clicked() {
                out.height = 0;
            }
            for h in NDI_HEIGHTS.into_iter().filter(|x| *x < project.height) {
                let (cw, ch) = NdiOutput {
                    height: h,
                    ..Default::default()
                }
                .size(project);
                if ui
                    .selectable_label(!full && ch == height, format!("{cw}×{ch}"))
                    .clicked()
                {
                    out.height = h;
                }
            }
        });
}

/// Quadros por segundo da saída NDI (nunca mais que o projeto).
fn ndi_rate_combo(ui: &mut Ui, index: usize, out: &mut NdiOutput, project: &VideoFormat, w: f32) {
    let (num, den) = out.rate(project);
    let same = (num, den) == (project.fps_num, project.fps_den) || out.fps == "auto";
    let auto = format!(
        "Igual ao projeto ({})",
        fps_label(project.fps_num, project.fps_den)
    );
    ComboBox::from_id_salt(("externa-ndi-cadencia", index))
        .width(w)
        .truncate()
        .selected_text(if same {
            auto.clone()
        } else {
            fps_label(num, den)
        })
        .show_ui(ui, |ui| {
            if ui.selectable_label(same, &auto).clicked() {
                out.fps = "auto".into();
            }
            let project_fps = project.fps();
            for (id, label, n, d) in NDI_RATES {
                // Mais quadros que o projeto não ganha nada; o mesmo já é o
                // "Igual ao projeto".
                if f64::from(n) / f64::from(d) > project_fps + 0.01
                    || (n, d) == (project.fps_num, project.fps_den)
                {
                    continue;
                }
                if ui.selectable_label(!same && out.fps == id, label).clicked() {
                    out.fps = id.to_owned();
                }
            }
        });
}

/// "Output" ou o nome da entrada.
fn shows(source: ExternalSource, input: &str) -> String {
    match source {
        ExternalSource::Output => "Output".to_owned(),
        ExternalSource::Entrada if input.is_empty() => "Entrada".to_owned(),
        ExternalSource::Entrada => input.to_owned(),
    }
}

/// Saída NDI nova: "Sintonia Stream 2", "… 3" (o primeiro nome livre).
fn next_ndi_output(list: &[NdiOutput]) -> NdiOutput {
    let taken = |name: &str| {
        list.iter()
            .any(|o| o.title().to_lowercase() == name.to_lowercase())
    };
    let name = (2..)
        .map(|n| format!("Sintonia Stream {n}"))
        .find(|n| !taken(n))
        .unwrap_or_default();
    NdiOutput {
        enabled: true,
        name,
        ..Default::default()
    }
}

/// "2 saídas de placa achadas", "nenhuma placa Blackmagic achada"…
fn devices_found(devices: Option<&[SdiDevice]>) -> String {
    match devices {
        None => "Procurando as placas…".to_owned(),
        Some([]) => "Nenhuma placa Blackmagic achada neste computador.".to_owned(),
        Some([_]) => "1 saída de placa achada.".to_owned(),
        Some(d) => format!("{} saídas de placa achadas.", d.len()),
    }
}

/// Conector: as saídas achadas no computador pelo nome; sem placa achada, pelo
/// número ("Saída 1…8").
fn connector_combo(
    ui: &mut Ui,
    index: usize,
    out: &mut SdiOutput,
    devices: Option<&[SdiDevice]>,
    w: f32,
) {
    let selected = if out.device_name.is_empty() {
        format!("Saída {} da placa", out.device + 1)
    } else {
        out.device_name.clone()
    };
    ComboBox::from_id_salt(("externa-sdi-conector", index))
        .width(w)
        .truncate()
        .selected_text(selected)
        .show_ui(ui, |ui| match devices {
            Some(list) if !list.is_empty() => {
                for d in list {
                    let chosen = if out.persistent_id >= 0 {
                        d.persistent_id == Some(out.persistent_id)
                    } else {
                        out.device_name == d.name
                    };
                    if ui.selectable_label(chosen, &d.name).clicked() {
                        out.device = d.number;
                        out.device_name = d.name.clone();
                        out.persistent_id = d.persistent_id.unwrap_or(-1);
                    }
                }
            }
            _ => {
                for n in 0..MAX_SDI as u32 {
                    let chosen = out.device_name.is_empty() && out.device == n;
                    if ui
                        .selectable_label(chosen, format!("Saída {} da placa", n + 1))
                        .clicked()
                    {
                        out.device = n;
                        out.device_name.clear();
                        out.persistent_id = -1;
                    }
                }
            }
        });
}

/// Linhas Resolução, Quadros por segundo e Cor (8/10 bits) da saída SDI.
fn sdi_format_rows(ui: &mut Ui, index: usize, out: &mut SdiOutput, project: &VideoFormat, w: f32) {
    let auto = out.mode.trim().is_empty() || out.mode == "auto";
    let current = out.resolved_mode(project);
    let auto_text = format!("Igual ao projeto ({})", current.label());
    field_label(ui, "Resolução");
    ui.vertical(|ui| {
        let text = if auto {
            auto_text.clone()
        } else {
            SDI_RESOLUTIONS[current.resolution].label.to_owned()
        };
        ComboBox::from_id_salt(("externa-sdi-resolucao", index))
            .width(w)
            .truncate()
            .selected_text(text)
            .show_ui(ui, |ui| {
                if ui.selectable_label(auto, &auto_text).clicked() {
                    out.mode = "auto".into();
                }
                for (r, res) in SDI_RESOLUTIONS.iter().enumerate() {
                    let chosen = !auto && current.resolution == r;
                    if ui.selectable_label(chosen, res.label).clicked() && !chosen {
                        // Mantém a cadência se a resolução nova tiver.
                        let pick = sdi_modes_of(r)
                            .find(|m| m.rate == current.rate)
                            .or_else(|| {
                                sdi_modes_of(r).min_by(|a, b| {
                                    (a.fps() - current.fps())
                                        .abs()
                                        .total_cmp(&(b.fps() - current.fps()).abs())
                                })
                            });
                        if let Some(m) = pick {
                            out.mode = m.id.to_owned();
                        }
                    }
                }
            });
        if !auto && sdi_mode(&out.mode).is_some() && current.width > project.width {
            hint(
                ui,
                &format!(
                    "O projeto é {}×{}: em {} a imagem é ampliada (não ganha detalhe). Para \
                     sair com tudo, mude o formato em Configurações → Vídeo.",
                    project.width,
                    project.height,
                    current.label()
                ),
            );
        }
    });
    ui.end_row();
    field_label(ui, "Quadros por segundo");
    ui.add_enabled_ui(!auto, |ui| {
        ComboBox::from_id_salt(("externa-sdi-cadencia", index))
            .width(w)
            .selected_text(current.rate_label())
            .show_ui(ui, |ui| {
                for m in sdi_modes_of(current.resolution) {
                    if ui
                        .selectable_label(m.id == current.id, m.rate_label())
                        .clicked()
                    {
                        out.mode = m.id.to_owned();
                    }
                }
            });
    });
    ui.end_row();
    field_label(ui, "Cor");
    ComboBox::from_id_salt(("externa-sdi-bits", index))
        .width(w)
        .selected_text(if out.ten_bit {
            "10 bits"
        } else {
            "8 bits (o padrão)"
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut out.ten_bit, false, "8 bits (o padrão)")
                .on_hover_text("Todo equipamento aceita");
            ui.selectable_value(&mut out.ten_bit, true, "10 bits")
                .on_hover_text("Menos faixas em degradês; o outro lado precisa aceitar");
        });
    ui.end_row();
}

/// O que a saída mostra: o Output ou uma entrada crua.
fn source_picker(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    source: &mut ExternalSource,
    input: &mut String,
    inputs: &[String],
    w: f32,
) {
    let text = match source {
        ExternalSource::Output => "Output (o que está no ar)".to_owned(),
        ExternalSource::Entrada if input.is_empty() => "Entrada (escolha)".to_owned(),
        ExternalSource::Entrada => format!("Entrada · {input}"),
    };
    ui.vertical(|ui| {
        ComboBox::from_id_salt(id)
            .width(w)
            .truncate()
            .selected_text(text)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        *source == ExternalSource::Output,
                        "Output (o que está no ar)",
                    )
                    .clicked()
                {
                    *source = ExternalSource::Output;
                }
                for title in inputs {
                    let chosen = *source == ExternalSource::Entrada && input == title;
                    if ui
                        .selectable_label(chosen, format!("Entrada · {title}"))
                        .clicked()
                    {
                        *source = ExternalSource::Entrada;
                        input.clone_from(title);
                    }
                }
            });
        if *source == ExternalSource::Entrada && !input.is_empty() && !inputs.contains(input) {
            warn(ui, &format!("A entrada \"{input}\" não está aberta agora."));
        }
    });
}

/// Saída nova: o próximo conector achado que ainda não tem saída, no mesmo
/// formato da última.
fn next_output(list: &[SdiOutput], devices: Option<&[SdiDevice]>) -> SdiOutput {
    let mut out = SdiOutput {
        mode: list
            .last()
            .map_or_else(|| "auto".into(), |o| o.mode.clone()),
        ..Default::default()
    };
    let free = devices.unwrap_or_default().iter().find(|d| {
        !list.iter().any(|o| {
            o.same_connector(&SdiOutput {
                device: d.number,
                device_name: d.name.clone(),
                persistent_id: d.persistent_id.unwrap_or(-1),
                ..Default::default()
            })
        })
    });
    match free {
        Some(d) => {
            out.device = d.number;
            out.device_name = d.name.clone();
            out.persistent_id = d.persistent_id.unwrap_or(-1);
        }
        None => {
            out.device = (0..MAX_SDI as u32)
                .find(|n| {
                    !list
                        .iter()
                        .any(|o| o.device_name.is_empty() && o.device == *n)
                })
                .unwrap_or(0);
        }
    }
    out
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(color::text_faint()));
}

fn warn(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(color::warning()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_output_takes_the_next_free_connector() {
        let devices = vec![
            SdiDevice {
                name: "DeckLink Duo (1)".into(),
                persistent_id: Some(11),
                number: 0,
            },
            SdiDevice {
                name: "DeckLink Duo (2)".into(),
                persistent_id: Some(12),
                number: 1,
            },
        ];
        let first = SdiOutput {
            device_name: "DeckLink Duo (1)".into(),
            persistent_id: 11,
            mode: "1080i5994".into(),
            ..Default::default()
        };
        let next = next_output(std::slice::from_ref(&first), Some(&devices));
        assert_eq!(next.device_name, "DeckLink Duo (2)");
        assert_eq!((next.device, next.persistent_id), (1, 12));
        assert_eq!(next.mode, "1080i5994");
        // Sem placa achada: o próximo número livre.
        let next = next_output(&[SdiOutput::default()], None);
        assert_eq!((next.device, next.device_name.as_str()), (1, ""));
    }

    #[test]
    fn new_ndi_output_gets_a_free_name() {
        let mut list = vec![NdiOutput::main()];
        let next = next_ndi_output(&list);
        assert_eq!(next.name, "Sintonia Stream 2");
        assert!(next.enabled);
        list.push(next);
        list.push(NdiOutput {
            name: "sintonia stream 3".into(),
            ..Default::default()
        });
        assert_eq!(next_ndi_output(&list).name, "Sintonia Stream 4");
    }

    #[test]
    fn selection_stays_inside_the_lists() {
        let mut dialog = ExternalDialog::new(ExternalSettings::default());
        // Padrão: a NDI principal vem ligada.
        assert_eq!(dialog.selected, Selected::Ndi(0));
        dialog.draft.sdi.push(SdiOutput::default());
        dialog.selected = Selected::Sdi(1);
        dialog.draft.sdi.pop();
        dialog.clamp_selection();
        assert_eq!(dialog.selected, Selected::Sdi(0));
        dialog.draft.sdi.clear();
        dialog.clamp_selection();
        assert_eq!(dialog.selected, Selected::Ndi(0));
    }
}
