#!/usr/bin/env python3
"""Monta a pasta PORTÁTIL do Sintonia Stream para Windows.

Copia, de uma instalação do GStreamer (MSVC ou MinGW), só os plugins que o
Sintonia Stream usa e todas as DLLs de que eles (e o executável) dependem,
descobertas lendo a tabela de importação dos arquivos PE. Python puro: roda no
Linux (build cruzado) e no Windows (CI).

Uso:
    gstreamer_portatil.py <raiz-do-gstreamer> <pasta-destino> <executavel.exe>

Resultado:
    <destino>/<executavel>.exe + DLLs
    <destino>/lib/gstreamer-1.0/<plugins>.dll
"""

from __future__ import annotations

import shutil
import struct
import sys
from pathlib import Path

# Plugins necessários (nome sem prefixo "gst"/"libgst" e sem ".dll").
PLUGINS = [
    # núcleo e reprodução de arquivos
    "coreelements", "app", "playback", "typefindfunctions", "pbtypes", "autodetect",
    "videoconvertscale", "videorate", "imagefreeze", "deinterlace",
    "interlace",
    # fotos com outra proporção (bordas transparentes) e gravação dividida em partes
    "videobox", "multifile",
    "audioconvert", "audioresample", "audiorate", "volume",
    # contêineres e parsers
    "isomp4", "matroska", "flv", "avi", "asf", "mpegtsdemux", "mpegtsmux", "mpegpsdemux",
    "ogg", "wavparse", "aiff", "id3demux", "apetag", "icydemux",
    "videoparsersbad", "audioparsers", "rawparse", "legacyrawparse",
    # decodificadores
    "libav", "dav1d", "vpx", "theora", "vorbis", "opus", "flac", "mpg123",
    "png", "jpeg", "gdkpixbuf", "gif", "pnm",
    # encoders
    "x264", "openh264", "voaacenc",
    # aceleração por hardware no Windows
    "mediafoundation", "nvcodec", "qsv", "amfcodec", "d3d11", "d3d12",
    # transmissão
    "rtmp2", "rtmp", "srt",
    # saída de áudio para fones/caixas (monitor) e entrada de microfones/placas de som
    "wasapi", "wasapi2", "directsound", "asio",
    # câmeras: USB/virtuais (Media Foundation, KS, DirectShow), Blackmagic e NDI
    # (DeckLink e NDI exigem o driver Desktop Video / o NDI Runtime instalados)
    "winks", "directshow", "decklink", "ndi",
    # geradores de teste (barras de cor e tom)
    "videotestsrc", "audiotestsrc",
    # entradas por rede: SRT/RTMP (acima), RTSP, RTP/UDP, HTTP e HLS/DASH
    "udp", "tcp", "rtsp", "rtp", "rtpmanager", "sdpelem", "soup", "adaptivedemux2", "hls", "dash",
]

# Bibliotecas carregadas em tempo de execução (não aparecem nas importações do PE):
# o plugin "soup" abre a libsoup sozinho.
DLLS_DINAMICAS = ["libsoup-3.0-0.dll"]

# DLLs do próprio Windows / runtime do sistema (não são copiadas).
SISTEMA_PREFIXOS = ("api-ms-win-", "ext-ms-")
SISTEMA = {
    "kernel32.dll", "user32.dll", "gdi32.dll", "advapi32.dll", "shell32.dll", "ole32.dll",
    "oleaut32.dll", "ws2_32.dll", "msvcrt.dll", "ucrtbase.dll", "ntdll.dll", "winmm.dll",
    "dnsapi.dll", "iphlpapi.dll", "shlwapi.dll", "comctl32.dll", "comdlg32.dll", "imm32.dll",
    "dwmapi.dll", "uxtheme.dll", "opengl32.dll", "d3d11.dll", "d3d12.dll", "dxgi.dll",
    "d3dcompiler_47.dll", "dcomp.dll", "mfplat.dll", "mf.dll", "mfreadwrite.dll",
    "mfuuid.dll", "evr.dll", "propsys.dll", "setupapi.dll", "cfgmgr32.dll", "crypt32.dll",
    "bcrypt.dll", "secur32.dll", "userenv.dll", "version.dll", "winhttp.dll", "wininet.dll",
    "dbghelp.dll", "psapi.dll", "powrprof.dll", "hid.dll", "mswsock.dll", "ncrypt.dll",
    "normaliz.dll", "rpcrt4.dll", "wintrust.dll", "avrt.dll", "ksuser.dll", "mmdevapi.dll",
    "dsound.dll", "dwrite.dll", "d2d1.dll", "windowscodecs.dll", "msimg32.dll", "usp10.dll",
    "gdiplus.dll", "netapi32.dll", "wtsapi32.dll", "mpr.dll", "credui.dll", "sspicli.dll",
    "vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "msvcp140_1.dll",
    "nvcuda.dll", "nvencodeapi64.dll", "nvcuvid.dll", "libmfx.dll", "amfrt64.dll",
    "d3d9.dll", "dxva2.dll", "mfplay.dll", "strmiids.dll", "winusb.dll", "ntoskrnl.exe",
    "shcore.dll", "dinput8.dll", "xinput1_4.dll", "glu32.dll", "dxcore.dll",
    "wsock32.dll", "bcryptprimitives.dll", "combase.dll", "pdh.dll",
}


def importacoes(caminho: Path) -> list[str]:
    """Nomes das DLLs importadas (normais e delay-load) por um arquivo PE."""
    dados = caminho.read_bytes()
    if dados[:2] != b"MZ":
        return []
    pe = struct.unpack_from("<I", dados, 0x3C)[0]
    if dados[pe:pe + 4] != b"PE\0\0":
        return []
    coff = pe + 4
    secoes_n = struct.unpack_from("<H", dados, coff + 2)[0]
    opt_tam = struct.unpack_from("<H", dados, coff + 16)[0]
    opt = coff + 20
    magia = struct.unpack_from("<H", dados, opt)[0]
    dirs = opt + (112 if magia == 0x20B else 96)
    secoes = []
    for i in range(secoes_n):
        s = opt + opt_tam + i * 40
        tam_virt, rva, tam_bruto, ptr = struct.unpack_from("<IIII", dados, s + 8)
        secoes.append((rva, max(tam_virt, tam_bruto), ptr))

    def deslocamento(rva: int) -> int | None:
        for inicio, tam, ptr in secoes:
            if inicio <= rva < inicio + tam:
                return rva - inicio + ptr
        return None

    def texto(rva: int) -> str:
        o = deslocamento(rva)
        if o is None:
            return ""
        fim = dados.index(b"\0", o)
        return dados[o:fim].decode("ascii", "replace")

    nomes: list[str] = []
    # Diretório 1 = importações; 13 = importações atrasadas (delay-load).
    for indice, tam_entrada, campo_nome in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from("<I", dados, dirs + indice * 8)[0]
        o = deslocamento(rva) if rva else None
        while o is not None and o + tam_entrada <= len(dados):
            entrada = dados[o:o + tam_entrada]
            if not any(entrada):
                break
            nome_rva = struct.unpack_from("<I", entrada, campo_nome)[0]
            if nome_rva:
                nomes.append(texto(nome_rva))
            o += tam_entrada
    return [n for n in nomes if n]


def eh_do_sistema(nome: str) -> bool:
    n = nome.lower()
    return n in SISTEMA or n.startswith(SISTEMA_PREFIXOS)


def main() -> int:
    if len(sys.argv) != 4:
        print(__doc__)
        return 2
    raiz, destino, exe = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
    bin_dir, plugins_dir = raiz / "bin", raiz / "lib" / "gstreamer-1.0"
    disponiveis = {p.name.lower(): p for p in bin_dir.glob("*.dll")}

    destino_plugins = destino / "lib" / "gstreamer-1.0"
    destino_plugins.mkdir(parents=True, exist_ok=True)

    pendentes: list[Path] = [exe]
    for nome in PLUGINS:
        achados = [p for p in plugins_dir.glob("*.dll")
                   if p.stem.lower() in (f"gst{nome}", f"libgst{nome}")]
        if not achados:
            print(f"  (plugin ausente nesta instalação: {nome})")
        for plugin in achados:
            shutil.copy2(plugin, destino_plugins / plugin.name)
            pendentes.append(plugin)

    # Módulos do GIO (TLS para RTMPS/HTTPS). O GLib procura em
    # <pasta da libgio>/lib/gio/modules, ou seja, <destino>/lib/gio/modules.
    gio_origem = raiz / "lib" / "gio" / "modules"
    if gio_origem.is_dir():
        gio_destino = destino / "lib" / "gio" / "modules"
        gio_destino.mkdir(parents=True, exist_ok=True)
        for modulo in gio_origem.glob("*.dll"):
            shutil.copy2(modulo, gio_destino / modulo.name)
            pendentes.append(modulo)

    copiadas: set[str] = set()
    faltando: set[str] = set()
    for nome in DLLS_DINAMICAS:
        origem = disponiveis.get(nome.lower())
        if origem is None:
            print(f"  (biblioteca ausente nesta instalação: {nome})")
            continue
        copiadas.add(nome.lower())
        shutil.copy2(origem, destino / origem.name)
        pendentes.append(origem)
    while pendentes:
        arquivo = pendentes.pop()
        for dep in importacoes(arquivo):
            chave = dep.lower()
            if chave in copiadas or eh_do_sistema(dep):
                continue
            origem = disponiveis.get(chave)
            if origem is None:
                faltando.add(dep)
                continue
            copiadas.add(chave)
            shutil.copy2(origem, destino / origem.name)
            pendentes.append(origem)

    print(f"Plugins: {len(list(destino_plugins.glob('*.dll')))} · DLLs: {len(copiadas)}")
    if faltando:
        print("Dependências não encontradas (devem vir do sistema):", ", ".join(sorted(faltando)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
