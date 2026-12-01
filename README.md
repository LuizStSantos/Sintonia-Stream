# Sintonia Stream

Software de **produção de vídeo ao vivo** para Windows, macOS e Linux, feito em
**Rust + GStreamer**, com o layout clássico de switcher (Preview | transições |
Output, entradas embaixo) e a identidade visual do **Sintonia** — o mesmo tema,
fontes e ícone do Sintonia e do Sintonia Teleprompter.

![Sintonia Stream: Preview, transições, Output, entradas e mixer de áudio com loudness](docs/tela-principal.png)

## O que já faz (0.1)

- **Entradas de arquivo** — vídeo, imagem e áudio. Arraste para a janela ou use
  **Abrir arquivos** (`Ctrl+O`). Cada entrada mostra miniatura ao vivo, número, tempo
  restante, estado e medidor de áudio; play/pause, voltar ao início, seek e loop.
- **Câmeras e microfones ao vivo** — botão **Adicionar Entrada**, como no vMix:
  - **Câmera**: webcams USB, câmeras virtuais (OBS, NVIDIA Broadcast, Camo…) e placas
    de captura (Media Foundation/KS no Windows, AVFoundation no macOS, V4L2 no Linux);
  - **Blackmagic**: DeckLink, UltraStudio e Intensity, com o áudio SDI/HDMI embutido
    (precisa do driver *Blackmagic Desktop Video*);
  - **NDI**: fontes da rede, com áudio (precisa do *NDI Runtime/NDI Tools*);
  - **Microfone / Áudio**: entrada P2, microfone USB, placa de som (WASAPI, Core Audio,
    PulseAudio/PipeWire) e interfaces **ASIO**;
  - **Gerador**: barras de cor e tom de 1 kHz para testes.

  A lista acompanha o que é plugado/desplugado. A câmera pode usar o **áudio de outro
  dispositivo** (ex.: webcam + microfone P2) ou de uma **entrada de áudio** já
  adicionada (botão direito na câmera → *Áudio desta entrada*): o som passa a seguir
  o vídeo da câmera. Se o sinal cair, a entrada mostra o aviso e reconecta sozinha.
- **Preview / Output** — clique numa entrada para mandá-la ao **Preview** (verde);
  **Quick Play** faz a transição para o **Output** (vermelho) e os dois trocam de
  lugar, como num switcher profissional.
- **Transições** — Cut, Fade, Wipe, Slide e Zoom em 4 botões configuráveis
  (efeito + duração), **T-bar** para transição manual e **FTB** (Fade To Black).
- **Áudio** — mixer com Master e um canal por entrada (volume, **M**ute e
  **A**udio automático: a entrada só toca quando está no ar), minimizável numa
  coluna fina. Entradas de vídeo e áudio começam a tocar ao entrar no ar e pausam
  ao sair (auto play / auto pause).
- **Loudness do master** (ITU-R BS.1770) — padrões **EBU R128** (−23 LUFS),
  **ATSC A/85** (−24 LKFS), **Streaming** (−16 LUFS) ou personalizado; mede M/S/I,
  LRA e pico real, normaliza devagar e, se quiser, limita o pico real.
- **Ouvir no computador** — o master toca nos fones/caixas do PC (botão de fone no
  mixer; dispositivo em Configurações → Áudio).
- **Transmitir** — até **3 destinos ao mesmo tempo**, RTMP/RTMPS ou SRT, com
  atalhos para YouTube, Twitch e Facebook, qualidade própria por destino e
  **reconexão automática**. Botão dividido como no vMix: liga/desliga tudo, e a
  seta abre a lista de destinos. Encoder x264 (software) ou de hardware (NVENC,
  Quick Sync, VideoToolbox, Media Foundation, VA-API).
- **Gravar** — MP4, MKV ou MOV (H.264 + AAC), nome por modelo
  (`{data}`, `{hora}`, `{contador}`), divisão em arquivos de N minutos, gravar
  junto com a transmissão e aviso de pouco espaço em disco.
- **Tema escuro e claro** (menu Exibir), atalhos de teclado e diagnóstico do
  GStreamer (Ajuda → Diagnóstico).

![No ar: Transmitir ativo (1 de 3 destinos), Câmera 2 no Output e Câmera 1 de volta ao Preview](docs/tela-ao-vivo.png)

### Atalhos

| Tecla | Ação |
|---|---|
| `1` … `9` | Entrada N no Preview |
| `Espaço` | Quick Play |
| `Enter` | Cut |
| `F` | Fade To Black |
| `P` | Play/Pause da entrada no Preview |
| `Ctrl+O` (`Cmd+O` no macOS) | Abrir arquivos como entradas |
| `Ctrl+,` (`Cmd+,` no macOS) | Configurações |
| `F11` | Tela cheia |
| `Esc` | Fecha a janela aberta (como Cancelar) |
| Duplo clique no Preview | Quick Play |
| Botão direito numa entrada | Menu da entrada (Preview, Cut, loop, áudio, fechar) |

## Instalação

Baixe o pacote do seu sistema na página de **Releases**:

| Sistema | Pacote | GStreamer |
|---|---|---|
| Windows 10/11 | `sintonia-stream-X.Y.Z-windows-x64.zip` | **já incluso** (pasta portátil) |
| macOS 11+ (Intel e Apple Silicon) | `sintonia-stream-X.Y.Z-macos-universal.dmg` | instale o [runtime oficial](https://gstreamer.freedesktop.org/download/#macos) |
| Ubuntu/Debian | `sintonia-stream-X.Y.Z-linux-x64.deb` | instalado pelo `apt` junto |
| Outros Linux | `sintonia-stream-X.Y.Z-linux-x64.tar.gz` + `./instalar.sh` | pacotes `gstreamer1.0-plugins-{base,good,bad,ugly}` e `libav` |

## Desenvolvimento

```bash
# Linux (Ubuntu/Debian): GStreamer + bibliotecas da interface
./scripts/ci/instalar-gstreamer-linux.sh

cargo run -- -i video.mp4 -i logo.png --program 1 --preview 2   # abre já com entradas
./scripts/verificar.sh                                           # fmt + clippy + testes (igual ao CI)
./scripts/build-windows.sh                                       # .zip portátil do Windows a partir do Linux
```

macOS e Windows: veja `CONTRIBUTING.md` (scripts de instalação do GStreamer oficial).
Opções de linha de comando: `sintonia-stream --help`. Logs detalhados: `--log debug`
ou `SINTONIA_LOG=debug`.

### Organização

```
apps/sintonia-stream     executável (CLI, logs, janela)
crates/sintonia-core     tipos de domínio (sem GStreamer/egui)
crates/sintonia-mixer    Preview/Program, transições, áudio (sem GStreamer)
crates/sintonia-media    entradas (GStreamer)
crates/sintonia-output   stream RTMP/SRT e gravação (GStreamer)
crates/sintonia-engine   fachada usada pela interface
crates/sintonia-ui       interface egui com a identidade do Sintonia
.claude/agents           agentes de IA por área (arquitetura, entradas, mixer, saídas, interface, QA, release)
.github/workflows        CI (3 sistemas), Release e Versionar
docs/                    arquitetura e decisões (ADRs)
```

Detalhes em [`docs/ARQUITETURA.md`](docs/ARQUITETURA.md).

### Versões e releases

1. Commits e PRs em Conventional Commits (`feat:`, `fix:`…).
2. **Actions → Versionar → Run workflow** (patch / minor / major): sobe a versão,
   gera o `CHANGELOG.md`, cria a tag e dispara a **Release**.
3. A Release compila e publica os pacotes de Windows, macOS e Linux com
   `SHA256SUMS.txt` e as notas da versão.

## Licenças de terceiros

Fontes IBM Plex e Space Grotesk sob SIL Open Font License (`crates/sintonia-ui/assets/fonts`).
O GStreamer é LGPL; o pacote do Windows inclui plugins GPL (x264).
