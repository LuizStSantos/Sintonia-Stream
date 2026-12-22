// Mixer na placa de vídeo (ADR 0006, fase 3). Um passo por desenho: cada um lê
// até duas imagens (a, b) e escreve uma. As contas são as mesmas, em inteiros,
// de `sintonia_mixer::compose`, para placa e processador darem o mesmo
// resultado ponto a ponto. Bordas, deslocamentos e pesos chegam já calculados
// (do mesmo jeito que o processador calcula) em `params`.

struct Params {
    op: u32,
    p0: u32,
    p1: u32,
    p2: u32,
    p3: u32,
    p4: u32,
    p5: u32,
    p6: u32,
    p7: u32,
    p8: u32,
    p9: u32,
    p10: u32,
    p11: u32,
    p12: u32,
    p13: u32,
    p14: u32,
}

@group(0) @binding(0) var tex_a: texture_2d<f32>;
@group(0) @binding(1) var tex_b: texture_2d<f32>;
@group(0) @binding(2) var<uniform> params: Params;
// Zoom das camadas: para a camada k, a linha 2k diz de que coluna de `b` vem
// cada coluna e a linha 2k+1 de que linha vem cada linha (−1 = fora).
@group(0) @binding(3) var zoom_map: texture_2d<i32>;

// Operações (`params.op`): os números de `OP_*` em compositor.rs.

// Um triângulo que cobre a tela inteira.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn load_a(x: u32, y: u32) -> vec4<u32> {
    return vec4<u32>(round(textureLoad(tex_a, vec2<i32>(i32(x), i32(y)), 0) * 255.0));
}

fn load_b(x: u32, y: u32) -> vec4<u32> {
    return vec4<u32>(round(textureLoad(tex_b, vec2<i32>(i32(x), i32(y)), 0) * 255.0));
}

// Pixel `t` (RGBA com alfa) sobre `o` com intensidade `level` (0–256): o
// `blend_px` do processador.
fn over(o: vec4<u32>, t: vec4<u32>, level: u32) -> vec4<u32> {
    let a = (t.a * level) >> 8u;
    if a == 0u {
        return o;
    }
    if a >= 255u {
        return vec4<u32>(t.rgb, 255u);
    }
    let ia = 255u - a;
    let rgb = (t.rgb * a + o.rgb * ia + vec3<u32>(127u)) / vec3<u32>(255u);
    return vec4<u32>(rgb, min(a + o.a * ia / 255u, 255u));
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let x = u32(pos.x);
    let y = u32(pos.y);
    var o = load_a(x, y);
    switch params.op {
        // Fade: p0 = peso de b (0–256).
        case 1u: {
            let w = params.p0;
            o = (o * (256u - w) + load_b(x, y) * w) >> vec4<u32>(8u);
        }
        // Wipe: p0 = borda (colunas à esquerda dela já são b).
        case 2u: {
            if x < params.p0 {
                o = load_b(x, y);
            }
        }
        // Slide: p0 = deslocamento, p1 = colunas que ainda são de a.
        case 3u: {
            if x < params.p1 {
                o = load_a(x + params.p0, y);
            } else {
                o = load_b(x - params.p1, y);
            }
        }
        // Zoom: p0, p1 = canto; p2, p3 = tamanho de b; p4, p5 = tamanho do quadro.
        case 4u: {
            if y >= params.p1 && y < params.p1 + params.p3 && x >= params.p0
                && x < min(params.p0 + params.p2, params.p4) {
                let sy = min((y - params.p1) * params.p5 / params.p3, params.p5 - 1u);
                let sx = min((x - params.p0) * params.p4 / params.p2, params.p4 - 1u);
                o = load_b(sx, sy);
            }
        }
        // Camada inteira: p0 = intensidade (0–256).
        case 5u: {
            o = over(o, load_b(x, y), params.p0);
        }
        // Camada revelada da esquerda: p0 = até onde.
        case 6u: {
            if x < params.p0 {
                o = over(o, load_b(x, y), 256u);
            }
        }
        // Camada entrando pela direita: p0 = onde começa.
        case 7u: {
            if x >= params.p0 {
                o = over(o, load_b(x - params.p0, y), 256u);
            }
        }
        // Camada crescendo do centro: p0 = primeira linha do mapa dela.
        case 8u: {
            let sx = textureLoad(zoom_map, vec2<i32>(i32(x), i32(params.p0)), 0).r;
            let sy = textureLoad(zoom_map, vec2<i32>(i32(y), i32(params.p0 + 1u)), 0).r;
            if sx >= 0 && sy >= 0 {
                o = over(o, load_b(u32(sx), u32(sy)), 256u);
            }
        }
        // Fade To Black: p0 = quanto fica (0–256); o alfa não muda.
        case 9u: {
            o = vec4<u32>((o.rgb * params.p0) >> vec3<u32>(8u), o.a);
        }
        default: {}
    }
    return vec4<f32>(o) / 255.0;
}

// ---- YUV para as saídas (a conta de `sintonia_core::yuv`, em inteiros):
// NV12 (encoders), UYVY (NDI, SDI) e v210 (SDI de 10 bits).
// p0–p8: coeficientes ×65536 das linhas Y, U e V (R, G, B), com sinal.

fn coef(v: u32) -> i32 {
    return bitcast<i32>(v);
}

// Arredonda `acc` (coeficientes × cores somadas de 2^k pixels) para `bits`
// bits a partir de `base` (16 no Y, 128 no U/V, na escala de 8 bits).
fn level(acc: i32, base: i32, k: u32, bits: u32) -> i32 {
    let shift = 16u + k - (bits - 8u);
    let v = (acc + (base << (16u + k)) + (1 << (shift - 1u))) >> shift;
    return clamp(v, 0, (1 << bits) - 1);
}

fn luma(c: vec3<i32>, bits: u32) -> i32 {
    return level(c.r * coef(params.p0) + c.g * coef(params.p1) + c.b * coef(params.p2), 16, 0u, bits);
}

// U e V de `s` = soma de 2^k pixels.
fn chroma(s: vec3<i32>, k: u32, bits: u32) -> vec2<i32> {
    let u = level(s.r * coef(params.p3) + s.g * coef(params.p4) + s.b * coef(params.p5), 128, k, bits);
    let v = level(s.r * coef(params.p6) + s.g * coef(params.p7) + s.b * coef(params.p8), 128, k, bits);
    return vec2<i32>(u, v);
}

// Pixel (x, y) preso à borda (tamanhos ímpares repetem o último).
fn rgb_at(x: u32, y: u32) -> vec3<i32> {
    let size = textureDimensions(tex_a);
    return vec3<i32>(load_a(min(x, size.x - 1u), min(y, size.y - 1u)).rgb);
}

// NV12, plano Y: um ponto por pixel.
@fragment
fn fs_y(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let y = luma(rgb_at(u32(pos.x), u32(pos.y)), 8u);
    return vec4<f32>(f32(y) / 255.0, 0.0, 0.0, 1.0);
}

// NV12, plano U/V: um ponto por bloco 2×2, da soma dos 4 pixels.
@fragment
fn fs_uv(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let x = u32(pos.x) * 2u;
    let y = u32(pos.y) * 2u;
    let s = rgb_at(x, y) + rgb_at(x + 1u, y) + rgb_at(x, y + 1u) + rgb_at(x + 1u, y + 1u);
    let uv = chroma(s, 2u, 8u);
    return vec4<f32>(f32(uv.x) / 255.0, f32(uv.y) / 255.0, 0.0, 1.0);
}

// UYVY: um ponto (U, Y, V, Y) por par de pixels.
@fragment
fn fs_uyvy(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let x = u32(pos.x) * 2u;
    let y = u32(pos.y);
    let a = rgb_at(x, y);
    let b = rgb_at(x + 1u, y);
    let uv = chroma(a + b, 1u, 8u);
    return vec4<f32>(vec4<i32>(uv.x, luma(a, 8u), uv.y, luma(b, 8u))) / 255.0;
}

// v210: um ponto (4 números de 32 bits) por grupo de 6 pixels, em 10 bits.
@fragment
fn fs_v210(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<u32> {
    let x = u32(pos.x) * 6u;
    let y = u32(pos.y);
    var ys: array<u32, 6>;
    var us: array<u32, 3>;
    var vs: array<u32, 3>;
    for (var j = 0u; j < 3u; j++) {
        let a = rgb_at(x + 2u * j, y);
        let b = rgb_at(x + 2u * j + 1u, y);
        ys[2u * j] = u32(luma(a, 10u));
        ys[2u * j + 1u] = u32(luma(b, 10u));
        let uv = chroma(a + b, 1u, 10u);
        us[j] = u32(uv.x);
        vs[j] = u32(uv.y);
    }
    return vec4<u32>(
        us[0] | (ys[0] << 10u) | (vs[0] << 20u),
        ys[1] | (us[1] << 10u) | (ys[2] << 20u),
        vs[1] | (ys[3] << 10u) | (us[2] << 20u),
        ys[4] | (vs[2] << 10u) | (ys[5] << 20u),
    );
}
