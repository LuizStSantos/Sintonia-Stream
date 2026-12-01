# 0001 — Rust + GStreamer

**Contexto.** Precisamos de um switcher ao vivo que rode em Windows, macOS e Linux,
decodifique praticamente qualquer formato, use encoders de hardware e transmita
(RTMP/SRT) com estabilidade de horas.

**Decisão.** Rust para a aplicação (segurança de memória, desempenho, threads sem
data races) e GStreamer 1.20+ via `gstreamer-rs` para tudo que é mídia
(decodificação, encoders, muxers, protocolos).

**Consequências.**
- + Um código só para os três sistemas; acesso a NVENC/QuickSync/VideoToolbox/MF/VA.
- + Mesma stack do Sintonia Teleprompter (Rust + egui).
- − O runtime do GStreamer precisa ir junto (Windows: zip portátil; macOS:
  framework instalado; Linux: dependências do apt).
