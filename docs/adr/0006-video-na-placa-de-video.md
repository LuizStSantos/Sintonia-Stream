# 0006 — Vídeo processado na placa de vídeo

**Situação.** Aceita: **opção A** (mixer na placa com `wgpu`), escolhida pelo usuário.
Fases 1, 2 (interface na placa), 3 (mixer na placa) e 4 entregues (ver "Andamento" no
fim).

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

## Andamento

- **Fase 1 — feita.** Crate `sintonia-gpu` (só `sintonia-core` + `wgpu`):
  - `scan()` lista as placas uma vez cada, pela melhor interface do sistema
    (Direct3D 12 › Vulkan no Windows, Metal no Mac, Vulkan no Linux; OpenGL só se as
    principais acharem apenas placa por software).
  - `choose()` aplica `GpuSettings` (`[gpu]` no `settings.toml`): automática (a mais
    forte que não seja por software), uma placa pelo nome (se sumir, vale a
    automática) ou só o processador.
  - `GpuBlender` faz o Fade num shader com a mesma conta inteira do
    `sintonia_mixer::compose::blend`; `self_test()` compara ponto a ponto (tolerância
    1, na prática 0) e mede os dois.
  - A engine lista e testa numa thread própria (`gpu_scan`, `gpu_self_test`,
    `gpu_status`); nada abre a placa antes de alguém pedir.
  - Configurações → Placa de vídeo: cartões de escolha, "Testar a placa" e o que já
    usa a placa (só os encoders, por enquanto).
  - Testes: `cargo test -p sintonia-gpu` (com `SINTONIA_GPU_OBRIGATORIA=1` falha sem
    placa; o CI do Linux roda com o llvmpipe/lavapipe do Mesa). Soak: etapa "Placa de
    vídeo" e passo na tela.
  - Nesta máquina de desenvolvimento (sem placa, OpenGL por software): Fade 1080p igual
    ao do processador (diferença 0).
  - Na GTX 1660 (Windows, Direct3D 12): Fade 1080p igual ao do processador; 7,04 ms
    por quadro na placa (quase tudo é enviar os dois quadros e ler o resultado de
    volta, esperando) contra 1,65 ms no processador. Confirma que só compensa levar o
    mixer inteiro para a placa (fases 3 e 4), não efeitos soltos com ida e volta.
- **Fase 2 — interface na placa, feita** (depois da 3 e da 4). A janela desenha na
  mesma placa do mixer e mostra o Preview e o Output direto das imagens dele, sem
  trazer cada quadro para a memória e mandar de volta (em 1080p, ~8 MB por monitor e
  por quadro em cada sentido).
  - Placa (`screen.rs`): `GpuScreen` guarda uma imagem fixa (Rgba8Unorm, o formato
    que o egui espera) para o Preview e outra para o Output. O `GpuCompositor` copia
    o monitor desenhado para ela dentro da placa (`Cmd::Screen`, logo onde estaria a
    leitura, antes de a próxima combinação reaproveitar as imagens de trabalho) e
    manda para ela o quadro que não passou pela placa (só quando muda). Só copia
    enquanto a janela olha (`watch` a cada pintura, vale 1 s): minimizada não custa.
    Quadro de outro tamanho fica de fora (`shows` falso) e a janela usa o da memória.
  - Quem quer o RGBA (`FrameJob::rgba_preview`/`rgba_program`): o mixer pede só se
    alguém leu há menos de 1 s (`Mixer::preview_frame`/`program_frame`: a janela no
    OpenGL, as miniaturas da vertical) ou se uma saída usa o Program em RGBA (sem YUV:
    gravação no processador, vertical; `ProgramSink::wants_video` tira as só de som,
    como o "Ouvir no computador"). Senão a placa não lê de volta e o quadro entregue é
    o último lido (o mesmo `Arc`: o mixer nem republica). A placa só deixa de ler com
    a janela olhando a tela dela — sem janela (testes, soak) tudo é lido como antes. A
    foto usa `Mixer::program_snapshot`, que espera um quadro lido de verdade (numa
    thread, até 1 s).
  - Engine (`engine/gpu.rs`): `open_screen_gpu` abre a placa da janela antes de ela
    aparecer (espera o driver) e chama `apply_gpu_mixer`, que passa a usar essa mesma
    placa (`GpuContext` é `Clone`: o mesmo `Device`) quando é a escolhida. `gpu_screen`
    só devolve as imagens se o mixer está desenhando nelas agora (caiu para o
    processador = `None`). A placa da janela não muda até reabrir o programa.
  - Interface: o eframe ganhou `wgpu_no_default_features` além do `glow`. `run` usa a
    `wgpu` com `WgpuSetup::Existing` (a mesma instância, placa, `Device` e fila do
    mixer; `AutoNoVsync`, como o OpenGL) quando `open_screen_gpu` abre; senão o OpenGL.
    `gpu_screen.rs` (o único arquivo da interface com tipos da `wgpu`, pelo
    `eframe::wgpu`) registra as duas imagens com `register_native_texture` e as solta
    quando o mixer troca. O `TextureCache` devolve `SizedTexture` (da placa ou da
    memória) para todos os desenhos.
  - Só Vulkan, Direct3D 12 e Metal (`GpuAdapter::draws_window`). Pelo OpenGL da
    `wgpu`, no Linux, o contexto EGL dividido entre a janela e a thread do mixer dá
    `BadAccess` e a `wgpu` entra em pânico (visto no llvmpipe): aí a janela fica no
    OpenGL de sempre. Se a janela não abrir na placa (`run` devolve erro com
    `on_gpu`), o programa reabre sozinho com `SINTONIA_INTERFACE=opengl`.
  - Configurações → Placa de vídeo: "Interface na placa de vídeo" (`GpuSettings::
    interface`, padrão ligado, vale ao reabrir) e a linha "Desenhar a interface" (na
    placa, com o Preview e o Output direto dela; na placa mas pela memória; no OpenGL).
  - Testes: no `sintonia-gpu`, a tela igual ao processador e a leitura pulada (o último
    quadro sai de novo) e o "Testar a placa" também confere a tela; no mixer, quem pede
    o RGBA. Soak da engine: etapa "Interface na placa" (a foto igual à tela, a cópia
    para quando a janela não olha). Soak da tela: a janela abre na lavapipe (Vulkan)
    e mostra o Preview e o Output direto da placa. Cores iguais ao OpenGL (diferença 0
    no Xvfb).
- **Fase 3 — mixer na placa, feita** (antes da 2, a pedido: a interface ficou no
  `glow`, recebendo os quadros prontos, até a fase 2).
  - `sintonia-mixer/src/compositor.rs`: o laço do mixer monta um `FrameJob` por quadro
    (Preview com as camadas só dele, fundo ou transição, camadas 1–4 com efeito e
    ponto, FTB, versões sem camadas pedidas pelas saídas) e um `Compositor` devolve os
    `FrameOutput`. `CpuCompositor` = `compose.rs` de sempre (`render_cpu` é a
    referência). O `sintonia-gpu` passa a depender do `sintonia-mixer` (para esses
    tipos); o mixer continua sem `wgpu`.
  - `GpuCompositor` (`sintonia-gpu/src/compositor.rs` + `compositor.wgsl`): um passo de
    shader por desenho, com as contas inteiras do processador; bordas, deslocamentos e
    pesos são calculados no processador do mesmo jeito (o zoom das camadas usa um mapa
    de colunas/linhas, para não depender da divisão da placa). Resultado igual ponto a
    ponto em todas as transições e efeitos (testes e `self_test_mixer`, diferença 0).
  - Não espera a placa: envia o quadro, devolve os que já voltaram (até 3 na placa;
    passou disso o quadro fica de fora; 2 s sem voltar nada = erro). O mixer guarda o
    áudio de cada quadro (`Pending`) até o vídeo chegar, então som e imagem saem juntos,
    1 quadro depois quando há desenho. Quadro sem nada para desenhar sai na hora, sem
    passar pela placa (o caso de uma câmera no ar sem camadas).
  - A placa não segura os quadros das câmeras (lembra deles por `Weak`): o buffer volta
    para a entrada na hora. Quadro que não mudou (logo, título parado) não sobe de novo.
  - Engine: `apply_gpu_mixer` abre a placa da escolha numa thread própria, ao iniciar e
    quando a escolha muda, e entrega com `Mixer::set_compositor`. Placa que não abre ou
    falha no ar → processador, sem parar; a página Placa de vídeo mostra onde o mixer
    está e por quê. Soak: etapa "Mixer na placa".
  - **YUV para as saídas** (feito): cada saída diz o formato que quer
    (`ProgramSink::wants_yuv` → `YuvFormat` = arranjo + matriz): **NV12** nos encoders,
    **UYVY** no NDI e no SDI de 8 bits e **v210** (10 bits) no SDI de 10 bits. O mixer
    pede essas combinações no `FrameJob::yuv` e a placa devolve também o YUV
    (`FrameOutput::yuv`, faixa limitada, cor do bloco = média dos pixels dele), igual
    byte a byte à referência `sintonia_core::yuv` (`YuvFrame::from_rgba`). Um passo por
    plano: `fs_y`/`fs_uv` (NV12), `fs_uyvy` (um ponto por par de pixels) e `fs_v210` (um
    ponto `Rgba32Uint` por grupo de 6 pixels, os 4 números de 32 bits do v210). O
    `OutputFeeder` manda o YUV com `colorimetry` e o `videoconvert` só passa adiante; sem
    ele (processador), manda RGBA como antes e os caps do `appsrc` trocam no meio sem
    parar. Com saída pedindo YUV, até a câmera sozinha no ar passa pela placa.
    Medido (Xeon 2,1 GHz, 1 núcleo, 1080p, por quadro e por saída): RGBA→NV12 6,5 ms,
    RGBA→UYVY 5,1 ms, **RGBA→v210 17,8 ms**; NV12/UYVY/v210 já prontos passam sem custo
    (UYVY→v210 ainda custaria 2 ms, por isso o v210 sai pronto da placa). A matriz é a da
    saída: encoders `YuvMatrix::for_height` (BT.709 também em 4K: o vídeo é SDR, e o 4K
    não é mais marcado como BT.2020); NDI a do GStreamer no tamanho do projeto
    (`gstreamer_default`); SDI a que a placa Blackmagic pede para o formato (SD BT.601, HD
    BT.709, 4K/8K BT.2020 — UYVY BT.709 → BT.2020 no processador custaria 3,7 ms). Os
    capsfilters fixam essa colorimetria: processador e placa dão a mesma cor.
  - Ainda no processador: interface (até a fase 2), saída vertical (passou para a placa
    depois, ver "Saída vertical na placa"), camadas Entrada do
    Composer e as saídas que levam uma entrada crua (NDI/SDI "Entrada", MultiCorder). Os
    ajustes de imagem da entrada e o desentrelaçamento (1080i) passaram para a placa na
    fase 4 parte 2.
- **Fase 4 parte 1 — entradas sobem no YUV de origem, feita.** A placa converte e
  encaixa; o processador não converte câmera nem vídeo no ar.
  - Medido antes (Xeon 2,1 GHz, 1 núcleo, 1080p, por quadro e por entrada, só o
    `videoconvert`/`videoscale`): UYVY→RGBA 2,7 ms, NV12→RGBA 3,8 ms, I420→RGBA 1,2 ms;
    720p I420 → RGBA 1080p (converter + escalar) 5,6 ms; 1080i UYVY desentrelaçar + RGBA
    6,2 ms (o desentrelaçar sozinho 0,8 ms). Era o que mais pesava com várias câmeras.
  - `sintonia_core::source_yuv`: `SourceYuv` guarda os planos como chegaram (**NV12,
    I420, UYVY, YUY2**), a matriz e a faixa das caps (sem elas, o padrão do GStreamer pela
    altura), o tamanho da origem e o encaixe no quadro do projeto (`Fit::inside`, igual
    ao `videoscale add-borders`, com o pixel não quadrado do SD). `to_rgba()` é a
    referência: centro do pixel, bilinear no Y e na cor, faixa e matriz exatas, preto
    nas tarjas. O caminho rápido do `videoconvert` fica alguns níveis abaixo nas cores
    fortes (branco Y 235 → 253; a conta exata dá 255).
  - `VideoFrame::from_yuv` (do tamanho do projeto): quem lê `data()` recebe o RGBA,
    calculado uma vez só (`OnceLock`) — monitor, ajuste de imagem, MultiCorder, Composer
    e o mixer no processador continuam funcionando sem mudar nada. A placa lê `yuv()`.
  - Quem precisa do RGBA avisa: `FrameSlot::latest()` marca a hora; `peek()` (o mixer)
    não. A entrada (`sintonia-media/src/branch.rs`) divide o vídeo num `tee` **antes** de
    converter: ramo RGBA (o de sempre), ramo YUV (`videoconvert` só passando adiante) e
    a miniatura (reduz e converte, a 10 fps). Uma sonda no `tee` decide por quadro: YUV
    quando o mixer está na placa (`SourceHandle::on_gpu`, avisado pelo mixer ao trocar o
    `Compositor` e quando a placa cai), a entrada não tem ajuste de imagem, o formato é
    um dos quatro e ninguém pediu RGBA dela nos últimos 2 s; senão RGBA. As sondas que
    descartam ficam na saída do `tee` (descartar na entrada de um elemento faz o
    GStreamer soltar de novo o quadro que o gstreamer-rs já soltou). Os dois `appsink`
    principais têm `async=false` (um deles fica sem quadro; o preroll é da miniatura).
    Imagem continua convertendo uma vez antes do `tee`.
  - Placa (`source.wgsl`): os planos sobem como texturas inteiras com o stride da origem
    (`R8Uint`/`Rg8Uint`/`Rgba8Uint`), e um passo no começo do quadro desenha o RGBA da
    entrada no lugar dela, com a mesma conta da referência (diferença ≤ 1). Preview e
    Program de uma entrada em YUV sozinha são sempre lidos da placa
    (`FrameJob::is_passthrough` não vale para elas). Origem maior que a imagem máxima da
    placa fica no processador.
  - Engine: `GpuStatus::video_inputs`/`inputs_on_gpu`; a página Placa de vídeo mostra
    "Câmeras e vídeos convertidos pela placa agora: N de M". Soak: na etapa "Mixer na
    placa", o VT (I420) vai ao ar, sobe em YUV e o Program mostra o VT.
  - Ficaram para a parte 2: o ajuste de imagem na placa e desentrelaçar na placa
    (feitos, abaixo) e 10 bits (P010/v210 de entrada).
- **Fase 4 parte 2 — ajustes de imagem da entrada na placa, feita.** Cor, chroma/luma
  key e posição (zoom, mover, girar, recortar, espelhar) da janela da entrada.
  - Medido antes (Xeon 2,1 GHz, 1 núcleo, 1080p, por quadro e por entrada, o
    `look::apply` no processador): só cor 42 ms, chroma key 44 ms, posição 64 ms, tudo
    junto 177 ms. Era de longe o que mais pesava: uma câmera com chroma key ocupava mais
    de um núcleo inteiro a 30 fps.
  - A conta saiu do `sintonia-mixer` para `sintonia_core::look::draw` (`apply` é a
    referência; `LookPlan` = as tabelas da cor, a direção da cor-chave, a rotação e o
    recorte, prontas para um quadro). O mixer reexporta `look::apply`.
  - `VideoFrame::adjusted(cru, ajustes)`: quadro com os ajustes por aplicar (o cru pode
    ser RGBA ou o YUV de origem). `look()`/`unadjusted()` para a placa; quem lê `data()`
    recebe o ajustado, calculado uma vez (`OnceLock`). `is_raw()` = YUV de origem ou
    ajustes por aplicar (o que a placa precisa desenhar).
  - `LookControl::main_frame(quadro, gpu)`: com o mixer na placa e ninguém pedindo o
    RGBA da entrada nos últimos 2 s (as mesmas regras do YUV), devolve o cru com os
    ajustes anotados; senão desenha ali, como antes. O redesenho ao mudar os ajustes
    (entrada pausada, imagem) segue igual. O mixer saindo da placa chama
    `mixer_left_gpu`: o último quadro é desenhado de novo numa thread à parte (a do
    mixer nunca faz a conta). A miniatura continua no processador (é pequena).
  - Entrada (`branch.rs`): o YUV de origem vai à placa mesmo com ajuste (a condição
    `look.is_neutral()` saiu); os ramos RGBA e YUV publicam por `publish_main`, que
    decide `gpu` pela mesma regra (`for_gpu`). Gerador, imagem, captura de tela e
    navegador (RGBA) também deixam o ajuste para a placa.
  - Placa (`look.wgsl`): o cru da entrada sobe (ou é convertido do YUV) numa imagem à
    parte do lugar dela, e um passo depois das conversões desenha o ajustado no lugar
    (`LookStage`: imagem crua, tabela da cor 256×1 e parâmetros). Mesma ordem e mesmos
    números do processador; no Mesa (llvmpipe) a diferença é 0 em todos os ajustes,
    sozinho no ar, no Preview e numa camada. A conta é em ponto flutuante, então outra
    placa pode arredondar 1 ou 2 diferente; o teste aceita até 2 (alfa e cor
    multiplicada pelo alfa) e alguns pontos na borda de um recorte girado.
  - A tela não faz a conta: `VideoFrame::prepare_rgba` calcula o RGBA de um quadro cru
    numa thread à parte e a textura (`textures.rs`) fica com a imagem anterior até ele
    ficar pronto. O redesenho de uma entrada pausada com a janela dela aberta (o
    operador mexendo nos ajustes) é feito no processador (`RGBA_HOLD`, agora no core).
  - "Testar a placa" passa a conferir também uma câmera em NV12 menor que o projeto e
    quatro ajustes (cor, chroma, luma, zoom espelhado): `SelfTestReport::look_diff`,
    tolerância `LOOK_TOLERANCE` = 2.
  - A página Placa de vídeo conta as entradas que a placa converte **e ajusta**
    ("Câmeras e vídeos que a placa converte e ajusta agora: N de M"). Soak: na etapa
    "Mixer na placa", o VT no ar ganha um ajuste (só o verde), continua contado como da
    placa e o Program sai sem vermelho nem azul.
- **Fase 4 parte 2 — desentrelaçar na placa, feita.** O quadro entrelaçado (1080i de
  placa de captura, arquivo entrelaçado) sobe inteiro, e a placa mostra um campo de
  cada vez.
  - Medido antes (Xeon 2,1 GHz, 1 núcleo, 1080i, por quadro, o `deinterlace` padrão:
    método `linear`, `fields=all`): UYVY 0,65 ms, I420 0,50 ms por campo de saída — uns
    2 a 4% de um núcleo por entrada 1080i29,97, mais a conversão do dobro de quadros
    (um por campo) no ramo RGBA. Pior que o custo: ao vivo (`appsink sync=false`) os
    dois campos desentrelaçados chegavam juntos e o mixer quase só via o segundo — a
    imagem andava a 30 e não a 60 campos por segundo.
  - Core (`source_yuv`): `Field` (`Top` = linhas pares, também nos planos de cor do
    4:2:0 entrelaçado) e `SourceYuv::with_field`/`field`. Com um campo à mostra, as
    linhas do outro são a média inteira, arredondada para cima, das vizinhas do mesmo
    plano (na borda, a única vizinha) — a conta do `linear` do GStreamer.
    `shown_luma`/`shown_chroma` são a referência e o `to_rgba` usa as duas.
  - Placa (`source.wgsl`): `field_rows` escolhe as linhas e `luma`/`chroma` fazem a
    média inteira antes da conversão; o campo vai em `chroma.z` dos parâmetros. O
    segundo campo divide os bytes do primeiro (`SourceYuv::bytes`), então os planos não
    sobem de novo: o lugar guarda um `Weak` dos bytes e só os parâmetros mudam; o
    `upload` prefere o lugar que já tem esses bytes. Diferença 0 no llvmpipe.
  - Entrada (`branch.rs`): o `deinterlace` saiu da cabeça (antes do `tee`) e ficou só
    onde vira RGBA no processador — no ramo principal (com outro teto de fps depois
    dele, ao vivo) e na miniatura, já reduzida (o `videoscale` mantém os campos
    separados) e com outro `videorate` de 10 fps depois. Sempre `fields=all`: com
    `fields=top` o `deinterlace` espera o quadro seguinte para soltar o primeiro, e a
    miniatura, que segura o preroll, recebe poucos quadros — a entrada não abria. O
    ramo YUV leva o quadro inteiro: `sample_to_yuv` (`util.rs`) diz o primeiro campo
    (`field-order` das caps, senão a marca TFF do buffer; `mixed` só desentrelaça o
    buffer marcado INTERLACED) e quando vem o segundo (meio quadro depois: a duração
    do buffer ou o fps). `interlace-mode=alternate`/`fields` (um campo por buffer) não
    vai pelo YUV.
  - `fields.rs` (`SecondField`): uma thread por entrada, criada no primeiro quadro
    entrelaçado, publica o mesmo quadro com o outro campo na hora dele.
    `FrameSlot::publish_after` só publica se nada chegou depois (a contagem sobe com o
    quadro trancado), então um campo velho nunca passa por cima de um quadro novo.
    Parado (preroll), só o primeiro campo.
  - Continua no processador: o desentrelaçar quando a entrada vai em RGBA (mixer no
    processador, janela da entrada aberta, MultiCorder, camada Entrada do Composer) e
    o da miniatura.
  - Engine: `GpuStatus::interlaced_on_gpu` (`SourceHandle::delivers_fields`); a página
    Placa de vídeo acrescenta "(N entrelaçados, desentrelaçados na placa)". "Testar a
    placa" confere uma placa de captura 1080i em UYVY nos dois campos. Soak: na etapa
    "Mixer na placa", um clipe entrelaçado vai ao ar, é contado como desentrelaçado na
    placa e o Program mostra a imagem.
- **Saída vertical 9:16 na placa, feita.** Os três modelos (Recorte, Fundo desfocado,
  Fundo da marca) são desenhados na placa e saem prontos para os encoders.
  - Medido antes (Xeon 2,1 GHz, 1 núcleo, 1080p → 1080×1920, por quadro, só o desenho
    em `sintonia_mixer::vertical::render`): Recorte 4,9 ms, Fundo desfocado 7,2 ms,
    Fundo da marca 2,5 ms — de 24% a 78% de um núcleo a 30 fps. Depois disso cada saída
    vertical ainda convertia o RGBA para NV12 no `videoconvert` (~6,5 ms por quadro no
    mesmo tamanho de 1080p).
  - Mixer (`vertical.rs`): o desenho virou plano + execução. `plan` faz as tabelas
    (`Plan`: `Backdrop` com `Scale`/`Blur` e a faixa do meio) e `draw` as executa; o
    `render` de antes é `plan` + `draw`, byte a byte igual ao antigo (540 casos
    conferidos contra a versão anterior). As tabelas são as mesmas na placa, então a
    placa dá o mesmo resultado ponto a ponto.
  - Pedido: o `ProgramSink` diz `vertical() -> Option<Arc<VerticalJob>>` (tamanho,
    ajustes, arte, formatos YUV das saídas, se quer RGBA inteiro e a prévia). Com o
    mixer na placa, o mixer põe `(máscara, pedido)` em `FrameJob.verticals` e não pede
    o RGBA dessa saída; a resposta volta em `FrameOutput.verticals` e chega ao sink em
    `ProgramTick.vertical` (`VerticalFrame`: RGBA, YUV, prévia). Se a placa não pôde
    (vertical maior que a textura, sem a imagem de trabalho, limite de 4 tamanhos), a
    máscara entra nas variantes RGBA e o barramento desenha no processador como antes;
    na queda da placa, `FrameJob::for_cpu` faz o mesmo.
  - Placa (`compositor/vertical.rs`, `vertical.wgsl`): por tamanho, uma imagem
    `Rgba8Unorm`, as tabelas numa textura `Rgba32Uint` (6 linhas: colunas/linhas do
    fundo, da faixa e os blocos do desfoque) e os parâmetros. O desfoque faz a média
    dos blocos (`fs_blocks`), duas caixas 3×3 (`fs_box`) e amplia (`fs_draw`), com a
    mesma conta inteira do processador. Depois o NV12 sai da imagem da vertical pelo
    mesmo caminho do Program (`Src::Vertical`), e a prévia 360×640 é outra imagem
    desenhada direto do quadro (não é reduzida da grande). A arte do Fundo da marca só
    sobe quando muda (`Weak` do quadro).
  - Engine (`engine/vertical.rs`): o `BusSink` monta o pedido com os ajustes, a arte e
    o formato de cada saída vertical (refeito quando algo muda; a thread do mixer só
    copia o `Arc`). Chegando `tick.vertical`, a thread `sintonia-vertical` só entrega:
    o NV12 a cada encoder, a prévia à tela; RGBA inteiro só com a tela cheia da
    vertical aberta ou com saída que não pede YUV. `GpuStatus::vertical_on_gpu` e a
    página Placa de vídeo dizem onde a vertical está sendo desenhada.
  - Testes: `vertical_matches_the_cpu` (12 ajustes, arte, camada; diferença 0 no
    llvmpipe), o "Testar a placa" com os três modelos, `vertical_drawn_on_the_gpu_records_standing_up`
    na engine e o soak `mixer_na_placa` passando pelos três modelos.
