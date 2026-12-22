"""Wrap data/html files as pages with GitHub's stylesheet, for a side-by-side check in Chromium."""
import pathlib
root = pathlib.Path(__file__).parent / "data"; out = root / "ref"; out.mkdir(exist_ok=True)
imgs = dict(l.split("\t") for l in (root/"img/index.tsv").read_text().splitlines())
for f in (root/"html").glob("*.html"):
    body = f.read_text()
    for u, p in imgs.items(): body = body.replace(u.replace("&", "&amp;"), "file://"+p).replace(u, "file://"+p)
    (out/f.name).write_text(f'''<!doctype html><meta charset=utf-8><link rel=stylesheet href="https://cdn.jsdelivr.net/npm/github-markdown-css@5/github-markdown-light.css">
<style>body{{margin:24px;width:812px}}.box{{border:1px solid #d1d9e0;border-radius:6px}}.head{{padding:8px 16px;background:#f6f8fa;border-bottom:1px solid #d1d9e0;color:#59636e;font:14px/21px -apple-system;border-radius:6px 6px 0 0}}.markdown-body{{padding:16px;font-size:14px}}</style>
<div class=box><div class=head>{f.stem}</div><div class=markdown-body>{body}</div></div>''')
print(len(list(out.glob("*.html"))), "reference pages")
