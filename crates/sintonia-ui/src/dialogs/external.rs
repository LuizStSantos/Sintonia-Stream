//! Janela Externa (engrenagem ao lado do botão): saídas NDI para a rede (vários
//! nomes ao mesmo tempo, cada um com qualidade própria) e as saídas SDI/HDMI
//! das placas Blackmagic DeckLink — uma por conector (Duo/Quad: várias ao mesmo
//! tempo), cada uma com formato (resolução, quadros por segundo, 8/10 bits).
//! Toda saída mostra o Output (com as camadas de overlay escolhidas e o som
//! do master) ou uma entrada crua com o som dela.

use egui::{Align, ComboBox, Layout, RichText, ScrollArea, Ui, vec2};
use sintonia_engine::core::ndi::{MAX_NDI_OUTPUTS, NDI_HEIGHTS, NDI_RATES, NdiOutput, fps_label};
use sintonia_engine::core::overlay::OVERLAY_CHANNELS;
use sintonia_engine::core::sdi::{
    ExternalSource, SDI_RESOLUTIONS, SdiDevice, SdiOutput, sdi_mode, sdi_modes_of,
};
use sintonia_engine::core::settings::ExternalSettings;

use super::{field_label, primary_button, secondary_button};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::{icon_button, labeled_button};

const CARD_W: f32 = 372.0;
const GAP: f32 = 12.0;
/// Saídas SDI que dá para criar (DeckLink 8K Pro / Quad 2 têm até 8 conectores).
const MAX_SDI: usize = 8;

pub(crate) struct ExternalDialog {
    draft: ExternalSettings,
}

impl ExternalDialog {
    pub(crate) fn new(draft: ExternalSettings) -> Self {
        Self { draft }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        let max_h = (ctx.content_rect().height() - 220.0).max(280.0);
        egui::Window::new(
            RichText::new("Saída Externa")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-externa"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .min_width(2.0 * CARD_W + GAP + 16.0)
        .max_width(2.0 * CARD_W + GAP + 16.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "Manda o Output (ou uma entrada) sem compressão para outros equipamentos: \
                     pela rede (NDI) para OBS, vMix, TriCaster e monitores NDI, ou por placas \
                     Blackmagic (SDI/HDMI) para telão, retorno de palco, gravador ou outra mesa.",
                )
                .color(color::text_dim()),
            );
            ui.add_space(10.0);
            ScrollArea::vertical()
                .max_height(max_h)
                .auto_shrink([false, true])
                .min_scrolled_height(max_h.min(560.0))
                .show(ui, |ui| {
                    self.ndi_section(ui, app);
                    ui.add_space(14.0);
                    self.sdi_section(ui, app);
                });
            super::divider(ui);
            self.footer(ui, app, &mut keep);
        });
        open && keep
    }

    /// Estado de uma saída ligada (pelo nome dela, ex.: "NDI · Retorno",
    /// "SDI · Telão"): o rótulo é o nome ou o nome seguido de " · detalhes".
    fn running_state(app: &SintoniaApp, name: &str) -> Option<(String, egui::Color32)> {
        let (_, info) = app.snapshot.external.iter().find(|(label, _)| {
            label
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
        })?;
        Some(match &info.state {
            sintonia_engine::core::state::OutputState::Running { since } => (
                format!(
                    "NO AR {}",
                    sintonia_engine::core::time::format_hms(since.elapsed())
                ),
                color::program(),
            ),
            sintonia_engine::core::state::OutputState::Error(_) => (
                info.note.clone().unwrap_or_else(|| "ERRO".into()),
                color::warning(),
            ),
            _ => ("LIGANDO".into(), color::warning()),
        })
    }

    fn status(ui: &mut Ui, running: Option<(String, egui::Color32)>, idle: &str) {
        match running {
            Some((text, tone)) if tone == color::program() => {
                kit::status_pill(ui, &text, tone, true);
            }
            // Erro: texto inteiro (quebra a linha), não cabe numa pílula.
            Some((text, tone)) => {
                ui.label(RichText::new(text).size(12.0).color(tone));
            }
            None => {
                ui.label(RichText::new(idle).size(11.5).color(color::text_faint()));
            }
        }
    }

    fn header(ui: &mut Ui, icon: Icon, title: &str, subtitle: &str, on: &mut bool) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
            icon.paint(
                ui.painter(),
                r,
                if *on {
                    color::text()
                } else {
                    color::text_faint()
                },
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(RichText::new(title).font(theme::forte(14.0))).truncate());
                ui.label(RichText::new(subtitle).size(11.5).color(color::text_dim()));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, fill) = if *on {
                    ("Ligada", Some(color::info()))
                } else {
                    ("Desligada", None)
                };
                if labeled_button(ui, None, text, vec2(96.0, 28.0), fill, true)
                    .on_hover_text("Liga/desliga esta saída quando a Externa estiver no ar")
                    .clicked()
                {
                    *on = !*on;
                }
            });
        });
    }

    /// Botões das camadas de overlay que a saída leva.
    fn layers_row(ui: &mut Ui, layers: &mut [bool; OVERLAY_CHANNELS]) {
        field_label(ui, "Camadas de overlay que saem");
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

    fn ndi_section(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        super::section(ui, "NDI — PELA REDE LOCAL");
        ui.label(
            RichText::new(
                "Cada saída aparece na rede com o próprio nome: o Output inteiro para o OBS \
                 ou o vMix, um retorno mais leve para o palco, uma câmera crua para outra mesa.",
            )
            .size(12.0)
            .color(color::text_dim()),
        );
        ui.add_space(8.0);
        let inputs = video_inputs(app);
        let project = app.engine.format();
        let mut remove = None;
        let count = self.draft.ndi.len();
        let mut i = 0;
        while i < count {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for k in i..(i + 2).min(count) {
                    ui.allocate_ui_with_layout(
                        vec2(CARD_W, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            let others: Vec<NdiOutput> = self
                                .draft
                                .ndi
                                .iter()
                                .enumerate()
                                .filter(|(j, _)| *j != k)
                                .map(|(_, o)| o.clone())
                                .collect();
                            let action = ndi_card(
                                ui,
                                app,
                                k,
                                &mut self.draft.ndi[k],
                                NdiContext {
                                    inputs: &inputs,
                                    project: &project,
                                    others: &others,
                                    removable: count > 1,
                                },
                            );
                            if action == CardAction::Remove {
                                remove = Some(k);
                            }
                        },
                    );
                }
            });
            ui.add_space(GAP);
            i += 2;
        }
        if let Some(k) = remove {
            self.draft.ndi.remove(k);
        }
        ui.horizontal(|ui| {
            if self.draft.ndi.len() < MAX_NDI_OUTPUTS
                && labeled_button(
                    ui,
                    Some(Icon::Plus),
                    "Adicionar saída NDI",
                    vec2(190.0, 30.0),
                    None,
                    true,
                )
                .on_hover_text("Mais um nome na rede (retorno, câmera crua, versão leve…)")
                .clicked()
            {
                self.draft.ndi.push(next_ndi_output(&self.draft.ndi));
            }
            ui.label(
                RichText::new("Precisa do NDI Tools (ou NDI Runtime) instalado no computador.")
                    .size(11.5)
                    .color(color::text_faint()),
            );
        });
    }

    fn sdi_section(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        super::section(ui, "SDI / HDMI — PLACAS BLACKMAGIC");
        ui.label(
            RichText::new(
                "Uma saída para cada conector: numa DeckLink Duo ou Quad dá para mandar o \
                 Output para o telão e uma câmera crua para outro lugar, cada um no seu formato.",
            )
            .size(12.0)
            .color(color::text_dim()),
        );
        ui.add_space(8.0);
        let devices = app.engine.sdi_devices();
        let inputs = video_inputs(app);
        let project = app.engine.format();
        let mut remove = None;
        let count = self.draft.sdi.len();
        let mut i = 0;
        while i < count {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for k in i..(i + 2).min(count) {
                    ui.allocate_ui_with_layout(
                        vec2(CARD_W, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            let others: Vec<SdiOutput> = self
                                .draft
                                .sdi
                                .iter()
                                .enumerate()
                                .filter(|(j, _)| *j != k)
                                .map(|(_, o)| o.clone())
                                .collect();
                            let action = sdi_card(
                                ui,
                                app,
                                k,
                                &mut self.draft.sdi[k],
                                SdiContext {
                                    devices: devices.as_deref(),
                                    inputs: &inputs,
                                    project: &project,
                                    others: &others,
                                    removable: count > 1,
                                },
                            );
                            if action == CardAction::Remove {
                                remove = Some(k);
                            }
                        },
                    );
                }
            });
            ui.add_space(GAP);
            i += 2;
        }
        if let Some(k) = remove {
            self.draft.sdi.remove(k);
        }
        ui.horizontal(|ui| {
            if self.draft.sdi.len() < MAX_SDI
                && labeled_button(
                    ui,
                    Some(Icon::Plus),
                    "Adicionar saída SDI",
                    vec2(190.0, 30.0),
                    None,
                    true,
                )
                .on_hover_text("Mais um conector da placa (DeckLink Duo, Quad, 8K Pro)")
                .clicked()
            {
                self.draft
                    .sdi
                    .push(next_output(&self.draft.sdi, devices.as_deref()));
            }
            if icon_button(ui, Icon::Refresh, "Procurar as placas de novo", None).clicked() {
                app.engine.refresh_sdi_devices();
            }
            let found = match &devices {
                None => "procurando as placas…".to_owned(),
                Some(d) if d.is_empty() => "nenhuma placa Blackmagic achada".to_owned(),
                Some(d) if d.len() == 1 => "1 saída de placa achada".to_owned(),
                Some(d) => format!("{} saídas de placa achadas", d.len()),
            };
            ui.label(RichText::new(found).size(12.0).color(color::text_faint()));
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Precisa do Blackmagic Desktop Video. Duo/Quad: se um conector não aparecer, \
                 deixe-o como saída no Desktop Video Setup. 4K pede placa 6G/12G-SDI ou HDMI \
                 2.0 (ex.: DeckLink Mini Monitor 4K, 8K Pro); a Duo 2 e a Quad 2 vão até \
                 1080p60.",
            )
            .size(11.5)
            .color(color::text_faint()),
        );
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            let running = !app.snapshot.external.is_empty();
            ui.label(
                RichText::new(if running {
                    "A Externa está ligada: nome, placa, formato, qualidade e fonte valem ao \
                     ligar de novo; as camadas valem na hora."
                } else {
                    "Salve e clique em Externa para ligar."
                })
                .size(12.0)
                .color(color::text_dim()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() {
                    let draft = self.draft.clone();
                    match app.engine.update_settings(|s| s.external = draft) {
                        Ok(()) => {
                            app.toasts.info("Saída Externa salva.");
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardAction {
    None,
    Remove,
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

/// O que cada cartão NDI precisa saber além da própria saída.
struct NdiContext<'a> {
    inputs: &'a [String],
    project: &'a sintonia_engine::core::VideoFormat,
    others: &'a [NdiOutput],
    removable: bool,
}

fn ndi_card(
    ui: &mut Ui,
    app: &SintoniaApp,
    index: usize,
    out: &mut NdiOutput,
    cx: NdiContext<'_>,
) -> CardAction {
    let mut action = CardAction::None;
    let title = out.title();
    let running = ExternalDialog::running_state(app, &format!("NDI · {title}"));
    kit::card(running.is_some()).show(ui, |ui| {
        ui.set_width(CARD_W - 26.0);
        ui.horizontal(|ui| {
            let trash = if cx.removable { 34.0 } else { 0.0 };
            ui.allocate_ui_with_layout(
                vec2(CARD_W - 26.0 - trash, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ExternalDialog::header(
                        ui,
                        Icon::Ndi,
                        &title,
                        &format!(
                            "{} · {}",
                            out.quality_label(cx.project),
                            shows(out.source, &out.input)
                        ),
                        &mut out.enabled,
                    );
                },
            );
            if cx.removable && icon_button(ui, Icon::Trash, "Tirar esta saída", None).clicked() {
                action = CardAction::Remove;
            }
        });
        ui.add_space(8.0);
        if !out.enabled {
            ui.disable();
        }
        field_label(ui, "Nome na rede");
        ui.add(
            egui::TextEdit::singleline(&mut out.name)
                .desired_width(f32::INFINITY)
                .char_limit(60)
                .hint_text("Sintonia Stream"),
        );
        ui.add_space(2.0);
        if out.name.trim().is_empty() {
            warn(
                ui,
                "Dê um nome: é por ele que os outros programas acham a saída.",
            );
        } else if out.enabled
            && let Some(other) = cx.others.iter().find(|o| o.enabled && o.same_name(out))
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
                "Aparece nos outros programas como \"NOME-DO-PC (nome)\".",
            );
        }
        ui.add_space(6.0);
        ndi_quality_picker(ui, index, out, cx.project);
        ui.add_space(6.0);
        field_label(ui, "Mostra");
        source_picker(
            ui,
            ("ndi-fonte", index),
            &mut out.source,
            &mut out.input,
            cx.inputs,
        );
        ui.add_space(6.0);
        match out.source {
            ExternalSource::Output => {
                ExternalDialog::layers_row(ui, &mut out.overlays);
                ui.add_space(2.0);
                hint(ui, "Com o som do Output (o master).");
            }
            ExternalSource::Entrada => hint(
                ui,
                "Entrada crua: sem transições nem overlays, com o som dela (como no \
                 MultiCorder).",
            ),
        }
        ui.add_space(8.0);
        ExternalDialog::status(ui, running, "");
    });
    action
}

/// Tamanho e quadros por segundo da saída NDI (nunca maior que o projeto).
fn ndi_quality_picker(
    ui: &mut Ui,
    index: usize,
    out: &mut NdiOutput,
    project: &sintonia_engine::core::VideoFormat,
) {
    let (w, h) = out.size(project);
    let full = (w, h) == (project.width, project.height);
    let auto_size = format!("Igual ao projeto ({}×{})", project.width, project.height);
    let auto_rate = format!(
        "Igual ao projeto ({})",
        fps_label(project.fps_num, project.fps_den)
    );
    let (num, den) = out.rate(project);
    let same_rate = (num, den) == (project.fps_num, project.fps_den) || out.fps == "auto";
    field_label(ui, "Tamanho");
    ComboBox::from_id_salt(("ndi-tamanho", index))
        .width(CARD_W - 40.0)
        .truncate()
        .selected_text(if full {
            auto_size.clone()
        } else {
            format!("{w}×{h}")
        })
        .show_ui(ui, |ui| {
            if ui.selectable_label(full, &auto_size).clicked() {
                out.height = 0;
            }
            for height in NDI_HEIGHTS.into_iter().filter(|x| *x < project.height) {
                let (cw, ch) = NdiOutput {
                    height,
                    ..Default::default()
                }
                .size(project);
                if ui
                    .selectable_label(!full && ch == h, format!("{cw}×{ch}"))
                    .clicked()
                {
                    out.height = height;
                }
            }
        });
    ui.add_space(4.0);
    field_label(ui, "Quadros por segundo");
    ComboBox::from_id_salt(("ndi-cadencia", index))
        .width(CARD_W - 40.0)
        .truncate()
        .selected_text(if same_rate {
            auto_rate.clone()
        } else {
            fps_label(num, den)
        })
        .show_ui(ui, |ui| {
            if ui.selectable_label(same_rate, &auto_rate).clicked() {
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
                if ui
                    .selectable_label(!same_rate && out.fps == id, label)
                    .clicked()
                {
                    out.fps = id.to_owned();
                }
            }
        });
    if !out.is_full(project) {
        hint(
            ui,
            "Mais leve para a rede e para quem recebe (retorno, monitor, gravação de \
             segurança).",
        );
    }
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

/// O que cada cartão SDI precisa saber além da própria saída.
struct SdiContext<'a> {
    devices: Option<&'a [SdiDevice]>,
    inputs: &'a [String],
    project: &'a sintonia_engine::core::VideoFormat,
    others: &'a [SdiOutput],
    removable: bool,
}

fn sdi_card(
    ui: &mut Ui,
    app: &SintoniaApp,
    index: usize,
    out: &mut SdiOutput,
    cx: SdiContext<'_>,
) -> CardAction {
    let mut action = CardAction::None;
    let title = out.title();
    let running = ExternalDialog::running_state(app, &format!("SDI · {title}"));
    kit::card(running.is_some()).show(ui, |ui| {
        ui.set_width(CARD_W - 26.0);
        ui.horizontal(|ui| {
            let trash = if cx.removable { 34.0 } else { 0.0 };
            ui.allocate_ui_with_layout(
                vec2(CARD_W - 26.0 - trash, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ExternalDialog::header(
                        ui,
                        Icon::CaptureCard,
                        &title,
                        &format!(
                            "{} · {}",
                            out.resolved_mode(cx.project).label(),
                            shows(out.source, &out.input)
                        ),
                        &mut out.enabled,
                    );
                },
            );
            if cx.removable && icon_button(ui, Icon::Trash, "Tirar esta saída", None).clicked() {
                action = CardAction::Remove;
            }
        });
        ui.add_space(8.0);
        if !out.enabled {
            ui.disable();
        }
        field_label(ui, "Nome");
        ui.add(
            egui::TextEdit::singleline(&mut out.name)
                .desired_width(f32::INFINITY)
                .char_limit(40)
                .hint_text("Telão, Retorno do palco…"),
        );
        ui.add_space(6.0);
        field_label(ui, "Conector da placa");
        connector_picker(ui, index, out, cx.devices);
        if out.enabled
            && let Some(other) = cx
                .others
                .iter()
                .find(|o| o.enabled && o.same_connector(out))
        {
            warn(
                ui,
                &format!(
                    "É o mesmo conector de \"{}\": escolha outro.",
                    other.title()
                ),
            );
        }
        ui.add_space(6.0);
        format_picker(ui, index, out, cx.project);
        ui.add_space(6.0);
        field_label(ui, "Mostra");
        source_picker(
            ui,
            ("sdi-fonte", index),
            &mut out.source,
            &mut out.input,
            cx.inputs,
        );
        ui.add_space(6.0);
        match out.source {
            ExternalSource::Output => ExternalDialog::layers_row(ui, &mut out.overlays),
            ExternalSource::Entrada => {
                ui.label(
                    RichText::new(
                        "Entrada crua: sem transições nem overlays, com o som dela (como no \
                         MultiCorder).",
                    )
                    .size(11.5)
                    .color(color::text_faint()),
                );
            }
        }
        ui.add_space(8.0);
        ExternalDialog::status(ui, running, "");
    });
    action
}

/// Conector: as saídas achadas no computador pelo nome; sem placa achada, pelo
/// número ("Saída 1…8").
fn connector_picker(ui: &mut Ui, index: usize, out: &mut SdiOutput, devices: Option<&[SdiDevice]>) {
    let selected = if out.device_name.is_empty() {
        format!("Saída {} da placa", out.device + 1)
    } else {
        out.device_name.clone()
    };
    ComboBox::from_id_salt(("sdi-conector", index))
        .width(CARD_W - 40.0)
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

/// Resolução, quadros por segundo e cor (8/10 bits).
fn format_picker(
    ui: &mut Ui,
    index: usize,
    out: &mut SdiOutput,
    project: &sintonia_engine::core::VideoFormat,
) {
    let auto = out.mode.trim().is_empty() || out.mode == "auto";
    let current = out.resolved_mode(project);
    let auto_text = format!("Igual ao projeto ({})", current.label());
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            field_label(ui, "Resolução");
            let text = if auto {
                auto_text.clone()
            } else {
                SDI_RESOLUTIONS[current.resolution].label.to_owned()
            };
            ComboBox::from_id_salt(("sdi-resolucao", index))
                .width(CARD_W - 40.0)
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
                            let pick =
                                sdi_modes_of(r)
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
        });
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            field_label(ui, "Quadros por segundo");
            ui.add_enabled_ui(!auto, |ui| {
                ComboBox::from_id_salt(("sdi-cadencia", index))
                    .width(200.0)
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
        });
        ui.vertical(|ui| {
            field_label(ui, "Cor");
            ComboBox::from_id_salt(("sdi-bits", index))
                .width(120.0)
                .selected_text(if out.ten_bit { "10 bits" } else { "8 bits" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut out.ten_bit, false, "8 bits")
                        .on_hover_text("O padrão; todo equipamento aceita");
                    ui.selectable_value(&mut out.ten_bit, true, "10 bits")
                        .on_hover_text("Menos faixas em degradês; o outro lado precisa aceitar");
                });
        });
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
}

/// O que a saída mostra: o Output ou uma entrada crua.
fn source_picker(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    source: &mut ExternalSource,
    input: &mut String,
    inputs: &[String],
) {
    let text = match source {
        ExternalSource::Output => "Output".to_owned(),
        ExternalSource::Entrada if input.is_empty() => "Entrada (escolha)".to_owned(),
        ExternalSource::Entrada => format!("Entrada · {input}"),
    };
    ComboBox::from_id_salt(id)
        .width(CARD_W - 40.0)
        .truncate()
        .selected_text(text)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(*source == ExternalSource::Output, "Output")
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
}
