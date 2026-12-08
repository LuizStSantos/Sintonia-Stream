# Notas verificadas

Fatos curtos, **conferidos no código**, que poupam investigação. Antes de confiar
numa nota, veja se o arquivo mudou desde o commit indicado (`git log -1 -- <arquivo>`).
Nada de segredos, arquivos inteiros, índices gerados ou logs longos aqui.

| Arquivo | Commit | Fato / comportamento | Verificado em |
|---|---|---|---|
| `crates/sintonia-core/src/audio.rs` | `32632fe` | `AudioRing::pull` só entrega depois de acumular um colchão de 60 ms; quem puxa tudo de uma vez recebe silêncio e nada é consumido. Puxe em blocos (o mixer usa 1 quadro). | 2026-12-01 |
| `crates/sintonia-media/src/file_input.rs` | `32632fe` | `play()` antes do preroll só marca `play_pending`; o PLAYING acontece no `AsyncDone`. Ir para PLAYING durante o preroll deixava o ramo de áudio sem base de tempo (som parava em 0,5 s). | 2026-12-01 |
| `crates/sintonia-media/src/file_input.rs` | `32632fe` | O estado segue `want_playing`: o PAUSED momentâneo do seek com flush (volta do loop) não aparece como pausa. | 2026-12-01 |
| `crates/sintonia-mixer/src/mixer.rs` | atual | Áudio compartilhado: `audio_links` (câmera → microfone) no mixer; o microfone soa no próprio canal com peso = soma do "no ar" das câmeras dele (máx. 1), então corte/Fade entre duas câmeras do mesmo microfone não derruba o som (teste `cameras_sharing_one_microphone_keep_audio_on_when_switching`). O antigo `AudioControls::routed` foi removido. | 2026-12-02 |
| `crates/sintonia-ui/src/panels/inputs.rs` | (este commit) | Caixas de entrada: 230 px, encolhem até 190 para caber; "Quick Play" ganha 1,5× a largura dos outros botões e vira "QP" só se não couber. | 2026-12-02 |
| `crates/sintonia-media/src/branch.rs` | (este commit) | `videoscale` com `add-borders` pinta bordas pretas **opacas** mesmo em RGBA; imagens usam `videoscale add-borders=false` + `videobox border-alpha=0` para bordas transparentes (logo PNG em overlay). | 2026-12-02 |
| `scripts/package/gstreamer_portatil.py` | atual | O zip do Windows só leva os plugins da lista `PLUGINS`. Faltavam `videobox` (fotos com outra proporção não abriam no Windows) e `multifile` (`splitmuxsink`, gravação dividida). Ao usar um elemento novo em `make("...")`, confira se o plugin dele está na lista; `videobox` e `splitmuxsink` agora estão nos elementos obrigatórios do Diagnóstico. Teste: `crates/sintonia-engine/tests/images.rs`. | 2026-12-02 |
| `crates/sintonia-ui/src/overlay/` | (este commit) | Janela egui redimensionável com colunas de largura "exata" cresce um pouco a cada quadro; deixe folga (espaçamentos + separadores) ao calcular a coluna do meio. | 2026-12-02 |
| `crates/sintonia-overlay/src/data.rs` | (este commit) | quick-xml ≥ 0.38 entrega `&amp;` como `Event::GeneralRef` separado; com `trim_text(true)` os espaços em volta somem ("A&B"). | 2026-12-02 |
| `crates/sintonia-output/src/pipeline.rs` | (este commit) | No Windows/macOS o AAC sai depois do 1º quadro de vídeo e o `mpegtsmux` (ao vivo) anunciava o programa só com H.264: o MediaMTX descartava o som ("undeclared track with PID 66"). `video_waits_for_audio` segura o vídeo até o 1º áudio codificado (máx. 2 s) nas transmissões RTMP/SRT. Achado pelo soak com MediaMTX. | 2026-12-08 |
| `crates/sintonia-media/src/browser.rs` | (este commit) | Entrada Navegador: página sem som deixava a imagem congelada no 1º quadro (o appsink de áudio da entrada segura o pipeline ao vivo). Enquanto não chega som por 250 ms (`SEM_SOM`), cada quadro de vídeo empurra o mesmo tempo em silêncio. O `videorate` do ramo exige framerate real nas caps e duração em cada buffer. | 2026-12-08 |
| `.github/workflows/navegador.yml` | (este commit) | Windows: o `bash` do Git traz um `link.exe` que esconde o linker do MSVC (cargo em `pwsh`); o cef-dll-sys compila o wrapper com CMake + **Ninja**. O `upload-artifact` perde a permissão de execução: dê `chmod 755` no `sintonia-navegador` depois de baixar. O libcef.so vem com 1,4 GB de símbolos (`strip` → ~285 MB). | 2026-12-08 |
