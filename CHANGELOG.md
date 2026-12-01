# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/); versões
seguem o [Versionamento Semântico](https://semver.org/lang/pt-BR/). As seções
novas são geradas pelo workflow **Versionar** a partir dos commits.

<!-- novas versões entram abaixo desta linha -->

## 0.1.0 — 2026-12-01
- **Primeira versão.** Workspace Rust + GStreamer com crates separadas
  (`core`, `mixer`, `media`, `output`, `engine`, `ui`) e o app `sintonia-stream`.
- **Entradas de arquivo**: vídeo, imagem e áudio (arrastar e soltar ou
  "Adicionar Entrada"), com miniatura, play/pause, seek, loop e medidor de áudio.
- **Preview / Output** no estilo de switcher: Quick Play, Cut, 4 transições
  configuráveis (Fade, Wipe, Slide, Zoom), **T-bar** e **Fade To Black**.
- **Áudio**: mixer com Master e um canal por entrada, volume, mute e
  "áudio automático" (segue o vídeo); auto play/pause ao entrar/sair do ar.
- **Transmitir**: até 3 destinos simultâneos (RTMP/RTMPS e SRT; atalhos para
  YouTube, Twitch e Facebook) com encoder de software (x264) ou hardware
  (NVENC, Quick Sync, VideoToolbox, Media Foundation, VA-API).
- **Gravar**: MP4, MKV ou MOV (H.264 + AAC).
- **Identidade visual do Sintonia**: cores, fontes (Space Grotesk, IBM Plex),
  ícone e tema claro/escuro iguais aos do Sintonia e do Sintonia Teleprompter.
- CI para Linux, Windows e macOS; workflows de Release (pacotes dos 3
  sistemas) e de Versionamento (SemVer + CHANGELOG automático).
