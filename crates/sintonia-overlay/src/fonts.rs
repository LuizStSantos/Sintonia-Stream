//! Fontes embutidas (as mesmas da interface do Sintonia).

use std::sync::OnceLock;

use ab_glyph::{FontVec, VariableFont};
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
