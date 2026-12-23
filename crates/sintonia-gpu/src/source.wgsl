// Entrada no YUV de origem → RGBA no quadro do projeto (ADR 0006, fase 4).
//
// A mesma conta de `sintonia_core::source_yuv::SourceYuv::to_rgba`, na mesma
// ordem: fora do encaixe, preto opaco; dentro, a posição na origem pelo
// centro do pixel, Y e a cor (U, V) bilineares e a matriz/faixa da origem.
// Os planos chegam como inteiros (os bytes de origem, sem arredondar).

struct Params {
    // Arranjo (0 NV12, 1 I420, 2 UYVY, 3 YUY2), largura, altura e cor em
    // metade das linhas (1 = 4:2:0).
    kind: vec4<u32>,
    // Amostras de cor: colunas, linhas.
    chroma: vec4<u32>,
    // Encaixe no quadro do projeto: x, y, largura, altura.
    fit: vec4<u32>,
    // Escala x, escala y, y_offset, y_scale.
    a: vec4<f32>,
    // c_scale, cr_r, cb_g, cr_g.
    b: vec4<f32>,
    // cb_b.
    c: vec4<f32>,
}

@group(0) @binding(0) var plane0: texture_2d<u32>;
@group(0) @binding(1) var plane1: texture_2d<u32>;
@group(0) @binding(2) var plane2: texture_2d<u32>;
@group(0) @binding(3) var<uniform> p: Params;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn texel(t: texture_2d<u32>, x: u32, y: u32) -> vec4<u32> {
    return textureLoad(t, vec2<i32>(i32(x), i32(y)), 0);
}

// Y do pixel (x, y) da origem.
fn luma(x: u32, y: u32) -> f32 {
    let arrangement = p.kind.x;
    if arrangement <= 1u {
        return f32(texel(plane0, x, y).x);
    }
    // 4:2:2 empacotado: um ponto da imagem = dois pixels.
    let t = texel(plane0, x / 2u, y);
    let odd = (x & 1u) == 1u;
    if arrangement == 2u {
        return f32(select(t.y, t.w, odd)); // U Y0 V Y1
    }
    return f32(select(t.x, t.z, odd)); // Y0 U Y1 V
}

// U e V da amostra de cor (x, y).
fn chroma(x: u32, y: u32) -> vec2<f32> {
    let arrangement = p.kind.x;
    if arrangement == 0u {
        let t = texel(plane1, x, y);
        return vec2<f32>(f32(t.x), f32(t.y));
    }
    if arrangement == 1u {
        return vec2<f32>(f32(texel(plane1, x, y).x), f32(texel(plane2, x, y).x));
    }
    let t = texel(plane0, x, y);
    if arrangement == 2u {
        return vec2<f32>(f32(t.x), f32(t.z));
    }
    return vec2<f32>(f32(t.y), f32(t.w));
}

// As duas amostras vizinhas de `pos` numa linha de `n` (bordas repetidas) e
// o peso da segunda.
fn taps(pos: f32, n: u32) -> vec3<f32> {
    let first = floor(pos);
    let last = f32(n - 1u);
    return vec3<f32>(clamp(first, 0.0, last), clamp(first + 1.0, 0.0, last), pos - first);
}

fn lerp2(a: f32, b: f32, c: f32, d: f32, fx: f32, fy: f32) -> f32 {
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    return top + (bottom - top) * fy;
}

fn to_level(v: f32) -> f32 {
    return clamp(floor(v + 0.5), 0.0, 255.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dx = u32(pos.x);
    let dy = u32(pos.y);
    let fit = p.fit;
    if dx < fit.x || dy < fit.y || dx - fit.x >= fit.z || dy - fit.y >= fit.w {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let u = (f32(dx - fit.x) + 0.5) * p.a.x - 0.5;
    let v = (f32(dy - fit.y) + 0.5) * p.a.y - 0.5;
    let lx = taps(u, p.kind.y);
    let ly = taps(v, p.kind.z);
    let y = lerp2(
        luma(u32(lx.x), u32(ly.x)),
        luma(u32(lx.y), u32(ly.x)),
        luma(u32(lx.x), u32(ly.y)),
        luma(u32(lx.y), u32(ly.y)),
        lx.z,
        ly.z,
    );
    let cu = (u + 0.5) * 0.5 - 0.5;
    let cv = select(v, (v + 0.5) * 0.5 - 0.5, p.kind.w == 1u);
    let cx = taps(cu, p.chroma.x);
    let cy = taps(cv, p.chroma.y);
    let c00 = chroma(u32(cx.x), u32(cy.x));
    let c10 = chroma(u32(cx.y), u32(cy.x));
    let c01 = chroma(u32(cx.x), u32(cy.y));
    let c11 = chroma(u32(cx.y), u32(cy.y));
    let cb_level = lerp2(c00.x, c10.x, c01.x, c11.x, cx.z, cy.z);
    let cr_level = lerp2(c00.y, c10.y, c01.y, c11.y, cx.z, cy.z);
    let yy = (y - p.a.z) * p.a.w;
    let cb = (cb_level - 128.0) * p.b.x;
    let cr = (cr_level - 128.0) * p.b.x;
    let r = yy + p.b.y * cr;
    let g = yy - p.b.z * cb - p.b.w * cr;
    let b = yy + p.c.x * cb;
    return vec4<f32>(to_level(r), to_level(g), to_level(b), 255.0) / 255.0;
}
