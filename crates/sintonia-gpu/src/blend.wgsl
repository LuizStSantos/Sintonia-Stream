// Fade (dissolve cruzado) na placa de vídeo, igual ao do processador
// (`sintonia_mixer::compose::blend`): saída = (a·(256−w) + b·w) >> 8, em
// inteiros, para os dois caminhos darem o mesmo resultado ponto a ponto.

struct Params {
    // Peso de `b`, de 0 a 256.
    weight: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
}

@group(0) @binding(0) var tex_a: texture_2d<f32>;
@group(0) @binding(1) var tex_b: texture_2d<f32>;
@group(0) @binding(2) var<uniform> params: Params;

// Um triângulo que cobre a tela inteira.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let a = vec4<u32>(round(textureLoad(tex_a, p, 0) * 255.0));
    let b = vec4<u32>(round(textureLoad(tex_b, p, 0) * 255.0));
    let w = params.weight;
    let o = (a * (256u - w) + b * w) >> vec4<u32>(8u);
    return vec4<f32>(o) / 255.0;
}
