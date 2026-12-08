//! Fontes dos títulos: as embutidas (as mesmas da interface do Sintonia) e as
//! instaladas no computador.
//!
//! A lista das instaladas sai de uma busca em segundo plano (com milhares de
//! arquivos ela leva alguns segundos): a interface pergunta e recebe "ainda
//! procurando" sem esperar; o desenho (que roda na sua própria thread) espera
//! a busca terminar antes de escolher a fonte, para o mesmo título não sair
//! primeiro com a fonte reserva e depois com a certa.

use std::collections::HashMap;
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
/// são lidos na hora de usar) e os nomes das famílias, em ordem alfabética.
struct Installed {
    db: fontdb::Database,
    families: Vec<String>,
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
                    "fontes do computador: {} famílias",
                    installed.families.len()
                );
            });
        if let Err(e) = spawned {
            // Sem a thread, fica só com as embutidas (não busca na thread de quem chamou).
            tracing::warn!("não deu para procurar as fontes do computador: {e}");
            let _ = INSTALLED.set(Installed {
                db: fontdb::Database::new(),
                families: Vec::new(),
            });
        }
    });
}

/// Famílias de fonte instaladas no computador, em ordem alfabética. `None`
/// enquanto a busca não terminou (não espera: serve para a interface).
pub fn system_font_families() -> Option<&'static [String]> {
    scan_system_fonts();
    INSTALLED.get().map(|i| i.families.as_slice())
}

fn scan() -> Installed {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut families: Vec<String> = db
        .faces()
        .filter_map(|face| face.families.first().map(|(name, _)| name.trim()))
        // No macOS, as que começam com ponto são internas do sistema.
        .filter(|name| !name.is_empty() && !name.starts_with('.'))
        .map(str::to_owned)
        .collect();
    families.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    families.dedup();
    Installed { db, families }
}

/// Regular e negrito já lidos de cada família (`None`: não está instalada ou o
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
    // Lida fora do lock: outra thread que peça a mesma família só repete a leitura.
    let faces = [
        load_face(&installed.db, name, false),
        load_face(&installed.db, name, true),
    ];
    if faces[0].is_none() {
        tracing::warn!("fonte \"{name}\" não está instalada; usando a embutida");
    }
    let font = faces[i].clone();
    loaded.lock().insert(name.to_owned(), faces);
    font
}

fn load_face(db: &fontdb::Database, name: &str, bold: bool) -> Option<Arc<FontVec>> {
    let weight = if bold {
        fontdb::Weight::BOLD
    } else {
        fontdb::Weight::NORMAL
    };
    let id = db.query(&fontdb::Query {
        families: &[fontdb::Family::Name(name)],
        weight,
        stretch: fontdb::Stretch::Normal,
        style: fontdb::Style::Normal,
    })?;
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
        let Some(name) = installed.families.first() else {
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
        let families = system_font_families().unwrap_or_default();
        assert!(families.windows(2).all(|w| w[0] != w[1]), "nomes repetidos");
    }
}
