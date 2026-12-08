#!/usr/bin/env python3
"""Cliente WebSocket da API que fica conectado durante o soak da interface.

Assina os níveis, manda um comando a cada 20 s e grava a contagem em
<saída> a cada 2 s: "estados niveis respostas_ok erros epoch_da_ultima_msg".
Só biblioteca padrão (o CI não instala nada para ele).

Uso: ws_ouvinte.py <porta> <senha> <arquivo-de-saída>
"""

import base64
import json
import os
import socket
import sys
import time


def main() -> int:
    porta, senha, saida = int(sys.argv[1]), sys.argv[2], sys.argv[3]
    s = None
    for _ in range(60):
        try:
            s = socket.create_connection(("127.0.0.1", porta), timeout=5)
            break
        except OSError:
            time.sleep(1)
    if s is None:
        print("ws_ouvinte: a API não abriu", file=sys.stderr)
        return 1
    chave = base64.b64encode(os.urandom(16)).decode()
    s.sendall(
        (
            f"GET /api/v1/ws?senha={senha} HTTP/1.1\r\nHost: 127.0.0.1\r\n"
            "Upgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {chave}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        ).encode()
    )
    buf = b""
    while b"\r\n\r\n" not in buf:
        pedaco = s.recv(4096)
        if not pedaco:
            print("ws_ouvinte: a conexão fechou no aperto de mão", file=sys.stderr)
            return 1
        buf += pedaco
    cabecalho, buf = buf.split(b"\r\n\r\n", 1)
    if b" 101 " not in cabecalho.split(b"\r\n")[0]:
        print(f"ws_ouvinte: resposta inesperada: {cabecalho[:80]!r}", file=sys.stderr)
        return 1
    s.settimeout(1.0)

    def enviar(opcode: int, dados: bytes) -> None:
        mascara = os.urandom(4)
        n = len(dados)
        cab = bytes([0x80 | opcode])
        cab += bytes([0x80 | n]) if n < 126 else bytes([0x80 | 126]) + n.to_bytes(2, "big")
        s.sendall(cab + mascara + bytes(b ^ mascara[i % 4] for i, b in enumerate(dados)))

    enviar(1, json.dumps({"assinar": "niveis"}).encode())
    cont = {"estado": 0, "niveis": 0, "ok": 0, "erro": 0}
    ultima = time.time()
    proximo_cmd = time.time() + 5
    proxima_gravacao = 0.0
    id_cmd = 0

    def quadro():
        """Próximo quadro inteiro (opcode, dados) ou None se nada chegou em 1 s."""
        nonlocal buf
        while True:
            if len(buf) >= 2:
                tamanho, inicio = buf[1] & 0x7F, 2
                if tamanho == 126:
                    tamanho, inicio = (int.from_bytes(buf[2:4], "big"), 4) if len(buf) >= 4 else (None, 0)
                elif tamanho == 127:
                    tamanho, inicio = (int.from_bytes(buf[2:10], "big"), 10) if len(buf) >= 10 else (None, 0)
                if tamanho is not None and len(buf) >= inicio + tamanho:
                    opcode, dados = buf[0] & 0x0F, buf[inicio : inicio + tamanho]
                    buf = buf[inicio + tamanho :]
                    return opcode, dados
            try:
                pedaco = s.recv(65536)
            except socket.timeout:
                return None
            if not pedaco:
                raise EOFError
            buf += pedaco

    while True:
        agora = time.time()
        if agora >= proxima_gravacao:
            with open(saida, "w", encoding="utf-8") as f:
                f.write(f"{cont['estado']} {cont['niveis']} {cont['ok']} {cont['erro']} {int(ultima)}\n")
            proxima_gravacao = agora + 2
        if agora >= proximo_cmd:
            id_cmd += 1
            enviar(1, json.dumps({"comando": "preview_proxima", "id": id_cmd}).encode())
            proximo_cmd = agora + 20
        try:
            q = quadro()
        except EOFError:
            print("ws_ouvinte: o servidor fechou a conexão", file=sys.stderr)
            return 1
        if q is None:
            continue
        opcode, dados = q
        if opcode == 8:
            print("ws_ouvinte: o servidor encerrou o WebSocket", file=sys.stderr)
            return 1
        if opcode == 9:
            enviar(10, dados)
            continue
        if opcode != 1:
            continue
        ultima = time.time()
        msg = json.loads(dados)
        tipo = msg.get("tipo")
        if tipo in ("estado", "niveis"):
            cont[tipo] += 1
        elif tipo == "resposta":
            cont["ok" if msg.get("ok") else "erro"] += 1


if __name__ == "__main__":
    sys.exit(main())
