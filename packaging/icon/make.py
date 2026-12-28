"""Genera los iconos de Tramoya: una polea de escenario con su cuerda.

Uso: python packaging/icon/make.py   (necesita Pillow)
"""
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).parent
BG, BRASS, DARK, RED = (27, 27, 31), (233, 169, 75), (20, 20, 23), (235, 87, 87)
S = 1024  # lienzo de dibujo; se reduce después para suavizar bordes


def draw() -> Image.Image:
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((40, 40, 984, 984), 210, fill=BG)
    # Cuerda: baja por ambos lados de la polea.
    d.rectangle((226, 400, 282, 790), fill=BRASS)
    d.rectangle((742, 400, 798, 640), fill=BRASS)
    # Polea.
    d.ellipse((226, 146, 798, 718), fill=BRASS)
    d.ellipse((282, 202, 742, 662), fill=BG)
    d.ellipse((330, 250, 694, 614), fill=BRASS)
    # El eje es un botón de grabar.
    d.ellipse((400, 320, 624, 544), fill=DARK)
    d.ellipse((432, 352, 592, 512), fill=RED)
    # Contrapeso.
    d.rounded_rectangle((164, 760, 344, 880), 26, fill=BRASS)
    return img


SVG = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">
<rect x="40" y="40" width="944" height="944" rx="210" fill="#1b1b1f"/>
<g fill="#e9a94b"><path d="M226 400h56v390h-56zM742 400h56v240h-56z"/><circle cx="512" cy="432" r="286"/></g>
<circle cx="512" cy="432" r="230" fill="#1b1b1f"/><circle cx="512" cy="432" r="182" fill="#e9a94b"/>
<circle cx="512" cy="432" r="112" fill="#141417"/><circle cx="512" cy="432" r="80" fill="#eb5757"/>
<rect x="164" y="760" width="180" height="120" rx="26" fill="#e9a94b"/></svg>
"""

if __name__ == "__main__":
    icon = draw()
    for size in (32, 48, 128, 256, 512):
        icon.resize((size, size), Image.LANCZOS).save(HERE / f"tramoya-{size}.png", optimize=True)
    icon.resize((256, 256), Image.LANCZOS).save(
        HERE / "tramoya.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    )
    (HERE / "tramoya.svg").write_text(SVG, encoding="utf-8", newline="\n")
