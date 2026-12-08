#!/usr/bin/env python3
"""Monta a pasta `navegador/` do pacote: o auxiliar da entrada Navegador
(sintonia-navegador) + o runtime do Chromium (CEF) de que ele precisa.

Uso:
    python3 scripts/package/navegador.py <pasta-do-cef> <executavel> <destino>

- <pasta-do-cef>: a pasta do CEF baixada pelo cef-dll-sys
  (ex.: ~/.cache/sintonia-cef/158.0.7/cef_linux_x86_64) ou a própria CEF_PATH;
- <executavel>: o sintonia-navegador(.exe) compilado em release;
- <destino>: a pasta `navegador/` que vai ao lado do Sintonia Stream.

Só o necessário entra: bibliotecas (.dll/.so), os .pak, icudtl.dat, os
snapshots do V8, o SwiftShader (vídeo sem GPU) e só os idiomas pt-BR e en-US
(os outros 200+ arquivos de idioma são 50 MB que ninguém usa aqui). No
Linux o libcef.so vem com os símbolos de depuração (1,4 GB): sai com
`strip` (~285 MB). O CREDITS.html (licenças do Chromium) vai junto.
"""

from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

EXTENSOES = {".dll", ".pak", ".dat", ".bin", ".json", ".html"}
FORA = {"archive.json"}  # metadado do download do cef-dll-sys
IDIOMAS = ("en-US.pak", "pt-BR.pak")


def runtime(cef: Path) -> list[Path]:
    """Arquivos do runtime do CEF (só os da raiz da pasta, sem pastas)."""
    arquivos = []
    for f in sorted(cef.iterdir()):
        if not f.is_file() or f.name in FORA:
            continue
        # .so, .so.1 (libvulkan) e as extensões da lista.
        if f.suffix in EXTENSOES or ".so" in f.suffixes:
            arquivos.append(f)
    return arquivos


def pasta_do_cef(raiz: Path) -> Path | None:
    """Aceita a própria pasta do CEF ou a de CEF_PATH (`<versão>/cef_<so>_<arq>`)."""
    if (raiz / "locales").is_dir():
        return raiz
    for p in sorted(raiz.glob("*/cef_*")) + sorted(raiz.glob("cef_*")):
        if (p / "locales").is_dir():
            return p
    return None


def main() -> int:
    if len(sys.argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    raiz, exe, destino = (Path(a) for a in sys.argv[1:])
    cef = pasta_do_cef(raiz)
    if cef is None:
        print(f"nenhuma pasta do CEF (com locales/) em {raiz}", file=sys.stderr)
        return 1
    if not exe.is_file():
        print(f"auxiliar não encontrado: {exe}", file=sys.stderr)
        return 1

    if destino.exists():
        shutil.rmtree(destino)
    (destino / "locales").mkdir(parents=True)

    shutil.copy2(exe, destino / exe.name)
    for f in runtime(cef):
        shutil.copy2(f, destino / f.name)
    for idioma in IDIOMAS:
        origem = cef / "locales" / idioma
        if not origem.is_file():
            print(f"idioma ausente no CEF: {origem}", file=sys.stderr)
            return 1
        shutil.copy2(origem, destino / "locales" / idioma)

    libcef = destino / "libcef.so"
    if libcef.is_file() and shutil.which("strip"):
        subprocess.run(["strip", "--strip-unneeded", str(libcef)], check=True)

    total = sum(f.stat().st_size for f in destino.rglob("*") if f.is_file())
    print(f"navegador/ pronto em {destino} ({total / 1e6:.0f} MB)")
    for f in sorted(destino.rglob("*")):
        if f.is_file():
            print(f"  {f.relative_to(destino)}  {f.stat().st_size / 1e6:.1f} MB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
