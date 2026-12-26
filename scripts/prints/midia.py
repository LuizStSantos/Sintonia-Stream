#!/usr/bin/env python3
"""Mídias de exemplo para os prints do README (scripts/prints/readme.sh).

Tudo é desenhado aqui (Pillow), sem imagem de terceiros: cenários com luzes
desfocadas, um campo de futebol visto de cima, uma vinheta de abertura e a
logo do Sintonia no canto (com fundo transparente, para a camada de overlay).
Sempre igual (sementes fixas), para os prints não mudarem sem motivo.

Uso: midia.py <pasta> — grava PNGs e a sequência de quadros da Câmera 1
(<pasta>/quadros/q0000.png …), que o readme.sh transforma em vídeo.
"""

import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

RAIZ = Path(__file__).resolve().parents[2]
FONTE = RAIZ / "crates/sintonia-ui/assets/fonts/SpaceGrotesk-Variable.ttf"
ICONE = RAIZ / "assets/icons/icone-1024.png"

W, H = 1920, 1080
QUADROS = 240  # 8 s a 30 quadros por segundo
LADO_VIDEO = (1280, 720)


def degrade(w, h, cima, baixo):
    """Degradê vertical de `cima` para `baixo` (RGB)."""
    faixa = Image.new("RGB", (1, h))
    for y in range(h):
        t = y / max(h - 1, 1)
        faixa.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(cima, baixo)))
    return faixa.resize((w, h))


def luzes(w, h, cores, semente, quantas, t=0.0, raio=(20, 90), faixa=(0.0, 0.75)):
    """Círculos de luz (bokeh) desfocados; `t` (0–1) anda com eles devagar."""
    rng = random.Random(semente)
    camada = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(camada)
    for _ in range(quantas):
        x0 = rng.uniform(-0.1, 1.1) * w
        y0 = rng.uniform(*faixa) * h
        r = rng.uniform(*raio) * w / 1920
        cor = rng.choice(cores)
        alfa = rng.randint(50, 150)
        vel = rng.uniform(-0.08, 0.08) * w
        fase = rng.uniform(0, math.tau)
        x = x0 + vel * t
        y = y0 + math.sin(fase + t * math.tau) * 6 * h / 1080
        pulso = 0.85 + 0.15 * math.sin(fase * 2 + t * math.tau * 2)
        d.ellipse((x - r, y - r, x + r, y + r), fill=(*cor, round(alfa * pulso)))
    return camada.filter(ImageFilter.GaussianBlur(14 * w / 1920))


def estudio(t=0.0, w=W, h=H):
    """Câmera 1: estúdio azul, com a bancada embaixo e luzes ao fundo."""
    img = degrade(w, h, (8, 18, 44), (2, 6, 16)).convert("RGBA")
    img.alpha_composite(
        luzes(w, h, [(70, 160, 255), (120, 220, 255), (255, 255, 255), (40, 90, 220)], 7, 45, t)
    )
    # Tudo o que é semitransparente vai numa camada à parte (desenhar direto
    # troca o pixel em vez de misturar).
    frente = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(frente)
    # Telão atrás da bancada.
    d.rounded_rectangle(
        (w * 0.56, h * 0.16, w * 0.9, h * 0.56), radius=round(10 * w / 1920),
        fill=(20, 60, 130, 190), outline=(90, 170, 255, 220), width=max(2, round(3 * w / 1920)),
    )
    for i in range(5):
        y = h * (0.24 + i * 0.06)
        d.rectangle((w * 0.6, y, w * (0.86 - 0.05 * (i % 2)), y + h * 0.018), fill=(120, 190, 255, 120))
    # Bancada.
    d.polygon(
        [(0, h * 0.74), (w, h * 0.70), (w, h), (0, h)], fill=(10, 22, 48, 255)
    )
    d.line([(0, h * 0.74), (w, h * 0.70)], fill=(90, 170, 255, 255), width=max(2, round(4 * w / 1920)))
    img.alpha_composite(frente)
    return img.convert("RGB")


def palco():
    """Câmera 2: palco âmbar com canhão de luz."""
    img = degrade(W, H, (40, 14, 6), (8, 3, 2)).convert("RGBA")
    cone = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(cone).polygon(
        [(W * 0.46, 0), (W * 0.54, 0), (W * 0.72, H), (W * 0.28, H)], fill=(255, 190, 110, 70)
    )
    img.alpha_composite(cone.filter(ImageFilter.GaussianBlur(40)))
    img.alpha_composite(
        luzes(W, H, [(255, 170, 60), (255, 210, 120), (255, 120, 40), (255, 240, 200)], 11, 50)
    )
    chao = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(chao).ellipse((W * 0.3, H * 0.86, W * 0.7, H * 1.04), fill=(255, 180, 90, 70))
    img.alpha_composite(chao.filter(ImageFilter.GaussianBlur(30)))
    return img.convert("RGB")


def campo():
    """Câmera 3: campo de futebol visto de cima, com faixas e o círculo central."""
    img = Image.new("RGB", (W, H))
    d = ImageDraw.Draw(img)
    faixas = 12
    for i in range(faixas):
        cor = (34, 120, 52) if i % 2 == 0 else (30, 108, 46)
        d.rectangle((i * W / faixas, 0, (i + 1) * W / faixas, H), fill=cor)
    branco = (235, 245, 235)
    d.line([(W / 2, 0), (W / 2, H)], fill=branco, width=6)
    r = H * 0.2
    d.ellipse((W / 2 - r, H / 2 - r, W / 2 + r, H / 2 + r), outline=branco, width=6)
    d.ellipse((W / 2 - 10, H / 2 - 10, W / 2 + 10, H / 2 + 10), fill=branco)
    d.rectangle((-6, H * 0.22, W * 0.14, H * 0.78), outline=branco, width=6)
    d.rectangle((W * 0.86, H * 0.22, W + 6, H * 0.78), outline=branco, width=6)
    sombra = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(sombra).rectangle((0, 0, W, H), outline=(0, 0, 0, 120), width=160)
    out = img.convert("RGBA")
    out.alpha_composite(sombra.filter(ImageFilter.GaussianBlur(80)))
    return out.convert("RGB")


def fonte(tamanho, peso="Bold"):
    f = ImageFont.truetype(str(FONTE), tamanho)
    try:
        f.set_variation_by_name(peso)
    except (OSError, ValueError):
        pass
    return f


def abertura():
    """VT de abertura: degradê vibrante com o nome do programa."""
    img = degrade(W, H, (120, 20, 90), (240, 90, 40)).convert("RGBA")
    formas = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(formas)
    for i in range(7):
        x = W * (0.05 + i * 0.16)
        d.polygon([(x, H), (x + W * 0.22, 0), (x + W * 0.28, 0), (x + W * 0.06, H)],
                  fill=(255, 255, 255, 18))
    img.alpha_composite(formas)
    d = ImageDraw.Draw(img)
    titulo = "BOA TARDE"
    f = fonte(190)
    bw = d.textlength(titulo, font=f)
    d.text(((W - bw) / 2, H * 0.36), titulo, font=f, fill=(255, 255, 255, 255))
    sub = "AO VIVO DE SÃO PAULO"
    fs = fonte(56, "Medium")
    sw = d.textlength(sub, font=fs)
    d.text(((W - sw) / 2, H * 0.58), sub, font=fs, fill=(255, 230, 210, 255))
    return img.convert("RGB")


def logo_no_canto():
    """Logo do Sintonia no canto de cima, à direita, com o resto transparente."""
    img = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    icone = Image.open(ICONE).convert("RGBA").resize((120, 120), Image.LANCZOS)
    img.alpha_composite(icone, (W - 120 - 70, 56))
    return img


def main():
    pasta = Path(sys.argv[1])
    quadros = pasta / "quadros"
    quadros.mkdir(parents=True, exist_ok=True)
    palco().save(pasta / "camera-2.png")
    campo().save(pasta / "camera-3.png")
    abertura().save(pasta / "abertura.png")
    logo_no_canto().save(pasta / "logo.png")
    estudio().save(pasta / "camera-1.png")
    w, h = LADO_VIDEO
    for i in range(QUADROS):
        estudio(i / QUADROS, w, h).save(quadros / f"q{i:04d}.png", compress_level=1)


if __name__ == "__main__":
    main()
