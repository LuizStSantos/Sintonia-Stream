# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/); versões
seguem o [Versionamento Semântico](https://semver.org/lang/pt-BR/). As seções
novas são geradas pelo workflow **Versionar** a partir dos commits.

<!-- novas versões entram abaixo desta linha -->

## 0.4.2 — 2027-01-02

### Correções

- **media:** NDI não cai com a fonte parada; senha da transmissão fora do log

## 0.4.1 — 2026-12-26

### Correções

- **release:** Cargo.lock do auxiliar do navegador com as dependências do sintonia-core
- **release:** Disco do Mac não enche mais antes do .dmg
- **release:** .dmg com tamanho explícito no hdiutil
- **media:** Foto decodifica no processador, nunca no decodificador de hardware
- **media:** Fim antigo na fila do bus não encerra mais a entrada
- **engine:** Vertical da placa não grava preto no começo

### Desempenho

- **gpu:** Saída vertical 9:16 desenhada na placa de vídeo

## 0.4.0 — 2026-12-26

### Novidades

- Automação liga/desliga o Ouvir no computador; Sobre com autor e GitHub; selos do Output no título
- Mixer de áudio com caixas de tamanho fixo (como no vMix)
- Placa de vídeo para codificar num clique e entradas ao vivo convertidas só no fps do projeto
- Escolher a placa de vídeo e testar o Fade na placa (ADR 0006, fase 1)
- Botões do player do mesmo tamanho e Áreas seguras com setinha
- X das janelas pergunta antes de perder mudanças, divisória do mixer e ajustes da revisão
- Mixer na placa de vídeo (fase 3 do ADR 0006)
- Placa de vídeo entrega o Program em NV12 para transmissão e gravação
- Placa de vídeo entrega UYVY e v210 para as saídas NDI e SDI
- Entradas sobem em YUV e a placa converte e escala (fase 4)
- Ajustes de imagem das entradas na placa (fase 4)
- Desentrelaçar as entradas na placa (fase 4)
- Interface na placa de vídeo (fase 2)

### Correções

- Janelas não descem mais ao trocar de aba (Adicionar Entrada: Arquivo ↔ NDI)
- Revisão da interface — tema claro, Esc, menus longos e textos para qualquer emissora
- Blackmagic pela aba Câmera (KS) no Windows abre a imagem
- NDI não congela mais e Composer com entradas pesa 13× menos
- Pausar no meio de um seek para mesmo o vídeo

### Documentação

- ADR 0006 (proposta) — vídeo processado na placa de vídeo
- Resultado do teste da placa na GTX 1660 (Fade igual, tempo da ida e volta)
- Atualiza o mapa do repositório
- README novo com prints, guia de uso e agentes de documentação

### Testes

- Testes do mixer na placa estáveis no CI lento (Windows/macOS)
- Caminho da gravação como propriedade no teste do NV12 (Windows)
- Câmera no ar nos testes que gravam o Output (macOS)
- Ritmo dos campos do entrelaçado medido em até 3 janelas
- Testes de tempo do CI sem depender de temporizador e carga

### Build e CI

- **deps:** Egui/eframe 0.38.1, serde, serde_json, chrono, tracing e ab_glyph

### Manutenção

- Tira a saída do soak da tela do repositório

## 0.3.0 — 2026-12-14

### Novidades

- Tela cheia abre sozinha no monitor escolhido (Configurações → Tela cheia)
- Saída Externa com várias saídas SDI, formato da Blackmagic (4K, 10 bits) e fonte por saída
- Várias saídas NDI na Externa com fonte e qualidade; qualidade da entrada NDI
- Saída Externa em lista + detalhe, no molde da Transmissão
- Automação e API ligam/desligam uma saída externa pelo nome
- Composer ajusta a imagem escolhida (do tamanho do projeto ocupa a tela)
- Composer lista cada estilo das fontes do computador (Gotham Bold, Thin…)
- Divisória arrastável entre o Preview/Output e as entradas
- Primeira vez pergunta o formato do projeto e "Reabrir agora" ao trocar o formato
- Composer toca a animação na tela e liga campos a uma fonte de dados
- Coluna central esconde as transições 4→1 ao encolher em vez de apertar
- Composer com desfazer e refazer (Ctrl+Z, Ctrl+Shift+Z/Ctrl+Y)
- Automação chama a API de outro programa (POST/GET/PUT/DELETE)

### Correções

- Monitores de dispositivos ligados e desligados um por vez
- Monitor de dispositivos só desliga depois de terminar de ligar
- Caixa Adicionar Entrada não pula ao escolher uma câmera
- Planilha com abas, cabeçalho certo, ▲▼ e linha fixa no título
- Dica do rodapé das Fontes de dados não cai em cima do texto de baixo
- Tela em pé e telas estreitas sem sobreposição, coluna e monitores como no vMix
- Entrada RTSP aceita rtspt:// (só por TCP) e o soak lê o retorno RTSP por TCP

### Documentação

- Índice do mapa atualizado

### Testes

- Estresse do monitor desligado no meio da partida e foto vertical sem flake
- Abertura de preset em thread pode já ter terminado na checagem
- Clipe mais longo no teste de gravar e automatizar (instável no Windows)
- Mais folga para pausar o clipe nos runners lentos do macOS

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
