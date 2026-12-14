//! Escolher a linha (registro) de uma fonte de dados direto pelo valor: um
//! botão com a linha atual abre a lista de todas (número e valores), com busca
//! por texto ou pelo número. É o que substitui ficar clicando na setinha até
//! chegar na linha. Usado em cada campo ligado do Editor de título (onde a
//! linha escolhida fica presa no título, ou ele acompanha a linha atual da
//! fonte) e na janela Fontes de dados (que muda a linha atual).

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, ComboBox, FontId, Id, Key, PopupCloseBehavior, Response, RichText, ScrollArea,
    TextFormat, TextStyle, Ui,
};
use sintonia_engine::core::overlay::Records;

use crate::theme::color;

/// Quantas outras colunas aparecem, apagadas, ao lado do valor principal.
const EXTRA_COLUMNS: usize = 3;
/// Corte de cada valor na lista (o resto aparece ao passar o mouse na tabela).
const VALUE_CHARS: usize = 60;

/// Busca digitada na lista aberta; some quando ela fecha.
#[derive(Clone, Default)]
struct Search {
    text: String,
    /// A lista já estava aberta no quadro anterior.
    opened: bool,
}

/// O que escolheram na lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    /// Esta linha.
    Row(usize),
    /// Acompanhar a linha atual da fonte (só quando `follow` é `Some`).
    Current,
}

/// Botão com a linha (número e valor); a lista que ele abre mostra todas as
/// linhas, com busca. `column` é a coluna em destaque (a do campo); sem ela, o
/// valor da primeira coluna preenchida. `follow` põe no topo da lista a opção
/// "Acompanhar a linha atual da fonte" (`Some(true)`: é a escolhida agora;
/// `Some(false)`: a linha está presa). Devolve o que escolheram.
pub(super) fn row_picker(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    records: &Records,
    selected: usize,
    column: Option<&str>,
    width: f32,
    follow: Option<bool>,
) -> (Response, Option<Pick>) {
    let key = Id::unique(salt);
    let memory = key.with("busca");
    let main = column.and_then(|c| records.columns.iter().position(|n| n == c));
    let mut picked = None;
    let shown = ComboBox::from_id_salt(key)
        .width(width)
        .height(380.0)
        .truncate()
        .selected_text(current_text(ui, records, selected, main, follow))
        // A busca é um campo dentro da lista: clicar nele não pode fechar.
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(width.max(300.0));
            let mut search: Search = ui.data(|d| d.get_temp(memory)).unwrap_or_default();
            let first = !search.opened;
            search.opened = true;
            if let Some(following) = follow {
                if ui
                    .add(egui::Button::selectable(
                        following,
                        "Acompanhar a linha atual da fonte",
                    ))
                    .clicked()
                {
                    picked = Some(Pick::Current);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Muda com a janela Fontes de dados, o avanço sozinho, a automação \
                             e a API. Escolher uma linha abaixo prende o título nela.",
                        )
                        .size(11.0)
                        .color(color::text_dim()),
                    )
                    .wrap(),
                );
                ui.separator();
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut search.text)
                    .desired_width(f32::INFINITY)
                    .hint_text("Buscar: texto ou número da linha"),
            );
            if first {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let found = matching_rows(records, &search.text);
            if found.is_empty() {
                ui.label(RichText::new("Nenhuma linha com esse texto.").color(color::text_dim()));
            }
            ScrollArea::vertical()
                .id_salt(key.with("lista"))
                .max_height(320.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for &i in &found {
                        let on = i == selected && follow != Some(true);
                        let item = ui.add(
                            egui::Button::selectable(on, row_job(ui, records, i, main, on))
                                .truncate(),
                        );
                        if first && i == selected {
                            item.scroll_to_me(Some(Align::Center));
                        }
                        if item.clicked() {
                            picked = Some(Pick::Row(i));
                        }
                    }
                });
            if enter && picked.is_none() {
                picked = found.first().copied().map(Pick::Row);
            }
            if picked.is_some() {
                ui.close();
            }
            ui.data_mut(|d| d.insert_temp(memory, search));
        });
    if shown.inner.is_none() {
        // Fechada: a próxima vez abre sem busca e rolada até a linha atual.
        ui.data_mut(|d| d.remove::<Search>(memory));
    }
    (shown.response, picked)
}

/// O que o botão mostra fechado: o número da linha (e se ela está presa ou
/// acompanha a fonte) e o valor principal.
fn current_text(
    ui: &Ui,
    records: &Records,
    row: usize,
    main: Option<usize>,
    follow: Option<bool>,
) -> LayoutJob {
    let font = TextStyle::Button.resolve(ui.style());
    let mut job = LayoutJob::default();
    if records.rows.is_empty() {
        job.append("sem linhas ainda", 0.0, plain(font, color::text_dim()));
        return job;
    }
    let (head, _) = row_text(records, row, main);
    let mode = match follow {
        Some(true) => "atual · ",
        Some(false) => "fixa · ",
        None => "",
    };
    job.append(
        &format!("{mode}linha {}  ", row + 1),
        0.0,
        plain(FontId::monospace(font.size), color::text_dim()),
    );
    job.append(&head, 0.0, plain(font, color::text()));
    job
}

/// Um item da lista: número, valor principal e outras colunas apagadas.
fn row_job(ui: &Ui, records: &Records, row: usize, main: Option<usize>, on: bool) -> LayoutJob {
    let font = TextStyle::Button.resolve(ui.style());
    // No item escolhido (fundo vermelho) tudo vai na cor de texto sobre cor.
    let (strong, dim) = if on {
        (color::on_color(), color::on_color())
    } else {
        (color::text(), color::text_dim())
    };
    let (head, rest) = row_text(records, row, main);
    let mut job = LayoutJob {
        wrap: TextWrapping::truncate_at_width(f32::INFINITY),
        ..Default::default()
    };
    job.append(
        &format!("{:>3}  ", row + 1),
        0.0,
        plain(FontId::monospace(font.size), dim),
    );
    job.append(&head, 0.0, plain(font.clone(), strong));
    if !rest.is_empty() {
        job.append(&format!("   {rest}"), 0.0, plain(font, dim));
    }
    job
}

fn plain(font: FontId, color: egui::Color32) -> TextFormat {
    TextFormat::simple(font, color)
}

/// Valor principal de uma linha (a coluna escolhida ou a primeira preenchida)
/// e, separadas por "·", até [`EXTRA_COLUMNS`] outras preenchidas.
fn row_text(records: &Records, row: usize, main: Option<usize>) -> (String, String) {
    let Some(values) = records.rows.get(row) else {
        return (String::new(), String::new());
    };
    let filled = |c: usize| values.get(c).map(|v| v.trim()).filter(|v| !v.is_empty());
    let head_col = main.or_else(|| (0..values.len()).find(|&c| filled(c).is_some()));
    let head = head_col
        .and_then(filled)
        .map_or_else(|| "(vazio)".to_owned(), short);
    let rest: Vec<String> = (0..values.len())
        .filter(|&c| Some(c) != head_col)
        .filter_map(filled)
        .take(EXTRA_COLUMNS)
        .map(short)
        .collect();
    (head, rest.join(" · "))
}

fn short(value: &str) -> String {
    let mut out: String = value.chars().take(VALUE_CHARS).collect();
    if out.len() < value.len() {
        out.push('…');
    }
    out
}

/// Linhas que batem com a busca, na ordem da fonte. Um número vira "a linha N"
/// (que vem primeiro), além das linhas que têm esse número no texto. Sem
/// diferença de maiúsculas nem de acentos ("joao" acha "João").
fn matching_rows(records: &Records, query: &str) -> Vec<usize> {
    let query = fold(query.trim());
    let total = records.rows.len();
    if query.is_empty() {
        return (0..total).collect();
    }
    let number = query
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=total).contains(n))
        .map(|n| n - 1);
    let mut found: Vec<usize> = number.into_iter().collect();
    found.extend((0..total).filter(|&i| {
        Some(i) != number && records.rows[i].iter().any(|v| fold(v).contains(&query))
    }));
    found
}

/// Minúsculas e sem acentos, para a busca.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records() -> Records {
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        Records {
            columns: vec!["A".into(), "B".into()],
            rows: (1..=25)
                .map(|n| match n {
                    3 => row("João Silva", "Repórter"),
                    12 => row("Ana", "Sala 20"),
                    20 => row("Thiago Moreira", "Editor"),
                    _ => row(&format!("Pessoa {n}"), ""),
                })
                .collect(),
        }
    }

    #[test]
    fn search_ignores_case_and_accents() {
        assert_eq!(matching_rows(&records(), "JOAO"), vec![2]);
        assert_eq!(matching_rows(&records(), "repórter"), vec![2]);
        assert_eq!(matching_rows(&records(), "  ").len(), 25);
    }

    #[test]
    fn number_goes_straight_to_the_row_first() {
        // Linha 20 primeiro; depois as que têm "20" no texto, na ordem.
        assert_eq!(matching_rows(&records(), "20"), vec![19, 11]);
        // Número fora da fonte: só a busca no texto.
        assert!(matching_rows(&records(), "99").is_empty());
    }

    #[test]
    fn row_text_uses_the_field_column_then_the_rest() {
        let r = records();
        assert_eq!(
            row_text(&r, 19, Some(1)),
            ("Editor".into(), "Thiago Moreira".into())
        );
        assert_eq!(
            row_text(&r, 19, None),
            ("Thiago Moreira".into(), "Editor".into())
        );
        // Coluna vazia nessa linha.
        assert_eq!(
            row_text(&r, 0, Some(1)),
            ("(vazio)".into(), "Pessoa 1".into())
        );
        assert_eq!(row_text(&r, 99, None), (String::new(), String::new()));
    }

    #[test]
    fn long_values_are_cut() {
        let long = "x".repeat(VALUE_CHARS + 10);
        assert_eq!(short(&long).chars().count(), VALUE_CHARS + 1);
        assert_eq!(short("curto"), "curto");
    }
}
