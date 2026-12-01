#!/usr/bin/env python3
"""Mapa do repositório do Sintonia Stream: índice de arquivos, símbolos e textos da tela.

Uso (na raiz do repositório):
    python3 scripts/mapa/mapa.py                  # atualiza o mapa (incremental)
    python3 scripts/mapa/mapa.py --buscar gravar  # acha arquivos, funções, tipos e textos da tela
    python3 scripts/mapa/mapa.py --completo       # refaz tudo, ignorando o cache
    python3 scripts/mapa/mapa.py --verificar      # falha se o mapa estiver desatualizado (CI)

Escreve só docs/ia/mapa-do-repositorio.md e docs/ia/indice.json. Não usa rede,
pacotes externos nem modelos de IA; a saída é determinística (sem datas), então
o mapa só muda quando o código muda. Baseado no mapa do NoAr.
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

RAIZ = Path(__file__).resolve().parents[2]
SAIDA = RAIZ / "docs" / "ia"
INDICE = SAIDA / "indice.json"
MAPA = SAIDA / "mapa-do-repositorio.md"
ESQUEMA = 1
MAX_SIMBOLOS = 1500
MAX_BYTES = 400_000
MAX_RESULTADOS = 30

PASTAS_IGNORADAS = {
    ".git", "target", "dist", "node_modules", "__pycache__", ".cache", "tmp", "logs",
}
EXTENSOES_IGNORADAS = {
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".icns", ".svg", ".mp4", ".mkv",
    ".mov", ".mp3", ".wav", ".ttf", ".otf", ".woff", ".woff2", ".zip", ".gz", ".tar",
    ".exe", ".dll", ".so", ".dylib", ".pdf", ".rgba", ".lock",
}
SEGREDOS = {".env", "credentials.json", "secrets.json", "id_rsa", "id_ed25519"}
LINGUAGENS = {
    ".rs": "Rust", ".py": "Python", ".sh": "Shell", ".ps1": "PowerShell",
    ".toml": "TOML", ".md": "Markdown", ".yml": "YAML", ".yaml": "YAML",
    ".json": "JSON", ".html": "HTML", ".iss": "Inno Setup", ".desktop": "Desktop",
}

# Itens Rust: visibilidade opcional + tipo do item + nome.
RUST_ITEM = re.compile(
    r"^\s*(?P<vis>pub(?:\([^)]*\))?\s+)?(?:(?:async|unsafe|const|extern\s+\"[^\"]+\")\s+)*"
    r"(?P<tipo>fn|struct|enum|trait|mod|type|const|static)\s+(?P<nome>[A-Za-z_]\w*)"
)
RUST_IMPL = re.compile(r"^\s*impl(?:<[^>]*>)?\s+(?:(?P<trait>[A-Za-z_][\w:]*)(?:<[^>]*>)?\s+for\s+)?(?P<nome>[A-Za-z_]\w*)")
PY_ITEM = re.compile(r"^\s*(?:async\s+)?(?P<tipo>def|class)\s+(?P<nome>[A-Za-z_]\w*)")
SH_FUNC = re.compile(r"^\s*(?:function\s+)?(?P<nome>[A-Za-z_][\w-]*)\s*\(\)\s*\{")
# Textos que aparecem na tela: literais com letras, de 3 a 70 caracteres.
TEXTO = re.compile(r'"((?:[^"\\]|\\.){3,70})"')
PARECE_TEXTO = re.compile(r"[A-Za-zÀ-ÿ]{2}")
NAO_E_TEXTO = re.compile(r"^[a-z0-9_.:/-]+$|^\{|::|^#|\\n.*\\n|^[A-Z_]+$")


def elegivel(caminho: str) -> bool:
    rel = Path(caminho)
    partes = rel.parts
    if not partes or ".." in partes or rel.is_absolute():
        return False
    if any(p in PASTAS_IGNORADAS for p in partes[:-1]):
        return False
    if partes[:2] == ("docs", "ia"):
        return False
    if rel.name.lower() in SEGREDOS or rel.suffix.lower() in EXTENSOES_IGNORADAS:
        return False
    if re.search(r"(^|[/._-])(secret|senha|password|credential|private[-_]?key)([/._-]|$)", caminho.lower()):
        return False
    return True


def arquivos_candidatos() -> list[str]:
    try:
        r = subprocess.run(
            ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
            cwd=RAIZ, capture_output=True, check=True, timeout=20,
        )
        nomes = [p.decode("utf-8", "replace") for p in r.stdout.split(b"\0") if p]
    except (OSError, subprocess.SubprocessError):
        nomes = [p.relative_to(RAIZ).as_posix() for p in RAIZ.rglob("*") if p.is_file()]
    return sorted(
        p for p in set(nomes)
        if elegivel(p) and (RAIZ / p).is_file() and not (RAIZ / p).is_symlink()
    )


def ler_indice() -> dict[str, dict]:
    try:
        dados = json.loads(INDICE.read_text(encoding="utf-8"))
        if dados.get("esquema") == ESQUEMA and isinstance(dados.get("arquivos"), dict):
            return dados["arquivos"]
    except (OSError, ValueError, TypeError):
        pass
    return {}


def resumo(texto: str, linguagem: str) -> str:
    """Primeira linha útil da documentação do arquivo."""
    linhas = texto.splitlines()
    if linguagem == "Rust":
        for linha in linhas:
            if linha.startswith("//!"):
                conteudo = linha[3:].strip()
                if conteudo and not conteudo.startswith("#") and not conteudo.startswith("```"):
                    return conteudo
            elif linha.strip() and not linha.startswith("//"):
                break
    elif linguagem == "Python":
        m = re.search(r'^\s*(?:#!.*\n)?\s*"""(.+?)(?:\n|""")', texto)
        if m:
            return m.group(1).strip()
    elif linguagem == "Markdown":
        for linha in linhas:
            if linha.startswith("#"):
                return linha.lstrip("#").strip()
    elif linguagem in {"Shell", "PowerShell", "YAML", "TOML"}:
        for linha in linhas[:12]:
            s = linha.strip()
            if s.startswith("#") and not s.startswith("#!") and len(s) > 3:
                return s.lstrip("#").strip()
            if linguagem == "YAML" and s.startswith("name:"):
                return s[5:].strip().strip("'\"")
    return ""


def simbolos(texto: str, linguagem: str) -> list[dict]:
    achados: list[dict] = []
    em_testes = False
    for n, linha in enumerate(texto.splitlines(), start=1):
        if linguagem == "Rust":
            if re.match(r"^mod tests\b|^\s*mod tests\s*\{", linha):
                em_testes = True
            m = RUST_ITEM.match(linha)
            if m:
                achados.append({
                    "nome": m.group("nome"), "tipo": m.group("tipo"), "linha": n,
                    "publico": bool(m.group("vis")), "teste": em_testes,
                })
            else:
                m = RUST_IMPL.match(linha)
                if m:
                    nome = m.group("nome")
                    if m.group("trait"):
                        nome = f"{m.group('trait')} for {nome}"
                    achados.append({"nome": nome, "tipo": "impl", "linha": n, "publico": False, "teste": em_testes})
        elif linguagem == "Python":
            m = PY_ITEM.match(linha)
            if m:
                achados.append({"nome": m.group("nome"), "tipo": m.group("tipo"), "linha": n, "publico": not m.group("nome").startswith("_"), "teste": False})
        elif linguagem == "Shell":
            m = SH_FUNC.match(linha)
            if m:
                achados.append({"nome": m.group("nome"), "tipo": "função", "linha": n, "publico": True, "teste": False})
        if len(achados) >= MAX_SIMBOLOS:
            break
    return achados


def textos_da_tela(texto: str) -> list[dict]:
    """Literais que parecem texto mostrado ao operador (botões, menus, avisos)."""
    achados: list[dict] = []
    vistos: set[str] = set()
    for n, linha in enumerate(texto.splitlines(), start=1):
        s = linha.strip()
        if s.startswith("//") or s.startswith("#[") or "tracing::" in s or "expect(" in s:
            continue
        for m in TEXTO.finditer(linha):
            t = m.group(1)
            if not PARECE_TEXTO.search(t) or NAO_E_TEXTO.search(t) or t in vistos:
                continue
            vistos.add(t)
            achados.append({"texto": t, "linha": n})
    return achados


def escrever_se_mudou(caminho: Path, conteudo: str) -> bool:
    if caminho.exists() and caminho.read_text(encoding="utf-8") == conteudo:
        return False
    caminho.write_text(conteudo, encoding="utf-8")
    return True


def construir(forcar: bool = False) -> tuple[dict[str, dict], int, int]:
    anterior = {} if forcar else ler_indice()
    entradas: dict[str, dict] = {}
    novos = reaproveitados = 0
    for rel in arquivos_candidatos():
        caminho = RAIZ / rel
        try:
            bruto = caminho.read_bytes()
        except OSError:
            continue
        soma = hashlib.sha256(bruto).hexdigest()
        cache = anterior.get(rel)
        if cache and cache.get("sha256") == soma:
            entradas[rel] = cache
            reaproveitados += 1
            continue
        linguagem = LINGUAGENS.get(caminho.suffix.lower(), "Outro")
        texto = bruto.decode("utf-8", "replace") if len(bruto) <= MAX_BYTES else ""
        entrada = {
            "sha256": soma,
            "linguagem": linguagem,
            "bytes": len(bruto),
            "resumo": resumo(texto, linguagem),
            "simbolos": simbolos(texto, linguagem),
        }
        if linguagem == "Rust" and rel.startswith("crates/sintonia-ui/"):
            entrada["textos"] = textos_da_tela(texto)
        entradas[rel] = entrada
        novos += 1
    return entradas, novos, reaproveitados


def pasta_do_grupo(rel: str) -> str:
    partes = rel.split("/")
    if partes[0] in {"crates", "apps"} and len(partes) > 1:
        return "/".join(partes[:2])
    if len(partes) == 1:
        return "(raiz)"
    return partes[0]


def itens_principais(meta: dict, limite: int = 6) -> list[str]:
    tipos = [s for s in meta.get("simbolos", []) if s["publico"] and not s["teste"] and s["tipo"] in {"struct", "enum", "trait", "type"}]
    funcoes = [s for s in meta.get("simbolos", []) if s["publico"] and not s["teste"] and s["tipo"] in {"fn", "def", "função"}]
    if not tipos and not funcoes:
        funcoes = [s for s in meta.get("simbolos", []) if not s["teste"] and s["tipo"] in {"fn", "def", "função"}]
    escolhidos = (tipos + funcoes)[:limite]
    return [f"`{s['nome']}`" for s in escolhidos]


def gerar_mapa(entradas: dict[str, dict]) -> str:
    grupos: dict[str, list[str]] = defaultdict(list)
    for rel in entradas:
        grupos[pasta_do_grupo(rel)].append(rel)
    linguagens = Counter(m["linguagem"] for m in entradas.values())
    total_textos = sum(len(m.get("textos", [])) for m in entradas.values())

    linhas = [
        "# Mapa do repositório — Sintonia Stream",
        "",
        "Índice gerado por `python3 scripts/mapa/mapa.py` (não edite à mão). É um guia de",
        "navegação: confirme sempre no código antes de mudar algo.",
        "",
        "## Como achar algo rápido",
        "",
        "```sh",
        "python3 scripts/mapa/mapa.py --buscar \"Quick Play\"   # texto que aparece na tela",
        "python3 scripts/mapa/mapa.py --buscar loudness       # arquivo, função ou tipo",
        "python3 scripts/mapa/mapa.py --buscar add_capture    # nome no código",
        "```",
        "",
        "- **Onde fica cada coisa da tela e de cada recurso:** `docs/ia/onde-fica.md` (escrito à mão).",
        "- **Fatos já conferidos no código:** `docs/ia/notas-verificadas.md`.",
        "- **Arquitetura e regras:** `docs/ARQUITETURA.md` e `CLAUDE.md`.",
        f"- **Índice completo** (símbolos e {total_textos} textos da tela): `docs/ia/indice.json` — não cole o JSON inteiro numa conversa.",
        "",
        "## Linguagens",
        "",
        *(f"- {nome}: {qtd} arquivos" for nome, qtd in linguagens.most_common()),
        "",
    ]
    ordem = sorted(grupos, key=lambda g: (not g.startswith("crates/"), not g.startswith("apps/"), g))
    for grupo in ordem:
        arquivos = sorted(grupos[grupo])
        cabeca = entradas.get(f"{grupo}/src/lib.rs") or entradas.get(f"{grupo}/src/main.rs") or {}
        titulo = f"`{grupo}/`"
        if cabeca.get("resumo"):
            titulo += f" — {cabeca['resumo']}"
        linhas += [f"## {titulo}", "", "| Arquivo | O que tem | Principais itens |", "|---|---|---|"]
        for rel in arquivos:
            meta = entradas[rel]
            curto = rel[len(grupo) + 1:] if grupo not in {"(raiz)"} and rel.startswith(grupo + "/") else rel
            resumo_txt = (meta.get("resumo") or "").replace("|", "\\|")
            itens = " · ".join(itens_principais(meta))
            linhas.append(f"| `{curto}` | {resumo_txt} | {itens} |")
        linhas.append("")
    return "\n".join(linhas)


def atualizar(forcar: bool = False, verificar: bool = False) -> int:
    SAIDA.mkdir(parents=True, exist_ok=True)
    entradas, novos, reaproveitados = construir(forcar)
    indice = json.dumps({"esquema": ESQUEMA, "arquivos": entradas}, indent=1, ensure_ascii=False, sort_keys=True) + "\n"
    mapa = gerar_mapa(entradas)
    if verificar:
        atual_indice = INDICE.read_text(encoding="utf-8") if INDICE.exists() else ""
        atual_mapa = MAPA.read_text(encoding="utf-8") if MAPA.exists() else ""
        desatualizado = atual_indice != indice or atual_mapa != mapa
        if desatualizado:
            print("Mapa desatualizado: rode `python3 scripts/mapa/mapa.py` e inclua docs/ia/ no commit.")
            return 1
        print(f"Mapa em dia ({len(entradas)} arquivos).")
        return 0
    escreveu_indice = escrever_se_mudou(INDICE, indice)
    escreveu_mapa = escrever_se_mudou(MAPA, mapa)
    print(f"{len(entradas)} arquivos: {novos} novos/alterados, {reaproveitados} sem mudança. "
          f"Escritos: índice={escreveu_indice}, mapa={escreveu_mapa}.")
    return 0


def buscar(termo: str) -> list[str]:
    entradas = ler_indice()
    agulha = termo.casefold()
    resultados: list[str] = []

    def add(linha: str) -> bool:
        resultados.append(linha)
        return len(resultados) >= MAX_RESULTADOS

    for rel, meta in sorted(entradas.items()):
        if agulha in rel.casefold() or agulha in (meta.get("resumo") or "").casefold():
            if add(f"{rel}  — {meta.get('resumo') or meta['linguagem']}"):
                return resultados
    for rel, meta in sorted(entradas.items()):
        for s in meta.get("simbolos", []):
            if agulha in s["nome"].casefold():
                marca = " (teste)" if s.get("teste") else ""
                if add(f"{rel}:{s['linha']}  {s['tipo']} {s['nome']}{marca}"):
                    return resultados
    for rel, meta in sorted(entradas.items()):
        for t in meta.get("textos", []):
            if agulha in t["texto"].casefold():
                if add(f"{rel}:{t['linha']}  texto \"{t['texto']}\""):
                    return resultados
    return resultados


def main() -> int:
    parser = argparse.ArgumentParser(description="Mapa do repositório do Sintonia Stream")
    grupo = parser.add_mutually_exclusive_group()
    grupo.add_argument("--buscar", metavar="TERMO", help=f"mostra até {MAX_RESULTADOS} arquivos, símbolos e textos da tela")
    grupo.add_argument("--completo", action="store_true", help="refaz o índice do zero")
    grupo.add_argument("--verificar", action="store_true", help="só confere se o mapa está em dia (CI)")
    args = parser.parse_args()
    if args.buscar:
        atualizar()
        achados = buscar(args.buscar)
        for linha in achados:
            print(linha)
        if not achados:
            print("Nada encontrado. Tente outro termo (parte do nome basta) ou veja docs/ia/onde-fica.md.")
        return 0
    return atualizar(forcar=args.completo, verificar=args.verificar)


if __name__ == "__main__":
    sys.exit(main())
