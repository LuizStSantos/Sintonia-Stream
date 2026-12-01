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
| `crates/sintonia-ui/src/panels/inputs.rs` | `32632fe` | Caixas de entrada encolhem de 214 até 172 px para caber; abaixo de 214 o "Quick Play" vira "QP". | 2026-12-01 |
