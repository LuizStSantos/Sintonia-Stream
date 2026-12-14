//! Overlays (grafismos): modelos do Composer, camadas, animações, campos e
//! fontes de dados — os mesmos parâmetros do composer do NoAr.
//!
//! Posições e tamanhos ficam em **% do quadro** (independentes da resolução);
//! tamanhos de fonte e raios em **% da altura**. Um modelo é desenhado pela crate
//! `sintonia-overlay` e entra numa das [`OVERLAY_CHANNELS`] camadas por cima do Output.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Camadas de overlay por cima do Output (1 fica embaixo, 4 por cima).
pub const OVERLAY_CHANNELS: usize = 4;
/// Limites das fontes de dados (iguais aos do NoAr).
pub const MAX_RECORDS: usize = 200;
pub const MAX_COLUMNS: usize = 64;
pub const MAX_VALUE_CHARS: usize = 1000;

/// Cor RGBA (0–255), sem pré-multiplicar.
pub type Rgba = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    #[default]
    Text,
    Image,
    /// Forma geométrica (retângulo/quadrado, círculo, triângulo, estrela…),
    /// preenchida e/ou com contorno. No arquivo continua `box` (era "Caixa").
    Box,
    Clock,
    /// Vídeo ao vivo de outra entrada (câmera, VT, NDI…), pelo número dela:
    /// câmeras lado a lado, câmera num canto do grafismo.
    Input,
}

impl LayerKind {
    pub const ALL: [Self; 5] = [Self::Text, Self::Image, Self::Box, Self::Clock, Self::Input];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Text => "Texto",
            Self::Image => "Imagem",
            Self::Box => "Forma",
            Self::Clock => "Relógio",
            Self::Input => "Entrada",
        }
    }
}

/// Como o vídeo de uma camada Entrada ocupa o retângulo dela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoFit {
    /// Enche o retângulo e corta as sobras (sem faixas).
    #[default]
    Preencher,
    /// A imagem inteira, sem cortar; a borda acompanha a imagem.
    Inteira,
    /// Estica até o retângulo (pode distorcer).
    Esticar,
}

impl VideoFit {
    pub const ALL: [Self; 3] = [Self::Preencher, Self::Inteira, Self::Esticar];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Preencher => "Preencher (corta as sobras)",
            Self::Inteira => "Imagem inteira",
            Self::Esticar => "Esticar",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Rectangle,
    Rounded,
    Ellipse,
    /// Apontando para cima.
    Triangle,
    Diamond,
    /// Inclinado para a direita (a faixa "cortada" dos GCs).
    Parallelogram,
    Pentagon,
    Hexagon,
    /// Cinco pontas.
    Star,
    /// Apontando para a direita.
    Arrow,
}

impl Shape {
    pub const ALL: [Self; 10] = [
        Self::Rectangle,
        Self::Rounded,
        Self::Ellipse,
        Self::Triangle,
        Self::Diamond,
        Self::Parallelogram,
        Self::Pentagon,
        Self::Hexagon,
        Self::Star,
        Self::Arrow,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rectangle => "Retângulo / quadrado",
            Self::Rounded => "Arredondado",
            Self::Ellipse => "Elipse / círculo",
            Self::Triangle => "Triângulo",
            Self::Diamond => "Losango",
            Self::Parallelogram => "Paralelogramo",
            Self::Pentagon => "Pentágono",
            Self::Hexagon => "Hexágono",
            Self::Star => "Estrela",
            Self::Arrow => "Seta",
        }
    }

    /// Os cantos podem ser arredondados (campo `radius`).
    pub const fn has_corner_radius(self) -> bool {
        matches!(self, Self::Rectangle | Self::Rounded)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Esquerda",
            Self::Center => "Centro",
            Self::Right => "Direita",
        }
    }
}

/// Fonte embutida do texto (as mesmas da interface do Sintonia). Uma fonte
/// instalada no computador vai em [`OverlayLayer::font_name`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FontFamily {
    #[default]
    Sans,
    Grotesk,
    Mono,
}

impl FontFamily {
    pub const ALL: [Self; 3] = [Self::Sans, Self::Grotesk, Self::Mono];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sans => "IBM Plex Sans",
            Self::Grotesk => "Space Grotesk",
            Self::Mono => "IBM Plex Mono",
        }
    }
}

/// Animação de entrada/saída de uma camada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Animation {
    None,
    #[default]
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    Wipe,
    Scale,
}

impl Animation {
    pub const ALL: [Self; 8] = [
        Self::None,
        Self::Fade,
        Self::SlideLeft,
        Self::SlideRight,
        Self::SlideUp,
        Self::SlideDown,
        Self::Wipe,
        Self::Scale,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Nenhuma",
            Self::Fade => "Fade",
            Self::SlideLeft => "Deslizar da esquerda",
            Self::SlideRight => "Deslizar da direita",
            Self::SlideUp => "Deslizar de baixo",
            Self::SlideDown => "Deslizar de cima",
            Self::Wipe => "Wipe",
            Self::Scale => "Escala",
        }
    }
}

/// Texto correndo (letreiro): atravessa o retângulo da camada e começa de
/// novo, sem parar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    #[default]
    Static,
    /// Da direita para a esquerda (o mais comum).
    RightToLeft,
    LeftToRight,
}

impl ScrollDirection {
    pub const ALL: [Self; 3] = [Self::Static, Self::RightToLeft, Self::LeftToRight];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Static => "Parado",
            Self::RightToLeft => "Direita → esquerda",
            Self::LeftToRight => "Esquerda → direita",
        }
    }
}

/// Uma camada de um modelo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayLayer {
    pub id: u32,
    pub name: String,
    pub kind: LayerKind,
    pub visible: bool,
    /// Posição e tamanho em % do quadro (0–100).
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// 0–1.
    pub opacity: f32,
    /// Texto (pode ter campos `{nome}`).
    pub text: String,
    /// Fonte embutida; vale quando `font_name` está vazio ou a fonte não está
    /// instalada no computador que desenha.
    pub font: FontFamily,
    /// Família de uma fonte instalada no computador (ex.: "Arial"). Vazio = a
    /// embutida (`font`). A fonte não vai junto ao exportar o modelo.
    pub font_name: String,
    /// Tamanho da fonte em % da altura do quadro.
    pub font_size: f32,
    pub bold: bool,
    pub color: Rgba,
    pub align: TextAlign,
    /// Preenchimento (caixa, ou fundo do texto).
    pub fill: Option<Rgba>,
    pub shape: Shape,
    /// Raio dos cantos (% da altura do quadro).
    pub radius: f32,
    /// Imagem (PNG/JPG) para camadas de imagem; pode ser um campo `{logo}`.
    pub image: Option<PathBuf>,
    /// Formato do relógio (`%H:%M`, `%H:%M:%S`, `%d/%m/%Y`...).
    pub clock_format: String,
    pub scroll: ScrollDirection,
    /// Velocidade da rolagem em pixels de saída por segundo.
    pub scroll_speed: f32,
    /// Espaço entre repetições da rolagem (pixels de saída).
    pub scroll_gap: f32,
    pub anim_in: Animation,
    pub anim_out: Animation,
    pub anim_ms: u32,
    pub delay_ms: u32,
    /// Grupo (camadas do mesmo grupo são escolhidas e arrastadas juntas).
    pub group: Option<u32>,
    /// Camada Entrada: número da entrada (1 = a primeira; 0 = nenhuma).
    pub input: u32,
    /// Camada Entrada: como o vídeo ocupa o retângulo.
    pub fit: VideoFit,
    /// Espessura da borda em % da altura do quadro (0 = sem borda). Camada
    /// Entrada: a cor é a de `fill`. Camada Forma: é o contorno, na cor `color`.
    pub border: f32,
}

impl Default for OverlayLayer {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Camada".into(),
            kind: LayerKind::Text,
            visible: true,
            x: 10.0,
            y: 70.0,
            width: 40.0,
            height: 10.0,
            opacity: 1.0,
            text: "Texto".into(),
            font: FontFamily::Sans,
            font_name: String::new(),
            font_size: 4.0,
            bold: false,
            color: [0xF0, 0xF1, 0xF3, 0xFF],
            align: TextAlign::Left,
            fill: None,
            shape: Shape::Rectangle,
            radius: 0.0,
            image: None,
            clock_format: "%H:%M".into(),
            scroll: ScrollDirection::Static,
            scroll_speed: 80.0,
            scroll_gap: 80.0,
            anim_in: Animation::Fade,
            anim_out: Animation::Fade,
            anim_ms: 400,
            delay_ms: 0,
            group: None,
            input: 0,
            fit: VideoFit::Preencher,
            border: 0.0,
        }
    }
}

impl OverlayLayer {
    /// Camada nova de um tipo, com valores razoáveis.
    pub fn new(id: u32, kind: LayerKind) -> Self {
        let base = Self {
            id,
            kind,
            ..Self::default()
        };
        match kind {
            LayerKind::Text => Self {
                name: format!("Texto {id}"),
                ..base
            },
            LayerKind::Image => Self {
                name: format!("Imagem {id}"),
                text: String::new(),
                x: 80.0,
                y: 6.0,
                width: 12.0,
                height: 12.0,
                ..base
            },
            // No meio da tela e quadrada em 16:9 (estrela e círculo sem achatar).
            LayerKind::Box => Self {
                name: format!("Forma {id}"),
                text: String::new(),
                x: 42.5,
                y: 36.7,
                width: 15.0,
                height: 26.6,
                fill: Some([0xE4, 0x37, 0x2B, 0xFF]),
                ..base
            },
            // Metade esquerda da tela, com borda branca fina: a segunda
            // câmera é só duplicar e arrastar para o lado.
            LayerKind::Input => Self {
                name: Self::input_name(1),
                text: String::new(),
                x: 3.0,
                y: 26.0,
                width: 46.0,
                height: 46.0,
                input: 1,
                fill: Some([0xFF, 0xFF, 0xFF, 0xFF]),
                // 1% da altura (11 px em 1080p): bem visível, como nos
                // quadros de câmeras lado a lado.
                border: 1.0,
                ..base
            },
            LayerKind::Clock => Self {
                name: format!("Relógio {id}"),
                text: String::new(),
                x: 4.0,
                y: 5.0,
                width: 12.0,
                height: 6.0,
                font: FontFamily::Mono,
                fill: Some([0x14, 0x16, 0x1A, 0xCC]),
                align: TextAlign::Center,
                ..base
            },
        }
    }

    /// Deixa a camada com a mesma largura e altura em pixels (quadrado, círculo,
    /// triângulo equilátero…) num quadro com proporção `aspect` (largura ÷
    /// altura, ex.: 16/9). Mantém a largura; se a altura passar de 200%, mantém
    /// a altura.
    pub fn square_up(&mut self, aspect: f32) {
        if !(aspect.is_finite() && aspect > 0.0) {
            return;
        }
        let height = self.width * aspect;
        if height <= 200.0 {
            self.height = height;
        } else {
            self.width = self.height / aspect;
        }
    }

    /// Nome automático de uma camada Entrada que mostra a entrada número `n`
    /// (o mesmo número da caixa da entrada, como no vMix).
    pub fn input_name(n: u32) -> String {
        format!("Entrada {n}")
    }

    /// Troca a entrada que uma camada Entrada mostra. O nome acompanha enquanto
    /// for o automático; um nome dado pelo operador fica.
    pub fn set_input(&mut self, n: u32) {
        if self.name == Self::input_name(self.input) {
            self.name = Self::input_name(n);
        }
        self.input = n;
    }

    /// Ajusta o retângulo à imagem escolhida (`image` e `project` em pixels).
    /// Do tamanho do projeto (mesma proporção e ao menos metade da largura)
    /// ocupa a tela inteira. Senão, só quando `natural` é verdadeiro: fica no
    /// tamanho natural dela no projeto (reduzida se não couber), sem sair do
    /// quadro. Retorna se mudou algo.
    pub fn fit_image(&mut self, image: (u32, u32), project: (u32, u32), natural: bool) -> bool {
        let (iw, ih) = (image.0.max(1) as f32, image.1.max(1) as f32);
        let (pw, ph) = (project.0.max(1) as f32, project.1.max(1) as f32);
        let same_shape = ((iw / ih) / (pw / ph) - 1.0).abs() < 0.01;
        let (x, y, w, h) = if same_shape && iw >= pw * 0.5 {
            (0.0, 0.0, 100.0, 100.0)
        } else if natural {
            let (mut w, mut h) = (iw / pw * 100.0, ih / ph * 100.0);
            let over = w.max(h) / 100.0;
            if over > 1.0 {
                w /= over;
                h /= over;
            }
            (
                self.x.clamp(0.0, 100.0 - w),
                self.y.clamp(0.0, 100.0 - h),
                w,
                h,
            )
        } else {
            return false;
        };
        let changed = (self.x, self.y, self.width, self.height) != (x, y, w, h);
        (self.x, self.y, self.width, self.height) = (x, y, w, h);
        changed
    }
}

/// Liga um campo `{nome}` de uma entrada de título a uma coluna de uma fonte de
/// dados. Sem `row`, o valor vem da **linha atual** da fonte (como no vMix), que
/// o operador troca na janela Fontes de dados (◀ ▶, lista, avanço automático,
/// automação, API). Com `row`, o campo fica preso naquela linha (letreiro com a
/// linha das cotações, por exemplo) e não muda quando a linha atual muda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FieldBinding {
    pub source: u32,
    pub column: String,
    /// Linha fixa (0 = primeira); `None` acompanha a linha atual da fonte.
    #[serde(rename = "linha", skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
}

/// Guia do Composer: linha de ajuda para alinhar camadas (não vai ao ar).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    /// Vertical (marca uma posição em x) ou horizontal (em y).
    pub vertical: bool,
    /// Posição em % da largura (vertical) ou da altura (horizontal).
    pub pos: f32,
}

/// Um modelo do Composer (o "desenho" de um título). Vira uma entrada do tipo
/// Título em "Adicionar entrada"; o texto de cada entrada é editado no Editor de título.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayModel {
    pub id: u32,
    pub name: String,
    pub group: String,
    pub layers: Vec<OverlayLayer>,
    /// Guias do Composer (só ajudam a montar; o desenho no ar não usa).
    #[serde(rename = "guias", skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    /// Campos já ligados a uma coluna de fonte de dados no Composer: a tela
    /// dele mostra os dados de verdade e títulos novos feitos com o modelo já
    /// começam ligados assim (cada título troca no Editor de título).
    #[serde(rename = "ligacoes", skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, FieldBinding>,
}

impl Default for OverlayModel {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Novo modelo".into(),
            group: String::new(),
            layers: Vec::new(),
            guides: Vec::new(),
            bindings: BTreeMap::new(),
        }
    }
}

impl OverlayModel {
    /// Campos `{nome}` usados nos textos e imagens, sem repetir, na ordem.
    pub fn fields(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for layer in &self.layers {
            let mut texts = vec![layer.text.as_str()];
            if let Some(img) = layer.image.as_ref().and_then(|p| p.to_str()) {
                texts.push(img);
            }
            for t in texts {
                for f in fields_in(t) {
                    if !out.contains(&f) {
                        out.push(f);
                    }
                }
            }
        }
        out
    }

    /// Tem camada Entrada visível (vídeo ao vivo: redesenha todo quadro).
    pub fn has_input_layers(&self) -> bool {
        self.layers
            .iter()
            .any(|l| l.visible && l.kind == LayerKind::Input)
    }

    /// Próximo id livre para uma camada.
    pub fn next_layer_id(&self) -> u32 {
        self.layers.iter().map(|l| l.id).max().unwrap_or(0) + 1
    }

    /// A camada e, se ela estiver num grupo, todas as do grupo.
    pub fn group_members(&self, id: u32) -> Vec<u32> {
        let group = self
            .layers
            .iter()
            .find(|l| l.id == id)
            .and_then(|l| l.group);
        match group {
            Some(g) => self
                .layers
                .iter()
                .filter(|l| l.group == Some(g))
                .map(|l| l.id)
                .collect(),
            None => vec![id],
        }
    }

    /// Junta as camadas num grupo novo (precisa de duas ou mais). Retorna o grupo.
    pub fn group_layers(&mut self, ids: &[u32]) -> Option<u32> {
        if ids.len() < 2 {
            return None;
        }
        let g = self
            .layers
            .iter()
            .filter_map(|l| l.group)
            .max()
            .unwrap_or(0)
            + 1;
        for l in self.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.group = Some(g);
        }
        Some(g)
    }

    /// Tira as camadas dos grupos delas.
    pub fn ungroup_layers(&mut self, ids: &[u32]) {
        for l in self.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.group = None;
        }
    }

    /// Duplica as camadas (um pouco deslocadas, por cima das outras). Cópias de um
    /// grupo viram um grupo novo. Retorna os ids das cópias.
    pub fn duplicate_layers(&mut self, ids: &[u32]) -> Vec<u32> {
        let first = self.next_layer_id();
        let mut next_group = self
            .layers
            .iter()
            .filter_map(|l| l.group)
            .max()
            .unwrap_or(0)
            + 1;
        let mut group_map: Vec<(u32, u32)> = Vec::new();
        let originals: Vec<OverlayLayer> = self
            .layers
            .iter()
            .filter(|l| ids.contains(&l.id))
            .cloned()
            .collect();
        let mut new_ids = Vec::new();
        for (id, mut copy) in (first..).zip(originals) {
            copy.id = id;
            if !copy.name.ends_with("(cópia)") {
                copy.name = format!("{} (cópia)", copy.name);
            }
            copy.x += 2.0;
            copy.y += 2.0;
            copy.group = copy.group.map(|g| {
                if let Some((_, n)) = group_map.iter().find(|(old, _)| *old == g) {
                    *n
                } else {
                    let n = next_group;
                    next_group += 1;
                    group_map.push((g, n));
                    n
                }
            });
            new_ids.push(copy.id);
            self.layers.push(copy);
        }
        new_ids
    }

    /// Move as camadas `dx`/`dy` (em % da tela).
    pub fn move_layers(&mut self, ids: &[u32], dx: f32, dy: f32) {
        for l in self.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.x = (l.x + dx).clamp(-50.0, 150.0);
            l.y = (l.y + dy).clamp(-50.0, 150.0);
        }
    }

    /// Apaga as camadas.
    pub fn remove_layers(&mut self, ids: &[u32]) {
        self.layers.retain(|l| !ids.contains(&l.id));
    }
}

/// Campos `{nome}` de um texto (letras, números, `_` e `-`).
pub fn fields_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        let name = &after[..end];
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
            && !out.iter().any(|f: &String| f == name)
        {
            out.push(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    out
}

/// Troca `{campo}` pelos valores; campos sem valor ficam vazios.
pub fn fill_fields(text: &str, values: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) if fields_in(&rest[start..start + end + 2]).len() == 1 => {
                let name = &after[..end];
                if let Some(v) = values.get(name) {
                    out.push_str(v);
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Tipo e endereço de uma fonte de dados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum DataSourceKind {
    /// CSV por endereço público (inclui link do Google Sheets) ou colado.
    Csv {
        url: String,
        text: String,
        /// A primeira linha é o cabeçalho (nomes das colunas)?
        #[serde(default)]
        header: CsvHeader,
    },
    /// Feed RSS ou Atom.
    Rss { url: String },
    /// JSON por HTTP; `pointer` (JSON Pointer) escolhe a lista de registros.
    Json { url: String, pointer: String },
}

/// A primeira linha do CSV: nomes das colunas ou já um registro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CsvHeader {
    /// Descobre sozinho: se a primeira linha tem números/percentuais, é dado.
    #[default]
    Auto,
    /// A primeira linha tem os nomes das colunas.
    Sim,
    /// A primeira linha já é dado: as colunas se chamam A, B, C...
    Nao,
}

impl CsvHeader {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Sim, Self::Nao];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Descobrir sozinho",
            Self::Sim => "É o cabeçalho (nomes das colunas)",
            Self::Nao => "Já é dado (colunas A, B, C…)",
        }
    }
}

impl DataSourceKind {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Csv { .. } => "CSV / Google Sheets",
            Self::Rss { .. } => "RSS / Atom",
            Self::Json { .. } => "JSON (HTTP)",
        }
    }

    pub const fn short(&self) -> &'static str {
        match self {
            Self::Csv { .. } => "CSV",
            Self::Rss { .. } => "RSS",
            Self::Json { .. } => "JSON",
        }
    }
}

/// Uma fonte de dados configurada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataSourceConfig {
    pub id: u32,
    pub name: String,
    pub kind: DataSourceKind,
    /// Atualizar a cada N segundos (0 = só manualmente).
    pub refresh_secs: u32,
    /// Ir para a próxima linha sozinho a cada N segundos (0 = desligado).
    #[serde(default)]
    pub auto_next_secs: u32,
}

/// Registros de uma fonte: colunas e linhas (todas com as mesmas colunas).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Records {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Records {
    /// Valor de uma coluna num registro.
    pub fn value(&self, record: usize, column: &str) -> Option<&str> {
        let c = self.columns.iter().position(|n| n == column)?;
        self.rows.get(record)?.get(c).map(String::as_str)
    }
}

/// Estado de uma fonte de dados para a interface.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DataSourceStatus {
    pub records: std::sync::Arc<Records>,
    /// Linha selecionada (é dela que os títulos ligados tiram o texto).
    pub selected_row: usize,
    /// Há quantos segundos foi a última atualização com sucesso.
    pub updated_ago_secs: Option<u64>,
    pub error: Option<String>,
    /// Buscando agora.
    pub loading: bool,
    /// Abas da planilha do Google (quando a fonte é um link do Sheets).
    pub sheet_tabs: Option<SheetTabs>,
}

/// Uma aba de planilha do Google: o nome e o `gid` dela.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetTab {
    pub name: String,
    pub gid: String,
}

/// As abas de uma planilha do Google (`sheet` = o ID da planilha no link).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetTabs {
    pub sheet: String,
    pub tabs: Vec<SheetTab>,
}

/// ID da planilha num link do Google Sheets ("…/spreadsheets/d/ID/edit…").
/// Links "publicados na web" (`/d/e/…`) não têm ID de planilha e dão `None`.
pub fn google_sheet_id(url: &str) -> Option<String> {
    let rest = url.trim().split("docs.google.com/spreadsheets/d/").nth(1)?;
    if rest.starts_with("e/") {
        return None;
    }
    let id: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (!id.is_empty()).then_some(id)
}

/// A aba (`gid`) que o link aponta, se ele diz.
pub fn google_sheet_gid(url: &str) -> Option<String> {
    url.split("gid=")
        .nth(1)
        .map(|g| {
            g.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|g| !g.is_empty())
}

/// O link da planilha apontando para a aba `gid`.
pub fn google_sheet_tab_url(url: &str, gid: &str) -> Option<String> {
    let id = google_sheet_id(url)?;
    Some(format!(
        "https://docs.google.com/spreadsheets/d/{id}/edit#gid={gid}"
    ))
}

/// Valores dos campos de um título: os ligados a uma fonte vêm da linha
/// selecionada dela; os outros, do que o operador digitou.
pub fn title_values(
    fields: &[String],
    typed: &BTreeMap<String, String>,
    bindings: &BTreeMap<String, FieldBinding>,
    records: impl Fn(u32) -> Option<(std::sync::Arc<Records>, usize)>,
) -> HashMap<String, String> {
    fields
        .iter()
        .map(|field| {
            let bound = bindings.get(field).and_then(|b| {
                let (r, current) = records(b.source)?;
                r.value(b.row.unwrap_or(current), &b.column)
                    .map(str::to_owned)
            });
            let value = bound
                .or_else(|| typed.get(field).cloned())
                .unwrap_or_default();
            (field.clone(), value)
        })
        .collect()
}

/// Efeito de uma camada de overlay ao entrar (e, ao contrário, ao sair).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayChannelConfig {
    pub effect: crate::TransitionKind,
    /// Duração do efeito (ms).
    pub effect_ms: u32,
    /// Tempo no ar antes de sair sozinha (s; 0 = até tirar).
    pub duration_secs: u32,
    /// Travada (Configurações → Camadas de overlay): o operador, na tela ou pela API, não
    /// põe nem tira nada nela, nem mexe nos textos do título que está nela;
    /// só a automação (põe e tira) e a PlayList (tira ao começar). O "Tirar
    /// todas" do operador passa por cima dela.
    pub locked: bool,
}

impl Default for OverlayChannelConfig {
    fn default() -> Self {
        Self {
            effect: crate::TransitionKind::Fade,
            effect_ms: 500,
            duration_secs: 0,
            locked: false,
        }
    }
}

impl OverlayChannelConfig {
    pub fn transition(&self) -> crate::TransitionConfig {
        crate::TransitionConfig::new(self.effect, self.effect_ms)
    }
}

/// Modelos e fontes salvos nas configurações.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    /// Configuração das camadas de overlay 1 a 4.
    pub channels: [OverlayChannelConfig; OVERLAY_CHANNELS],
    pub models: Vec<OverlayModel>,
    pub sources: Vec<DataSourceConfig>,
}

impl Default for OverlaySettings {
    /// Começa com dois exemplos (terço inferior e relógio), que podem ser apagados.
    fn default() -> Self {
        Self {
            channels: [OverlayChannelConfig::default(); OVERLAY_CHANNELS],
            models: vec![example_lower_third(), example_clock()],
            sources: Vec::new(),
        }
    }
}

impl OverlaySettings {
    pub fn next_model_id(&self) -> u32 {
        self.models.iter().map(|m| m.id).max().unwrap_or(0) + 1
    }

    pub fn next_source_id(&self) -> u32 {
        self.sources.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }

    pub fn model(&self, id: u32) -> Option<&OverlayModel> {
        self.models.iter().find(|m| m.id == id)
    }
}

fn example_lower_third() -> OverlayModel {
    let bar = OverlayLayer {
        name: "Faixa vermelha".into(),
        x: 6.0,
        y: 70.0,
        width: 1.0,
        height: 15.0,
        anim_in: Animation::SlideLeft,
        ..OverlayLayer::new(1, LayerKind::Box)
    };
    let panel = OverlayLayer {
        name: "Fundo".into(),
        x: 7.0,
        y: 70.0,
        width: 42.0,
        height: 15.0,
        fill: Some([0xF0, 0xF1, 0xF3, 0xF5]),
        anim_in: Animation::SlideLeft,
        ..OverlayLayer::new(2, LayerKind::Box)
    };
    let name = OverlayLayer {
        name: "Nome".into(),
        text: "{nome}".into(),
        x: 8.5,
        y: 71.5,
        width: 39.0,
        height: 7.0,
        font_size: 5.0,
        bold: true,
        color: [0x14, 0x16, 0x1A, 0xFF],
        delay_ms: 150,
        ..OverlayLayer::new(3, LayerKind::Text)
    };
    let role = OverlayLayer {
        name: "Cargo".into(),
        text: "{cargo}".into(),
        x: 8.5,
        y: 78.0,
        width: 39.0,
        height: 5.5,
        font_size: 3.2,
        color: [0x46, 0x4B, 0x54, 0xFF],
        delay_ms: 250,
        ..OverlayLayer::new(4, LayerKind::Text)
    };
    OverlayModel {
        id: 1,
        name: "Terço inferior".into(),
        group: "Exemplos".into(),
        layers: vec![bar, panel, name, role],
        guides: Vec::new(),
        bindings: BTreeMap::new(),
    }
}

fn example_clock() -> OverlayModel {
    OverlayModel {
        id: 2,
        name: "Relógio".into(),
        group: "Exemplos".into(),
        layers: vec![OverlayLayer {
            name: "Hora".into(),
            font_size: 3.6,
            ..OverlayLayer::new(1, LayerKind::Clock)
        }],
        guides: Vec::new(),
        bindings: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_of_project_size_fills_the_frame() {
        let full_hd = (1920, 1080);
        let rect = |l: &OverlayLayer| (l.x, l.y, l.width, l.height);
        // Arte do tamanho do projeto (ou 4K num projeto Full HD): tela inteira,
        // mesmo trocando a imagem de uma camada já posicionada.
        for size in [(1920, 1080), (3840, 2160), (1280, 720)] {
            let mut layer = OverlayLayer::new(1, LayerKind::Image);
            assert!(layer.fit_image(size, full_hd, false));
            assert_eq!(rect(&layer), (0.0, 0.0, 100.0, 100.0));
        }
        // Vertical: o mesmo com o projeto em pé.
        let mut layer = OverlayLayer::new(1, LayerKind::Image);
        layer.fit_image((1080, 1920), (1080, 1920), false);
        assert_eq!(rect(&layer), (0.0, 0.0, 100.0, 100.0));

        // Logo pequeno: tamanho natural, no canto onde a camada estava.
        let mut logo = OverlayLayer::new(1, LayerKind::Image);
        assert!(logo.fit_image((192, 108), full_hd, true));
        assert_eq!(rect(&logo), (80.0, 6.0, 10.0, 10.0));
        // Sem `natural` (imagem trocada numa camada já arrumada): fica onde está.
        let mut kept = OverlayLayer::new(1, LayerKind::Image);
        assert!(!kept.fit_image((192, 108), full_hd, false));
        assert_eq!(rect(&kept), (80.0, 6.0, 12.0, 12.0));

        // Foto maior que a tela em outra proporção: reduzida para caber, dentro do quadro.
        let mut photo = OverlayLayer::new(1, LayerKind::Image);
        photo.fit_image((4000, 3000), full_hd, true);
        let (x, y, w, h) = rect(&photo);
        assert!(
            (h - 100.0).abs() < 1e-3 && (w - 75.0).abs() < 1e-3,
            "{w}x{h}"
        );
        assert!(x + w <= 100.0 + 1e-3 && y == 0.0, "{x},{y}");
        // Metade da largura em 16:9 ainda é "do projeto"; menos que isso não.
        let mut half = OverlayLayer::new(1, LayerKind::Image);
        half.fit_image((960, 540), full_hd, true);
        assert_eq!(rect(&half), (0.0, 0.0, 100.0, 100.0));
        let mut small = OverlayLayer::new(1, LayerKind::Image);
        small.fit_image((640, 360), full_hd, true);
        assert_ne!(rect(&small), (0.0, 0.0, 100.0, 100.0));
    }

    #[test]
    fn google_sheet_links() {
        let url = "https://docs.google.com/spreadsheets/d/1jW-4_x/edit?gid=13#gid=13";
        assert_eq!(google_sheet_id(url).as_deref(), Some("1jW-4_x"));
        assert_eq!(google_sheet_gid(url).as_deref(), Some("13"));
        assert_eq!(
            google_sheet_tab_url(url, "92").as_deref(),
            Some("https://docs.google.com/spreadsheets/d/1jW-4_x/edit#gid=92")
        );
        assert_eq!(
            google_sheet_gid("https://docs.google.com/spreadsheets/d/AbC"),
            None
        );
        assert_eq!(
            google_sheet_id("https://docs.google.com/spreadsheets/d/e/2PACX/pub?output=csv"),
            None
        );
        assert_eq!(google_sheet_id("https://example.com/a.csv"), None);
    }

    #[test]
    fn finds_and_fills_fields() {
        assert_eq!(
            fields_in("{nome} · {cargo} e {nome}"),
            vec!["nome", "cargo"]
        );
        assert!(fields_in("sem campos {").is_empty());
        assert!(fields_in("{ com espaço }").is_empty());
        let mut v = HashMap::new();
        v.insert("nome".to_owned(), "Ana".to_owned());
        assert_eq!(fill_fields("{nome} · {cargo}", &v), "Ana · ");
        assert_eq!(fill_fields("chave {sem fim", &v), "chave {sem fim");
        assert_eq!(fill_fields("{ nada }", &v), "{ nada }");
    }

    #[test]
    fn square_up_keeps_pixels_equal() {
        let mut l = OverlayLayer::new(1, LayerKind::Box);
        l.width = 9.0;
        l.square_up(16.0 / 9.0);
        assert!((l.height - 16.0).abs() < 1e-4, "{}", l.height);
        // Altura passaria de 200%: mantém a altura e ajusta a largura.
        l.width = 150.0;
        l.height = 90.0;
        l.square_up(16.0 / 9.0);
        assert!((l.width - 50.625).abs() < 1e-3, "{}", l.width);
        l.square_up(0.0);
        assert!((l.width - 50.625).abs() < 1e-3);
    }

    /// Modelos antigos (sem `font_name`, com "caixa") abrem iguais; os novos
    /// guardam a fonte do computador e a forma.
    #[test]
    fn font_name_and_new_shapes_round_trip() {
        let old: OverlayLayer =
            serde_json::from_str(r#"{"kind":"box","shape":"ellipse"}"#).expect("antigo");
        assert!(old.font_name.is_empty());
        assert_eq!((old.kind, old.shape), (LayerKind::Box, Shape::Ellipse));
        let layer = OverlayLayer {
            font_name: "Arial".into(),
            shape: Shape::Star,
            ..OverlayLayer::new(2, LayerKind::Box)
        };
        let json = serde_json::to_string(&layer).expect("json");
        assert!(json.contains(r#""shape":"star""#), "{json}");
        let back: OverlayLayer = serde_json::from_str(&json).expect("volta");
        assert_eq!(back, layer);
        assert_eq!(LayerKind::Box.label(), "Forma");
    }

    #[test]
    fn input_layer_defaults_and_old_files() {
        let layer = OverlayLayer::new(7, LayerKind::Input);
        assert_eq!(layer.name, "Entrada 1", "nome = número da entrada");
        assert_eq!(layer.input, 1);
        let mut moved = layer.clone();
        moved.set_input(3);
        assert_eq!((moved.input, moved.name.as_str()), (3, "Entrada 3"));
        moved.name = "Câmera do apresentador".into();
        moved.set_input(2);
        assert_eq!(moved.name, "Câmera do apresentador", "nome escolhido fica");
        assert_eq!(layer.fit, VideoFit::Preencher);
        assert!(layer.border > 0.0 && layer.fill.is_some());
        let model = OverlayModel {
            layers: vec![layer.clone()],
            ..OverlayModel::default()
        };
        assert!(model.has_input_layers());
        assert!(model.fields().is_empty());
        // Modelo salvo antes da camada Entrada abre com os valores padrão.
        let old: OverlayLayer = toml::from_str("id = 1\nkind = \"box\"").expect("camada antiga");
        assert_eq!(
            (old.input, old.fit, old.border),
            (0, VideoFit::Preencher, 0.0)
        );
        let back: OverlayLayer =
            toml::from_str(&toml::to_string(&layer).expect("toml")).expect("volta");
        assert_eq!(back, layer);
    }

    #[test]
    fn example_models_have_fields() {
        let s = OverlaySettings::default();
        let lower = s.model(1).expect("terço inferior");
        assert_eq!(lower.fields(), vec!["nome", "cargo"]);
        assert_eq!(lower.next_layer_id(), 5);
        assert_eq!(s.next_model_id(), 3);
    }

    #[test]
    fn title_values_from_selected_row_or_typed() {
        let model = example_lower_third();
        let fields = model.fields();
        let mut bindings = BTreeMap::new();
        bindings.insert(
            "nome".to_owned(),
            FieldBinding {
                source: 9,
                column: "nome".into(),
                row: None,
            },
        );
        let recs = std::sync::Arc::new(Records {
            columns: vec!["nome".into()],
            rows: vec![vec!["Ana".into()], vec!["Carlos".into()]],
        });
        let lookup = |id: u32| (id == 9).then(|| (std::sync::Arc::clone(&recs), 1));
        let mut typed = BTreeMap::new();
        typed.insert("nome".to_owned(), "ignorado".to_owned());
        typed.insert("cargo".to_owned(), "Economista".to_owned());
        let v = title_values(&fields, &typed, &bindings, lookup);
        assert_eq!(v.get("nome").map(String::as_str), Some("Carlos"));
        assert_eq!(v.get("cargo").map(String::as_str), Some("Economista"));
        // Fonte sem dados: cai no que foi digitado.
        let v = title_values(&fields, &typed, &bindings, |_| None);
        assert_eq!(v.get("nome").map(String::as_str), Some("ignorado"));
        // Linha fixa: não acompanha a linha atual da fonte (que é a 2ª).
        if let Some(b) = bindings.get_mut("nome") {
            b.row = Some(0);
        }
        let v = title_values(&fields, &typed, &bindings, lookup);
        assert_eq!(v.get("nome").map(String::as_str), Some("Ana"));
    }

    #[test]
    fn fixed_row_only_saved_when_set() {
        let follow = FieldBinding {
            source: 1,
            column: "A".into(),
            row: None,
        };
        let text = toml::to_string(&follow).expect("toml");
        assert!(!text.contains("linha"), "{text}");
        let fixed: FieldBinding =
            toml::from_str("source = 1\ncolumn = \"A\"\nlinha = 10").expect("toml");
        assert_eq!(fixed.row, Some(10));
        let old: FieldBinding = toml::from_str("source = 1\ncolumn = \"A\"").expect("toml");
        assert_eq!(old.row, None);
    }

    #[test]
    fn old_settings_get_channel_defaults() {
        let s: OverlaySettings = toml::from_str("models = []").expect("toml");
        assert_eq!(s.channels[3], OverlayChannelConfig::default());
    }

    #[test]
    fn duplicate_group_and_move_layers() {
        let mut m = example_lower_third();
        // Agrupa a faixa e o fundo; escolher um escolhe os dois.
        let g = m.group_layers(&[1, 2]).expect("grupo");
        assert_eq!(m.group_members(1), vec![1, 2]);
        assert_eq!(m.group_members(3), vec![3]);
        assert!(
            m.group_layers(&[3]).is_none(),
            "uma camada só não vira grupo"
        );
        // Duplicar o grupo: cópias num grupo novo, deslocadas e com nomes próprios.
        let copies = m.duplicate_layers(&[1, 2]);
        assert_eq!(copies, vec![5, 6]);
        let c = m.layers.iter().find(|l| l.id == 5).expect("cópia");
        assert_eq!(c.name, "Faixa vermelha (cópia)");
        assert_eq!(c.x, 8.0);
        assert!(c.group.is_some() && c.group != Some(g));
        assert_eq!(m.group_members(5), vec![5, 6]);
        // Mover o grupo e desagrupar.
        m.move_layers(&[1, 2], 1.0, -1.0);
        assert_eq!(m.layers[0].x, 7.0);
        assert_eq!(m.layers[1].y, 69.0);
        m.ungroup_layers(&[1, 2]);
        assert_eq!(m.group_members(1), vec![1]);
        m.remove_layers(&copies);
        assert_eq!(m.layers.len(), 4);
    }

    #[test]
    fn records_lookup() {
        let r = Records {
            columns: vec!["nome".into(), "cargo".into()],
            rows: vec![vec!["Ana".into(), "Secretária".into()]],
        };
        assert_eq!(r.value(0, "cargo"), Some("Secretária"));
        assert_eq!(r.value(1, "cargo"), None);
        assert_eq!(r.value(0, "x"), None);
    }

    #[test]
    fn settings_roundtrip_toml() {
        let s = OverlaySettings::default();
        let text = toml::to_string(&s).expect("toml");
        let back: OverlaySettings = toml::from_str(&text).expect("volta");
        assert_eq!(s, back);
    }
}
