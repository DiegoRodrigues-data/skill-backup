#!/usr/bin/env python3
"""Desenha o ícone do Skill Backup em estilo de papel recortado (1024 x 1024).

Uso: python3 packaging/icone.py packaging/icone.png              (borda rasgada: README e janela)
     python3 packaging/icone.py packaging/macos/icone.png --macos
O macOS 26+ põe uma moldura cinza em ícones de contorno irregular; com --macos o papel
preenche exatamente o quadrado arredondado padrão da Apple.
Só é preciso ao mudar o desenho: o PNG fica versionado. Requer pillow, numpy, scipy e a
fonte Arial Rounded Bold (vem no macOS).
"""
import math
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy import ndimage as nd

K = 2  # desenha no dobro e reduz no fim
N = 1024 * K
FONTE = "/System/Library/Fonts/Supplemental/Arial Rounded Bold.ttf"
CREME, AZUL, AMARELO, ESCURO = (238, 216, 176), (47, 155, 176), (244, 181, 27), (66, 55, 49)
rng = np.random.default_rng(7)


def ruido(sigma):
    """Ruído suave com desvio padrão 1."""
    s = sigma * K
    f = max(1, int(s / 3))
    n = nd.gaussian_filter(rng.standard_normal((N // f + 2, N // f + 2)), s / f)
    n = nd.zoom(n, f, order=1)[:N, :N]
    return (n - n.mean()) / n.std()


def mascara(desenhar):
    img = Image.new("L", (N, N), 0)
    desenhar(ImageDraw.Draw(img))
    return np.asarray(img, dtype=np.float32) / 255


def irregular(m, forca):
    """Borda de tesoura/rasgo: desloca a máscara com ruído. forca = [(escala, pixels)]."""
    yy, xx = np.mgrid[0:N, 0:N].astype(np.float32)
    for sigma, px in forca:
        yy += ruido(sigma) * px * K
        xx += ruido(sigma) * px * K
    return nd.map_coordinates(m, [yy, xx], order=1)


# Relevo do papel, iluminado de cima e da esquerda.
relevo = 1.1 * ruido(9) + 0.4 * ruido(3.5) + 0.13 * ruido(1.3)
luz = nd.sobel(relevo, 0) + nd.sobel(relevo, 1)
luz = nd.gaussian_filter(luz, 0.6 * K)
luz /= luz.std()
fibra = ruido(0.6)

tela = np.zeros((N, N, 4), dtype=np.float32)


def por_cima(rgb, alfa):
    a = alfa[..., None]
    fundo = tela[..., 3:4]
    saida = a + fundo * (1 - a)
    tela[..., :3] = np.where(saida > 0, (rgb * a + tela[..., :3] * fundo * (1 - a)) / np.maximum(saida, 1e-6), 0)
    tela[..., 3:4] = saida


def camada(m, cor, altura=7, textura=0.026):
    """Uma folha de papel: sombra projetada, cor com textura e borda com espessura."""
    for dist, borrao, forca in ((altura, altura * 0.9, 0.42), (altura * 0.4, altura * 0.3, 0.35)):
        sombra = nd.shift(nd.gaussian_filter(m, borrao * K), (dist * K, dist * 0.55 * K), order=1)
        por_cima(np.array([52, 36, 24], np.float32), np.clip(sombra, 0, 1) * forca)
    borda = nd.gaussian_filter(m, 2.2 * K)
    chanfro = nd.sobel(borda, 0) + nd.sobel(borda, 1)
    chanfro = np.clip(chanfro / (np.abs(chanfro).max() + 1e-6), -1, 1)
    tom = 1 + textura * luz + 0.018 * fibra + 0.17 * chanfro
    por_cima(np.clip(np.array(cor, np.float32) * tom[..., None], 0, 255), np.clip(m, 0, 1))


def ret(d, x0, y0, x1, y1, r):
    d.rounded_rectangle([x0 * K, y0 * K, x1 * K, y1 * K], r * K, fill=255)


def linha(d, pontos, largura):
    r = largura / 2
    for (x0, y0), (x1, y1) in zip(pontos, pontos[1:]):
        passos = max(1, int(math.hypot(x1 - x0, y1 - y0)))
        for i in range(passos + 1):
            x, y = x0 + (x1 - x0) * i / passos, y0 + (y1 - y0) * i / passos
            d.ellipse([(x - r) * K, (y - r) * K, (x + r) * K, (y + r) * K], fill=255)


TESOURA = [(14, 0.9), (2.5, 0.35)]

MACOS = "--macos" in sys.argv
if MACOS:
    # --- folha inteira no formato do sistema (824 de 1024, cantos de 185), sem sombra
    m = mascara(lambda d: ret(d, 100, 100, 924, 924, 185))
    tom = 1 + 0.032 * luz + 0.02 * fibra
    por_cima(np.clip(np.array(CREME, np.float32) * tom[..., None], 0, 255), m)
else:
    # --- base rasgada: uma folha mais clara aparece na beirada do rasgo
    base = mascara(lambda d: ret(d, 106, 106, 918, 918, 168))
    camada(irregular(base, [(30, 4), (10, 2.6), (3.5, 1.2)]), (244, 227, 193), altura=1)
    base = mascara(lambda d: ret(d, 117, 115, 909, 907, 160))
    m = irregular(base, [(30, 3.5), (10, 2.8), (3.5, 1.3)])
    tom = 1 + 0.032 * luz + 0.02 * fibra
    por_cima(np.clip(np.array(CREME, np.float32) * tom[..., None], 0, 255), nd.gaussian_filter(m, 1.2 * K))

# --- seta amarela, saindo de trás do S
ini, fim = np.array([470, 500]), np.array([704, 172])
dire = (fim - ini) / np.linalg.norm(fim - ini)
lado = np.array([-dire[1], dire[0]])


def seta(d):
    colo = fim - dire * 128
    linha(d, [tuple(ini), tuple(colo)], 78)
    ponta = [fim - dire * 10, fim - dire * 142 + lado * 104, fim - dire * 142 - lado * 104]
    d.polygon([tuple(p * K) for p in ponta], fill=255)
    linha(d, [tuple(p) for p in ponta + ponta[:1]], 26)


camada(irregular(mascara(seta), TESOURA), AMARELO, altura=8)

# --- S azul
cx, rx, ry, cy1, cy2 = 352, 102, 78, 308, 464
pts = [(cx + rx * math.cos(math.radians(a)), cy1 + ry * math.sin(math.radians(a))) for a in range(-28, -271, -3)]
pts += [(cx + rx * math.cos(math.radians(a)), cy2 + ry * math.sin(math.radians(a))) for a in range(-90, 153, 3)]
camada(irregular(mascara(lambda d: linha(d, pts, 100)), TESOURA), AZUL, altura=9)

# --- pilha de armazenamento
for i in range(3):
    y = 394 + i * 74
    camada(irregular(mascara(lambda d: ret(d, 632, y, 848, y + 62, 17)), TESOURA), AZUL, altura=5)

    def detalhes(d):
        d.ellipse([658 * K, (y + 20) * K, 680 * K, (y + 42) * K], fill=255)
        ret(d, 706, y + 23, 822 - (i % 2) * 34, y + 39, 8)

    camada(irregular(mascara(detalhes), [(9, 0.4)]), ESCURO, altura=2.5)

# --- nome
fonte = ImageFont.truetype(FONTE, (113 if MACOS else 122) * K)
t1, t2 = "Skill", "Backup"
l1, l2 = fonte.getlength(t1), fonte.getlength(t2)
x, y = (N - l1 - l2) / 2, 742 * K


def texto(s, x0, grosso):
    return mascara(lambda d: d.text((x0, y), s, font=fonte, fill=255, anchor="lm", stroke_width=int(grosso * K)))


contorno = np.maximum(texto(t1, x, 27), texto(t2, x + l1, 27))
contorno = np.maximum(contorno, nd.binary_fill_holes(contorno > 0.5))
camada(irregular(contorno, TESOURA), ESCURO, altura=8)
camada(irregular(texto(t1, x, 3.5), [(12, 0.5)]), (246, 231, 202), altura=4)
camada(irregular(texto(t2, x + l1, 3.5), [(12, 0.5)]), AMARELO, altura=4)

rgba = np.dstack([tela[..., :3], tela[..., 3] * 255]).clip(0, 255).astype(np.uint8)
saida = sys.argv[1] if len(sys.argv) > 1 else "icone.png"
Image.fromarray(rgba, "RGBA").resize((1024, 1024), Image.LANCZOS).save(saida, optimize=True)
# Versão pequena para a janela (Windows e Linux).
if not MACOS:
    Image.open(saida).resize((128, 128), Image.LANCZOS).save(saida.replace(".png", "-128.png"), optimize=True)
