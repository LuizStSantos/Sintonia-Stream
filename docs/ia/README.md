# Navegação do código (para pessoas e para a IA)

| Arquivo | O que é | Como atualizar |
|---|---|---|
| `onde-fica.md` | Da tela e de cada recurso até o arquivo/função. Comece por aqui. | À mão, quando mover ou criar uma área da tela ou um recurso. |
| `mapa-do-repositorio.md` | Índice gerado: cada arquivo com o resumo (`//!`) e os principais itens. | `python3 scripts/mapa/mapa.py` |
| `indice.json` | Índice completo: símbolos (com linha) e textos que aparecem na tela. | Gerado junto com o mapa. Não cole inteiro numa conversa. |
| `notas-verificadas.md` | Fatos conferidos no código que evitam reinvestigar. | À mão, com o commit em que foi conferido. |

Para achar algo: `python3 scripts/mapa/mapa.py --buscar "<texto da tela, função ou arquivo>"`.
O `scripts/verificar.sh` atualiza o mapa e o CI falha se ele estiver desatualizado.
