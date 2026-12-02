//! Janela "Fontes de dados": CSV/Google Sheets, RSS/Atom e JSON que preenchem
//! os campos dos modelos.

use egui::{Align, ComboBox, Layout, RichText, ScrollArea, Stroke, Ui, vec2};
use sintonia_engine::core::overlay::{
    DataSourceConfig, DataSourceKind, MAX_COLUMNS, MAX_RECORDS, MAX_VALUE_CHARS, OverlaySettings,
};

use crate::app::SintoniaApp;
use crate::dialogs::{CONTENT_MARGIN, field_label, primary_button, section, status_dot};
use crate::theme::{self, color};

const LIST_W: f32 = 270.0;

/// Opções de atualização automática (segundos; 0 = só manualmente).
const REFRESH: [(u32, &str); 5] = [
    (0, "Só manualmente"),
    (30, "A cada 30 segundos"),
    (60, "A cada 1 minuto"),
    (300, "A cada 5 minutos"),
    (900, "A cada 15 minutos"),
];

fn kind_options() -> [DataSourceKind; 3] {
    [
        DataSourceKind::Csv {
            url: String::new(),
            text: String::new(),
            header: Default::default(),
        },
        DataSourceKind::Rss { url: String::new() },
        DataSourceKind::Json {
            url: String::new(),
            pointer: String::new(),
        },
    ]
}

fn ago(secs: u64) -> String {
    match secs {
        0..=59 => format!("há {secs} s"),
        60..=3599 => format!("há {} min", secs / 60),
        _ => format!("há {} h", secs / 3600),
    }
}

impl SintoniaApp {
    pub(crate) fn sources_window(&mut self, ctx: &egui::Context) {
        let engine = std::sync::Arc::clone(&self.engine);
        let mut draft = self
            .overlay
            .draft
            .take()
            .unwrap_or_else(|| engine.overlay_settings());
        let before = draft.clone();
        let mut open = true;
        let mut save = false;
        egui::Window::new(
            RichText::new("Fontes de dados")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-fontes"))
        .default_size([980.0, 620.0])
        .min_size([820.0, 480.0])
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .resizable(true)
        .collapsible(false)
        .open(&mut open)
        .show(ctx, |ui| {
            let h = ui.available_height().max(420.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(LIST_W, h), Layout::top_down(Align::Min), |ui| {
                    self.sources_list(ui, &mut draft);
                });
                ui.separator();
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        egui::Frame::new()
                            .inner_margin(CONTENT_MARGIN)
                            .show(ui, |ui| {
                                save = self.source_detail(ui, &mut draft);
                            });
                    },
                );
            });
        });
        if draft != before {
            self.overlay.dirty = true;
        }
        self.overlay.draft = Some(draft);
        if save {
            self.save_overlay_draft(true);
        }
        if !open {
            self.overlay.sources_open = false;
        }
    }

    fn sources_list(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) {
        section(ui, "FONTES");
        ui.add_space(4.0);
        ScrollArea::vertical()
            .id_salt("lista-fontes")
            .max_height((ui.available_height() - 50.0).max(80.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if draft.sources.is_empty() {
                    ui.label(RichText::new("Nenhuma fonte ainda.").color(color::text_dim()));
                }
                for s in &draft.sources {
                    let selected = self.overlay.selected_source == Some(s.id);
                    let status = self.engine.data_status(s.id);
                    let line = match &status {
                        Some(st) if st.loading => "buscando…".to_owned(),
                        Some(st) if st.error.is_some() => "erro — veja ao lado".to_owned(),
                        Some(st) => format!(
                            "{} registros{}",
                            st.records.rows.len(),
                            st.updated_ago_secs
                                .map(|a| format!(" · {}", ago(a)))
                                .unwrap_or_default()
                        ),
                        None => "não salva ainda".to_owned(),
                    };
                    let frame = egui::Frame::new()
                        .fill(if selected {
                            color::panel_2()
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if selected {
                                color::program()
                            } else {
                                egui::Color32::TRANSPARENT
                            },
                        ))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(8, 6));
                    let resp = frame
                        .show(ui, |ui| {
                            ui.set_width(LIST_W - 22.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(s.kind.short())
                                        .monospace()
                                        .size(10.0)
                                        .color(color::text_dim())
                                        .background_color(color::well()),
                                );
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&s.name).strong())
                                            .truncate(),
                                    );
                                    ui.label(
                                        RichText::new(line).size(11.0).color(color::text_dim()),
                                    );
                                });
                            });
                        })
                        .response;
                    if ui
                        .interact(
                            resp.rect,
                            ui.scope_id().with(("fonte", s.id)),
                            egui::Sense::click(),
                        )
                        .clicked()
                    {
                        self.overlay.selected_source = Some(s.id);
                    }
                }
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let w = ui.available_width();
            ui.menu_button(RichText::new("+ Nova fonte"), |ui| {
                for kind in kind_options() {
                    if ui.button(kind.label()).clicked() {
                        let id = draft.next_source_id();
                        draft.sources.push(DataSourceConfig {
                            id,
                            name: format!("Fonte {id}"),
                            kind,
                            refresh_secs: 60,
                            auto_next_secs: 0,
                        });
                        self.overlay.selected_source = Some(id);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("CSV/Google Sheets, RSS/Atom ou JSON");
            let _ = w;
        });
    }

    /// Detalhe da fonte escolhida. Retorna verdadeiro se clicou em Salvar.
    fn source_detail(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) -> bool {
        let mut save = false;
        let Some(id) = self.overlay.selected_source else {
            ui.add_space(30.0);
            ui.label(
                RichText::new(
                    "Crie uma fonte em \"+ Nova fonte\": uma planilha do Google (ou CSV), um feed \
                     RSS ou uma API JSON. Cada coluna vira um campo {coluna} dos modelos.",
                )
                .color(color::text_dim()),
            );
            return false;
        };
        let Some(idx) = draft.sources.iter().position(|s| s.id == id) else {
            self.overlay.selected_source = None;
            return false;
        };
        let saved = self
            .engine
            .overlay_settings()
            .sources
            .into_iter()
            .find(|s| s.id == id);
        let mut delete = false;
        {
            let src = &mut draft.sources[idx];
            ui.horizontal(|ui| {
                ui.label(RichText::new(&src.name).font(theme::titulo(18.0)));
                ui.label(RichText::new(src.kind.label()).color(color::text_dim()));
            });
            ui.add_space(6.0);
            egui::Grid::new("fonte-campos")
                .num_columns(2)
                .spacing([14.0, 8.0])
                .min_col_width(120.0)
                .show(ui, |ui| {
                    field_label(ui, "Nome");
                    ui.add(egui::TextEdit::singleline(&mut src.name).desired_width(320.0));
                    ui.end_row();
                    field_label(ui, "Tipo");
                    let current = src.kind.label();
                    ComboBox::from_id_salt("fonte-tipo")
                        .width(220.0)
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for kind in kind_options() {
                                let same = std::mem::discriminant(&kind)
                                    == std::mem::discriminant(&src.kind);
                                if ui.selectable_label(same, kind.label()).clicked() && !same {
                                    let url = match &src.kind {
                                        DataSourceKind::Csv { url, .. }
                                        | DataSourceKind::Rss { url }
                                        | DataSourceKind::Json { url, .. } => url.clone(),
                                    };
                                    src.kind = match kind {
                                        DataSourceKind::Csv { text, header, .. } => {
                                            DataSourceKind::Csv { url, text, header }
                                        }
                                        DataSourceKind::Rss { .. } => DataSourceKind::Rss { url },
                                        DataSourceKind::Json { pointer, .. } => {
                                            DataSourceKind::Json { url, pointer }
                                        }
                                    };
                                }
                            }
                        });
                    ui.end_row();
                    let hint = match &src.kind {
                        DataSourceKind::Csv { .. } => {
                            "link do Google Sheets, endereço de um CSV ou arquivo no computador"
                        }
                        DataSourceKind::Rss { .. } => "endereço do feed (https://…/feed)",
                        DataSourceKind::Json { .. } => "endereço da API (https://…)",
                    };
                    field_label(ui, "Endereço");
                    let url = match &mut src.kind {
                        DataSourceKind::Csv { url, .. }
                        | DataSourceKind::Rss { url }
                        | DataSourceKind::Json { url, .. } => url,
                    };
                    ui.add(
                        egui::TextEdit::singleline(url)
                            .desired_width(f32::INFINITY)
                            .hint_text(hint)
                            .font(egui::TextStyle::Monospace),
                    );
                    ui.end_row();
                    if let DataSourceKind::Json { pointer, .. } = &mut src.kind {
                        field_label(ui, "Caminho (JSON)");
                        ui.add(
                            egui::TextEdit::singleline(pointer)
                                .desired_width(260.0)
                                .hint_text("ex.: /data/items (vazio = raiz)")
                                .font(egui::TextStyle::Monospace),
                        );
                        ui.end_row();
                    }
                    if let DataSourceKind::Csv { header, .. } = &mut src.kind {
                        field_label(ui, "Primeira linha");
                        ComboBox::from_id_salt("fonte-cabecalho")
                            .width(260.0)
                            .selected_text(header.label())
                            .show_ui(ui, |ui| {
                                for h in sintonia_engine::core::overlay::CsvHeader::ALL {
                                    ui.selectable_value(header, h, h.label());
                                }
                            });
                        ui.end_row();
                    }
                    if let DataSourceKind::Csv { text, .. } = &mut src.kind {
                        field_label(ui, "Ou cole o CSV");
                        ui.add(
                            egui::TextEdit::multiline(text)
                                .desired_width(f32::INFINITY)
                                .desired_rows(2)
                                .hint_text("nome,cargo\nAna Ribeiro,Secretária")
                                .font(egui::TextStyle::Monospace),
                        );
                        ui.end_row();
                    }
                    field_label(ui, "Atualizar");
                    let label = REFRESH
                        .iter()
                        .find(|(s, _)| *s == src.refresh_secs)
                        .map_or_else(
                            || format!("A cada {} s", src.refresh_secs),
                            |(_, l)| (*l).to_owned(),
                        );
                    ComboBox::from_id_salt("fonte-atualizar")
                        .width(220.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for (secs, l) in REFRESH {
                                ui.selectable_value(&mut src.refresh_secs, secs, l);
                            }
                        });
                    ui.end_row();
                });
        }
        let src = draft.sources[idx].clone();
        let changed = saved.as_ref() != Some(&src);
        ui.add_space(8.0);
        let status = self.engine.data_status(id);
        ui.horizontal(|ui| {
            let (dot, text) = match (&status, changed) {
                (_, true) => (
                    color::warning(),
                    "Alterações não salvas: salve para buscar.".to_owned(),
                ),
                (Some(st), _) if st.loading => (color::warning(), "Buscando…".to_owned()),
                (Some(st), _) if st.error.is_some() => (
                    color::program(),
                    format!("Erro: {}", st.error.clone().unwrap_or_default()),
                ),
                (Some(st), _) => (
                    color::preview(),
                    format!(
                        "Última atualização com sucesso: {} · {} registros",
                        st.updated_ago_secs.map_or_else(|| "—".to_owned(), ago),
                        st.records.rows.len()
                    ),
                ),
                (None, _) => (color::text_faint(), "Ainda não buscada.".to_owned()),
            };
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
            status_dot(ui, r.center(), dot);
            ui.add(
                egui::Label::new(RichText::new(text).size(12.5).color(color::text_dim()))
                    .truncate(),
            );
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!changed, egui::Button::new("Atualizar agora"))
                .clicked()
            {
                self.engine.refresh_data_source(id);
            }
            if ui
                .add(egui::Button::new(
                    RichText::new("Excluir fonte").color(color::program()),
                ))
                .clicked()
            {
                delete = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            section(
                ui,
                "REGISTROS · A LINHA SELECIONADA VAI PARA OS TÍTULOS LIGADOS",
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let src = &mut draft.sources[idx];
                let label = if src.auto_next_secs == 0 {
                    "Não avançar sozinho".to_owned()
                } else {
                    format!("Avançar a cada {} s", src.auto_next_secs)
                };
                ComboBox::from_id_salt("fonte-avancar")
                    .width(170.0)
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut src.auto_next_secs, 0, "Não avançar sozinho");
                        for s in [5u32, 8, 10, 15, 30, 60] {
                            ui.selectable_value(
                                &mut src.auto_next_secs,
                                s,
                                format!("Avançar a cada {s} s"),
                            );
                        }
                    });
                if crate::widgets::icon_button(
                    ui,
                    crate::icons::Icon::ChevronRight,
                    "Próxima linha",
                    None,
                )
                .clicked()
                {
                    self.engine.data_next_row(id);
                }
                let total = status.as_ref().map_or(0, |s| s.records.rows.len());
                let row = status.as_ref().map_or(0, |s| s.selected_row);
                let text = if total == 0 {
                    "—".to_owned()
                } else {
                    format!("linha {} de {total}", row + 1)
                };
                ui.label(RichText::new(text).monospace());
                if crate::widgets::icon_button(
                    ui,
                    crate::icons::Icon::ChevronLeft,
                    "Linha anterior",
                    None,
                )
                .clicked()
                {
                    self.engine.data_prev_row(id);
                }
            });
        });
        ui.add_space(4.0);
        let footer_h = 64.0;
        egui::Frame::new()
            .fill(color::bg())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::both()
                    .id_salt("registros-fonte")
                    .max_height((ui.available_height() - footer_h).max(80.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match &status {
                        Some(st) if !st.records.columns.is_empty() => {
                            egui::Grid::new("tabela-registros")
                                .striped(true)
                                .spacing([16.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label(RichText::new("#").monospace().color(color::text_dim()));
                                    for c in &st.records.columns {
                                        ui.label(RichText::new(c).monospace().strong().color(color::text_dim()));
                                    }
                                    ui.end_row();
                                    for (i, row) in st.records.rows.iter().enumerate() {
                                        let selected = i == st.selected_row;
                                        if ui
                                            .selectable_label(
                                                selected,
                                                RichText::new(format!("{:>3}", i + 1)).monospace(),
                                            )
                                            .on_hover_text("Selecionar esta linha (os títulos ligados mostram ela)")
                                            .clicked()
                                        {
                                            self.engine.data_select_row(id, i);
                                        }
                                        for v in row {
                                            let short: String = v.chars().take(60).collect();
                                            let label = if short.len() < v.len() {
                                                format!("{short}…")
                                            } else {
                                                short
                                            };
                                            ui.label(label).on_hover_text(v);
                                        }
                                        ui.end_row();
                                    }
                                });
                        }
                        _ => {
                            ui.label(RichText::new("Sem registros ainda.").color(color::text_dim()));
                        }
                    });
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Até {MAX_RECORDS} registros, {MAX_COLUMNS} colunas e {MAX_VALUE_CHARS} \
                         caracteres por valor · só endereços públicos (sem login) · planilha do \
                         Google: compartilhe como \"qualquer pessoa com o link\"."
                    ))
                    .size(11.5)
                    .color(color::text_dim()),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.overlay.dirty {
                    "Salvar"
                } else {
                    "Salvo"
                };
                if primary_button(ui, label).clicked() {
                    save = true;
                }
            });
        });
        if delete {
            draft.sources.retain(|s| s.id != id);
            self.overlay.selected_source = draft.sources.first().map(|s| s.id);
        }
        save
    }
}
