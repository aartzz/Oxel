"""Download the images referenced by data/html so the prototype can draw them offline."""
import hashlib, html, pathlib, re, urllib.request
from concurrent.futures import ThreadPoolExecutor
root = pathlib.Path(__file__).parent / "data"; out = root / "img"; out.mkdir(exist_ok=True)
urls = sorted({html.unescape(u) for f in (root/"html").glob("*.html") for u in re.findall(r'<img[^>]* src="(https?://[^"]+)"', f.read_text())})
EXT = {"image/svg+xml": "svg", "image/png": "png", "image/gif": "gif", "image/jpeg": "jpg", "image/webp": "webp"}
def get(u):
    try:
        r = urllib.request.urlopen(urllib.request.Request(u, headers={"User-Agent": "Mozilla/5.0"}), timeout=20)
        kind = r.headers.get_content_type(); data = r.read(8_000_000)
        p = out / f"{hashlib.md5(u.encode()).hexdigest()}.{EXT.get(kind, 'bin')}"; p.write_bytes(data)
        return u, p, kind
    except Exception as e: return u, None, str(e)[:60]
with ThreadPoolExecutor(8) as ex: res = list(ex.map(get, urls))
(out / "index.tsv").write_text("".join(f"{u}\t{p}\n" for u, p, _ in res if p))
from collections import Counter; print(len(urls), "urls", Counter(k for _, _, k in res).most_common(8))
