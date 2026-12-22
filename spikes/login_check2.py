"""Q3, part 2: how do organizations that restrict OAuth apps answer Oxel on PUBLIC repos, and do tokens renew without a secret?

Usage: python3 login_check2.py CLIENT_ID     (read-only; tokens stay in memory and are never printed)
       python3 login_check2.py --gh          (same reads with the gh login, no sign-in)
"""
import concurrent.futures, json, subprocess, sys, time
src = open(__file__.replace("check2", "check")).read(); exec(src[src.index("import json"):src.index("def check(")])
REPOS = """microsoft/vscode kubernetes/kubernetes rust-lang/rust vercel/next.js golang/go swiftlang/swift nodejs/node denoland/deno astral-sh/ruff cli/cli
tauri-apps/tauri zed-industries/zed home-assistant/core grafana/grafana hashicorp/terraform elastic/elasticsearch angular/angular docker/compose openai/codex
anthropics/claude-code react/react python/cpython django/django rails/rails pytorch/pytorch tensorflow/tensorflow electron/electron flutter/flutter Homebrew/brew mozilla/pdf.js""".split()

def reads(name, token):
    def graph(r):
        q = {"query": "query($o:String!,$n:String!){repository(owner:$o,name:$n){issues(first:1){nodes{title}} pullRequests(first:1){nodes{title}}}}", "variables": dict(zip("on", r.split("/")))}
        req = urllib.request.Request("https://api.github.com/graphql", json.dumps(q).encode(), {"Authorization": f"Bearer {token}"})
        try: return json.load(urllib.request.urlopen(req, timeout=20))
        except urllib.error.HTTPError as e: return {"errors": [{"type": f"HTTP {e.code}", "message": e.read().decode()[:200]}]}
    with concurrent.futures.ThreadPoolExecutor(5) as pool:
        rest, graphs = pool.map(lambda r: get(f"/repos/{r}/issues?per_page=1", token), REPOS), pool.map(graph, REPOS)
        rest, graphs = dict(zip(REPOS, rest)), dict(zip(REPOS, graphs))
    bad = {r: (s, b.get("message", "") if isinstance(b, dict) else "") for r, (s, _, b) in rest.items() if s != 200}
    gbad = {r: (g["errors"][0].get("type"), g["errors"][0]["message"]) for r, g in graphs.items() if g.get("errors")}
    print(f"\n[{name}] {len(REPOS)} public repos\n  REST: {len(REPOS) - len(bad)} readable, {len(bad)} refused {sorted(bad)}\n  GraphQL: {len(REPOS) - len(gbad)} readable, {len(gbad)} refused {sorted(gbad)}")
    for kind, d in (("REST", bad), ("GraphQL", gbad)):
        if d: r, (s, m) = next(iter(d.items())); print(f"  example {kind} answer for {r}: {s} - {m}")

gh = lambda: reads("gh login", subprocess.run(["gh", "auth", "token"], capture_output=True, text=True).stdout.strip())
if sys.argv[1:] == ["--gh"]: gh(); sys.exit()
if len(sys.argv) < 2: sys.exit(__doc__)
client = sys.argv[1]
main = src[src.index("start = post("):src.index('check("our app"')]
exec(main)
reads("Oxel", t["access_token"])
n = post("https://github.com/login/oauth/access_token", client_id=client, grant_type="refresh_token", refresh_token=t.get("refresh_token", ""))
if "access_token" in n: print(f"\nRenewed without a client secret: yes. New token works: HTTP {get('/user', n['access_token'])[0]}. Old token now: HTTP {get('/user', t['access_token'])[0]}")
else: print(f"\nRenewed without a client secret: no - {n.get('error')}: {n.get('error_description')}")
