// Ajustes de imagem de uma entrada — posição, chroma/luma key e cor — sobre o
// quadro cru dela, já no tamanho do projeto (ADR 0006, fase 4).
//
// A mesma conta de `sintonia_core::look::draw::LookPlan::pixel`, na mesma
// ordem e com os números que o processador calcula (`LookPlan`: tabelas da
// cor, direção da cor-chave, rotação, recorte): posição (de onde vem cada
// pixel) → key (na cor original) → alfa → cor. Onde fica transparente, sai
// preto transparente.

struct Params {
    // Largura, altura, marcas (1 = posição sem zoom/mover/girar, 2 =
    // espelhar, 4 = cor sem mudança) e o key (0 desligado, 1 luma, 2 chroma).
    size: vec4<u32>,
    // Recorte em pixels: x0, x1, y0, y1.
    crop: vec4<f32>,
    // Centro x, centro y, seno e cosseno do giro.
    geo: vec4<f32>,
    // 1/zoom, opacidade, saturação.
    more: vec4<f32>,
    // Chroma: direção da cor-chave (Cb, Cr), tamanho dela e reflexo.
    key: vec4<f32>,
    // Começo e fim da transição do key.
    key2: vec4<f32>,
}

@group(0) @binding(0) var raw: texture_2d<f32>;
// Tabela da cor: no ponto v, o valor de saída de cada canal (R, G, B).
@group(0) @binding(1) var lut: texture_2d<u32>;
@group(0) @binding(2) var<uniform> p: Params;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

// Pixel (x, y) do quadro cru, de 0 a 255 (inteiros exatos).
fn texel(x: u32, y: u32) -> vec4<f32> {
    return round(textureLoad(raw, vec2<i32>(i32(x), i32(y)), 0) * 255.0);
}

fn bilinear(px: f32, py: f32) -> vec4<f32> {
    let w = p.size.x;
    let h = p.size.y;
    let x = clamp(px, 0.0, f32(w - 1u));
    let y = clamp(py, 0.0, f32(h - 1u));
    let x0 = u32(x);
    let y0 = u32(y);
    let x1 = min(x0 + 1u, w - 1u);
    let y1 = min(y0 + 1u, h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = texel(x0, y0);
    let b = texel(x1, y0);
    let c = texel(x0, y1);
    let d = texel(x1, y1);
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    return floor(top + (bottom - top) * fy + 0.5);
}

// De onde vem o pixel de saída (x, y); alfa −1 = fora da imagem.
fn sample(x: u32, y: u32) -> vec4<f32> {
    let w = p.size.x;
    let wf = f32(w);
    let hf = f32(p.size.y);
    let mirror = (p.size.z & 2u) != 0u;
    if (p.size.z & 1u) != 0u {
        let sx = select(x, w - 1u - x, mirror);
        let cx = f32(sx) + 0.5;
        let cy = f32(y) + 0.5;
        if cx < p.crop.x || cx > p.crop.y || cy < p.crop.z || cy > p.crop.w {
            return vec4<f32>(-1.0);
        }
        return texel(sx, y);
    }
    let dx = f32(x) + 0.5 - p.geo.x;
    let dy = f32(y) + 0.5 - p.geo.y;
    var sx = (p.geo.w * dx + p.geo.z * dy) * p.more.x + wf * 0.5;
    let sy = (-p.geo.z * dx + p.geo.w * dy) * p.more.x + hf * 0.5;
    if mirror {
        sx = wf - sx;
    }
    if sx < p.crop.x || sx > p.crop.y || sy < p.crop.z || sy > p.crop.w {
        return vec4<f32>(-1.0);
    }
    return bilinear(sx - 0.5, sy - 0.5);
}

// Y, Cb, Cr (BT.709) de um RGB em 0–255: Y em 0–1, Cb/Cr em −0,5–0,5.
fn ycbcr(c: vec3<f32>) -> vec3<f32> {
    let r = c.x / 255.0;
    let g = c.y / 255.0;
    let b = c.z / 255.0;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    return vec3<f32>(y, (b - y) / 1.8556, (r - y) / 1.5748);
}

fn rgb_from(y: f32, cb: f32, cr: f32) -> vec3<f32> {
    let r = y + 1.5748 * cr;
    let b = y + 1.8556 * cb;
    let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
    return floor(clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.5);
}

fn ramp(lo: f32, hi: f32, x: f32) -> f32 {
    if hi <= lo {
        return select(0.0, 1.0, x >= hi);
    }
    let t = clamp((x - lo) / (hi - lo), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = sample(u32(pos.x), u32(pos.y));
    if px.w < 0.0 {
        return vec4<f32>(0.0);
    }

    // Key, na cor original.
    var rgb = px.xyz;
    var key_alpha = 1.0;
    let mode = p.size.w;
    if mode == 1u {
        key_alpha = ramp(p.key2.x, p.key2.y, ycbcr(rgb).x);
    } else if mode == 2u {
        let ycc = ycbcr(rgb);
        let dir = p.key.xy;
        let proj = ycc.y * dir.x + ycc.z * dir.y;
        let pb = ycc.y - proj * dir.x;
        let pr = ycc.z - proj * dir.y;
        let perp = sqrt(pb * pb + pr * pr);
        let amount = (proj - 2.0 * perp) / p.key.z;
        key_alpha = 1.0 - ramp(p.key2.x, p.key2.y, amount);
        let spill = p.key.w;
        if proj > 0.0 && spill > 0.0 && key_alpha > 0.0 {
            let cut = proj * spill;
            rgb = rgb_from(ycc.x, ycc.y - cut * dir.x, ycc.z - cut * dir.y);
        }
    }

    let a = px.w / 255.0 * key_alpha * p.more.y;
    let a8 = min(floor(a * 255.0 + 0.5), 255.0);
    if a8 <= 0.0 {
        return vec4<f32>(0.0);
    }

    // Cor: tabela por canal, depois a saturação.
    if (p.size.z & 4u) == 0u {
        let i = vec3<i32>(rgb);
        rgb = vec3<f32>(
            f32(textureLoad(lut, vec2<i32>(i.x, 0), 0).x),
            f32(textureLoad(lut, vec2<i32>(i.y, 0), 0).y),
            f32(textureLoad(lut, vec2<i32>(i.z, 0), 0).z),
        );
        let saturation = p.more.z;
        if saturation != 1.0 {
            let y = 0.2126 * rgb.x + 0.7152 * rgb.y + 0.0722 * rgb.z;
            rgb = floor(clamp(y + (rgb - y) * saturation, vec3<f32>(0.0), vec3<f32>(255.0)) + 0.5);
        }
    }
    return vec4<f32>(rgb / 255.0, a8 / 255.0);
}
