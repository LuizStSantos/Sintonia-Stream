# 0006 — Vídeo processado na placa de vídeo (proposta)

**Situação.** Proposta, esperando a escolha do usuário entre as opções A, B e C.

**Contexto.** Num projeto real (3 câmeras DeckLink 1080p29,97, 1 NDI, transmissão
1080p, saída SDI) o Sintonia usou 70% do processador e o vMix 7%. A maior parte da
diferença é o encoder: lá a transmissão usa o NVENC da placa; aqui estava no x264
(isso já tem botão: Configurações → Saídas e encoders → "Usar a placa de vídeo em
tudo"). O resto vem de onde cada um trata a imagem. O vMix usa a placa de vídeo para
"todo o processamento de vídeo de entrada e saída" e o processador só para codificar.
Aqui tudo é feito no processador, quadro a quadro, em RGBA de tamanho cheio:

| Etapa (1080p30, por quadro) | Onde está | Custo medido (1 núcleo) |
|---|---|---|
| Converter cada câmera/NDI para RGBA (`videoconvert`) | `sintonia-media/src/branch.rs` | ~9–15% por entrada |
| Mixer: transições, overlays 1–4, FTB, chroma key, cor, saída vertical | `sintonia-mixer` | ~3,5% sem nada; sobe com cada camada |
| Converter o Output para o encoder (RGBA→NV12/I420) | `sintonia-output/src/pipeline.rs` | ~10% por saída |
| Converter para SDI/NDI (RGBA→UYVY) | idem | ~11% por saída |
| Mostrar Preview/Output/miniaturas na interface (cópia + envio para a placa) | `sintonia-ui/src/textures.rs` | ~10–25% (estimado) |

No projeto acima isso dá perto de **um núcleo inteiro** só para mexer na imagem. A
captura da DeckLink e a decodificação do NDI continuam no processador em qualquer
opção, como no vMix.

## Opções

**A — Mixer na placa de vídeo com `wgpu` (recomendada, é o jeito do vMix).**
`wgpu` é a biblioteca de gráficos do Rust: usa Direct3D 12/Vulkan no Windows, Metal
no Mac e Vulkan/OpenGL no Linux, sem `unsafe` no nosso código.
- Cada entrada sobe para a placa **no formato de origem** (UYVY, v210, NV12, I420,
  BGRA, metade do tamanho do RGBA) e a placa converte, desentrelaça e aplica cor,
  chroma key e posição.
- A placa faz a mistura: corte, Fade/Wipe/Slide/Zoom, overlays 1–4, FTB, saída
  vertical com desfoque, MultiView.
- A interface passa a desenhar com `wgpu` na **mesma placa** (eframe com
  `WgpuSetup::Existing`) e mostra Preview, Output e miniaturas direto da placa,
  sem cópia (`register_native_texture`). O vsync fica desligado como hoje
  (`PresentMode::AutoNoVsync`), porque com ele o Preview travava quando outra janela
  ficava por cima.
- Cada saída recebe da placa o quadro **já no formato dela**: NV12 para o encoder,
  UYVY/v210 para SDI e NDI. A leitura é assíncrona, com 1 quadro de atraso, e a
  thread do mixer não espera.
- **O processador continua como reserva.** Sem placa compatível, com falha da placa
  ou nos testes, tudo volta sozinho para o caminho atual. Em Configurações aparece
  "Placa de vídeo", como o "Graphics Adapter" do vMix: escolher a placa (no notebook
  com Intel e NVIDIA, a NVIDIA por padrão) ou "Processador".
- Estimativa (sem placa de vídeo nesta máquina, a confirmar no seu PC): a imagem
  passa de cerca de 1 núcleo para 0,1–0,2 núcleo. O que sobra é copiar os quadros de
  entrada para a placa e ler de volta só o das saídas.

**B — Só Windows, com os elementos D3D11 do GStreamer.** O `d3d11convert` converte as
entradas e saídas na placa, e o `nvd3d11h264enc` lê direto da memória da placa.
- Dá menos código.
- Ganha só nas conversões: a mistura e a interface continuam no processador.
- Mac e Linux ficam de fora.

**C — Só ajustes no processador.** As entradas que não estão no Preview, no Output ou
num overlay passam a converter devagar (5 fps); as prévias da interface passam a usar
um tamanho menor.
- É rápido e de baixo risco.
- Ganho estimado: 20–30% do trabalho de imagem.
- Fica longe do vMix, e esse trabalho seria jogado fora se depois for feita a A.

## Plano da opção A (cada fase sai numa versão, medida antes e depois)

1. **Base.** Crate novo `sintonia-gpu` (depende só de `sintonia-core` e `wgpu`) com:
   - a escolha da placa;
   - a página "Placa de vídeo" em Configurações;
   - teste que compara o resultado da placa com o do processador, ponto a ponto, com
     tolerância. O CI roda com placa por software (lavapipe no Linux, WARP no Windows).
2. **Interface na placa.** O eframe troca `glow` por `wgpu`, na mesma placa do mixer;
   Preview, Output e miniaturas viram texturas. Esta fase também prova a `wgpu` no seu
   Windows/GTX 1660 antes das fases grandes: vsync, tela cheia, vários monitores.
3. **Mixer na placa.**
   - Cada efeito do `sintonia-mixer` vira um shader: transições, overlays, FTB, look
     (cor, chroma, posição), vertical e MultiView.
   - O Program sai da placa em NV12/UYVY para as saídas.
   - O caminho no processador continua como reserva, e os mesmos testes rodam nos
     dois.
4. **Entradas sobem no formato de origem.** O `videoconvert` sai das entradas; a
   placa converte e desentrelaça (1080i).
5. Depois, se valer a pena: o encoder ler direto da placa no Windows (D3D11 com o
   GStreamer). Isso exige ponte entre bibliotecas, com nova decisão sobre `unsafe`.

**Regras que continuam valendo.**
- `sintonia-core` e `sintonia-mixer` sem GStreamer e sem egui.
- A `wgpu` fica no `sintonia-gpu`, e o mixer usa um `Compositor` (processador ou
  placa) escolhido pela engine.
- Sem `unsafe`.
- A thread do mixer nunca espera a placa: envia o trabalho e pega o resultado no
  quadro seguinte.
- Encoders recebem 4:2:0.
- Cada fase ganha uma etapa no soak, rodando nos dois modos.

**Riscos.**
- Placas e drivers antigos: daí a reserva automática e a escolha manual.
- +1 quadro de atraso nas saídas.
- Trabalho grande: as fases 2 a 4 são semanas, e a economia grande só chega com a 3
  e a 4.
- Testes visuais: cada transição precisa sair igual nos dois caminhos.
