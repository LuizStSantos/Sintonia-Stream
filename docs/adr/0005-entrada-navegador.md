# 0005 — Entrada Navegador: Chromium embutido (CEF) num processo à parte

**Contexto.** Operadores querem páginas da web como entrada: YouTube, chat ao
vivo, placar, gráficos em HTML com fundo transparente. Também querem mexer na
página, como no vMix: fazer login, clicar, digitar, navegar. Abrir o navegador
do sistema e capturar a tela não serve: a janela aparece para o operador, o som
vai para as caixas do PC, o tamanho depende do monitor e qualquer janela por cima
entra no ar. O GStreamer tem o `wpesrc` (WebKit), mas ele não existe no Windows
nem no macOS.

**Decisão.** Um Chromium embutido via **CEF** (Chromium Embedded Framework,
crate `cef` do projeto tauri-apps/cef-rs, versão fixa), desenhando **fora da
tela** (*windowless rendering*), num **executável auxiliar à parte**:
`apps/sintonia-navegador`.

- **Processo à parte, um por entrada.** Se a página travar ou o Chromium cair,
  o switcher continua no ar: `sintonia-media/src/browser.rs` vigia o auxiliar e
  o reabre (espera de 2 s, que dobra a cada queda rápida, até 30 s). Fechar a
  entrada encerra o auxiliar (e os filhos do Chromium junto).
- **Workspace próprio** (fora do workspace da raiz, `exclude` no `Cargo.toml`).
  O CEF baixa ~500 MB e compila um wrapper C++. O `cargo test --workspace` e o
  CI principal continuam leves. O workflow **Navegador** compila o auxiliar
  (Windows/MSVC e Linux) e monta a pasta `navegador/` dos pacotes
  (`scripts/package/navegador.py`).
- **Único lugar com `unsafe`.** O resto do projeto tem `unsafe_code = "forbid"`.
  No auxiliar ele aparece na fronteira com o CEF: os ponteiros que o CEF entrega
  em `on_paint` e `on_audio_stream_packet`, e o que os macros `wrap_*!` do cef-rs
  geram. Cada bloco tem um comentário SAFETY.
- **Conversa por TCP local.** O Sintonia escuta em `127.0.0.1:0` e chama o
  auxiliar com `--porta` e uma `--chave` aleatória. O auxiliar se conecta e
  manda a chave primeiro; conexão sem a chave certa é descartada. O formato fica
  em `sintonia-core/src/navegador.rs`, sem CEF nem GStreamer:
  - do auxiliar para o Sintonia, quadros binários `SNAV` + tipo: vídeo BGRA,
    som f32 estéreo 48 kHz, eventos JSON (endereço, título, carregando, erro);
  - do Sintonia para o auxiliar, comandos JSON por linha: navegar, mouse,
    teclado, texto, foco, tamanho, sair.
- **Na engine é uma entrada ao vivo comum.** Dois `appsrc` (vídeo com
  framerate e duração por quadro; áudio com duração) entram nos mesmos ramos das
  câmeras. Página sem som: enquanto não chega áudio por 250 ms, cada quadro de
  vídeo leva junto o mesmo tempo em silêncio. Sem isso, o ramo de áudio segura o
  pipeline e a imagem congela no primeiro quadro.
- **Som da página vai para o mixer**, não para as caixas do PC (o CEF entrega o
  áudio ao auxiliar e ele repassa).
- **Tamanho** = o do projeto (ou o escolhido na hora de adicionar).
  **Transparente** = fundo da página com alfa (gráficos em HTML por cima).
- **Perfis.** Cookies e logins ficam em `<dados locais>/navegador/perfil-N`. Duas
  instâncias não podem usar o mesmo perfil, então cada entrada aberta pega o
  menor `N` livre: a primeira entrada Navegador sempre reencontra os logins do
  `perfil-1`.
- **Sem GPU por padrão.** O CEF desenha no processador (SwiftShader). Funciona em
  qualquer máquina, até sem placa de vídeo, como o servidor do CI. A opção `--gpu`
  já existe no auxiliar para quando precisarmos.
- **Sem o sandbox do Chromium.** Ele exige o executável assinado (Windows) ou
  SUID (Linux), e o auxiliar só abre o que o operador escolhe.
- **Privacidade no log.** Endereços vão para o log só como o site
  (`browser_label`): caminho e `?…` podem ter tokens. O `Debug` do endereço na
  API faz o mesmo.
- **Interagir.** A janela "Interagir…" (`sintonia-ui/src/browser.rs`) mostra a
  página ao vivo e repassa mouse, roda, teclado, texto e colar. Enquanto a página
  tem o foco, os atalhos do switcher não disparam.

**Consequências.**
- + Funciona igual no Windows e no Linux, com som no mixer e interação de verdade.
- + Uma página travada nunca derruba o switcher.
- + O `unsafe` fica isolado num executável pequeno, fora das regras do workspace.
- − O pacote cresce ~350 MB no Linux (libcef ~285 MB sem símbolos) e ~300 MB no
  Windows. Só os idiomas pt-BR e en-US vão junto.
- − Cada entrada Navegador é um Chromium inteiro (~150–300 MB de memória).
- − **macOS ainda não.** O CEF no Mac exige os pacotes `.app` auxiliares
  (renderer, GPU, plugin), o `LibraryLoader` e uma subclasse de `NSApplication`
  com `CefAppProtocol`. Sem um Mac para testar, a aba Navegador mostra "não
  instalado" lá. Para fazer: montar `Sintonia Navegador.app` dentro de
  `Contents/Frameworks` (o Sintonia já procura em
  `../Frameworks/Sintonia Navegador.app/Contents/MacOS/`), com os helpers e o
  `Chromium Embedded Framework.framework`, e assinar tudo no `criar-app.sh`.
- − O CEF é atualizado à mão (versão fixa `=` no `Cargo.toml` do auxiliar): o
  wrapper C++ e o protocolo do cef-rs mudam entre versões.
