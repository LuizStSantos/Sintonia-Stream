# 0002 — Mixer próprio em vez do `compositor` do GStreamer

**Contexto.** Um switcher precisa adicionar/remover entradas no ar, pausar, buscar
e repetir cada entrada de forma independente, e ter Preview e Program com
transições controladas quadro a quadro (inclusive pela T-bar).

**Decisão.** Cada entrada roda num pipeline GStreamer próprio que só entrega o
último quadro/áudio; a composição acontece num mixer em Rust (`sintonia-mixer`)
com relógio próprio, que alimenta as saídas por `appsrc`.

**Consequências.**
- + Entradas isoladas: uma entrada com problema não derruba o Program.
- + Transições, T-bar, FTB e áudio "segue o vídeo" ficam simples e testáveis sem GStreamer.
- + Mesmo modelo de softwares como o vMix/OBS (motor de renderização próprio).
- − Composição em CPU (rayon). Para 4K/muitas camadas, o próximo passo é a GPU (wgpu)
  mantendo a mesma interface (`SourceHandle` → `ProgramTick`).
