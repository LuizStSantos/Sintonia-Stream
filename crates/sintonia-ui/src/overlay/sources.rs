//! Janela "Fontes de dados": CSV/Google Sheets, RSS/Atom e JSON que preenchem
//! os campos dos modelos.

use egui::{
    Align, ComboBox, CursorIcon, Id, Layout, Rangef, Rect, RichText, ScrollArea, Sense, Shape,
    Stroke, Ui, vec2,
};
use sintonia_engine::core::overlay::{
    DataSourceConfig, DataSourceKind, DataSourceStatus, MAX_COLUMNS, MAX_RECORDS, MAX_VALUE_CHARS,
    OverlaySettings, SheetTabs, google_sheet_gid, google_sheet_id, google_sheet_tab_url,
};

use crate::app::SintoniaApp;
use crate::dialogs::{CONTENT_MARGIN, field_label, primary_button, section, status_dot};
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;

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
        .default_size([980.0, 740.0])
        .min_size([820.0, 520.0])
        .centered(
            ctx,
            egui::Id::unique("janela-fontes"),
            ctx.content_rect().center(),
        )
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
        let composer_open = self.overlay.composer_open;
        if self.overlay_window_closes(ctx, "Fontes de dados", !open, composer_open) {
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
        let tabs = self.engine.data_status(id).and_then(|st| st.sheet_tabs);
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
                    if let DataSourceKind::Csv { url, .. } = &mut src.kind
                        && let Some(sheet) = google_sheet_id(url)
                    {
                        field_label(ui, "Aba da planilha");
                        sheet_tab_picker(ui, url, &sheet, tabs.as_ref());
                        ui.end_row();
                    }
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
                        // Altura limitada: um CSV grande rola aqui dentro em vez de
                        // empurrar a tabela dos registros para fora da janela.
                        ScrollArea::vertical()
                            .id_salt("fonte-csv-colado")
                            .max_height(110.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(text)
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(2)
                                        .hint_text("nome,cargo\nAna Ribeiro,Secretária")
                                        .font(egui::TextStyle::Monospace),
                                );
                            });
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
            section(ui, "REGISTROS");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let src = &mut draft.sources[idx];
                let label = if src.auto_next_secs == 0 {
                    "Não avançar sozinho".to_owned()
                } else {
                    format!("Avançar a cada {} s", src.auto_next_secs)
                };
                ComboBox::from_id_salt(("fonte-avancar", id))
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
                ui.add_space(6.0);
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
                if let Some(st) = &status {
                    ui.label(
                        RichText::new(format!("de {}", st.records.rows.len()))
                            .monospace()
                            .color(color::text_dim()),
                    );
                    // O que sobra, tirando a seta da esquerda e o "REGISTROS".
                    let w = (ui.available_width() - 130.0).clamp(150.0, 300.0);
                    let (response, picked) = super::rows::row_picker(
                        ui,
                        ("linha-fonte", id),
                        &st.records,
                        st.selected_row,
                        None,
                        w,
                        None,
                    );
                    response.on_hover_text(
                        "Linha atual da fonte: os títulos que acompanham a fonte mostram esta. \
                         Os campos com linha fixa (Editor de título) não mudam.",
                    );
                    if let Some(super::rows::Pick::Row(row)) = picked {
                        self.engine.data_select_row(id, row);
                    }
                }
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
        let footer_h = 84.0;
        egui::Frame::new()
            .fill(color::bg())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Barras sempre à vista: com muitas colunas, a rolagem para o
                // lado (que só aparecia com o mouse em cima) passava despercebida.
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                ScrollArea::both()
                    .id_salt("registros-fonte")
                    .max_height((ui.available_height() - footer_h).max(80.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match &status {
                        Some(st) if !st.records.columns.is_empty() => {
                            if let Some(row) = records_table(ui, id, st) {
                                self.engine.data_select_row(id, row);
                            }
                        }
                        _ => {
                            ui.label(
                                RichText::new("Sem registros ainda.").color(color::text_dim()),
                            );
                        }
                    });
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "Até {MAX_RECORDS} registros, {MAX_COLUMNS} colunas e {MAX_VALUE_CHARS} \
                         caracteres por valor · só endereços públicos (sem login) · planilha do \
                         Google: compartilhe como \"qualquer pessoa com o link\"."
                    ))
                    .size(11.5)
                    .color(color::text_dim()),
                )
                .wrap(),
            );
            ui.add_space(2.0);
            // Fileira com altura de duas linhas: o texto quebra antes do botão
            // Salvar (nunca passa por baixo dele nem cai no texto de baixo).
            let row = vec2(ui.available_width(), 38.0);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                let w = (ui.available_width() - 130.0).max(160.0);
                ui.allocate_ui_with_layout(vec2(w, 34.0), Layout::top_down(Align::Min), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Clique numa linha (ou escolha acima): os títulos que \
                                     acompanham a fonte mudam; os de linha fixa, não.",
                            )
                            .size(12.0)
                            .color(color::text_dim()),
                        )
                        .wrap(),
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
        });
        if delete {
            draft.sources.retain(|s| s.id != id);
            self.overlay.selected_source = draft.sources.first().map(|s| s.id);
        }
        save
    }
}

/// Tabela dos registros. Clicar em qualquer parte de uma linha manda ela para
/// os títulos ligados; a linha atual fica marcada e a tabela rola até ela
/// quando ela muda por fora (setas, lista, "avançar sozinho", automação, API).
/// Devolve a linha clicada.
fn records_table(ui: &mut Ui, source: u32, status: &DataSourceStatus) -> Option<usize> {
    let records = &status.records;
    let selected = status.selected_row;
    let hover_key = Id::unique(("registros-sob-o-mouse", source));
    let last_key = Id::unique(("registros-linha-vista", source));
    let hovered: Option<usize> = ui.data(|d| d.get_temp(hover_key)).flatten();
    let last: Option<usize> = ui.data(|d| d.get_temp(last_key)).flatten();
    let selected_fill = color::selected().gamma_multiply(0.35);
    let hover_fill = color::button_hover();
    let mut spans: Vec<Rangef> = Vec::with_capacity(records.rows.len());
    // Fundo da linha atual e da linha sob o mouse, pintados por baixo das
    // células na largura toda (a grade só pinta as listras).
    let marks = [ui.painter().add(Shape::Noop), ui.painter().add(Shape::Noop)];
    let grid = egui::Grid::new(("tabela-registros", source))
        .spacing([16.0, 4.0])
        .with_row_color(move |row, style| {
            // A linha 0 da grade é o cabeçalho.
            let i = row.checked_sub(1)?;
            let marked = i == selected || Some(i) == hovered;
            (!marked && i % 2 == 1).then(|| style.visuals.grid_stripe_fill())
        })
        .show(ui, |ui| {
            ui.label(RichText::new("#").monospace().color(color::text_dim()));
            for c in &records.columns {
                ui.label(
                    RichText::new(c)
                        .monospace()
                        .strong()
                        .color(color::text_dim()),
                );
            }
            ui.end_row();
            for (i, row) in records.rows.iter().enumerate() {
                let number = RichText::new(format!("{:>3}", i + 1))
                    .monospace()
                    .color(color::text_dim());
                let mut span = ui
                    .add(egui::Label::new(number).selectable(false))
                    .rect
                    .y_range();
                for v in row {
                    let cell = ui.add(egui::Label::new(cut(v)).selectable(false));
                    span = span.union(cell.rect.y_range());
                }
                ui.end_row();
                spans.push(span);
            }
        });
    // Uma área de clique por linha, por cima das células e na largura toda.
    let x = grid
        .response
        .rect
        .x_range()
        .union(ui.clip_rect().x_range())
        .expand(6.0);
    let mut picked = None;
    let mut now_hovered = None;
    let mut seen = last;
    for (i, span) in spans.iter().enumerate() {
        let rect = Rect::from_x_y_ranges(x, span.expand(2.0));
        let response = ui.interact(rect, Id::unique(("registro", source, i)), Sense::click());
        if response.clicked() {
            picked = Some(i);
        }
        if i == selected {
            ui.painter()
                .set(marks[0], Shape::rect_filled(rect, 4.0, selected_fill));
        } else if response.hovered() {
            ui.painter()
                .set(marks[1], Shape::rect_filled(rect, 4.0, hover_fill));
        }
        // Rola até a linha atual quando ela muda por fora, até ela aparecer
        // (depois o operador rola à vontade).
        if i == selected && last != Some(selected) && picked.is_none() {
            if ui.clip_rect().contains_rect(rect) {
                seen = Some(selected);
            } else {
                ui.scroll_to_rect(rect, Some(Align::Center));
            }
        }
        if response.hovered() {
            now_hovered = Some(i);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            // Valores cortados: a linha inteira ao passar o mouse.
            let row = &records.rows[i];
            if row.iter().any(|v| v.chars().count() > CELL_CHARS) {
                response.on_hover_ui(|ui| {
                    for (c, v) in records.columns.iter().zip(row) {
                        ui.label(format!("{c}: {v}"));
                    }
                });
            }
        }
    }
    if now_hovered != hovered {
        ui.data_mut(|d| d.insert_temp(hover_key, now_hovered));
        ui.ctx().request_repaint();
    }
    if let Some(row) = picked {
        seen = Some(row);
    }
    if seen != last {
        ui.data_mut(|d| d.insert_temp(last_key, seen));
    }
    picked
}

/// Corte das células da tabela (o valor inteiro aparece ao passar o mouse).
const CELL_CHARS: usize = 60;

/// Aba da planilha do Google: a lista das abas dela (lida ao buscar a fonte);
/// escolher uma troca o `gid` do link.
fn sheet_tab_picker(ui: &mut Ui, url: &mut String, sheet: &str, tabs: Option<&SheetTabs>) {
    let Some(tabs) = tabs.filter(|t| t.sheet == sheet && !t.tabs.is_empty()) else {
        ui.label(
            RichText::new(match tabs {
                Some(t) if t.sheet == sheet => {
                    "Não deu para ler as abas: a da planilha é a do link (gid=…)."
                }
                _ => "Salve para ver as abas da planilha.",
            })
            .size(12.0)
            .color(color::text_dim()),
        );
        return;
    };
    let gid = google_sheet_gid(url);
    let current = gid
        .as_deref()
        .and_then(|g| tabs.tabs.iter().find(|t| t.gid == g))
        .or_else(|| gid.is_none().then(|| tabs.tabs.first()).flatten());
    let text = current.map_or_else(
        || format!("Aba do link (gid={})", gid.clone().unwrap_or_default()),
        |t| t.name.clone(),
    );
    ui.horizontal(|ui| {
        ComboBox::from_id_salt("fonte-aba")
            .width(260.0)
            .truncate()
            .selected_text(text)
            .show_ui(ui, |ui| {
                for tab in &tabs.tabs {
                    let on = current.is_some_and(|c| c.gid == tab.gid);
                    if ui.selectable_label(on, &tab.name).clicked()
                        && !on
                        && let Some(new) = google_sheet_tab_url(url, &tab.gid)
                    {
                        *url = new;
                    }
                }
            });
        let n = tabs.tabs.len();
        ui.label(
            RichText::new(if n == 1 {
                "1 aba nesta planilha".to_owned()
            } else {
                format!("{n} abas nesta planilha")
            })
            .size(12.0)
            .color(color::text_dim()),
        );
    });
}

fn cut(value: &str) -> String {
    let mut out: String = value.chars().take(CELL_CHARS).collect();
    if out.len() < value.len() {
        out.push('…');
    }
    out
}
