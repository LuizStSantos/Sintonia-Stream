//! Fontes dos títulos: as embutidas (as mesmas da interface do Sintonia) e as
//! instaladas no computador.
//!
//! A lista das instaladas sai de uma busca em segundo plano (com milhares de
//! arquivos ela leva alguns segundos): a interface pergunta e recebe "ainda
//! procurando" sem esperar; o desenho (que roda na sua própria thread) espera
//! a busca terminar antes de escolher a fonte, para o mesmo título não sair
//! primeiro com a fonte reserva e depois com a certa.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::{Arc, Once, OnceLock};
use std::thread;

use ab_glyph::{FontVec, VariableFont};
use parking_lot::Mutex;
use sintonia_core::overlay::FontFamily;

const PLEX_SANS: &[u8] = include_bytes!("../../sintonia-ui/assets/fonts/IBMPlexSans-Variable.ttf");
const PLEX_MONO: &[u8] = include_bytes!("../../sintonia-ui/assets/fonts/IBMPlexMono-Medium.ttf");
const SPACE_GROTESK: &[u8] =
    include_bytes!("../../sintonia-ui/assets/fonts/SpaceGrotesk-Variable.ttf");

/// Regular e negrito de cada família.
pub(crate) struct Fonts {
    sans: [FontVec; 2],
    grotesk: [FontVec; 2],
    mono: FontVec,
}

impl Fonts {
    /// As fontes carregadas uma vez por processo (`None` se uma estiver corrompida).
    pub(crate) fn get() -> Option<&'static Self> {
        static FONTS: OnceLock<Option<Fonts>> = OnceLock::new();
        FONTS.get_or_init(Self::load).as_ref()
    }

    fn load() -> Option<Self> {
        let weighted = |bytes: &[u8], weight: f32| -> Option<FontVec> {
            let mut font = FontVec::try_from_vec(bytes.to_vec()).ok()?;
            font.set_variation(b"wght", weight);
            Some(font)
        };
        Some(Self {
            sans: [weighted(PLEX_SANS, 400.0)?, weighted(PLEX_SANS, 650.0)?],
            grotesk: [
                weighted(SPACE_GROTESK, 500.0)?,
                weighted(SPACE_GROTESK, 700.0)?,
            ],
            mono: FontVec::try_from_vec(PLEX_MONO.to_vec()).ok()?,
        })
    }

    pub(crate) fn font(&self, family: FontFamily, bold: bool) -> &FontVec {
        let i = usize::from(bold);
        match family {
            FontFamily::Sans => &self.sans[i],
            FontFamily::Grotesk => &self.grotesk[i],
            FontFamily::Mono => &self.mono,
        }
    }
}

/// A fonte de um texto: uma embutida ou uma do computador.
pub(crate) enum TextFont {
    Builtin(&'static FontVec),
    System(Arc<FontVec>),
}

impl Deref for TextFont {
    type Target = FontVec;

    fn deref(&self) -> &FontVec {
        match self {
            Self::Builtin(f) => f,
            Self::System(f) => f,
        }
    }
}

/// A fonte de uma camada: a do computador (`name`) se estiver instalada; se não,
/// a embutida (`family`). `None` só se as embutidas estiverem corrompidas.
pub(crate) fn text_font(family: FontFamily, name: &str, bold: bool) -> Option<TextFont> {
    let name = name.trim();
    if !name.is_empty()
        && let Some(font) = system_font(name, bold)
    {
        return Some(TextFont::System(font));
    }
    Fonts::get().map(|f| TextFont::Builtin(f.font(family, bold)))
}

/// Fontes instaladas: o banco do `fontdb` (só nomes e caminhos; os arquivos
/// são lidos na hora de usar) e os nomes da lista, um por estilo ("Gotham",
/// "Gotham Bold", "Gotham Thin Italic"), em ordem de família e peso.
struct Installed {
    db: fontdb::Database,
    names: Vec<String>,
    /// A face de cada nome da lista.
    faces: HashMap<String, fontdb::ID>,
    /// Nomes de família: o que modelos antigos guardaram ("Gotham" = a normal).
    families: HashSet<String>,
}

static INSTALLED: OnceLock<Installed> = OnceLock::new();

/// Começa a procurar as fontes do computador em segundo plano (uma vez por
/// processo; chamar de novo não faz nada).
pub fn scan_system_fonts() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let spawned = thread::Builder::new()
            .name("sintonia-fontes".into())
            .spawn(|| {
                let installed = INSTALLED.get_or_init(scan);
                tracing::info!(
                    "fontes do computador: {} famílias, {} estilos",
                    installed.families.len(),
                    installed.names.len()
                );
            });
        if let Err(e) = spawned {
            // Sem a thread, fica só com as embutidas (não busca na thread de quem chamou).
            tracing::warn!("não deu para procurar as fontes do computador: {e}");
            let _ = INSTALLED.set(Installed {
                db: fontdb::Database::new(),
                names: Vec::new(),
                faces: HashMap::new(),
                families: HashSet::new(),
            });
        }
    });
}

/// Fontes instaladas no computador, uma por estilo ("Gotham Bold", "Gotham
/// Thin"…), em ordem de família e peso. `None` enquanto a busca não terminou
/// (não espera: serve para a interface).
pub fn system_font_families() -> Option<&'static [String]> {
    scan_system_fonts();
    INSTALLED.get().map(|i| i.names.as_slice())
}

/// A fonte `name` (um nome da lista ou só a família) está instalada? `None`
/// enquanto a busca não terminou.
pub fn system_font_installed(name: &str) -> Option<bool> {
    scan_system_fonts();
    let name = name.trim();
    INSTALLED
        .get()
        .map(|i| i.faces.contains_key(name) || i.families.contains(name))
}

fn scan() -> Installed {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut families = HashSet::new();
    let mut entries: Vec<(String, (String, u16, bool), fontdb::ID)> = db
        .faces()
        .filter_map(|face| {
            let family = face.families.first()?.0.trim();
            // No macOS, as que começam com ponto são internas do sistema.
            if family.is_empty() || family.starts_with('.') {
                return None;
            }
            families.insert(family.to_owned());
            let italic = face.style != fontdb::Style::Normal;
            let label = face_label(family, &face.post_script_name, face.weight.0, face.style);
            Some((
                label,
                (family.to_lowercase(), face.weight.0, italic),
                face.id,
            ))
        })
        .collect();
    entries.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let mut names = Vec::with_capacity(entries.len());
    let mut faces = HashMap::with_capacity(entries.len());
    for (label, _, id) in entries {
        // O mesmo estilo em dois arquivos (versões repetidas): fica o primeiro.
        if !faces.contains_key(&label) {
            faces.insert(label.clone(), id);
            names.push(label);
        }
    }
    Installed {
        db,
        names,
        faces,
        families,
    }
}

/// Nome de um estilo na lista: a família e o estilo do nome PostScript
/// ("Gotham-BoldItalic" → "Gotham Bold Italic"); sem ele, o peso e a
/// inclinação ("Thin", "Bold Italic"). O estilo normal é só a família.
fn face_label(family: &str, post_script: &str, weight: u16, style: fontdb::Style) -> String {
    let words = post_script_style(post_script).unwrap_or_else(|| weight_style(weight, style));
    let in_family: Vec<String> = family.split_whitespace().map(str::to_lowercase).collect();
    let extra: Vec<String> = words
        .into_iter()
        .filter(|w| {
            let w = w.to_lowercase();
            !in_family.contains(&w)
                && !matches!(
                    w.as_str(),
                    "regular" | "roman" | "normal" | "plain" | "upright"
                )
        })
        .collect();
    if extra.is_empty() {
        family.to_owned()
    } else {
        format!("{family} {}", extra.join(" "))
    }
}

/// Palavras do estilo no nome PostScript (o que vem depois do último hífen,
/// sem o "MT"/"PS" do fim): "SemiBoldItalic" → ["SemiBold", "Italic"].
/// `None` se não houver hífen ou o resto não for só letras e números.
fn post_script_style(post_script: &str) -> Option<Vec<String>> {
    let (_, suffix) = post_script.rsplit_once('-')?;
    let suffix = suffix
        .strip_suffix("MT")
        .or_else(|| suffix.strip_suffix("PS"))
        .unwrap_or(suffix);
    if suffix.is_empty()
        || !suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    // Quebra no CamelCase e no "_".
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut after_lower = false;
    for c in suffix.chars() {
        if c == '_' || (c.is_ascii_uppercase() && after_lower) {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            after_lower = false;
            if c == '_' {
                continue;
            }
        }
        word.push(c);
        after_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    if !word.is_empty() {
        words.push(word);
    }
    // "Semi Bold", "Extra Light"… ficam juntos, como se escreve.
    let mut joined: Vec<String> = Vec::with_capacity(words.len());
    for w in words {
        match joined.last_mut() {
            Some(prev)
                if matches!(
                    prev.to_lowercase().as_str(),
                    "semi" | "demi" | "extra" | "ultra"
                ) =>
            {
                prev.push_str(&w);
            }
            _ => joined.push(w),
        }
    }
    Some(joined)
}

/// Estilo pelo peso e pela inclinação (fontes sem nome PostScript com hífen).
fn weight_style(weight: u16, style: fontdb::Style) -> Vec<String> {
    let weight = match (weight + 50) / 100 {
        0 | 1 => "Thin",
        2 => "ExtraLight",
        3 => "Light",
        4 => "",
        5 => "Medium",
        6 => "SemiBold",
        7 => "Bold",
        8 => "ExtraBold",
        _ => "Black",
    };
    let slant = match style {
        fontdb::Style::Normal => "",
        fontdb::Style::Italic => "Italic",
        fontdb::Style::Oblique => "Oblique",
    };
    [weight, slant]
        .into_iter()
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Regular e negrito já lidos de cada nome (`None`: não está instalada ou o
/// arquivo não abriu).
type Loaded = HashMap<String, [Option<Arc<FontVec>>; 2]>;

/// A fonte instalada `name` (regular ou negrito). Espera a busca terminar e lê
/// o arquivo na primeira vez: chame só fora da thread da interface.
fn system_font(name: &str, bold: bool) -> Option<Arc<FontVec>> {
    static LOADED: OnceLock<Mutex<Loaded>> = OnceLock::new();
    let loaded = LOADED.get_or_init(Mutex::default);
    let i = usize::from(bold);
    if let Some(faces) = loaded.lock().get(name) {
        return faces[i].clone();
    }
    let installed = INSTALLED.get_or_init(scan);
    // Lida fora do lock: outra thread que peça a mesma fonte só repete a leitura.
    let faces = [
        load_face(installed, name, false),
        load_face(installed, name, true),
    ];
    if faces[0].is_none() {
        tracing::warn!("fonte \"{name}\" não está instalada; usando a embutida");
    }
    let font = faces[i].clone();
    loaded.lock().insert(name.to_owned(), faces);
    font
}

/// Um nome da lista ("Gotham Thin") é aquela face; com negrito, o negrito da
/// mesma família (se ela já não for pesada). Só a família ("Gotham", de
/// modelos antigos) é a normal dela.
fn load_face(installed: &Installed, name: &str, bold: bool) -> Option<Arc<FontVec>> {
    let db = &installed.db;
    let query = |family: &str, weight, stretch, style| {
        db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight,
            stretch,
            style,
        })
    };
    let picked = installed.faces.get(name).and_then(|&id| db.face(id));
    let (id, weight) = match picked {
        Some(face) if !bold || face.weight.0 >= 600 => (face.id, face.weight),
        Some(face) => {
            let family = face.families.first()?.0.as_str();
            let weight = fontdb::Weight::BOLD;
            (query(family, weight, face.stretch, face.style)?, weight)
        }
        None => {
            let weight = if bold {
                fontdb::Weight::BOLD
            } else {
                fontdb::Weight::NORMAL
            };
            let id = query(name, weight, fontdb::Stretch::Normal, fontdb::Style::Normal)?;
            (id, weight)
        }
    };
    let mut font = db
        .with_face_data(id, |data, index| {
            FontVec::try_from_vec_and_index(data.to_vec(), index).ok()
        })
        .flatten()?;
    // Fonte variável: o peso vem do eixo (nas fixas não faz nada).
    font.set_variation(b"wght", f32::from(weight.0));
    Some(Arc::new(font))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_glyph::Font;

    #[test]
    fn missing_system_font_falls_back_to_builtin() {
        let Some(font) = text_font(FontFamily::Mono, "Fonte Que Não Existe 123", false) else {
            panic!("as fontes embutidas não abriram");
        };
        assert!(matches!(font, TextFont::Builtin(_)));
        let mono = Fonts::get().map(|f| f.font(FontFamily::Mono, false));
        assert!(mono.is_some_and(|m| std::ptr::eq(m, &*font)));
    }

    #[test]
    fn empty_name_uses_builtin() {
        let font = text_font(FontFamily::Sans, "  ", true);
        assert!(matches!(font, Some(TextFont::Builtin(_))));
    }

    /// Com alguma fonte instalada (no CI sempre há), ela abre e tem letras.
    #[test]
    fn installed_font_loads() {
        let installed = INSTALLED.get_or_init(scan);
        let Some(name) = installed.names.first() else {
            eprintln!("nenhuma fonte instalada neste computador; teste pulado");
            return;
        };
        let Some(font) = text_font(FontFamily::Sans, name, false) else {
            panic!("fonte {name} não abriu");
        };
        assert!(
            matches!(font, TextFont::System(_)),
            "{name} caiu na embutida"
        );
        assert!(font.glyph_count() > 0);
        // O negrito também resolve (o próprio regular, se a família não tiver).
        assert!(matches!(
            text_font(FontFamily::Sans, name, true),
            Some(TextFont::System(_))
        ));
        let names = system_font_families().unwrap_or_default();
        let unique: HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "nomes repetidos");
        // Cada nome da lista abre e conta como instalado, como a família sozinha.
        for name in names.iter().take(20) {
            assert!(
                matches!(
                    text_font(FontFamily::Sans, name, false),
                    Some(TextFont::System(_))
                ),
                "{name} caiu na embutida"
            );
            assert_eq!(system_font_installed(name), Some(true));
        }
        assert_eq!(system_font_installed(name), Some(true));
        assert_eq!(
            system_font_installed("Fonte Que Não Existe 123"),
            Some(false)
        );
    }

    #[test]
    fn style_names_from_post_script_or_weight() {
        use fontdb::Style::{Italic, Normal};
        let label = |family, ps, weight, style| face_label(family, ps, weight, style);
        assert_eq!(label("Gotham", "Gotham-Bold", 700, Normal), "Gotham Bold");
        assert_eq!(label("Gotham", "Gotham-Thin", 100, Normal), "Gotham Thin");
        assert_eq!(
            label("Gotham", "Gotham-BookItalic", 400, Italic),
            "Gotham Book Italic"
        );
        assert_eq!(
            label("Gotham", "Gotham-XLight", 200, Normal),
            "Gotham XLight"
        );
        assert_eq!(
            label("Open Sans", "OpenSans-SemiBoldItalic", 600, Italic),
            "Open Sans SemiBold Italic"
        );
        assert_eq!(label("Arial", "Arial-BoldMT", 700, Normal), "Arial Bold");
        assert_eq!(label("Arial", "ArialMT", 400, Normal), "Arial");
        assert_eq!(label("Roboto", "Roboto-Regular", 400, Normal), "Roboto");
        // Família antiga que já tem o estilo no nome não repete a palavra.
        assert_eq!(
            label("Gotham Black", "Gotham-Black", 800, Normal),
            "Gotham Black"
        );
        assert_eq!(
            label("Gotham Black", "Gotham-BlackItalic", 800, Italic),
            "Gotham Black Italic"
        );
        // Sem hífen no nome PostScript: pelo peso e pela inclinação.
        assert_eq!(
            label("DejaVu Sans", "DejaVuSans", 300, Italic),
            "DejaVu Sans Light Italic"
        );
        assert_eq!(label("Inter", "", 900, Normal), "Inter Black");
    }
}
