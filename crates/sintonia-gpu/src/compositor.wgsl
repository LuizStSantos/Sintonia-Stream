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

// ---- NV12 para os encoders (a conta de `sintonia_core::yuv`, em inteiros).
// p0–p8: coeficientes ×65536 das linhas Y, U e V (R, G, B), com sinal.

fn coef(v: u32) -> i32 {
    return bitcast<i32>(v);
}

// Plano Y: um ponto por pixel.
@fragment
fn fs_y(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec3<i32>(load_a(u32(pos.x), u32(pos.y)).rgb);
    // + 16 (preto) e meio, para arredondar.
    let y = (c.r * coef(params.p0) + c.g * coef(params.p1) + c.b * coef(params.p2) + 1081344) >> 16u;
    return vec4<f32>(f32(clamp(y, 0, 255)) / 255.0, 0.0, 0.0, 1.0);
}

// Plano U/V: um ponto por bloco 2×2, da soma dos 4 pixels (na borda de
// tamanho ímpar, o pixel da borda conta de novo).
@fragment
fn fs_uv(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = textureDimensions(tex_a);
    let x0 = u32(pos.x) * 2u;
    let y0 = u32(pos.y) * 2u;
    let x1 = min(x0 + 1u, size.x - 1u);
    let y1 = min(y0 + 1u, size.y - 1u);
    let s = vec3<i32>(load_a(x0, y0).rgb + load_a(x1, y0).rgb + load_a(x0, y1).rgb + load_a(x1, y1).rgb);
    // + 128 (sem cor) e meio, na escala da soma (×4).
    let u = (s.r * coef(params.p3) + s.g * coef(params.p4) + s.b * coef(params.p5) + 33685504) >> 18u;
    let v = (s.r * coef(params.p6) + s.g * coef(params.p7) + s.b * coef(params.p8) + 33685504) >> 18u;
    return vec4<f32>(f32(clamp(u, 0, 255)) / 255.0, f32(clamp(v, 0, 255)) / 255.0, 0.0, 1.0);
}
