# 0004 — API de controle remoto: própria + compatível com o vMix

**Contexto.** Operadores querem controlar o Sintonia de fora: Bitfocus Companion e
Stream Deck, painéis web próprios, automações da igreja/emissora, tally em
câmeras. Quase todo esse ecossistema já sabe falar com o vMix (funções pela web,
XML de estado, TCP na porta 8099). Também queremos uma API nossa, em português e
em JSON, que não dependa das decisões de outro produto.

**Decisão.** Um crate `sintonia-api` entre a engine e a interface, com um núcleo
próprio e uma camada de compatibilidade que só traduz:

- **Núcleo (API própria).** `comando.rs`: os comandos em português (`corte`,
  `transicao`, `overlay_entra`, `texto`…) e a execução deles na `Engine`.
  `estado.rs`: uma foto do programa que vira JSON. HTTP/1.1 simples (`http.rs`,
  com `httparse`) em `/api/v1/…` e WebSocket (`ws.rs`, com `tungstenite`) em
  `/api/v1/ws`, que empurra o estado quando muda.
- **Compatibilidade com o vMix** (`src/vmix/`): mapeia as funções do vMix para
  os comandos do núcleo (`funcoes.rs`), escreve o XML de estado e o tally a
  partir do mesmo `Estado` (`xml.rs`) e atende o TCP da porta 8099 (`tcp.rs`).
  Nada de lógica própria: se não dá para expressar como um `Comando`, não entra.
- **Servidor** (`servidor.rs`): um supervisor em thread própria segue
  `Settings::api` (liga, desliga, muda porta/senha sem reiniciar). Uma thread
  por conexão, com limite (32 HTTP/WebSocket, 16 TCP). A interface só lê
  `ApiServer::status()`.
- **Segurança.** Vem **desligada**. Ligada, escuta na rede local (0.0.0.0) com
  senha opcional (Basic, Bearer, cabeçalho `X-Senha` ou `?senha=`; comparação
  em tempo constante; resposta 401 atrasada). O TCP do vMix não tem senha (o
  protocolo não prevê): fica num interruptor separado, com aviso na tela. A
  chave de transmissão e os endereços dos destinos nunca saem pela API; a
  senha da API nunca vai para o log (o `Debug` de `ApiSettings` a esconde).

**Consequências.**
- + Companion/Stream Deck funcionam no dia 1 com o módulo do vMix.
- + A API própria evolui sem amarras; recurso novo = variante nova em `Comando`
  (+ a linha em `COMANDOS`), e o vMix ganha de graça se tiver função equivalente.
- + Sem servidor web pesado: só `httparse` e `tungstenite` (sem async).
- − Uma thread por conexão: suficiente para a rede local (dezenas de clientes),
  não para a internet. Não exponha a porta para fora da rede.
- − HTTP sem TLS: a senha viaja aberta na rede local.

## Como deixar só a API própria

Se um dia a compatibilidade com o vMix não fizer mais sentido:

1. Apague a pasta `crates/sintonia-api/src/vmix/` e tire `pub mod vmix;` do
   `crates/sintonia-api/src/lib.rs`.
2. Em `crates/sintonia-api/src/http.rs`: remova a rota `("GET" | "POST", "/api")`
   e a função `vmix()`; em `comandos_json()`, tire o campo `"vmix"`; em
   `indice()`, a linha `GET /api?Function=…`.
3. Em `crates/sintonia-api/src/servidor.rs`: remova `Tipo::VmixTcp`, o bloco
   `if cfg.vmix_tcp` de `subir()`, `LIMITE_TCP`, o contador `tcp` do `Contexto`
   e o campo `tcp` de `ApiStatus::NoAr`.
4. Em `crates/sintonia-core/src/api.rs`: remova `vmix_tcp`, `tcp_port` e
   `DEFAULT_TCP_PORT` (arquivos de configuração antigos continuam abrindo: os
   campos a mais são ignorados).
5. Na interface (`crates/sintonia-ui/src/dialogs/api.rs`): tire a seção
   "COMPANION / STREAM DECK" e a linha "Web do vMix" do cartão de situação.
6. Testes e soak: tire as partes de vMix de `crates/sintonia-api/tests/api.rs`
   e os passos `vmix …` e `web /api…` de `scripts/soak/interface.sh` (com
   `vmix_tcp`/`tcp_port` do arquivo de configurações do soak).
7. Documentação: `docs/API.md` (seção do vMix), `README.md`, `docs/ia/onde-fica.md`.

O núcleo (`comando.rs`, `estado.rs`, `ws.rs`, as rotas `/api/v1`) não muda.
