"""Build the Chinese display font subset used by headings.

The page is rendered in Chinese, every glyph that is drawn with the display
family is collected, and Noto Sans SC (SIL OFL 1.1) is cut down to those
characters with its weight axis limited to 500-700.

Usage: python scripts/build-display-font.py [page-url] [source-font]
The page URL defaults to the Vite dev server.
"""
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / 'public' / 'fonts' / 'rc-display-sc.woff2'
URL = sys.argv[1] if len(sys.argv) > 1 else 'http://127.0.0.1:4173/'
SOURCE = sys.argv[2] if len(sys.argv) > 2 else 'C:/Windows/Fonts/NotoSansSC-VF.ttf'

COLLECT = """() => {
  const text = new Set()
  for (const el of document.querySelectorAll('body *')) {
    if (!getComputedStyle(el).fontFamily.includes('RC Display SC')) continue
    for (const node of el.childNodes) if (node.nodeType === 3) for (const ch of node.textContent) text.add(ch)
  }
  return [...text].join('')
}"""


def collect(url):
    with sync_playwright() as p:
        browser = p.chromium.launch(channel='chrome')  # The system Chrome; no browser download needed.
        page = browser.new_page(viewport={'width': 1440, 'height': 900})
        page.add_init_script("localStorage.setItem('rc-language', 'zh')")
        page.goto(url, wait_until='networkidle')
        chars = set(page.evaluate(COLLECT))
        browser.close()
    # Full-width punctuation that headings may gain later.
    return ''.join(sorted(chars | set('，。、：；！？“”‘’（）《》…—·')))


def main():
    chars = collect(URL)
    cjk = [c for c in chars if ord(c) > 0x2000]
    print(f'{len(cjk)} display characters')
    # Subset first: instancing the full 17 MB font is far slower than instancing the cut.
    font = TTFont(SOURCE)
    options = subset.Options()
    options.layout_features = ['*']
    options.name_IDs = ['*']
    options.notdef_outline = True
    sub = subset.Subsetter(options)
    sub.populate(text=''.join(cjk))
    sub.subset(font)
    font = instancer.instantiateVariableFont(font, {'wght': (500, 700)})
    OUT.parent.mkdir(parents=True, exist_ok=True)
    font.flavor = 'woff2'
    font.save(OUT)
    print(f'{OUT.relative_to(ROOT)}: {OUT.stat().st_size / 1024:.1f} KB')


if __name__ == '__main__':
    main()
