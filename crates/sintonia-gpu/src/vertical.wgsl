// Saída vertical 9:16 na placa de vídeo. As contas são as do processador
// (`sintonia_mixer::vertical`), em inteiros, a partir do mesmo plano: as
// tabelas de cada coluna e linha chegam prontas em `maps`, e placa e
// processador dão o mesmo resultado ponto a ponto.
//
// Linhas de `maps` (um ponto por coluna/linha da saída, ou por bloco):
//   0 = colunas do fundo, 1 = linhas do fundo (início, fim, peso do fim)
//   2 = colunas da faixa, 3 = linhas da faixa
//   4 = colunas dos blocos do desfoque, 5 = linhas (início, fim, passo)

struct Params {
    // 0 = o quadro (Recorte), 1 = a versão pequena borrada, 2 = a arte, 3 = a cor.
    mode: u32,
    // Quanto da cor do fundo fica (0–256).
    keep: u32,
    band_y0: u32,
    // Linhas da faixa (0 = sem faixa).
    band_rows: u32,
    // Cor do fundo (R | G << 8 | B << 16), já escurecida.
    color: u32,
    // Colunas e linhas do fundo (fora delas fica vazio, como no processador).
    bg_cols: u32,
    bg_rows: u32,
    band_cols: u32,
    p8: u32,
    p9: u32,
    p10: u32,
    p11: u32,
    p12: u32,
    p13: u32,
    p14: u32,
    p15: u32,
}

// O quadro deitado (nas caixas do desfoque, a versão pequena).
@group(0) @binding(0) var tex_a: texture_2d<f32>;
// O fundo: a versão pequena borrada ou a arte.
@group(0) @binding(1) var tex_b: texture_2d<f32>;
@group(0) @binding(2) var maps: texture_2d<u32>;
@group(0) @binding(3) var<uniform> params: Params;

// Um triângulo que cobre a imagem inteira.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn map(row: u32, i: u32) -> vec4<u32> {
    return textureLoad(maps, vec2<i32>(i32(i), i32(row)), 0);
}

fn load_a(x: u32, y: u32) -> vec3<u32> {
    return vec3<u32>(round(textureLoad(tex_a, vec2<i32>(i32(x), i32(y)), 0).rgb * 255.0));
}

fn load_b(x: u32, y: u32) -> vec3<u32> {
    return vec3<u32>(round(textureLoad(tex_b, vec2<i32>(i32(x), i32(y)), 0).rgb * 255.0));
}

// A conta bilinear de `scale_rows`: os quatro vizinhos com pesos de 0–256 e a
// cor multiplicada por `keep`.
fn mix4(t0: vec3<u32>, t1: vec3<u32>, b0: vec3<u32>, b1: vec3<u32>, fx: u32, fy: u32, keep: u32) -> vec4<f32> {
    let top = t0 * (256u - fx) + t1 * fx;
    let bot = b0 * (256u - fx) + b1 * fx;
    let v = (top * (256u - fy) + bot * fy) >> vec3<u32>(16u);
    let c = (v * keep) >> vec3<u32>(8u);
    return vec4<f32>(vec3<f32>(c) / 255.0, 1.0);
}

fn bilinear_a(col: vec4<u32>, row: vec4<u32>, keep: u32) -> vec4<f32> {
    return mix4(load_a(col.x, row.x), load_a(col.y, row.x), load_a(col.x, row.y), load_a(col.y, row.y), col.z, row.z, keep);
}

fn bilinear_b(col: vec4<u32>, row: vec4<u32>, keep: u32) -> vec4<f32> {
    return mix4(load_b(col.x, row.x), load_b(col.y, row.x), load_b(col.x, row.y), load_b(col.y, row.y), col.z, row.z, keep);
}

// A vertical: a faixa com o quadro inteiro por cima do fundo.
@fragment
fn fs_draw(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let x = u32(pos.x);
    let y = u32(pos.y);
    if params.band_rows > 0u && y >= params.band_y0 && y < params.band_y0 + params.band_rows {
        if x >= params.band_cols {
            return vec4<f32>(0.0);
        }
        return bilinear_a(map(2u, x), map(3u, y - params.band_y0), 256u);
    }
    if params.mode == 3u {
        let c = vec3<u32>(params.color & 255u, (params.color >> 8u) & 255u, (params.color >> 16u) & 255u);
        return vec4<f32>(vec3<f32>(c) / 255.0, 1.0);
    }
    if x >= params.bg_cols || y >= params.bg_rows {
        return vec4<f32>(0.0);
    }
    if params.mode == 0u {
        return bilinear_a(map(0u, x), map(1u, y), params.keep);
    }
    return bilinear_b(map(0u, x), map(1u, y), params.keep);
}

// A versão pequena: cada ponto é a média das amostras do bloco dele.
@fragment
fn fs_blocks(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = map(4u, u32(pos.x));
    let r = map(5u, u32(pos.y));
    var acc = vec3<u32>(0u);
    var n = 0u;
    for (var y = r.x; y < r.y; y += r.z) {
        for (var x = c.x; x < c.y; x += c.z) {
            acc += load_a(x, y);
            n += 1u;
        }
    }
    let avg = acc / vec3<u32>(max(n, 1u));
    return vec4<f32>(vec3<f32>(avg) / 255.0, 1.0);
}

// Caixa 3×3 com as bordas repetidas (a `box3` do processador).
@fragment
fn fs_box(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(tex_a));
    let x = i32(pos.x);
    let y = i32(pos.y);
    var acc = vec3<u32>(0u);
    for (var dy = -1; dy <= 1; dy++) {
        let yy = clamp(y + dy, 0, size.y - 1);
        for (var dx = -1; dx <= 1; dx++) {
            let xx = clamp(x + dx, 0, size.x - 1);
            acc += load_a(u32(xx), u32(yy));
        }
    }
    return vec4<f32>(vec3<f32>(acc / vec3<u32>(9u)) / 255.0, 1.0);
}
