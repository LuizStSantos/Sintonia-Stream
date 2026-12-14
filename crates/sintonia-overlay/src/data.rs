//! Fontes de dados dos overlays: CSV (inclui Google Sheets), RSS/Atom e JSON.
//!
//! Mesmas regras do NoAr: até [`MAX_RECORDS`] registros, [`MAX_COLUMNS`]
//! colunas e [`MAX_VALUE_CHARS`] caracteres por valor. Endereços com chave na
//! URL nunca vão para o log nem para a mensagem de erro.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;
use sintonia_core::overlay::{
    CsvHeader, DataSourceKind, MAX_COLUMNS, MAX_RECORDS, MAX_VALUE_CHARS, Records, SheetTab,
    google_sheet_gid, google_sheet_id,
};

/// Maior resposta aceita (5 MB).
const MAX_BYTES: u64 = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);

/// Busca e interpreta uma fonte. Bloqueia: chame fora da thread da UI.
pub fn fetch(kind: &DataSourceKind) -> Result<Records, String> {
    match kind {
        DataSourceKind::Csv { url, text, header } => {
            if !text.trim().is_empty() {
                return parse_csv_with(text, *header);
            }
            match google_sheets_csv_url(url) {
                // Google Sheets: o "export" redireciona para outro servidor; se
                // falhar, a consulta "gviz" devolve o CSV direto.
                Some(export) => {
                    let text = match read_address(&export) {
                        Ok(t) => t,
                        Err(first) => {
                            // Endereço fora do log (pode ser planilha privada).
                            tracing::warn!(
                                "planilha do Google: a exportação falhou ({first}); usando a \
                                 consulta direta"
                            );
                            google_sheets_gviz_url(url)
                                .map_or(Err(first.clone()), |g| read_address(&g))
                                .map_err(|_| first)?
                        }
                    };
                    parse_csv_with(&text, *header)
                }
                None => parse_csv_with(&read_address(url.trim())?, *header),
            }
        }
        DataSourceKind::Rss { url } => parse_rss(&read_address(url.trim())?),
        DataSourceKind::Json { url, pointer } => parse_json(&read_address(url.trim())?, pointer),
    }
}

/// Lê um endereço `http(s)://` ou um arquivo local.
fn read_address(address: &str) -> Result<String, String> {
    if address.is_empty() {
        return Err("informe o endereço".into());
    }
    let lower = address.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return http_get(address);
    }
    let path = address.strip_prefix("file://").unwrap_or(address);
    let file =
        std::fs::File::open(Path::new(path)).map_err(|_| "arquivo não encontrado".to_owned())?;
    let mut text = String::new();
    file.take(MAX_BYTES)
        .read_to_string(&mut text)
        .map_err(|_| "o arquivo não é texto (UTF-8)".to_owned())?;
    Ok(text)
}

fn http_get(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent("SintoniaStream")
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(401 | 403) => {
            "acesso negado: o endereço precisa ser público (sem login)".to_owned()
        }
        ureq::Error::StatusCode(404) => "endereço não encontrado (404)".to_owned(),
        ureq::Error::StatusCode(code) => format!("o servidor respondeu {code}"),
        ureq::Error::Timeout(_) => "o servidor demorou demais para responder".to_owned(),
        ureq::Error::HostNotFound => {
            "servidor não encontrado (confira o endereço e a internet)".to_owned()
        }
        ureq::Error::BadUri(_) => "endereço inválido".to_owned(),
        _ => "sem conexão com o endereço".to_owned(),
    })?;
    resp.body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_string()
        .map_err(|_| "resposta grande demais ou não é texto".to_owned())
}

/// Link de planilha do Google → link de exportação CSV: a aba do `gid` do
/// link ou, sem `gid`, a primeira aba (nem toda planilha tem a aba 0).
pub fn google_sheets_csv_url(url: &str) -> Option<String> {
    let url = url.trim();
    if url.contains("/export") || url.contains("output=csv") {
        return None;
    }
    let id = google_sheet_id(url)?;
    Some(match google_sheet_gid(url) {
        Some(gid) => {
            format!("https://docs.google.com/spreadsheets/d/{id}/export?format=csv&gid={gid}")
        }
        None => format!("https://docs.google.com/spreadsheets/d/{id}/export?format=csv"),
    })
}

/// Abas de uma planilha do Google (nome e `gid`), lidas da página pública
/// dela. Bloqueia: chame fora da thread da UI.
pub fn google_sheet_tabs(url: &str) -> Result<Vec<SheetTab>, String> {
    let id = google_sheet_id(url).ok_or_else(|| "não é um link de planilha".to_owned())?;
    let page = http_get(&format!(
        "https://docs.google.com/spreadsheets/d/{id}/htmlview"
    ))?;
    let tabs = parse_sheet_tabs(&page);
    if tabs.is_empty() {
        Err("a página da planilha não mostrou as abas".into())
    } else {
        Ok(tabs)
    }
}

/// As abas na página `htmlview`: `items.push({name: "Cotacoes", pageUrl: "…",
/// gid: "922480717", …})`.
pub fn parse_sheet_tabs(page: &str) -> Vec<SheetTab> {
    let mut tabs: Vec<SheetTab> = Vec::new();
    for chunk in page.split("items.push({").skip(1) {
        let Some(name) = js_string_after(chunk, "name:") else {
            continue;
        };
        let Some(gid) = js_string_after(chunk, "gid:") else {
            continue;
        };
        if !gid.is_empty()
            && gid.chars().all(|c| c.is_ascii_digit() || c == '-')
            && !tabs.iter().any(|t| t.gid == gid)
        {
            tabs.push(SheetTab { name, gid });
        }
    }
    tabs
}

/// O texto entre aspas logo depois de `key` (com os escapes do JavaScript).
fn js_string_after(text: &str, key: &str) -> Option<String> {
    let rest = text.split_once(key)?.1.trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'x' => {
                    let hex: String = chars.by_ref().take(2).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                'n' => out.push(' '),
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

fn clip(value: &str) -> String {
    let v = value.trim();
    if v.chars().count() > MAX_VALUE_CHARS {
        v.chars().take(MAX_VALUE_CHARS).collect()
    } else {
        v.to_owned()
    }
}

/// Monta os registros respeitando os limites; nomes de coluna vazios ou repetidos
/// ganham um nome próprio.
fn finish(columns: Vec<String>, rows: Vec<Vec<String>>) -> Records {
    let mut names: Vec<String> = Vec::new();
    for (i, c) in columns.into_iter().take(MAX_COLUMNS).enumerate() {
        let mut name = c.trim().to_owned();
        if name.is_empty() {
            name = format!("coluna{}", i + 1);
        }
        let base = name.clone();
        let mut n = 2;
        while names.contains(&name) {
            name = format!("{base}{n}");
            n += 1;
        }
        names.push(name);
    }
    let rows = rows
        .into_iter()
        .filter(|r| r.iter().any(|v| !v.trim().is_empty()))
        .take(MAX_RECORDS)
        .map(|mut r| {
            r.resize(names.len(), String::new());
            r.truncate(names.len());
            r.iter().map(|v| clip(v)).collect()
        })
        .collect();
    Records {
        columns: names,
        rows,
    }
}

/// Consulta "gviz" do Google Sheets (CSV sem redirecionamento), do mesmo link.
/// `headers=1`: só a primeira linha é cabeçalho (sem isso o Google às vezes
/// junta várias linhas num cabeçalho só, ex.: "Boi Soja Vaca…").
pub fn google_sheets_gviz_url(url: &str) -> Option<String> {
    google_sheets_csv_url(url)?;
    let id = google_sheet_id(url)?;
    let base = format!("https://docs.google.com/spreadsheets/d/{id}/gviz/tq?tqx=out:csv&headers=1");
    Some(match google_sheet_gid(url) {
        Some(gid) => format!("{base}&gid={gid}"),
        None => base,
    })
}

/// Nome de coluna como na planilha: A, B, ..., Z, AA, AB...
fn column_letter(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// A célula parece um dado (número, preço, percentual, só símbolos como ▲)?
fn looks_like_data(cell: &str) -> bool {
    let c = cell.trim();
    if c.is_empty() {
        return false;
    }
    if !c.chars().any(char::is_alphanumeric) {
        return true; // "▲", "▼", "—"
    }
    // Erro de fórmula da planilha: é resultado de célula, nunca nome de coluna.
    if matches!(
        c.to_ascii_uppercase().as_str(),
        "#N/A"
            | "#N/D"
            | "#REF!"
            | "#VALUE!"
            | "#VALOR!"
            | "#DIV/0!"
            | "#NAME?"
            | "#NOME?"
            | "#NUM!"
            | "#NULL!"
            | "#NULO!"
            | "#ERROR!"
            | "#ERRO!"
            | "#SPILL!"
            | "#CALC!"
    ) {
        return true;
    }
    let digits: String = c
        .trim_start_matches("R$")
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '%' | '+' | '-' | '.' | ','))
        .collect();
    !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit())
}

/// CSV com cabeçalho na primeira linha (descobre sozinho se é cabeçalho).
pub fn parse_csv(text: &str) -> Result<Records, String> {
    parse_csv_with(text, CsvHeader::Auto)
}

/// CSV; `header` diz se a primeira linha tem os nomes das colunas. Detecta `;`
/// (Excel em português), tabulação ou `,`.
pub fn parse_csv_with(text: &str, header: CsvHeader) -> Result<Records, String> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    if first.trim().is_empty() {
        return Err("o CSV está vazio".into());
    }
    if first.trim_start().starts_with('<') {
        return Err("o endereço devolveu uma página, não um CSV (a planilha é pública?)".into());
    }
    let delimiter = if first.matches(';').count() > first.matches(',').count() {
        b';'
    } else if first.matches('\t').count() > first.matches(',').count() {
        b'\t'
    } else {
        b','
    };
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .has_headers(false)
        .from_reader(text.as_bytes());
    let mut rows: Vec<Vec<String>> = Vec::new();
    for rec in reader.records().take(MAX_RECORDS * 2 + 1) {
        let rec = rec.map_err(|_| "CSV inválido".to_owned())?;
        rows.push(rec.iter().map(str::to_owned).collect());
    }
    if rows.is_empty() {
        return Err("o CSV está vazio".into());
    }
    let has_header = match header {
        CsvHeader::Sim => true,
        CsvHeader::Nao => false,
        CsvHeader::Auto => !rows[0].iter().any(|c| looks_like_data(c)),
    };
    let columns: Vec<String> = if has_header {
        rows.remove(0)
    } else {
        let n = rows.iter().map(Vec::len).max().unwrap_or(0);
        (0..n).map(column_letter).collect()
    };
    Ok(finish(columns, rows))
}

/// RSS (`<item>`) ou Atom (`<entry>`): cada item vira um registro e cada
/// elemento filho uma coluna (`title`, `link`, `description`, `pubDate`...).
pub fn parse_rss(text: &str) -> Result<Records, String> {
    let mut reader = Reader::from_str(text);
    // Sem cortar espaços: "A &amp; B" chega em três pedaços (texto, entidade, texto).
    reader.config_mut().trim_text(false);
    let mut columns: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    let mut current: Option<Vec<(String, String)>> = None;
    let mut depth_in_item = 0usize;
    let mut field: Option<String> = None;
    let mut value = String::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|_| "o feed não é um XML válido".to_owned())?;
        match event {
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_owned();
                if current.is_none() && (name == "item" || name == "entry") {
                    current = Some(Vec::new());
                    depth_in_item = 0;
                } else if current.is_some() {
                    depth_in_item += 1;
                    if depth_in_item == 1 {
                        field = Some(name);
                        value.clear();
                    }
                }
            }
            Event::Empty(e) => {
                // Atom: <link href="..."/>
                if let Some(item) = current.as_mut()
                    && depth_in_item == 0
                    && e.local_name().as_ref() == "link"
                    && let Ok(Some(href)) = e.try_get_attribute("href")
                    && let Ok(v) = href.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    && !item.iter().any(|(k, _)| k == "link")
                {
                    item.push(("link".into(), v.into_owned()));
                }
            }
            Event::Text(t) => {
                if field.is_some() && depth_in_item == 1 {
                    value.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if field.is_some() && depth_in_item == 1 {
                    value.push_str(&t.xml10_content());
                }
            }
            Event::GeneralRef(r) => {
                if field.is_some() && depth_in_item == 1 {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        value.push(c);
                    } else {
                        value.push_str(
                            quick_xml::escape::resolve_predefined_entity(r.as_ref()).unwrap_or(""),
                        );
                    }
                }
            }
            Event::End(e) => {
                if current.is_some() {
                    if depth_in_item == 0 {
                        if let Some(item) = current.take() {
                            rows.push(item);
                        }
                        if rows.len() >= MAX_RECORDS {
                            break;
                        }
                    } else {
                        if depth_in_item == 1
                            && let Some(name) = field.take()
                            && let Some(item) = current.as_mut()
                            && !item.iter().any(|(k, _)| *k == name)
                        {
                            let _ = e;
                            item.push((name, strip_html(&value)));
                        }
                        depth_in_item -= 1;
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if rows.is_empty() {
        return Err("o feed não tem itens (é mesmo RSS ou Atom?)".into());
    }
    for item in &rows {
        for (k, _) in item {
            if !columns.contains(k) {
                columns.push(k.clone());
            }
        }
    }
    let table = rows
        .into_iter()
        .map(|item| {
            columns
                .iter()
                .map(|c| {
                    item.iter()
                        .find(|(k, _)| k == c)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    Ok(finish(columns, table))
}

/// Tira marcações HTML de descrições de feed e decodifica entidades comuns.
fn strip_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// JSON: `pointer` (JSON Pointer, ex.: `/data/items`; também aceita `data.items`)
/// escolhe a lista de registros. Objetos dentro de objetos viram `pai.filho`.
pub fn parse_json(text: &str, pointer: &str) -> Result<Records, String> {
    let root: Value = serde_json::from_str(text).map_err(|_| "não é um JSON válido".to_owned())?;
    let pointer = pointer.trim();
    let target = if pointer.is_empty() || pointer == "/" {
        &root
    } else {
        let p = if pointer.starts_with('/') {
            pointer.to_owned()
        } else {
            format!("/{}", pointer.replace('.', "/"))
        };
        root.pointer(&p)
            .ok_or_else(|| format!("o caminho {pointer} não existe no JSON"))?
    };
    let items: Vec<&Value> = match target {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    let mut columns: Vec<String> = Vec::new();
    let mut flat_rows: Vec<Vec<(String, String)>> = Vec::new();
    for item in items.into_iter().take(MAX_RECORDS) {
        let mut row = Vec::new();
        match item {
            Value::Object(_) => flatten("", item, &mut row, 0),
            scalar => row.push(("valor".to_owned(), scalar_text(scalar))),
        }
        for (k, _) in &row {
            if !columns.contains(k) && columns.len() < MAX_COLUMNS {
                columns.push(k.clone());
            }
        }
        flat_rows.push(row);
    }
    if columns.is_empty() {
        return Err("o JSON não tem registros nesse caminho".into());
    }
    let rows = flat_rows
        .into_iter()
        .map(|row| {
            columns
                .iter()
                .map(|c| {
                    row.iter()
                        .find(|(k, _)| k == c)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    Ok(finish(columns, rows))
}

fn flatten(prefix: &str, value: &Value, out: &mut Vec<(String, String)>, depth: usize) {
    match value {
        Value::Object(map) if depth < 2 => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out, depth + 1);
            }
        }
        other => out.push((prefix.to_owned(), scalar_text(other))),
    }
}

fn scalar_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "sim" } else { "não" }.to_owned(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_with_semicolon_and_bom() {
        let r = parse_csv("\u{feff}nome;cargo\nAna;Secretária\n;\nCarlos;\"Eco; nomista\"\n")
            .expect("csv");
        assert_eq!(r.columns, vec!["nome", "cargo"]);
        assert_eq!(r.rows.len(), 2, "linhas vazias saem");
        assert_eq!(r.value(1, "cargo"), Some("Eco; nomista"));
    }

    #[test]
    fn csv_rejects_html_page() {
        assert!(parse_csv("<!DOCTYPE html><html>").is_err());
        assert!(parse_csv("").is_err());
    }

    #[test]
    fn csv_limits_and_duplicate_columns() {
        let mut text = String::from("a,a,\n");
        for i in 0..300 {
            text.push_str(&format!("{i},{},{}\n", "x".repeat(1500), i));
        }
        let r = parse_csv(&text).expect("csv");
        assert_eq!(r.columns, vec!["a", "a2", "coluna3"]);
        assert_eq!(r.rows.len(), MAX_RECORDS);
        assert_eq!(r.rows[0][1].chars().count(), MAX_VALUE_CHARS);
    }

    #[test]
    fn sheet_without_header_row_gets_letter_columns() {
        // Cotações: a primeira linha já é dado.
        let text = "\"Boi\",\"382,88\",\"▲\",\"+0,08%\"\n\"Soja\",\"136,53\",\"▼\",\"-0,65%\"\n";
        let r = parse_csv(text).expect("csv");
        assert_eq!(r.columns, vec!["A", "B", "C", "D"]);
        assert_eq!(r.rows.len(), 2);
        assert_eq!(r.value(0, "A"), Some("Boi"));
        assert_eq!(r.value(1, "D"), Some("-0,65%"));
        // Forçando: a primeira linha vira cabeçalho.
        let r = parse_csv_with(text, CsvHeader::Sim).expect("csv");
        assert_eq!(r.columns[0], "Boi");
        assert_eq!(r.rows.len(), 1);
        // Com cabeçalho de verdade, descobre sozinho.
        let r = parse_csv("produto,preço\nBoi,\"382,88\"\n").expect("csv");
        assert_eq!(r.columns, vec!["produto", "preço"]);
        assert_eq!(column_letter(26), "AA");
        assert_eq!(
            google_sheets_gviz_url("https://docs.google.com/spreadsheets/d/AbC/edit#gid=7")
                .as_deref(),
            Some("https://docs.google.com/spreadsheets/d/AbC/gviz/tq?tqx=out:csv&headers=1&gid=7")
        );
        // Sem gid: a primeira aba (a planilha pode não ter a aba 0).
        assert_eq!(
            google_sheets_csv_url("https://docs.google.com/spreadsheets/d/1jW44jS5vA").as_deref(),
            Some("https://docs.google.com/spreadsheets/d/1jW44jS5vA/export?format=csv")
        );
        assert_eq!(
            google_sheets_gviz_url("https://docs.google.com/spreadsheets/d/1jW44jS5vA").as_deref(),
            Some("https://docs.google.com/spreadsheets/d/1jW44jS5vA/gviz/tq?tqx=out:csv&headers=1")
        );
    }

    #[test]
    fn formula_errors_are_data_not_header() {
        // Lista "nome | valor" com fórmulas quebradas: "Boi" não vira coluna.
        let r = parse_csv("Boi,#N/A\nSoja,#N/A\nDolar,\"5,71\"\n").expect("csv");
        assert_eq!(r.columns, vec!["A", "B"]);
        assert_eq!(r.rows.len(), 3);
        assert_eq!(r.value(0, "A"), Some("Boi"));
        assert_eq!(r.value(2, "B"), Some("5,71"));
        assert!(looks_like_data("#REF!") && looks_like_data("#n/a"));
        assert!(!looks_like_data("#hashtag"));
    }

    #[test]
    fn sheet_tabs_from_the_public_page() {
        let page = r#"var items = [];items.push({name: "P\u00e1gina1", pageUrl: "https:\/\/docs.google.com\/x?gid\x3d1324441037", gid: "1324441037",initialSheet: ("1324441037" == gid)});items.push({name: "Cota\xe7\xf5es \"hoje\"", pageUrl: "u", gid: "922480717",initialSheet: false});items.push({name: "Repetida", pageUrl: "u", gid: "922480717"});"#;
        let tabs = parse_sheet_tabs(page);
        assert_eq!(
            tabs,
            vec![
                SheetTab {
                    name: "Página1".into(),
                    gid: "1324441037".into()
                },
                SheetTab {
                    name: "Cotações \"hoje\"".into(),
                    gid: "922480717".into()
                },
            ]
        );
        assert!(parse_sheet_tabs("<html>sem abas</html>").is_empty());
    }

    #[test]
    fn google_sheets_link_becomes_csv_export() {
        assert_eq!(
            google_sheets_csv_url("https://docs.google.com/spreadsheets/d/AbC-12_x/edit#gid=345")
                .as_deref(),
            Some("https://docs.google.com/spreadsheets/d/AbC-12_x/export?format=csv&gid=345")
        );
        assert_eq!(
            google_sheets_csv_url("https://docs.google.com/spreadsheets/d/AbC/edit?usp=sharing")
                .as_deref(),
            Some("https://docs.google.com/spreadsheets/d/AbC/export?format=csv")
        );
        assert!(google_sheets_csv_url("https://example.com/a.csv").is_none());
        assert!(
            google_sheets_csv_url("https://docs.google.com/spreadsheets/d/e/2PACX/pub?output=csv")
                .is_none()
        );
    }

    #[test]
    fn rss_and_atom() {
        let rss = r#"<?xml version="1.0"?><rss><channel><title>Canal</title>
            <item><title>Prefeitura &amp; Câmara</title><link>https://a/1</link>
            <description><![CDATA[<p>Texto <b>forte</b></p>]]></description></item>
            <item><title>Segunda</title><pubDate>Mon, 01 Dec 2026</pubDate></item>
            </channel></rss>"#;
        let r = parse_rss(rss).expect("rss");
        assert_eq!(r.rows.len(), 2);
        assert_eq!(r.value(0, "title"), Some("Prefeitura & Câmara"));
        assert_eq!(r.value(0, "description"), Some("Texto forte"));
        assert_eq!(r.value(1, "pubDate"), Some("Mon, 01 Dec 2026"));
        assert_eq!(r.value(1, "link"), Some(""));

        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>F</title>
            <entry><title>Notícia</title><link href="https://b/2"/><updated>2026-12-01</updated></entry></feed>"#;
        let r = parse_rss(atom).expect("atom");
        assert_eq!(r.value(0, "title"), Some("Notícia"));
        assert_eq!(r.value(0, "link"), Some("https://b/2"));
        assert!(parse_rss("<html><body>oi</body></html>").is_err());
    }

    #[test]
    fn json_pointer_and_flatten() {
        let text = r#"{"data":{"items":[{"moeda":"USD","valor":5.31,"extra":{"var":"+1%"}},{"moeda":"EUR","valor":6.1}]}}"#;
        let r = parse_json(text, "/data/items").expect("json");
        assert_eq!(r.columns, vec!["moeda", "valor", "extra.var"]);
        assert_eq!(r.value(0, "valor"), Some("5.31"));
        assert_eq!(r.value(1, "extra.var"), Some(""));
        let r = parse_json(text, "data.items").expect("json com pontos");
        assert_eq!(r.rows.len(), 2);
        let r = parse_json(r#"{"temp": 23, "cidade": "Campinas"}"#, "").expect("objeto");
        assert_eq!(r.value(0, "cidade"), Some("Campinas"));
        assert!(parse_json(text, "/nada").is_err());
        assert!(parse_json("{", "").is_err());
    }

    #[test]
    fn local_csv_file() {
        let dir = std::env::temp_dir().join(format!("sintonia-dados-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("pasta");
        let file = dir.join("lista.csv");
        std::fs::write(&file, "nome,cidade\nJúlia,Campinas\n").expect("arquivo");
        let r = fetch(&DataSourceKind::Csv {
            url: file.to_string_lossy().into_owned(),
            text: String::new(),
            header: CsvHeader::Auto,
        })
        .expect("csv local");
        assert_eq!(r.value(0, "cidade"), Some("Campinas"));
        let _ = std::fs::remove_dir_all(dir);
        assert!(fetch(&DataSourceKind::Rss { url: String::new() }).is_err());
    }
}
