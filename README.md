<div align="center">

<img src="assets/icons/icone-256.png" width="112" alt="Ícone do Sintonia Stream">

# Sintonia Stream

**Switcher de vídeo ao vivo para Windows, macOS e Linux.**<br>
Câmeras, VTs, títulos e áudio no layout clássico de produção — transmita, grave e mande
para o telão, tudo em português.

[![CI](https://github.com/LuizStSantos/Sintonia-Stream/actions/workflows/ci.yml/badge.svg)](https://github.com/LuizStSantos/Sintonia-Stream/actions/workflows/ci.yml)
[![Versão](https://img.shields.io/github/v/release/LuizStSantos/Sintonia-Stream?label=vers%C3%A3o&color=E4372B)](https://github.com/LuizStSantos/Sintonia-Stream/releases/latest)
![Sistemas](https://img.shields.io/badge/Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-262a33)
![Feito com](https://img.shields.io/badge/Rust%20%2B%20GStreamer-262a33)

[**Baixar**](https://github.com/LuizStSantos/Sintonia-Stream/releases/latest) ·
[Guia de uso](docs/GUIA.md) ·
[Controle remoto (API)](docs/API.md) ·
[Arquitetura](docs/ARQUITETURA.md)

</div>

<br>

![Sintonia Stream no ar: Câmera 2 no Preview, Câmera 1 no Output com o terço inferior e a logo, gravando, e o mixer de áudio com loudness](docs/imagens/tela-principal.png)

## Por que o Sintonia Stream

- **O layout que o operador já conhece.** Preview, coluna de transições e Output em cima,
  entradas e mixer embaixo, como num switcher profissional (no modelo do vMix): quem já
  operou um, opera este sem treinamento.
- **Feito para quem produz no Brasil.** Toda a interface, os avisos e o manual em
  português; relógios por fuso, padrões de loudness das plataformas e modelos de título
  prontos.
- **Leve na máquina.** O mixer, a conversão das câmeras, o desentrelaçamento e a própria
  tela trabalham na placa de vídeo, e a transmissão usa o encoder da placa (NVENC, Quick
  Sync, AMF ou VideoToolbox).
- **Feito para ficar horas no ar.** Entradas que caem voltam sozinhas, a transmissão
  reconecta, e todo domingo um teste de resistência liga tudo ao mesmo tempo por 30
  minutos em Linux e Windows.

## Recursos

| Área | O que faz |
|---|---|
| **Entradas** | Vídeos, imagens e áudio · webcams e câmeras virtuais · Blackmagic (DeckLink, UltraStudio, Intensity) · NDI · SRT, RTMP, RTSP, HLS e UDP · microfones, placas de som e ASIO · tela do computador · páginas da internet (navegador embutido) · gerador de barras e tom |
| **Produção** | Preview e Output com Quick Play e Cut · Fade, Wipe, Slide e Zoom · T-bar · Fade To Black · 4 camadas de overlay · PlayLists com nome · Mark In/Out · áreas seguras · até 4 relógios por fuso |
| **Gráficos** | Composer de títulos com camadas de texto, imagem, forma, relógio e câmera, animações de entrada e saída e texto correndo · fontes de dados (CSV, planilha do Google) ligadas aos textos |
| **Áudio** | Mixer por entrada com mudo e áudio automático · loudness do master (EBU R128, −16 LUFS para streaming) com limitador de pico · várias câmeras com o mesmo microfone · ouvir no fone do computador |
| **Saídas** | Transmissão para até 5 destinos ao mesmo tempo (RTMP, RTMPS e SRT) com reconexão · gravação em MP4, MKV ou MOV · saída vertical 9:16 para as redes · NDI e SDI · MultiCorder (cada câmera num arquivo) · tela cheia e MultiView |
| **Automação** | Regras "quando X, faça Y" (horário, entrada no ar, fim da gravação…) · controle remoto por HTTP e WebSocket, compatível com a API do vMix (web, XML e TCP) |
| **Projeto do dia** | Presets guardam tudo num arquivo `.sintonia`: entradas, títulos, PlayLists, automação, destinos e formato do vídeo — a chave de transmissão nunca vai junto |
| **Desempenho** | Mixer, conversão de cor, ajustes de imagem, desentrelaçamento e saída vertical 9:16 na placa de vídeo, com reserva automática no processador · encoders de hardware |

O passo a passo de cada recurso está no **[Guia de uso](docs/GUIA.md)**.

## Telas

| ![Composer: o modelo Terço inferior com as camadas e as propriedades](docs/imagens/composer.png) | ![Saída vertical 9:16 ao lado do Output](docs/imagens/tela-vertical.png) |
|:---:|:---:|
| **Composer** — títulos com camadas, animação e dados | **Saída vertical 9:16** — a versão em pé acompanha cada corte |
| ![Adicionar Entrada: os modelos de título](docs/imagens/adicionar-entrada.png) | ![O Sintonia Stream no tema claro](docs/imagens/tela-tema-claro.png) |
| **Adicionar Entrada** — de arquivos a câmeras, NDI, streams e títulos | **Tema claro** — para estúdios iluminados |

## Baixar e instalar

Baixe o pacote do seu sistema na página de
**[Releases](https://github.com/LuizStSantos/Sintonia-Stream/releases/latest)**:

| Sistema | Pacote | GStreamer |
|---|---|---|
| Windows 10/11 | `sintonia-stream-X.Y.Z-windows-x64.zip` | **já incluso** (pasta portátil, é só descompactar) |
| macOS 11+ (Intel e Apple Silicon) | `sintonia-stream-X.Y.Z-macos-universal.dmg` | instale o [runtime oficial](https://gstreamer.freedesktop.org/download/#macos) |
| Ubuntu/Debian | `sintonia-stream-X.Y.Z-linux-x64.deb` | instalado pelo `apt` junto |
| Outros Linux | `sintonia-stream-X.Y.Z-linux-x64.tar.gz` + `./instalar.sh` | pacotes `gstreamer1.0-plugins-{base,good,bad,ugly}` e `libav` |

No Windows, se aparecer "O Windows protegeu o computador", clique em **Mais informações →
Executar assim mesmo**. Blackmagic e NDI usam os drivers dos fabricantes (*Desktop Video* e
*NDI Tools*). O navegador embutido vai junto no Windows e no Linux (no macOS, ainda não).

## Primeiros passos

1. **Abra o programa** e escolha o formato do projeto (ex.: 1080p 29,97). Dá para mudar
   depois em *Configurações → Vídeo*.
2. **Adicione as entradas** pelo botão **Adicionar Entrada** ou arrastando arquivos para a
   janela: câmeras, VTs, imagens, microfones e títulos.
3. **Monte o programa**: clique numa entrada para mandá-la ao **Preview** e use **Quick
   Play** (`Espaço`) ou **Cut** (`Enter`) para levá-la ao **Output**.
4. **Vá ao ar**: na engrenagem ao lado de **Transmitir**, cadastre os destinos (servidor e
   chave) e clique em **Transmitir**. **Gravar** grava ao mesmo tempo.
5. **Guarde a produção**: *Presets → Salvar preset* (`Ctrl+S`). Na próxima vez, *Abrir
   preset* recria tudo.

| Tecla | Ação | Tecla | Ação |
|---|---|---|---|
| `1` … `9` | Entrada no Preview | `F` | Fade To Black |
| `Espaço` | Quick Play | `P` | Tocar/pausar o Preview |
| `Enter` | Cut | `Ctrl+S` | Salvar preset |

Todos os atalhos estão no [Guia de uso](docs/GUIA.md#atalhos) e em *Configurações → Atalhos*.

## Documentação

| Documento | Para quê |
|---|---|
| [Guia de uso](docs/GUIA.md) | Tudo o que o programa faz, área por área, com os atalhos |
| [Controle remoto (API)](docs/API.md) | Comandos por HTTP/WebSocket e a compatibilidade com o vMix |
| [Arquitetura](docs/ARQUITETURA.md) | Como o programa é dividido e por onde passa o vídeo |
| [Decisões (ADRs)](docs/adr/) | Por que cada escolha grande foi feita |
| [Como contribuir](CONTRIBUTING.md) | Ambiente, testes, soak e regras do projeto |
| [Novidades](CHANGELOG.md) | O que mudou em cada versão |

## Desenvolvimento

```bash
# Linux (Ubuntu/Debian): GStreamer + bibliotecas da interface
./scripts/ci/instalar-gstreamer-linux.sh

cargo run -- -i video.mp4 -i logo.png --program 1 --preview 2  # abre já com entradas
cargo run -- --preset "Culto de domingo.sintonia"              # abre já com um preset
./scripts/verificar.sh                                         # fmt + clippy + testes (igual ao CI)
./scripts/build-windows.sh                                     # .zip portátil do Windows a partir do Linux
./scripts/soak/interface.sh 5                                  # soak da tela (Xvfb)
./scripts/soak/mediamtx.sh /tmp/mediamtx                       # servidor MediaMTX para o soak transmitir
./scripts/prints/readme.sh                                     # refaz os prints deste README (Xvfb)

# soak da engine (tudo em rodadas)
SINTONIA_SOAK_MINUTOS=5 cargo test -p sintonia-engine --release --test soak -- --ignored --nocapture
```

macOS e Windows: veja o [`CONTRIBUTING.md`](CONTRIBUTING.md) (scripts de instalação do
GStreamer oficial). Opções de linha de comando: `sintonia-stream --help`. Logs
detalhados: `--log debug` ou `SINTONIA_LOG=debug`.

<details>
<summary><b>Navegador embutido (auxiliar CEF)</b></summary>

O auxiliar `apps/sintonia-navegador` é um workspace à parte (Chromium via CEF, ~500 MB de
download; ver [ADR 0005](docs/adr/0005-entrada-navegador.md)). Para testar no Linux:

```bash
cd apps/sintonia-navegador && CEF_PATH=~/.cache/sintonia-cef cargo build --release
python3 ../../scripts/package/navegador.py ~/.cache/sintonia-cef target/release/sintonia-navegador /tmp/navegador
SINTONIA_NAVEGADOR=/tmp/navegador/sintonia-navegador cargo run    # (na raiz) usa esse auxiliar
```

O workflow *Navegador* compila o auxiliar de Windows e Linux; o `build-windows.sh` inclui
a pasta se `SINTONIA_NAVEGADOR_WINDOWS` apontar para ela (artefato `navegador-Windows` do
workflow).

</details>

<details>
<summary><b>Soak (teste de resistência)</b></summary>

O workflow *Soak* roda todo domingo (e sob demanda) o programa ligado usando tudo ao mesmo
tempo por 30 min, em Linux e Windows, e reprova se algo travar, falhar ou vazar memória.
As transmissões vão para um servidor **MediaMTX** de verdade (RTMP, SRT e vertical juntos,
retorno pelas entradas RTMP e RTSP e reconexão quando o servidor derruba). Todo recurso
novo ganha uma etapa nele (ver [`CONTRIBUTING.md`](CONTRIBUTING.md)).

</details>

<details>
<summary><b>Organização do código</b></summary>

```
apps/sintonia-stream     executável (CLI, logs, janela)
crates/sintonia-core     tipos de domínio (sem GStreamer/egui)
crates/sintonia-mixer    Preview/Program, transições, áudio (sem GStreamer)
crates/sintonia-media    entradas (GStreamer)
crates/sintonia-output   stream RTMP/SRT e gravação (GStreamer)
crates/sintonia-overlay  títulos (modelos do Composer) e fontes de dados
crates/sintonia-engine   fachada usada pela interface; automação
crates/sintonia-api      API de controle remoto (HTTP/WebSocket e formato do vMix)
crates/sintonia-gpu      placa de vídeo (wgpu): mixer na placa e imagens da tela
crates/sintonia-ui       interface egui com a identidade do Sintonia
apps/sintonia-navegador  auxiliar da entrada Navegador (Chromium/CEF; workspace à parte)
.claude/agents           agentes de IA por área (arquitetura, entradas, mixer, saídas,
                         interface, desempenho, QA, release, documentação e README)
.github/workflows        CI (3 sistemas), Soak, Navegador, Release e Versionar
docs/                    guia de uso, API, arquitetura, decisões (ADRs) e prints
scripts/                 verificação, instalação, empacotamento, soak e prints
```

Detalhes em [`docs/ARQUITETURA.md`](docs/ARQUITETURA.md).

</details>

### Versões e releases

1. Commits e PRs em Conventional Commits (`feat:`, `fix:`…).
2. **Actions → Versionar → Run workflow** (patch / minor / major): sobe a versão, gera o
   `CHANGELOG.md`, cria a tag e dispara a **Release**.
3. A Release compila e publica os pacotes de Windows, macOS e Linux com `SHA256SUMS.txt` e
   as notas da versão.

## Licenças de terceiros

Fontes IBM Plex e Space Grotesk sob SIL Open Font License (`crates/sintonia-ui/assets/fonts`).
O GStreamer é LGPL; o pacote do Windows inclui plugins GPL (x264). O navegador embutido usa
o CEF (BSD) e o Chromium; as licenças vão junto em `navegador/CREDITS.html`.

<div align="center">
<br>
<sub>Feito por Luiz Stormorwski dos Santos · parte da família <b>Sintonia</b>, com o Sintonia Teleprompter</sub>
</div>
