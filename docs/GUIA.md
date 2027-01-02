# Guia de uso do Sintonia Stream

Tudo o que o programa faz, área por área. Para baixar e começar, veja o
[README](../README.md); para controlar de outro computador, a [API](API.md).

![Sintonia Stream: Preview, transições, Output, entradas e mixer de áudio](imagens/tela-principal.png)

## Índice

- [Produção ao vivo](#produção-ao-vivo)
  - [Preview / Output](#preview--output)
  - [Transições](#transições)
  - [Barra de tempo](#barra-de-tempo)
  - [Áreas seguras](#áreas-seguras)
  - [Divisória entre os monitores e as entradas](#divisória-entre-os-monitores-e-as-entradas)
  - [Monitor em pé e telas estreitas](#monitor-em-pé-e-telas-estreitas)
  - [Barra inferior e status](#barra-inferior-e-status)
- [Presets e projeto](#presets-e-projeto)
  - [Presets (a base do dia)](#presets-a-base-do-dia)
  - [Formato do projeto](#formato-do-projeto)
- [Entradas](#entradas)
  - [Entradas de arquivo](#entradas-de-arquivo)
  - [Câmeras e microfones ao vivo](#câmeras-e-microfones-ao-vivo)
  - [Caixa de cada entrada](#caixa-de-cada-entrada)
  - [Configurações da entrada](#configurações-da-entrada)
  - [Categorias](#categorias)
- [Gráficos](#gráficos)
  - [Overlays](#overlays)
  - [Títulos](#títulos)
- [Áudio](#áudio)
  - [Áudio](#áudio)
  - [Loudness do master](#loudness-do-master)
  - [Ouvir no computador](#ouvir-no-computador)
- [Saídas](#saídas)
  - [Transmitir](#transmitir)
  - [Gravar](#gravar)
  - [Saída vertical 9:16 (redes sociais)](#saída-vertical-916-redes-sociais)
  - [Externa (NDI e SDI)](#externa-ndi-e-sdi)
  - [MultiCorder](#multicorder)
  - [Tela cheia e MultiView](#tela-cheia-e-multiview)
- [Automação e controle remoto](#automação-e-controle-remoto)
  - [PlayList](#playlist)
  - [Automação](#automação)
  - [Controle remoto (API)](#controle-remoto-api)
- [Desempenho](#desempenho)
  - [Placa de vídeo](#placa-de-vídeo)
- [Sistema](#sistema)
  - [Logs e travamentos](#logs-e-travamentos)
  - [Tema escuro e claro](#tema-escuro-e-claro)
  - [Sobre](#sobre)
- [Atalhos](#atalhos)

## Produção ao vivo

### Preview / Output

Clique numa entrada para mandá-la ao **Preview** (verde);
**Quick Play** faz a transição para o **Output** (vermelho) e os dois trocam de
lugar, como num switcher profissional. Nada é desenhado por cima da imagem do
Output: **AO VIVO**, **REC**, **FTB** e a transição em andamento aparecem no título
dele (um título do Composer no canto continua visível).

### Transições

*Coluna no modelo do vMix.* Quick Play e Cut, 4 botões com seta ▾
para escolher o efeito (Cut, Fade, Wipe, Slide, Zoom) e a duração, **FTB** (Fade To
Black), **OVERLAY 1–4** (como no vMix: acende a camada ativa; clique tira o overlay
do ar, ou coloca a entrada do Preview na camada) e a **T-bar** embaixo para
transição manual. Em **Configurações → Coluna central** você escolhe o que aparece
(desmarque o que não usa; o escondido continua nos atalhos, na automação e na API) e
põe até 4 **relógios**, cada um no seu fuso (Brasília, Lisboa, Nova York… com
horário de verão automático), com nome e com ou sem segundos; ficam entre o
OVERLAY e a T-bar. Coluna baixa demais: os relógios saem antes de a T-bar ficar
pequena (esconda a T-bar para preferir os relógios), e o resto rola com a roda do mouse.

### Barra de tempo

Embaixo do Preview e do Output (modelo do vMix): **tempo que já
rodou / tempo total / tempo que falta** (âmbar nos últimos 10 s), linha do tempo
com marcas, a parte tocada em vermelho e as marcas de entrada (verde) e saída
(vermelha). Botões de ícone do mesmo tamanho: **voltar ao início** e
**tocar/pausar** (verde tocando) à esquerda, **loop** à direita (âmbar ligado).

### Áreas seguras

*Como no vMix.* No botão com a setinha ▾ no canto do título do
**Preview** (fica vermelho quando há guia ligada):
**EBU/SMPTE** (ação 93%, títulos 90%), **Clássica** (90%/80%), **Terços** e grades
**4×4** e **8×8**; *Também no Output* mostra no Output. **Guia da vertical 9:16**: no
mesmo menu, *Mostrar o que entra na vertical* marca no Preview/Output o recorte que
vai para a vertical (o resto fica escurecido) e *Marcar botões e textos das redes*
pinta de vermelho o que Instagram, TikTok, Shorts e Kwai cobrem (perfil no alto,
legenda embaixo, botões à direita) — assim você monta a imagem deitada já pensando
na vertical. As mesmas áreas aparecem no monitor **Vertical 9:16** e na prévia de
**Configurações → Saída vertical**. Só guias na tela: nada disso vai para o ar.

### Divisória entre os monitores e as entradas

*Como no vMix.* Arraste a linha
logo abaixo do Preview/Output para cima e as entradas ganham espaço (os monitores
diminuem e cada um fica no meio do seu lado, com a coluna de transições parada no
centro, como no vMix); arrastar até embaixo ou dar **duplo clique** nela
volta ao tamanho automático. A posição fica salva.

### Monitor em pé e telas estreitas

Nada fica um por cima do outro: na barra de
cima some primeiro o nome do preset, depois a **Tela cheia** fica só com o ícone
(sem o formato), depois a marca fica só com o ícone e, por último, AO VIVO/REC
ficam só com a luz (o nome aparece ao passar o mouse). Na barra de baixo, Externa,
MultiCorder e PlayList vão para o **Mais**; depois Composer e Overlay ficam só com o
ícone, **Adicionar Entrada** vira só o **+** e, se nem assim couber, o
**Transmitir** também vai para o **Mais** (Gravar e o Mais ficam sempre à vista).
Com os monitores baixos (janela em pé ou divisória lá em cima), a coluna de
transições fica mais limpa em vez de esmagar os botões: conforme ela encolhe, saem
a **Transição 4**, depois a 3, a 2 e a 1 (continuam nos atalhos 1–4, na automação e
na API) e voltam quando há espaço. Nem assim cabe: ela se aperta como no vMix —
**Quick Play** e **Cut** lado a lado, **FTB** junto dos overlays 1–4, relógios em uma
linha (ou escondidos) e a T-bar com o que sobrar. Os tempos embaixo dos monitores
diminuem para não cortar.

### Barra inferior e status

Engrenagem ao lado de cada botão (como no vMix),
**foto do Output** em PNG, **cadeado** que trava os controles contra clique
acidental e linha de status com formato, FPS, render, **CPU**, quadros perdidos e
loudness do master.

## Presets e projeto

### Presets (a base do dia)

*Presets → Salvar preset* (`Ctrl+S`) grava a produção
inteira num arquivo `.sintonia`: as entradas na ordem (VTs, imagens, áudios, câmeras,
Blackmagic, NDI, streams, microfones, gerador e títulos com os textos), o nome, loop,
volume, mudo e áudio automático de cada uma, o áudio compartilhado (câmera +
microfone), o que estava no Preview e no Output e a PlayList. *Abrir preset*
(`Ctrl+Shift+O`) ou *Presets recentes* recria tudo em segundo plano (as entradas abrem
em paralelo, com barra de progresso); o que não abrir (câmera desligada, VT que sumiu)
é avisado e o resto entra normalmente. VTs que mudaram de pasta são procurados ao lado
do preset (preset + VTs copiados juntos num pendrive). Marque *Abrir o último preset
ao iniciar* para o programa já começar pronto. O preset também guarda o **projeto**
(formato de vídeo, transições, destinos de transmissão, gravação, MultiCorder, Externa,
efeitos das camadas de overlay e loudness), as **regras de automação** e todas as
PlayLists. A chave de transmissão nunca vai para o arquivo: ao abrir, vale a chave já
salva neste computador para o mesmo servidor (se faltar, ele avisa). Pastas de
gravação do preset só valem se existirem neste computador. O formato de vídeo do
preset aberto ao iniciar já vale na hora; aberto depois, vale ao reiniciar. O preset
em uso aparece no alto.

### Formato do projeto

*Configurações → Vídeo.* 720p, 1080p (25/29,97/30/60),
**2K** (1440p) e **4K** (2160p), e também **vertical** (720×1280 e 1080×1920) para
produzir só para Instagram, TikTok e Shorts — aí Preview e Output já ficam em pé e a
Saída vertical extra não é necessária. **Na primeira vez** que o Sintonia Stream abre
num computador (como no vMix), ele pergunta o formato (Full HD 30p já vem marcado;
Enter = Começar). O formato vale ao abrir o programa: escolher outro na primeira vez,
ou trocar depois em Configurações → Vídeo e salvar, oferece **Reabrir agora** — o
programa fecha direitinho e abre de novo sozinho no formato novo.

## Entradas

### Entradas de arquivo

Vídeo, imagem e áudio. Arraste para a janela, use
**Adicionar Entrada** ou `Ctrl+O`. Cada entrada mostra miniatura ao vivo, número, tempo
restante, estado e medidor de áudio; play/pause, voltar ao início, seek e loop.
**Mark In / Mark Out** (como no vMix, na engrenagem da entrada): o vídeo passa a
tocar só o trecho marcado — começa no Mark In e termina (ou volta, no loop) no Mark
Out; as marcas vão no preset.

### Câmeras e microfones ao vivo

Botão **Adicionar Entrada**, como no vMix:
- **Câmera**: webcams USB, câmeras virtuais (OBS, NVIDIA Broadcast, Camo…) e placas
  de captura (Media Foundation/KS no Windows, AVFoundation no macOS, V4L2 no Linux).
  Escolha o **Tamanho**, os **Quadros por segundo** e o **Formato** (cru, MJPEG ou
  H.264) entre os que a própria câmera oferece. No **Automático** ela abre no maior
  tamanho até o do projeto com fps igual ou maior que o dele, preferindo cru e depois
  MJPEG — muitas webcams só dão 1080p a 30 fps em MJPEG; sem compressão ficam em 5 fps.
  Embaixo aparece o modo que vai ser usado. Dá para trocar depois nas configurações da
  entrada (aba **Geral**), sem recriar a entrada: só aquela câmera reabre. Vai no preset;
- **Blackmagic**: DeckLink, UltraStudio e Intensity, com o áudio SDI/HDMI embutido
  (precisa do driver *Blackmagic Desktop Video*). Ao adicionar, escolha o **Formato do
  sinal** e a **Conexão** (HDMI/SDI/componente) — placas que não detectam o formato
  sozinhas, como a **Intensity Pro**, precisam do formato igual ao da câmera (ex.:
  1080i 59,94); no automático a placa detecta;
- **NDI**: fontes da rede, com áudio (precisa do *NDI Runtime/NDI Tools*); se uma
  fonte não aparecer, **Atualizar** procura de novo, ou digite o nome/IP da fonte.
  **Qualidade**: *Alta* (imagem completa) ou *Baixa* (a versão de prévia do
  transmissor, bem mais leve — boa para retornos e redes fracas); dá para trocar
  depois na engrenagem da entrada (ela reconecta sozinha). A entrada **não cai**
  quando a fonte para de mandar imagem (a captura de tela do NDI Tools só manda
  quando a tela muda): ela segura a última imagem e volta sozinha quando a fonte
  voltar, pelo nome — mesmo se o transmissor reabrir em outra porta. Se nada chegar
  em 10 s depois de abrir, a caixa mostra *aguardando a fonte NDI* (confira se o
  transmissor está aberto e na mesma rede);
- **Stream / URL**: é só colar o endereço — o tipo é **reconhecido sozinho** e
  aparece embaixo do campo: **SRT** (inclusive recebendo do OBS, `srt://:9000`),
  **RTMP** buscado de um servidor, **RTSP** (câmeras IP; `rtspt://` em vez de
  `rtsp://` força o envio por TCP — use com câmera em Wi-Fi ou quando a imagem
  falha e o som chega), **HLS/HTTP** (`.m3u8`) e
  **UDP/RTP** (MPEG-TS). Sem o protocolo (`192.168.0.50:554/stream1`), ele sugere pela
  porta (554 → RTSP, 1935 → RTMP, 9000 → SRT…). Senha e chave do endereço não
  aparecem na tela nem na lista de entradas;
- **Microfone / Áudio**: entrada P2, microfone USB, placa de som (WASAPI, Core Audio,
  PulseAudio/PipeWire) e interfaces **ASIO**;
- **Tela do computador**: um monitor inteiro (Windows: monitor 1–4; macOS: tela
  principal ou outra; Linux X11: a área de trabalho inteira), com ou sem o ponteiro;
- **Navegador**: uma página da internet como entrada — YouTube, chat ao vivo,
  placar, gráficos em HTML. É um Chromium **embutido** (não abre janela nem toca nas
  caixas do PC): a página é desenhada no tamanho do projeto (ou no que você escolher),
  o **som dela vai para o mixer** e o **fundo pode ser transparente** (gráficos por
  cima, nos overlays). Botão direito na entrada → **Interagir…** abre a página ao vivo
  para clicar, rolar, digitar, fazer login e navegar (endereço, voltar, avançar,
  recarregar); enquanto a página tem o foco, os atalhos do switcher ficam de lado.
  Logins ficam salvos para a próxima vez. Cada página roda num processo à parte: se
  ela travar, o switcher continua no ar e a página reabre sozinha. Windows e Linux
  (no macOS, ainda não);
- **Gerador**: barras de cor e tom de 1 kHz para testes.

A lista acompanha o que é plugado/desplugado. A câmera pode usar o **áudio de outro
dispositivo** (ex.: webcam + microfone P2) ou o de **qualquer outra entrada** já
adicionada — microfone, placa de captura, outra câmera, NDI, VT (botão direito na
entrada → *Áudio desta entrada*, ou aba Áudio da engrenagem). Ex.: um NDI com o som
da placa de captura. O som passa a seguir o vídeo das duas: sai quando qualquer uma
delas está no ar. **Várias câmeras podem usar o mesmo áudio** (ex.: 3 câmeras e 1
microfone): o som fica num canal só (o do microfone, no mixer) e continua no ar
enquanto qualquer uma delas estiver no Output — trocar de câmera, por corte ou
transição, não corta nem abaixa o som. O botão **Áudio N** na caixa da câmera
silencia/liga esse áudio. Se o sinal cair, a entrada mostra o aviso e reconecta sozinha.
Qualquer entrada pode ser **renomeada** (duplo clique no nome ou botão direito → *Renomear*).
Para mudar a ordem, **arraste a imagem da entrada** sobre outra: ela fica com aquele
número e as outras andam (como no vMix). **Botão direito no título** recolhe a caixa
(fica estreita, só com nome e áudio — bom para microfones e músicas); de novo, abre.

![Adicionar Entrada: arquivos, câmeras, Blackmagic, NDI, streams, áudio, títulos, tela, navegador e gerador](imagens/adicionar-entrada.png)

### Caixa de cada entrada

*Modelo do vMix.* Duas fileiras: **Fechar**, **Quick
Play**, **Cut**, **Loop**; e **1 2 3 4** (camadas de overlay), **Áudio** (verde
ligado, vermelho mudo), **monitor** (a entrada numa janela própria) e
**engrenagem** (as configurações da entrada, abaixo).

### Configurações da entrada

*Como as Input Settings do vMix.* Na engrenagem, uma
janela grande como a do Composer (**Expandir a janela** ocupa a tela toda), com abas
**Geral**, **Áudio**, **Cor**, **Chroma key** e **Posição** e prévia ao vivo sobre um
xadrez (o xadrez é o que ficou transparente). Entrada só de som (microfone, música)
tem só Geral e Áudio, com o medidor grande no centro. **Título** (modelo do Composer)
usa a mesma janela, com a prévia ao vivo do título: **Geral** traz o **Editor de
título…** e **Abrir o modelo no Composer** (posição e cores do título se ajustam lá);
**Áudio** é o *Som desta entrada* (abaixo, em Títulos):
- **Geral**: nome, categoria, **Ao clicar na caixa** (como no vMix: o clique põe no
  **Preview** — o padrão —, ou leva direto ao ar com **Cut**, **Quick Play** ou um
  **efeito próprio** com duração, ou **liga/tira a entrada numa camada de Overlay
  1–4**; quando o clique mexe no ar, a caixa mostra "Clique: …" em vermelho e o botão
  direito continua com *Enviar para o Preview*; vale para arquivos, câmeras, NDI,
  títulos… e vai no preset), loop e **Mark In / Mark Out** — **Ver entrada** para no
  começo do trecho e **Ver saída** toca os 3 s antes do fim, para conferir os pontos;
  mostra onde entra, onde sai e o tamanho do trecho. Nas entradas ao vivo mostra o
  sinal que está chegando (ex.: *Recebendo: 1920×1080 · 30 fps · MJPEG*) e, nas
  câmeras, o tamanho, o fps e o formato da captura.
- **Áudio**: medidor, **mudo**, **volume**, **ganho** (até +24 dB, para microfone
  fraco), **canais** — **esquerdo nos dois lados** ou **direito nos dois lados**
  (microfone ligado só num lado da placa), **mono** e **inverter** —, **áudio
  automático** e o **áudio de outra entrada** (câmera com o som do microfone, NDI com o
  som da placa de captura; o botão
  leva às configurações da entrada que dá o som). Ganho e canais valem também no
  MultiCorder e vão no preset.
- **Cor**: brilho, contraste, gama, saturação (0 = preto e branco), ganho de
  vermelho/verde/azul e opacidade. Duplo clique no nome volta ao padrão.
- **Chroma key**: tira o fundo verde ou azul — cor pronta (**Verde**/**Azul**),
  **Automático** (acha o fundo pelas bordas) ou **Conta-gotas** (clique no fundo, na
  prévia); tolerância, suavidade e **tirar reflexo** (bordas esverdeadas). **Luma
  key** tira o que é escuro (letras brancas sobre preto). Numa camada de overlay
  aparece o que está embaixo.
- **Posição**: **num canto** (picture-in-picture, 1 clique), zoom, mover X/Y, girar,
  recortar cada lado e espelhar.
- **Copiar de** outra entrada e **Restaurar** a aba. Vale em tudo que mostra a
  entrada (Preview, Output, overlay, miniatura, vertical, MultiCorder) e vai no
  preset. Títulos não têm (o Composer já cuida). Vídeo **entrelaçado** (1080i de
  placa de captura) é desentrelaçado sozinho (com o mixer na placa, pela placa).

### Categorias

*Como no vMix.* À esquerda das entradas: **Todas**, as **6 cores**
(vermelho, verde, laranja, roxo, ciano, azul) e a **busca** pelo nome ou número.
Arraste a miniatura de uma entrada até uma cor (ou botão direito → **Categoria**, ou
a engrenagem) para pô-la ali; clique na cor para ver só aquelas entradas; botão
direito na cor dá um nome (ex.: "Câmeras", "VTs"). A engrenagem da entrada fica da
cor da categoria. As categorias vão no preset.

## Gráficos

### Overlays

*Como no vMix.* **Qualquer entrada** vai por cima do Output numa das
**4 camadas** pelos botões **1–4** da caixa dela: clique coloca/tira do Output;
**botão direito** mostra só no **Preview** e ela entra no Output na próxima
transição. O botão **Overlay** da barra inferior configura cada camada: **efeito**
(Cut, Fade, Wipe, Slide, Zoom), duração do efeito e **tempo no ar** (sai sozinha).
A camada 1 fica embaixo e a 4 por cima; PNG com transparência funciona como logo.
Vídeo numa camada **toca sozinho** ao entrar (recomeça se já tinha acabado) e pausa
ao sair, como no Output. O mesmo título pode ficar em duas camadas: tirar de uma não
o apaga da outra.
- **Camada travada** (*Configurações → Camadas de overlay*, uma ou várias): só a
  **automação** põe ou tira algo nela, e a **PlayList** (opção de tirar os overlays ao
  começar) também tira. O operador não mexe — os botões 1–4 da camada ficam apagados e,
  com algo no ar, acesos meio foscos; **Tirar todas do ar** passa por cima; a **API**
  recebe erro; os textos do título que está nela não mudam; e a entrada que está nela
  não pode ser fechada (aparece o aviso). As saídas continuam iguais. Vai nas
  configurações e no preset.

### Títulos

*Adicionar Entrada → Título* cria uma entrada a partir de um modelo
do **Composer** (terço inferior, relógio, letreiro…). O texto se edita no **Editor
de título** (botão direito na entrada ou duplo clique), com **Ao vivo** para mudar
no ar. Cada campo `{nome}` pode vir de uma **Fonte de dados** (Google Sheets/CSV,
RSS/Atom, JSON). Clique no valor do campo e escolha a linha direto: a lista mostra
todas, com busca por texto (sem ligar para acentos) ou pelo **número da linha**
(digite 20 e Enter). A linha escolhida no Editor fica **fixa** naquele título (o
letreiro das cotações fica na linha dele); no topo da lista, **Acompanhar a linha
atual da fonte** faz o título seguir a linha que você troca na janela **Fontes de
dados** (clique em qualquer parte da linha na tabela, ◀ ▶ uma por uma, ou avançar
sozinha a cada N segundos), na automação e na API. Planilha do Google: cole o link de
compartilhamento (a planilha precisa estar como "qualquer pessoa com o link"); a
linha **Aba da planilha** troca de aba sem copiar outro link. Se a primeira linha já
for dado (sem cabeçalho), as colunas viram **A, B, C…** — dá para forçar em
*Primeira linha*. Fórmulas com erro (#N/A, #REF!…) contam como dado. O Composer tem
um atalho para as Fontes de dados. O **Composer** (botão ao lado do Overlay, na barra
de baixo) desenha os modelos: camadas de texto, **forma**, imagem, relógio e **Entrada**,
posição em % da tela e animações de entrada/saída (fade, deslizar, wipe, escala).
Uma **imagem do tamanho do projeto** (a arte inteira, mesmo em 4K num projeto Full HD)
já ocupa a tela toda ao ser escolhida; numa camada nova, as outras entram no tamanho
natural delas. **Fontes**: as do Sintonia ou **qualquer fonte instalada no computador** (aba
**Estilo** → Fonte → *Do computador*, com busca; a lista aparece sozinha alguns
segundos depois de abrir o programa), **cada estilo separado** — *Gotham Thin*,
*Gotham Book*, *Gotham Bold Italic*… (busque "bold" para ver os negritos). A fonte do computador não vai junto ao
exportar o modelo: em outro computador sem ela, o texto sai com a fonte do Sintonia
escolhida (o Composer avisa). **Texto correndo** (letreiro): aba **Animação** → *Texto
correndo* → Direita → esquerda (ou o contrário), com velocidade e espaço entre as
voltas; o texto atravessa a camada e começa de novo, sem parar, enquanto o título
estiver no ar — estique a camada na largura da tela e ligue o fundo para virar uma
faixa. **Forma** (*+ Forma*): retângulo/quadrado, arredondado, elipse/círculo,
triângulo, losango, paralelogramo (a faixa inclinada dos GCs), pentágono, hexágono,
estrela e seta, **preenchida** e/ou com **contorno** (espessura e cor); **Largura =
altura** deixa a forma perfeita (o retângulo vira quadrado, a elipse vira círculo).
A camada **Entrada** põe o vídeo ao vivo
de uma entrada (câmera, VT, NDI…) onde você quiser no modelo — duas câmeras lado a
lado sobre um fundo, câmera num canto do grafismo, várias de uma vez —, escolhida
pelo número (como no vMix), com encaixe **Preencher**, **Imagem inteira** ou
**Esticar**, forma (retângulo, círculo, hexágono… as mesmas da camada Forma) e **borda** com cor (branca, 1%
da altura, já vem ligada). Cor, chroma key e recorte da entrada valem ali também. O
modelo vira uma entrada de Título como os outros (Preview, Output, overlay).
**Som do título** (engrenagem do título → aba **Áudio**): **Sem som**, **Das
entradas do modelo** (o som das câmeras/VTs das camadas Entrada vai junto quando o
título está no ar — inclusive como overlay) ou **o som de qualquer outra entrada**
(uma câmera, uma placa Blackmagic, um NDI, um VT ou um microfone): num modelo com uma
câmera e um NDI, por exemplo, dá para levar só o som da câmera. Essa entrada passa a
seguir o vídeo (soa quando ela ou o título estão no ar). Cada som continua no seu
canal do mixer, com volume e mudo próprios.
A tela do Composer tem **fundo quadriculado** (o que é transparente), **réguas** em
% e **guias**: arraste da régua de cima (guia horizontal) ou da esquerda (vertical);
para tirar, arraste a guia para fora. O **Ímã** gruda as camadas no centro e nas
bordas da tela, nas guias e nas outras camadas (linhas magenta); segure **Alt** para
soltar sem ímã. Arrastar no vazio faz uma **seleção em área**. As guias ficam salvas
no modelo. Ctrl/Shift + clique escolhe várias camadas; **Vincular** (Ctrl+G) junta
camadas — uma imagem com outra e um texto, por exemplo — para escolher e arrastar
juntas; com uma só escolhida, **Vincular…** mostra a lista para escolher com qual.
**Desvincular** (Ctrl+Shift+G) separa, **Duplicar** (Ctrl+D) copia, Delete apaga e as
setas fazem o ajuste fino (Shift: passo maior). **Ctrl+Z** desfaz e **Ctrl+Shift+Z** ou
**Ctrl+Y** refazem (também nas setinhas ao lado do Expandir): um arrasto ou o que você
digitou num campo volta de uma vez; dentro de um campo de texto o Ctrl+Z desfaz só a
digitação dele. **Expandir** põe o Composer na tela toda.
**Tocar animação** (embaixo da tela do Composer) mostra o modelo como numa camada de
overlay — animação de entrada, 2 segundos no ar e a de saída — sem nada ir ao ar;
com **Repetir**, toca sem parar enquanto você ajusta duração e atraso na aba
**Animação** (o texto correndo e o relógio se mexem na tela também). **Fonte de
dados no modelo**: na aba **Conteúdo** de um texto com `{campo}`, escolha a fonte e
a coluna — a tela do Composer mostra os dados de verdade (◀ ▶ embaixo da tela troca
a linha só na prévia; o que está no ar não muda) e os **títulos novos** feitos com o
modelo já começam ligados assim (cada título troca no Editor de título).
**Exportar…** salva o modelo num arquivo `.sintonia-modelo` com as imagens dentro;
no outro computador, **Importar…** traz o modelo igual (as imagens vão para a pasta
de dados do programa) — depois é só **Salvar**.

![Composer: o modelo "Terço inferior" com as camadas e as propriedades](imagens/composer.png)

## Áudio

### Áudio

Mixer com Master e um canal por entrada (volume, **M**ute e
**A**udio automático: a entrada só toca quando está no ar), minimizável numa
coluna fina e escondido/mostrado em **Exibir → Mixer de áudio**. Cada canal é uma
caixa do mesmo tamanho (como no vMix) que nunca estica: com espaço para uma fileira
o Master fica parado à esquerda e os canais rolam de lado; com monitor em pé as
caixas descem em fileiras. A **borda esquerda do mixer** arrasta para mudar a
largura (duplo clique volta ao padrão); numa janela estreita ele ocupa no máximo
45% dela. No fader, 0 dB fica a ¾ da altura, **duplo clique** volta
a 0 dB e **Shift** dá o ajuste fino (clicar no trilho não pula o volume); o canal no
ar tem borda vermelha e o do Preview, verde. Entradas de vídeo e áudio começam a tocar ao entrar no ar e pausam
ao sair (auto play / auto pause).

### Loudness do master

*ITU-R BS.1770.* Padrões **EBU R128** (−23 LUFS),
**ATSC A/85** (−24 LKFS), **Streaming** (−16 LUFS) ou personalizado; mede M/S/I,
LRA e pico real, normaliza devagar e, se quiser, limita o pico real.

### Ouvir no computador

O master toca nos fones/caixas do PC (botão de fone no
mixer; dispositivo em Configurações → Áudio).

## Saídas

### Transmitir

Até **5 destinos ao mesmo tempo**, RTMP/RTMPS ou SRT, com
atalhos para YouTube, Twitch e Facebook, qualidade própria por destino e
**reconexão automática**. Cada destino pode ter um **nome** ("YouTube do canal")
que aparece na lista e na automação. Um botão só, dividido por uma linha:
**Transmitir | ⌃ 2/5** — a esquerda liga/desliga tudo; a direita mostra quantos
destinos estão no ar e abre a lista de destinos. Encoder x264 (software) ou de hardware (NVENC,
Quick Sync, AMD AMF, VideoToolbox, Media Foundation, VA-API).
Servidor com usuário e senha no próprio endereço (`rtmp://usuario:senha@servidor/…`,
`srt://servidor:8890?streamid=publish:…:usuario:senha`) também funciona: na tela e no
log aparece só o servidor — a senha, a chave e o `streamid` viram `•••`.

### Gravar

MP4, MKV ou MOV (H.264 + AAC), nome por modelo
(`{data}`, `{hora}`, `{contador}`), divisão em arquivos de N minutos, gravar
junto com a transmissão e aviso de pouco espaço em disco. **Gravação limpa**:
escolha quais camadas de overlay 1–4 entram no arquivo (ex.: o selo "AO VIVO" só
na transmissão) — vale na hora, mesmo gravando.

### Saída vertical 9:16 (redes sociais)

Um 2º Output **em pé** (1080×1920 num
projeto 1080p), feito sozinho do mesmo Output 16:9: você opera um programa só e a
vertical acompanha cada corte, transição e overlay. Em **Configurações → Saída
vertical** (ou na engrenagem do monitor vertical) escolha o modelo — **Recorte**
(corta o meio; dá para mover o recorte), **Fundo desfocado** (imagem inteira com o
próprio vídeo borrado atrás) ou **Fundo da marca** (imagem inteira sobre a sua arte
ou cor) —, o
desfoque, o escurecimento, a posição do vídeo e quais **camadas de overlay** entram
na vertical; a prévia muda na hora. Em **Transmissão**, cada destino tem
**Formato: Horizontal 16:9 ou Vertical 9:16** (ex.: YouTube deitado, Instagram e
TikTok em pé); um clique em Transmitir põe todos no ar juntos e a lista mostra
`16:9`/`9:16`. O monitor **Vertical 9:16** fica ao lado do Output (Exibir → Monitor
vertical), **Tela cheia → Vertical 9:16** manda para uma TV em pé e **Gravar a
vertical** cria o arquivo "… vertical.mp4" junto com a gravação. Na **automação**:
ligar/desligar a vertical e trocar o modelo (vale na hora, mesmo no ar).

![Saída vertical 9:16 ao lado do Output, no modelo Fundo desfocado](imagens/tela-vertical.png)

### Externa (NDI e SDI)

O Output (ou uma entrada) sem compressão para outros
equipamentos, pelo botão **Externa**. A engrenagem abre a janela no molde da
Transmissão: à esquerda a **lista das saídas** (NDI e SDI, com a bolinha do estado),
com o **+** de cada grupo para criar mais uma; à direita os ajustes da escolhida, o
botão **Ligada/Desligada** (só as Ligadas entram no ar) e, no rodapé, **Salvar e
ligar**. **NDI** na rede local
(OBS, vMix, TriCaster, monitores NDI; precisa do NDI Tools/Runtime), com **várias
saídas ao mesmo tempo**, cada uma com o **nome na rede**,
a **qualidade** — tamanho (igual ao projeto ou menor: 1080, 720, 540, 360 linhas) e
quadros por segundo (do projeto para baixo, até 10) —, **o que mostra** (o Output
com o som do master e as camadas escolhidas, ou uma entrada crua com o som dela) — ex.:
o programa inteiro para o OBS, um retorno leve em 720p 15 para o palco e a câmera 2
crua para outra mesa. E **SDI/HDMI** por placas **Blackmagic DeckLink** (precisa do Desktop Video): **uma
saída por conector**, várias ao mesmo tempo (DeckLink Duo/Quad/8K Pro). Cada uma tem nome ("Telão"), o conector da placa pelo nome que o sistema
mostra, o **formato** — resolução (SD 480i/576i, 720p, 1080i, 1080p, 2K DCI, **4K UHD**
e **4K DCI**), quadros por segundo (23,98 a 60) e cor (**8 ou 10 bits**), ou igual ao
projeto —, **o que mostra** (o Output ou uma entrada crua, ex.: a câmera do palco) e
as camadas de overlay que leva (ex.: telão sem o terço inferior). Saída que não liga
(nome NDI ou conector repetido, entrada fechada, placa sem aquele formato) aparece no
botão com o motivo, e as outras continuam.

### MultiCorder

Grava **cada entrada marcada num arquivo separado**, com o sinal
cru dela (sem transições, overlays nem volume), além da gravação normal; pode incluir
o Output. Engrenagem ao lado do botão: entradas, formato, qualidade, encoder, pasta e
novo arquivo a cada N minutos. Os arquivos levam data/hora, número e nome da entrada.

### Tela cheia e MultiView

O botão **Tela cheia** (no alto, à direita) manda o
**Output**, o **Preview**, o **MultiView** ou uma entrada para outro monitor,
projetor ou TV (seta: o que mostrar). **Onde** ela abre fica em **Configurações →
Tela cheia**: os monitores aparecem com o nome do aparelho ("DELL P2419H", "LG TV")
e na ordem em que estão na mesa (o 1 é o da esquerda, com um mapa para clicar) — não
na numeração do sistema — ou **Numa janela** (duplo clique põe em tela cheia; Esc
sai). Ali também se marca **Abrir a Tela cheia sozinha** ao iniciar o programa, já
no monitor escolhido e mostrando o que foi escolhido. Se o monitor não estiver ligado,
abre numa janela em vez de cobrir a sua tela (e avisa). **Exibir → MultiView** abre
Preview e Output grandes e todas as entradas com tally.

## Automação e controle remoto

### PlayList

Entradas que vão ao Output **uma depois da outra**. Dá para ter
**várias PlayLists com os nomes que você quiser** (abertura, intervalo, encerramento…):
na engrenagem, escolha a lista no alto e use **Nova**, **Renomear**, **Duplicar** e
**Excluir**. Em cada lista: entradas disponíveis → lista (seta ou duplo clique), tempo
no ar de cada item (0 = a duração do vídeo; imagem/câmera/título: 10 s), transição e
"do início". **Vídeo com Mark In/Out** toca na PlayList **só o trecho marcado**: entra
no Mark In, sai no Mark Out e passa para o próximo (a etiqueta do item mostra
"In/Out" e o tamanho do trecho); **Repetir**, **Limpar overlays ao iniciar**, **Modo manual** e **Começar do
item escolhido**; Iniciar, Anterior, Próximo e Parar. Iniciar outra lista troca a que
está tocando. O botão PlayList da barra de baixo inicia/para a lista escolhida e mostra
o nome da que toca. O preset salva todas as listas, e a automação pode iniciar uma
PlayList pelo nome.

### Automação

No menu **Automação**, regras **"quando X, faça Y"**. *Quando*: num
**horário** com **fuso** (Brasília, Manaus, Lisboa, Nova York… qualquer fuso IANA,
com horário de verão automático) em dias da semana ou numa data só; quando uma
**entrada entra/sai do Output**; quando um **vídeo termina**; quando a transmissão ou a
gravação começa; quando a **gravação para** — dispara assim que os arquivos ficam
prontos no disco (a normal, o MultiCorder ou qualquer uma). *Faça* (em ordem, com **esperas** entre as ações): iniciar/parar
transmissão (todos os destinos ou um escolhido pelo nome — a regra acompanha se você renomear o destino), gravação, MultiCorder e Externa (todas as saídas marcadas ou **uma
saída NDI/SDI pelo nome**, mesmo com outras já no ar — ex.: ligar o "NDI 2"); **tocar um vídeo do início no Output**; levar uma entrada ao Output (corte, Quick
Play ou transição 1–4) ou ao Preview; **ligar/tirar overlay** numa camada; play, pausa,
voltar ao início; iniciar uma **PlayList pelo nome** ou só **deixá-la pronta** (o botão
PlayList toca quando você quiser), parar, próximo; Fade To Black; ligar/desligar a
**saída vertical 9:16** e trocar o modelo dela; **trocar o que a Tela cheia mostra**
(Output, Preview, MultiView, vertical ou uma entrada — abre no monitor escolhido no
botão Tela cheia) ou fechá-la; **copiar os arquivos
da gravação** para outra pasta — no próprio PC, num HD externo ou no **servidor/NAS**
pelo caminho da rede (`\\servidor\pasta`). A cópia não trava nada, nunca sobrescreve
(`nome (2).mp4`) e só aparece com o nome final quando termina; o original fica onde
está; **chamar a API de outro programa** (encoder, playout, Stream Deck/Companion, outro
Sintonia): **POST**, GET, PUT ou DELETE num endereço `http://` ou `https://`, com um
**cabeçalho** opcional para a chave (ex.: `X-Live-Key` — o valor fica escondido como a
chave da transmissão) e um **corpo** (JSON ou texto) no POST/PUT. A chamada não trava a
tela (espera até 10 s) e o registro mostra a resposta (`respondeu 200 OK`, `409`…)
sem a chave: nem o valor do cabeçalho nem o `?key=…` do endereço aparecem nele ou nos
logs. Ex.: quando a transmissão parar, `POST http://192.168.1.22:8787/live/1/end` para
o playout voltar à grade; **ligar/desligar o Ouvir no computador** (fones/caixas do
operador — a transmissão e a gravação seguem com som). Ex.: domingo às 18:55 (Brasília) iniciar a
transmissão e a gravação; quando a Câmera 2 entrar no Output, ligar o título na camada
1 e tirar depois de 8 s; quando a transmissão começar, pôr o Output na TV do estúdio;
quando o MultiCorder terminar, copiar tudo para o NAS. Cada regra tem seu botão **Ligada/Desligada** (desligar uma não mexe nas outras). **Testar agora** executa a regra na hora; a chave geral liga
e desliga tudo e o indicador **AUTO** no alto mostra o próximo horário. Entradas são
citadas pelo nome (valem depois de abrir um preset). O registro mostra o que disparou
e o que deu errado.

### Controle remoto (API)

*Configurações → Controle remoto (API)*: liga uma API
na rede local (vem desligada; senha opcional) para **Companion/Stream Deck**,
painéis web e sistemas próprios. Tem a **API própria** em português (JSON em
`/api/v1`, WebSocket com o estado ao vivo) e é **compatível com o vMix** (web
`/api?Function=…`, XML e, se ligado, o TCP 8099 do Companion — sem senha, só em
rede confiável). A chave de transmissão nunca sai pela API. Guia:
[`API.md`](API.md).

## Desempenho

### Placa de vídeo

O x264 em 1080p ocupa vários núcleos do processador. Em
**Configurações → Saídas e encoders** dá para ver onde cada saída codifica (Transmissão,
Gravação, MultiCorder) e passar **tudo para a placa de vídeo** num clique (como o "Use
Hardware Encoder" do vMix); se a placa falhar, volta sozinho para o x264. Quando uma
saída codifica no processador num computador com placa, a janela dela avisa embaixo do
Encoder ("usar a placa de vídeo"). Entradas ao vivo mais rápidas que o projeto (câmera
ou NDI a 60p num projeto 30p) são convertidas só no fps do projeto.
Em **Configurações → Placa de vídeo** escolha qual placa o programa usa (como o
"Graphics Adapter" do vMix): **Automática** (a mais forte; no notebook com Intel e
NVIDIA, a NVIDIA), uma placa pelo nome ou **Processador**. O **mixer** (transições,
overlays 1–4 com efeito, FTB e gravação limpa) desenha nessa placa; se ela não abrir ou
falhar no meio, o mixer volta sozinho para o processador sem parar o ar, e a página
mostra onde ele está desenhando. Com o mixer na placa, a transmissão, a gravação e as
saídas **NDI** e **SDI** (Blackmagic, 8 e 10 bits) já recebem a imagem no formato
delas (NV12, UYVY, v210): o processador deixa de converter cada quadro de cada
saída. As **câmeras e vídeos** no ar também sobem como chegam (NV12, I420, UYVY,
YUY2) e a placa converte e ajusta ao tamanho do projeto; entrada fora do ar só gasta
a miniatura. Os **ajustes de imagem** da entrada (cor, chroma/luma key, zoom, mover,
girar, recortar, espelhar) também são feitos na placa — no processador, uma câmera com
chroma key em 1080p ocupava mais de um núcleo. Vídeo **entrelaçado** (1080i de placa
de captura) também é desentrelaçado na placa, um campo de cada vez — ao vivo os dois
campos agora aparecem cada um no seu tempo (60 por segundo no 1080i59,94). A **saída
vertical 9:16** (os três modelos) também é desenhada na placa e vai pronta para a
transmissão e a gravação em pé; a página mostra se ela está na placa. Uma entrada
aberta numa janela, no MultiCorder ou numa camada Entrada do Composer volta a ser
convertida, ajustada e desentrelaçada no processador enquanto precisar. A página
mostra quantas a placa está convertendo e ajustando (e quantas são entrelaçadas).
**Testar a placa** desenha tudo isso (inclusive uma câmera em NV12, uma placa de
captura 1080i e os ajustes) na placa e no
processador, confere que o resultado é igual ponto a ponto e mostra quanto cada um
leva por quadro. A **interface** também desenha na mesma placa (Vulkan, Direct3D 12 ou
Metal) e mostra o Preview e o Output direto dela, sem trazer cada quadro para a
memória; desligue em **Interface na placa de vídeo** (vale ao reabrir). Se a janela
não abrir na placa, o programa reabre sozinho no OpenGL (`SINTONIA_INTERFACE=opengl`
força isso) (ADR 0006).

## Sistema

### Logs e travamentos

Tudo o que acontece vai para um arquivo por dia (os últimos
14 dias ficam guardados), junto com os avisos do GStreamer (placas, drivers,
codecs). Se uma parte do programa der erro grave, sai um relatório
"travamento-….txt"; se o programa fechar sozinho, na próxima vez ele avisa. Ao
fechar, cada etapa vai para o log; se alguma travar, o processo se encerra sozinho
em até 1 minuto (o log diz em qual etapa).
**Ajuda → Abrir pasta de logs** (Windows: `%LOCALAPPDATA%\Sintonia\Sintonia
Stream\data\logs`).

### Tema escuro e claro

Tema escuro ou claro no menu **Exibir**. Os atalhos de teclado estão [no fim deste
guia](#atalhos) e em **Configurações → Atalhos**; o diagnóstico do GStreamer (plugins,
placas e codecs encontrados) fica em **Ajuda → Diagnóstico**.

![O Sintonia Stream no tema claro](imagens/tela-tema-claro.png)

### Sobre

*Ajuda → Sobre o Sintonia Stream.* Versão, autor (Luiz Stormorwski dos
Santos) e o link do projeto no GitHub, com o atalho para baixar a versão mais recente.

## Atalhos

| Tecla | Ação |
|---|---|
| `1` … `9` | Entrada N no Preview |
| `Espaço` | Quick Play |
| `Enter` | Cut |
| `F` | Fade To Black |
| `P` | Tocar/pausar a entrada no Preview |
| `Ctrl+O` (`Cmd+O` no macOS) | Abrir arquivos como entradas |
| `Ctrl+S` / `Ctrl+Shift+S` | Salvar preset / Salvar preset como |
| `Ctrl+Shift+O` | Abrir preset |
| `Ctrl+,` (`Cmd+,` no macOS) | Configurações |
| `F11` | Esta janela (a de controle) em tela cheia — não é a Tela cheia de retorno |
| `Esc` | Fecha a janela aberta sem salvar (como Cancelar) |
| `X` da janela | Com mudanças não salvas, pergunta **Salvar as mudanças?** (Salvar, Não salvar ou Continuar editando) |
| Duplo clique no Preview | Quick Play |
| Botão direito numa entrada | Menu da entrada (Preview, Cut, loop, áudio, fechar) |

No **Composer** (fora de um campo de texto): setas movem a camada, `Ctrl+D` duplica,
`Ctrl+G`/`Ctrl+Shift+G` vincula/desvincula, `Delete` apaga, `Ctrl+Z` desfaz e `Ctrl+Y`
(ou `Ctrl+Shift+Z`) refaz. A lista completa fica em **Configurações → Atalhos**.
