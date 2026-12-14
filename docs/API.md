# API de controle remoto

Controle o Sintonia Stream de outro computador, celular, Companion/Stream Deck ou
de um sistema próprio. Duas formas, ao mesmo tempo:

- **API própria** (JSON, em português): `http://<computador>:8088/api/v1` e o
  WebSocket `ws://<computador>:8088/api/v1/ws`.
- **Compatível com o vMix**: a web do vMix (`/api?Function=…` e o XML de estado)
  na mesma porta e, se ligado, o TCP da porta 8099 — o que o Companion usa.

## Ligar

**Configurações → Controle remoto (API)**: marque "Ligar a API", escolha a porta
e (recomendado) uma senha, e clique em **Salvar**. Vale na hora, sem reiniciar.
A página mostra a situação, as conexões e os endereços deste computador na rede
(com botão de copiar).

- Vem **desligada**. Ligada, aceita qualquer computador da rede local.
- Sem senha, qualquer pessoa na rede pode cortar, transmitir e gravar.
- O **TCP do vMix** (porta 8099) não tem senha — o protocolo não prevê. Só ligue
  numa rede em que você confia.
- A **chave de transmissão** e os endereços dos destinos **nunca** saem pela API.
- Não exponha a porta para a internet (sem TLS: a senha viaja aberta).

### Senha

Qualquer uma destas formas (a senha é a de Configurações):

| Forma | Exemplo |
|---|---|
| Cabeçalho | `X-Senha: minha-senha` |
| Basic (usuário qualquer) | `curl -u operador:minha-senha …` |
| Bearer | `Authorization: Bearer minha-senha` |
| Na URL | `…/api/v1/estado?senha=minha-senha` (útil no navegador e no WebSocket) |

Senha errada ou faltando: `401` com `{"ok": false, "erro": "…"}`.

## API própria

| Rota | O que faz |
|---|---|
| `GET /api/v1` | Índice das rotas e versão |
| `GET /api/v1/estado` | Estado do programa (`?niveis=1` inclui os medidores) |
| `GET /api/v1/comandos` | Lista dos comandos com os parâmetros |
| `POST /api/v1/comando` | Executa `{"comando": "…", …}` |
| `GET /api/v1/comando/<nome>?…` | Executa pelo endereço (bom para atalhos e botões) |
| `WS /api/v1/ws` | Estado ao vivo, medidores e comandos |

Resposta dos comandos: `{"ok": true}` ou `400` com `{"ok": false, "erro": "não há entrada 9"}`.

```sh
# Entrada 2 no Preview e corte
curl -H "X-Senha: minha-senha" -d '{"comando":"preview","entrada":2}' http://192.168.0.10:8088/api/v1/comando
curl -H "X-Senha: minha-senha" -d '{"comando":"corte"}' http://192.168.0.10:8088/api/v1/comando

# O mesmo pelo endereço
curl "http://192.168.0.10:8088/api/v1/comando/transicao?efeito=fade&duracao_ms=800&entrada=3&senha=minha-senha"

# Texto do terço inferior (campo {nome} do modelo)
curl -u x:minha-senha -d '{"comando":"texto","entrada":"Terço inferior","campo":"nome","valor":"Ana Lima"}' \
  http://192.168.0.10:8088/api/v1/comando
```

### Entradas e valores

- **`entrada`**: o número (como na tela, `2`), o nome (`"Câmera 1"`) ou a chave
  (`"input-7"`, que não muda quando a ordem muda). Sem `entrada`, vale a do **Preview**.
- **`camada`**: overlay de 1 a 4.
- **`ligado`**: `true`/`false` (também `1`/`0`, `sim`/`não`). Sem `ligado`, alterna.
- **`valor` de volume**: em % (100 = normal, até 200) ou relativo: `"+10"`, `"-10"`.

### Comandos

| Comando | Parâmetros | O que faz |
|---|---|---|
| `corte` | `entrada?` | Corta o Preview para o Output (ou a entrada, direto) |
| `transicao` | `efeito` (corte, fade, wipe, slide, zoom), `duracao_ms?`, `entrada?` | Transição (a entrada vai para o Preview antes) |
| `quick_play` | `entrada?` | Botão Quick Play |
| `botao_transicao` | `numero` (1–4) | Botões de transição 1 a 4 |
| `fade_to_black` | — | Liga/desliga o FTB |
| `tbar` | `valor` (0 a 1) | Posição da T-bar |
| `preview` | `entrada` | Entrada no Preview |
| `preview_proxima` / `preview_anterior` | — | Próxima/anterior no Preview |
| `overlay_entra` | `camada`, `entrada` | Entrada no ar na camada |
| `overlay_sai` | `camada` | Tira a camada do ar |
| `overlay_alterna` | `camada`, `entrada` | Entra ou sai (como o botão 1–4 da entrada) |
| `overlay_preview` | `camada`, `entrada` | Camada só no Preview (entra na próxima transição) |
| `overlays_saem` | — | Tira todas as camadas (menos as travadas) |
| `tocar` / `pausar` / `tocar_pausar` / `reiniciar` | `entrada?` | Vídeo |
| `posicao` | `entrada?`, `ms` | Vai para o ponto |
| `loop` | `entrada?`, `ligado?` | Loop |
| `volume` | `entrada?`, `valor` | Volume da entrada |
| `mudo` | `entrada?`, `ligado?` | Som da entrada |
| `master_volume` / `master_mudo` | `valor` / `ligado?` | Master |
| `gravar` | `ligado?` | Gravação |
| `transmitir` | `ligado?`, `destino?` (1–5 ou nome) | Transmissão (todos os destinos ou um) |
| `multicorder` / `externa` | `ligado?` | MultiCorder / saída Externa (NDI/SDI) |
| `externa` com `saida` | `saida` (nome da saída NDI/SDI), `ligado?` | Só aquela saída da Externa (as outras continuam como estão) |
| `playlist_iniciar` | `nome?` | Inicia a PlayList (a escolhida ou pelo nome) |
| `playlist_parar` / `playlist_proximo` / `playlist_anterior` | — | PlayList |
| `playlist_escolher` | `nome` | Escolhe a PlayList |
| `texto` | `entrada?`, `campo`, `valor` | Texto de um campo `{nome}` do título |
| `navegar` | `entrada?`, `url` | Entrada Navegador: abre o endereço (sem `https://` também vale) |
| `navegador_voltar` / `navegador_avancar` / `navegador_recarregar` | `entrada?` | Entrada Navegador |

**Camada travada** (Configurações → Camadas de overlay; `"travada": true` no estado): a API não
mexe nela — `overlay_entra`, `overlay_sai`, `overlay_alterna` e `overlay_preview` respondem com
erro, `overlays_saem` passa por cima, e `texto` recusa mudar o título que está nela. Só a
automação põe ou tira algo numa camada travada; a PlayList (tirar overlays ao começar) também tira. Na camada vMix vale o mesmo.

### Estado (`GET /api/v1/estado`)

```json
{
  "versao": "0.1.0",
  "preview": 2, "output": 1, "em_transicao": false, "fade_to_black": false,
  "entradas": [
    {"numero": 1, "chave": "input-1", "titulo": "Câmera 1", "tipo": "camera",
     "estado": "tocando", "posicao_ms": 0, "duracao_ms": 0, "loop": false,
     "tem_audio": true, "tem_video": true, "mudo": false, "volume": 100.0,
     "ganho_db": 0.0, "no_ar": true, "no_preview": false, "categoria": null},
    {"numero": 3, "titulo": "Terço inferior", "tipo": "titulo",
     "textos": {"nome": "Ana Lima", "cargo": "Pastora"}, "…": "…"}
  ],
  "overlays": [{"camada": 1, "entrada": 3, "preview": null, "travada": false}, "…"],
  "transicoes": [{"botao": 1, "efeito": "fade", "duracao_ms": 500}, "…"],
  "gravando": false, "transmitindo": true,
  "destinos": [{"numero": 1, "nome": "YouTube da igreja", "estado": "no_ar", "no_ar": true}],
  "multicorder": false, "externa": false,
  "playlist": {"tocando": false, "nome": "Abertura", "item": null},
  "master": {"volume": 100.0, "mudo": false, "lufs": -16.2}
}
```

`no_ar` vale também para a entrada que está numa camada de overlay no ar.
`destinos` lista só os configurados, pelo nome — nunca o endereço nem a chave.
Entradas Navegador aparecem com `"tipo": "navegador"`; o endereço da página não
sai no estado (pode ter login ou token) e, no log, só o site.

### WebSocket (`ws://<computador>:8088/api/v1/ws?senha=…`)

O servidor manda:

- `{"tipo": "ola", "versao": "…"}` ao conectar;
- `{"tipo": "estado", "estado": {…}}` logo depois e sempre que algo muda
  (se só o tempo dos vídeos andou, no máximo 1 vez por segundo);
- `{"tipo": "niveis", "master": [e, d], "entradas": {"1": [e, d], …}}` a cada
  100 ms, para quem assinou (valores lineares de 0 a 1);
- `{"tipo": "resposta", "id": …, "ok": true}` (ou `"erro"`) para cada mensagem.

O cliente manda:

```json
{"comando": "corte", "id": 1}
{"comando": "overlay_entra", "camada": 1, "entrada": "Logo", "id": 2}
{"assinar": "niveis"}
{"cancelar": "niveis"}
{"pedir": "estado"}
```

Exemplo no navegador:

```js
const ws = new WebSocket("ws://192.168.0.10:8088/api/v1/ws?senha=minha-senha");
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.tipo === "estado") console.log("no ar:", msg.estado.output);
};
ws.onopen = () => ws.send(JSON.stringify({ comando: "quick_play", entrada: 2, id: 1 }));
```

## Compatível com o vMix

Para o Companion, o Stream Deck e outros programas feitos para o vMix. Use o
**módulo do vMix** com o endereço deste computador.

### Web (`/api`, porta da API, com a senha)

- `GET /api?Function=Cut&Input=2` → `Function completed successfully.` (erro: `500` com o motivo).
- `GET /api` → XML de estado no formato do vMix (`<vmix><version>…`, `<inputs>`,
  `<overlays>`, `<preview>`, `<active>`, `<transitions>`, `<recording>`,
  `<streaming>`, `<audio><master …/>`…). Os títulos trazem os textos em
  `<text name="campo.Text">`.
- Espaço nos valores vai como `%20` (o `+` fica `+`, como em `Value=+=10`).

### TCP (porta 8099, sem senha)

Uma linha por comando, terminada em `\r\n`. Ao conectar, o Sintonia manda
`VERSION OK 27.0.0.0`.

| Comando | Resposta |
|---|---|
| `TALLY` | `TALLY OK 0121` — um dígito por entrada: 0 fora, 1 no ar, 2 no Preview |
| `FUNCTION Cut Input=2` | `FUNCTION OK Completed` ou `FUNCTION ER <motivo>` |
| `XML` | `XML <bytes>` e, em seguida, o XML |
| `XMLTEXT vmix/inputs/input[2]/@title` | `XMLTEXT OK Câmera 2` (caminhos simples: `[n]`, `[@atributo='valor']`, `@atributo`) |
| `SUBSCRIBE TALLY` / `SUBSCRIBE ACTS` | Passa a receber `TALLY OK …` e `ACTS OK …` quando mudam |
| `UNSUBSCRIBE TALLY` / `UNSUBSCRIBE ACTS` | Para de receber |
| `ACTS Input` | `ACTS OK Input 1 1` (ativadores: `Input`, `InputPreview`, `InputPlaying`, `InputAudio`, `Overlay1`–`Overlay4`, `FadeToBlack`, `Recording`, `Streaming`, `External`, `MultiCorder`, `PlayList`, `MasterAudio`) |
| `VERSION` | `VERSION OK 27.0.0.0` |
| `QUIT` | `QUIT OK Bye` e fecha |

### Funções do vMix aceitas

`Cut`, `CutDirect`, `ActiveInput`, `QuickPlay`, `PreviewInput`, `PreviewInputNext`,
`PreviewInputPrevious`, transições (`Fade`, `Merge`, `Wipe`, `Slide`, `Zoom`,
`CrossZoom`, `Fly`, `Cube`… viram o efeito mais parecido) com `Duration`,
`Transition1`–`Transition4`, `FadeToBlack`, `SetFader` (0–255),
`OverlayInput1`–`4` (+ `In`, `Out`, `Off`), `PreviewOverlayInput1`–`4`,
`OverlayInputAllOff`, `Play`, `Pause`, `PlayPause`, `Restart`, `SetPosition`,
`Loop`, `LoopOn`, `LoopOff`, `SetVolume` (0–100, ou `+=5`/`-=5`), `Audio`,
`AudioOn`, `AudioOff`, `SetMasterVolume`, `MasterAudio`, `MasterAudioON`,
`MasterAudioOFF`, `StartRecording`, `StopRecording`, `StartStopRecording`,
`StartStreaming`/`StopStreaming`/`StartStopStreaming` (`Value=0` = destino 1),
`StartMultiCorder`…, `StartExternal`…, `StartPlayList`, `StopPlayList`,
`NextPlayListEntry`, `PreviousPlayListEntry`, `SelectPlayList`, `SetText`
(`SelectedName=campo.Text` ou `SelectedIndex`), `BrowserNavigate` (`Value=endereço`),
`BrowserBack`, `BrowserForward`, `BrowserReload`.

`Input` aceita o número, o nome ou a chave (`key` do XML). O Sintonia tem um só
mix: `Mix=1` ou mais é recusado.

## Para quem desenvolve

O crate `crates/sintonia-api` (ver `docs/adr/0004-api-controle-remoto.md`):
comando novo = variante em `Comando` + linha em `COMANDOS` (`comando.rs`); a
função equivalente do vMix, se houver, vai em `vmix/funcoes.rs`. Testes de
verdade em `crates/sintonia-api/tests/api.rs`; o soak da interface usa a API o
tempo todo (`scripts/soak/interface.sh`).
