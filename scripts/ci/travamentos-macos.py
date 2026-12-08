#!/usr/bin/env python3
"""Mostra os relatórios de travamento do macOS (~/Library/Logs/DiagnosticReports/*.ips)
de forma resumida: o motivo e a pilha da thread que travou, com a biblioteca de
cada quadro. Usado pelo CI quando um teste morre com SIGABRT/SIGSEGV."""
import glob
import json
import os

relatorios = sorted(glob.glob(os.path.expanduser("~/Library/Logs/DiagnosticReports/*.ips")))
if not relatorios:
    print("Nenhum relatório de travamento.")
for caminho in relatorios:
    with open(caminho, encoding="utf-8", errors="replace") as f:
        _cabecalho, _, corpo = f.read().partition("\n")
    print(f"=== {os.path.basename(caminho)}")
    try:
        dados = json.loads(corpo)
    except json.JSONDecodeError:
        print("  (formato desconhecido)")
        continue
    print(f"  exceção: {dados.get('exception', {})}")
    for linha in (dados.get("asi") or {}).values():
        print(f"  mensagem: {linha}")
    imagens = dados.get("usedImages", [])
    for thread in dados.get("threads", []):
        if not thread.get("triggered"):
            continue
        print(f"  thread {thread.get('name') or thread.get('queue') or ''}:")
        for quadro in thread.get("frames", [])[:45]:
            indice = quadro.get("imageIndex")
            imagem = imagens[indice].get("name", "?") if isinstance(indice, int) and indice < len(imagens) else "?"
            print(f"    {imagem:34} {quadro.get('symbol', hex(quadro.get('imageOffset', 0)))}")
