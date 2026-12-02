# Notas verificadas

Fatos curtos, **conferidos no código**, que poupam investigação. Antes de confiar
numa nota, veja se o arquivo mudou desde o commit indicado (`git log -1 -- <arquivo>`).
Nada de segredos, arquivos inteiros, índices gerados ou logs longos aqui.

| Arquivo | Commit | Fato / comportamento | Verificado em |
|---|---|---|---|
| `crates/sintonia-core/src/audio.rs` | `32632fe` | `AudioRing::pull` só entrega depois de acumular um colchão de 60 ms; quem puxa tudo de uma vez recebe silêncio e nada é consumido. Puxe em blocos (o mixer usa 1 quadro). | 2026-12-01 |
| `crates/sintonia-media/src/file_input.rs` | `32632fe` | `play()` antes do preroll só marca `play_pending`; o PLAYING acontece no `AsyncDone`. Ir para PLAYING durante o preroll deixava o ramo de áudio sem base de tempo (som parava em 0,5 s). | 2026-12-01 |
| `crates/sintonia-media/src/file_input.rs` | `32632fe` | O estado segue `want_playing`: o PAUSED momentâneo do seek com flush (volta do loop) não aparece como pausa. | 2026-12-01 |
| `crates/sintonia-engine/src/engine.rs` | `32632fe` | Câmera usando áudio de outra entrada: o mixer recebe o vídeo da câmera com o `AudioRing` do microfone; o microfone fica `routed` e não é somado sozinho. | 2026-12-01 |
| `crates/sintonia-ui/src/panels/inputs.rs` | (este commit) | Caixas de entrada: 230 px, encolhem até 190 para caber; "Quick Play" ganha 1,5× a largura dos outros botões e vira "QP" só se não couber. | 2026-12-02 |
| `crates/sintonia-media/src/branch.rs` | (este commit) | `videoscale` com `add-borders` pinta bordas pretas **opacas** mesmo em RGBA; imagens usam `videoscale add-borders=false` + `videobox border-alpha=0` para bordas transparentes (logo PNG em overlay). | 2026-12-02 |
| `crates/sintonia-ui/src/overlay/` | (este commit) | Janela egui redimensionável com colunas de largura "exata" cresce um pouco a cada quadro; deixe folga (espaçamentos + separadores) ao calcular a coluna do meio. | 2026-12-02 |
| `crates/sintonia-overlay/src/data.rs` | (este commit) | quick-xml ≥ 0.38 entrega `&amp;` como `Event::GeneralRef` separado; com `trim_text(true)` os espaços em volta somem ("A&B"). | 2026-12-02 |
