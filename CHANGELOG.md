# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/); versões
seguem o [Versionamento Semântico](https://semver.org/lang/pt-BR/). As seções
novas são geradas pelo workflow **Versionar** a partir dos commits.

<!-- novas versões entram abaixo desta linha -->

## 0.2.0 — 2026-12-08

### Novidades

- Fontes do computador, formas e texto correndo no Composer
- Escolher a linha da fonte de dados direto, sem clicar na setinha

### Correções

- **release:** Versionar também atualiza o Cargo.lock do auxiliar do Navegador

### Documentação

- **ia:** A asserção do Metal no macOS não vem do encoder (os testes usam x264)
- **ia:** Mapa atualizado com o teste das fotos

### Testes

- **soak:** Navegador confere que o som da página chega à entrada
- **engine:** Mais folga para a foto de 12 MP abrir no macOS do CI

## 0.1.1 — 2026-12-08

### Correções

- **app:** Processo não fica aberto no Windows depois de fechar a janela

### Testes

- **media:** Áudio contínuo confere o total no ritmo real, não cada janela

### Build e CI

- Mostra o relatório de travamento do macOS quando um teste morre por sinal
- **deps:** Ureq 3.5.2 → 3.6.0

## 0.1.0 — 2026-12-08
**Primeira versão.** Switcher de vídeo ao vivo em Rust + GStreamer, no layout de
produção do vMix e com a identidade visual do Sintonia (temas escuro e claro).

- **Entradas**: arquivos de vídeo, imagem (qualquer tamanho e proporção) e áudio;
  câmeras USB/virtuais com tamanho, fps e formato escolhidos; **Blackmagic
  DeckLink** (formato e conexão); **NDI**; microfones e placas de som; captura de
  tela; streams **SRT, RTMP, HLS, RTSP, HTTP e UDP**; gerador; **Navegador**
  (Chromium embutido, Windows e Linux); som de outra entrada para qualquer entrada.
- **Caixa e configurações da entrada** no modelo do vMix: Mark In/Out, loop,
  categorias por cor, arrastar para reordenar, aba Áudio, e a **ação do clique**
  (Preview, Cut, Quick Play, efeito próprio ou Overlay 1–4).
- **Preview / Output**: Quick Play, Cut, 4 transições configuráveis, **T-bar**,
  **Fade To Black**, barra de tempo e áreas seguras.
- **Overlays 1–4** com qualquer entrada, trava de camada e **títulos** do
  Composer (camadas de texto, imagem e entrada; fontes de dados como Google
  Sheets; exportar/importar modelos).
- **Áudio**: mixer com Master e canal por entrada, "segue o vídeo", áudio
  compartilhado entre câmeras, **loudness** (EBU R128 e outros) com limitador,
  e retorno nos fones/caixas do computador.
- **Transmitir** para até 5 destinos (RTMP/RTMPS e SRT) com reconexão
  automática; **Gravar** em MP4, MKV ou MOV, com divisão de arquivos e gravação
  limpa (sem as camadas escolhidas); **MultiCorder** (cada entrada num arquivo);
  **Externa** por NDI e SDI.
- **Saída vertical 9:16** para redes sociais (prévia, gravação e destinos próprios).
- **PlayLists** com nome (respeitam o Mark In/Out), **Tela cheia** e **MultiView**.
- **Automação** "quando X, faça Y" (horários com fuso, entrada no ar, fim da
  gravação, copiar arquivos para pasta/NAS, trocar a tela cheia e mais).
- **Presets**: salvar e abrir a base do dia (entradas, overlays, PlayLists).
- **Controle remoto (API)**: HTTP/WebSocket próprio e compatibilidade com a API
  do vMix, com senha.
- Logs diários em arquivo e relatório de travamento.
- Pacotes: Windows portátil (.zip, GStreamer embutido), macOS (.dmg universal) e
  Linux (.deb e .tar.gz).
