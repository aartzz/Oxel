"""Collect rendered HTML bodies from public GitHub repos into data/html."""
import json, pathlib, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
out = pathlib.Path(__file__).parent / "data/html"
def gh(*a):
    r = subprocess.run(["gh", "api", *a], capture_output=True, text=True, timeout=60)
    if r.returncode: print("FAIL", a[:2], r.stderr.strip()[:150], file=sys.stderr); return ""
    return r.stdout
READMES = ["rust-lang/rust","facebook/react","microsoft/vscode","zed-industries/zed","torvalds/linux","mermaid-js/mermaid",
  "sindresorhus/awesome","tauri-apps/tauri","astral-sh/ruff","ohmyzsh/ohmyzsh","KaTeX/KaTeX","denoland/deno"]
THREADS = [("rust-lang/rust","PR"),("facebook/react","PR"),("microsoft/vscode","ISSUE"),("cli/cli","ISSUE"),
  ("tauri-apps/tauri","ISSUE"),("astral-sh/ruff","PR"),("mermaid-js/mermaid","ISSUE"),("vercel/next.js","PR")]
Q = """query($q:String!){search(type:ISSUE,first:3,query:$q){nodes{
 ... on Issue{number bodyHTML comments(first:4){nodes{bodyHTML}}}
 ... on PullRequest{number bodyHTML comments(first:4){nodes{bodyHTML}}}}}}"""
def readme(r):
    h = gh(f"repos/{r}/readme", "-H", "Accept: application/vnd.github.html+json")
    if h: (out / f"readme-{r.replace('/','-')}.html").write_text(h)
def thread(t):
    r, kind = t
    q = f"repo:{r} is:{'pr' if kind=='PR' else 'issue'} comments:>6 sort:comments-desc created:>2025-06-01"
    d = gh("graphql", "-f", f"query={Q}", "-f", f"q={q}")
    if not d: return
    for n in json.loads(d)["data"]["search"]["nodes"]:
        for i, h in enumerate([n["bodyHTML"]] + [c["bodyHTML"] for c in n["comments"]["nodes"]]):
            if len(h) > 80: (out / f"thread-{r.replace('/','-')}-{n['number']}-{i}.html").write_text(h)
with ThreadPoolExecutor(4) as ex:
    list(ex.map(readme, READMES)); list(ex.map(thread, THREADS))
files = sorted(out.glob("*.html")); print(len(files), "files,", sum(f.stat().st_size for f in files)//1024, "KB")
