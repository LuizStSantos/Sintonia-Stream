//! Ajustes de imagem de cada entrada — cor, chroma/luma key e posição (zoom,
//! mover, girar, recortar, espelhar). O desenho é o de
//! [`sintonia_core::look::draw`]; aqui ficam o conta-gotas, a cor automática
//! e o [`LookControl`]: a entrada passa cada quadro cru por ele (na thread
//! dela, nunca na do mixer) e publica o quadro já ajustado — ou, com o mixer
//! na placa, o cru com os ajustes anotados ([`VideoFrame::adjusted`]), e a
//! placa aplica.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::Mutex;
use sintonia_core::frame::RGBA_HOLD;
use sintonia_core::look::InputLook;
use sintonia_core::{FrameSlot, VideoFrame};

pub use sintonia_core::look::draw::apply;
use sintonia_core::look::draw::ycbcr;

/// Cor média num quadrado de lado `2·radius+1` em volta de (`x`, `y`) — o
/// conta-gotas do chroma key.
pub fn sample_color(frame: &VideoFrame, x: u32, y: u32, radius: u32) -> Option<[u8; 3]> {
    let (w, h) = (frame.width(), frame.height());
    if x >= w || y >= h {
        return None;
    }
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for yy in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
        for xx in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
            if let Some(p) = frame.pixel(xx, yy) {
                for (acc, v) in sum.iter_mut().zip(p) {
                    *acc += u64::from(v);
                }
                n += 1;
            }
        }
    }
    (n > 0).then(|| sum.map(|s| (s / n) as u8))
}

/// Cor do fundo para o chroma key automático: a cor mais saturada e mais
/// comum nas bordas do quadro (onde quase sempre está o fundo verde/azul).
pub fn auto_key_color(frame: &VideoFrame) -> Option<[u8; 3]> {
    let (w, h) = (frame.width(), frame.height());
    if w < 4 || h < 4 {
        return None;
    }
    // Amostras nas bordas (8% de cada lado), agrupadas por matiz.
    let mut buckets: [([u64; 3], u64); 12] = [([0; 3], 0); 12];
    let band_x = (w * 8 / 100).max(1);
    let band_y = (h * 8 / 100).max(1);
    let step = ((w.min(h)) / 60).max(1);
    let mut add = |x: u32, y: u32| {
        let Some(p) = frame.pixel(x, y) else { return };
        let (_, cb, cr) = ycbcr(p[0], p[1], p[2]);
        let sat = (cb * cb + cr * cr).sqrt();
        if sat < 0.12 {
            return; // cinza/branco/preto: não é fundo de chroma
        }
        let angle = cr.atan2(cb) + std::f32::consts::PI;
        let i = ((angle / std::f32::consts::TAU) * 12.0) as usize % 12;
        for (acc, v) in buckets[i].0.iter_mut().zip(p) {
            *acc += u64::from(v);
        }
        buckets[i].1 += 1;
    };
    for y in (0..h).step_by(step as usize) {
        for x in (0..w).step_by(step as usize) {
            if x < band_x || x >= w - band_x || y < band_y || y >= h - band_y {
                add(x, y);
            }
        }
    }
    let (sum, n) = buckets.iter().max_by_key(|(_, n)| *n)?;
    (*n >= 8).then(|| sum.map(|s| (s / n) as u8))
}

// ------------------------------------------------------------------ controle

/// Último quadro cru de um ramo (principal ou miniatura).
#[derive(Default)]
struct Stream {
    raw: Mutex<Option<Arc<VideoFrame>>>,
    seq: AtomicU64,
}

impl Stream {
    fn store(&self, raw: Arc<VideoFrame>) {
        *self.raw.lock() = Some(raw);
        self.seq.fetch_add(1, Ordering::AcqRel);
    }
}

/// Os ajustes de imagem de uma entrada, compartilhados entre a engine (que
/// muda) e a thread da entrada (que aplica a cada quadro).
#[derive(Default)]
pub struct LookControl {
    look: Mutex<InputLook>,
    version: AtomicU64,
    main: Stream,
    thumb: Stream,
    busy: AtomicBool,
    /// O último quadro principal saiu cru para a placa ajustar (o redesenho
    /// segue igual).
    gpu: AtomicBool,
}

impl std::fmt::Debug for LookControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LookControl")
            .field("look", &*self.look.lock())
            .finish_non_exhaustive()
    }
}

impl LookControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn look(&self) -> InputLook {
        *self.look.lock()
    }

    /// Sem ajuste nenhum: o quadro sai como chegou.
    pub fn is_neutral(&self) -> bool {
        self.look.lock().is_neutral()
    }

    /// Quadro cru novo do ramo principal: guarda e devolve o ajustado. Com
    /// `gpu` (mixer na placa e ninguém pedindo o RGBA), devolve o cru com os
    /// ajustes anotados: a placa aplica, e o processador só se alguém ler os
    /// bytes.
    pub fn main_frame(&self, raw: VideoFrame, gpu: bool) -> Arc<VideoFrame> {
        self.gpu.store(gpu, Ordering::Release);
        self.process(&self.main, Arc::new(raw), gpu)
    }

    /// Quadro cru novo da miniatura: guarda e devolve o ajustado (sempre no
    /// processador: é pequena).
    pub fn thumb_frame(&self, raw: VideoFrame) -> Arc<VideoFrame> {
        self.process(&self.thumb, Arc::new(raw), false)
    }

    /// O mixer saiu da placa: o último quadro principal, se saiu cru, é
    /// ajustado de novo no processador (numa thread à parte) — uma entrada
    /// pausada ou uma imagem não espera quadro novo, e o mixer não faz a
    /// conta.
    pub fn mixer_left_gpu(self: &Arc<Self>, main: &Arc<FrameSlot>) {
        if self.gpu.swap(false, Ordering::AcqRel) && !self.is_neutral() {
            self.version.fetch_add(1, Ordering::AcqRel);
            self.spawn_redraw(main, None);
        }
    }

    /// Último quadro sem ajuste (para o conta-gotas do chroma key).
    pub fn raw_main(&self) -> Option<Arc<VideoFrame>> {
        self.main.raw.lock().clone()
    }

    fn process(&self, stream: &Stream, raw: Arc<VideoFrame>, gpu: bool) -> Arc<VideoFrame> {
        stream.store(Arc::clone(&raw));
        loop {
            let version = self.version.load(Ordering::Acquire);
            let out = Self::draw(&raw, self.look(), gpu);
            // Mudou no meio: refaz, para não publicar por cima do redesenho.
            if self.version.load(Ordering::Acquire) == version {
                return out;
            }
        }
    }

    /// Muda os ajustes. O último quadro de cada ramo é redesenhado numa thread
    /// à parte e publicado em `main`/`thumb` — assim uma entrada pausada (ou
    /// uma imagem) mostra a mudança na hora, sem esperar quadro novo.
    pub fn set(
        self: &Arc<Self>,
        look: InputLook,
        main: &Arc<FrameSlot>,
        thumb: Option<&Arc<FrameSlot>>,
    ) {
        *self.look.lock() = look.clamped();
        self.version.fetch_add(1, Ordering::AcqRel);
        self.spawn_redraw(main, thumb);
    }

    /// Redesenha o último quadro de cada ramo numa thread à parte (uma só por
    /// vez; a que já está desenhando pega a versão nova).
    fn spawn_redraw(self: &Arc<Self>, main: &Arc<FrameSlot>, thumb: Option<&Arc<FrameSlot>>) {
        if self.busy.swap(true, Ordering::AcqRel) {
            return; // a thread que já está redesenhando pega a versão nova
        }
        let me = Arc::clone(self);
        let main = Arc::clone(main);
        let thumb = thumb.map(Arc::clone);
        let spawned = std::thread::Builder::new()
            .name("sintonia-ajuste".into())
            .spawn(move || {
                loop {
                    let version = me.version.load(Ordering::Acquire);
                    me.redraw(&me.main, &main, me.gpu.load(Ordering::Acquire));
                    if let Some(t) = &thumb {
                        me.redraw(&me.thumb, t, false);
                    }
                    me.busy.store(false, Ordering::Release);
                    // Mudou de novo enquanto desenhava (e ninguém assumiu)?
                    if me.version.load(Ordering::Acquire) == version
                        || me.busy.swap(true, Ordering::AcqRel)
                    {
                        break;
                    }
                }
            });
        if spawned.is_err() {
            self.busy.store(false, Ordering::Release);
        }
    }

    /// `raw` com `look`: aplicado aqui ou, com `gpu`, anotado para a placa.
    fn draw(raw: &Arc<VideoFrame>, look: InputLook, gpu: bool) -> Arc<VideoFrame> {
        if look.is_neutral() {
            Arc::clone(raw)
        } else if gpu {
            VideoFrame::adjusted(Arc::clone(raw), look)
        } else {
            Arc::new(apply(raw, &look))
        }
    }

    fn redraw(&self, stream: &Stream, slot: &FrameSlot, gpu: bool) {
        let seq = stream.seq.load(Ordering::Acquire);
        let Some(raw) = stream.raw.lock().clone() else {
            return;
        };
        // Uma entrada pausada com a janela dela aberta (o operador mexendo nos
        // ajustes): quem lê quer o RGBA, então desenha aqui e não na tela.
        let gpu = gpu && !slot.rgba_wanted_within(RGBA_HOLD);
        let frame = Self::draw(&raw, self.look(), gpu);
        // Chegou quadro novo enquanto desenhava: ele já saiu com o ajuste novo.
        if stream.seq.load(Ordering::Acquire) == seq {
            slot.publish(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::look::{KeyMode, Position};

    fn frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> VideoFrame {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&f(x, y));
            }
        }
        VideoFrame::new(w, h, data).expect("quadro")
    }

    fn px(f: &VideoFrame, x: u32, y: u32) -> [u8; 4] {
        f.pixel(x, y).expect("pixel")
    }

    #[test]
    fn neutral_look_keeps_the_frame() {
        let f = frame(8, 4, |x, y| [x as u8 * 20, y as u8 * 50, 7, 255]);
        assert_eq!(apply(&f, &InputLook::default()).data(), f.data());
    }

    #[test]
    fn mirror_and_crop() {
        let f = frame(10, 4, |x, _| [x as u8 * 10, 0, 0, 255]);
        let mut look = InputLook::default();
        look.position.mirror = true;
        let m = apply(&f, &look);
        assert_eq!(px(&m, 0, 0)[0], 90);
        assert_eq!(px(&m, 9, 0)[0], 0);
        let mut look = InputLook::default();
        look.position.crop = [0.2, 0.0, 0.0, 0.5];
        let c = apply(&f, &look);
        assert_eq!(px(&c, 1, 0)[3], 0, "esquerda recortada");
        assert_eq!(px(&c, 5, 0), [50, 0, 0, 255]);
        assert_eq!(px(&c, 5, 3)[3], 0, "embaixo recortado");
    }

    #[test]
    fn zoom_pan_and_rotate() {
        // Metade esquerda vermelha, direita azul.
        let f = frame(40, 20, |x, _| {
            if x < 20 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let mut look = InputLook::default();
        look.position.zoom = 0.5;
        let z = apply(&f, &look);
        assert_eq!(px(&z, 2, 2)[3], 0, "canto vazio com zoom 50%");
        assert_eq!(px(&z, 12, 10)[0], 255, "vermelho no meio-esquerda");
        assert_eq!(px(&z, 28, 10)[2], 255, "azul no meio-direita");
        // Girar 180° troca os lados.
        let mut look = InputLook::default();
        look.position.rotate = 180.0;
        let r = apply(&f, &look);
        assert_eq!(px(&r, 5, 10)[2], 255);
        assert_eq!(px(&r, 35, 10)[0], 255);
        // PiP no canto de baixo à direita: o canto de cima à esquerda fica vazio.
        let look = InputLook {
            position: Position::picture_in_picture(3),
            ..InputLook::default()
        };
        let p = apply(&f, &look);
        assert_eq!(px(&p, 3, 3)[3], 0);
        assert_eq!(px(&p, 33, 15)[3], 255);
    }

    #[test]
    fn chroma_key_removes_green_and_keeps_the_rest() {
        let green = [0, 177, 64, 255];
        let skin = [224, 172, 140, 255];
        let f = frame(4, 1, |x, _| match x {
            0 => green,
            1 => [0, 120, 45, 255], // verde mais escuro (sombra no fundo)
            2 => skin,
            _ => [40, 40, 40, 255],
        });
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Chroma;
        let k = apply(&f, &look);
        assert_eq!(
            px(&k, 0, 0),
            [0, 0, 0, 0],
            "verde some (e o RGB vira preto)"
        );
        assert!(px(&k, 1, 0)[3] < 128, "sombra do fundo quase some");
        assert_eq!(px(&k, 2, 0)[3], 255, "pele fica");
        assert_eq!(px(&k, 3, 0)[3], 255, "cinza fica");
    }

    #[test]
    fn spill_takes_green_off_the_edges() {
        let greenish = [120, 170, 110, 255];
        let f = frame(1, 1, |_, _| greenish);
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Chroma;
        look.key.tolerance = 0.0;
        look.key.softness = 0.0;
        look.key.spill = 1.0;
        let k = px(&apply(&f, &look), 0, 0);
        assert_eq!(k[3], 255);
        assert!(k[1] < 160, "menos verde: {k:?}");
    }

    #[test]
    fn luma_key_and_colour() {
        let f = frame(3, 1, |x, _| {
            [x as u8 * 120, x as u8 * 120, x as u8 * 120, 255]
        });
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Luma;
        look.key.luma_threshold = 0.2;
        look.key.luma_softness = 0.05;
        let k = apply(&f, &look);
        assert_eq!(px(&k, 0, 0)[3], 0, "preto some");
        assert_eq!(px(&k, 2, 0)[3], 255, "claro fica");

        let f = frame(1, 1, |_, _| [200, 100, 50, 255]);
        let mut look = InputLook::default();
        look.colour.saturation = 0.0;
        let g = px(&apply(&f, &look), 0, 0);
        assert!(g[0] == g[1] && g[1] == g[2], "preto e branco: {g:?}");
        let mut look = InputLook::default();
        look.colour.brightness = 0.2;
        look.colour.opacity = 0.5;
        let b = px(&apply(&f, &look), 0, 0);
        assert!(b[0] > 200 && b[1] > 100, "mais claro: {b:?}");
        assert_eq!(b[3], 128);
    }

    #[test]
    fn auto_color_finds_the_background() {
        // Fundo verde com uma "pessoa" cinza no meio.
        let f = frame(100, 60, |x, y| {
            if (30..70).contains(&x) && (10..60).contains(&y) {
                [128, 128, 128, 255]
            } else {
                [10, 180, 70, 255]
            }
        });
        let c = auto_key_color(&f).expect("cor");
        assert!(c[1] > 150 && c[0] < 40, "{c:?}");
        assert_eq!(sample_color(&f, 50, 30, 2), Some([128, 128, 128]));
    }

    #[test]
    fn control_redraws_the_last_frame_when_the_look_changes() {
        let control = Arc::new(LookControl::new());
        let slot = Arc::new(FrameSlot::new());
        let f = frame(4, 2, |_, _| [200, 50, 50, 255]);
        slot.publish(control.main_frame(f, false));
        assert_eq!(px(&slot.latest().expect("quadro"), 0, 0)[0], 200);
        let mut look = InputLook::default();
        look.colour.red = 0.0;
        control.set(look, &slot, None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if slot.latest().is_some_and(|f| px(&f, 0, 0)[0] == 0) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("o quadro não foi redesenhado");
    }

    /// Mixer na placa: o quadro sai cru com os ajustes anotados (nada
    /// desenhado aqui), o redesenho também; saindo da placa, é desenhado.
    #[test]
    fn on_the_gpu_the_look_is_left_for_the_card() {
        let wait = |ok: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while std::time::Instant::now() < deadline {
                if ok() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            false
        };
        let control = Arc::new(LookControl::new());
        let slot = Arc::new(FrameSlot::new());
        let mut look = InputLook::default();
        look.colour.red = 0.0;
        control.set(look, &slot, None);
        let raw = frame(4, 2, |_, _| [200, 50, 50, 255]);
        let out = control.main_frame(raw.clone(), true);
        assert_eq!(out.look(), Some(&look));
        assert_eq!(out.unadjusted(), &raw);
        assert!(!out.converted_on_cpu());
        assert_eq!(
            px(&out, 0, 0),
            [0, 50, 50, 255],
            "quem lê recebe o ajustado"
        );
        slot.publish(control.main_frame(raw.clone(), true));

        look.colour.green = 0.0;
        control.set(look, &slot, None);
        assert!(
            wait(&|| slot.peek().is_some_and(|f| f.look() == Some(&look))),
            "redesenho na placa continua cru"
        );
        // Janela da entrada aberta (alguém lê o RGBA): o redesenho de uma
        // entrada pausada é feito aqui, não na thread da tela.
        let _ = slot.latest();
        look.colour.blue = 0.5;
        control.set(look, &slot, None);
        assert!(
            wait(&|| slot
                .peek()
                .is_some_and(|f| !f.is_raw() && px(&f, 0, 0) == [0, 0, 25, 255])),
            "com a janela aberta, desenhado"
        );
        control.mixer_left_gpu(&slot);
        assert!(
            wait(&|| slot
                .peek()
                .is_some_and(|f| !f.is_raw() && px(&f, 0, 0) == [0, 0, 25, 255])),
            "fora da placa, desenhado"
        );
        // Sem ajuste, o cru sai como está nos dois casos.
        let plain = LookControl::new();
        assert!(!plain.main_frame(raw.clone(), true).is_raw());
    }
}
