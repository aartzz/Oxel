"""Q3: does our own OAuth app reach notifications, and what does an organization that blocks it answer?

Usage: python3 login_check.py CLIENT_ID [ORG]
Signs in with GitHub's device flow (no client secret). The token stays in memory and is never printed.
"""
import json, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

def post(url, **data):
    req = urllib.request.Request(url, urllib.parse.urlencode(data).encode(), {"Accept": "application/json"})
    try: return json.load(urllib.request.urlopen(req, timeout=20))
    except urllib.error.HTTPError as e: return {"error": f"HTTP {e.code}"}

def get(path, token):
    req = urllib.request.Request("https://api.github.com" + path, headers={"Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json"})
    try:
        r = urllib.request.urlopen(req, timeout=20); return r.status, r.headers, json.load(r)
    except urllib.error.HTTPError as e:
        return e.code, e.headers, json.loads(e.read() or b"{}")

def check(name, token, org):
    status, headers, _ = get("/notifications?per_page=1", token)
    print(f"\n[{name}]\n  notifications: HTTP {status}, scopes: {headers.get('X-OAuth-Scopes')}, poll every {headers.get('X-Poll-Interval')} s")
    if org:
        status, _, body = get(f"/orgs/{org}/repos?type=private&per_page=1", token)
        print(f"  private repos of {org}: HTTP {status}", f"- {body['message']}" if isinstance(body, dict) else f"- {len(body)} returned")

        q = json.dumps({"query": "query($o:String!){organization(login:$o){repositories(privacy:PRIVATE){totalCount}}}", "variables": {"o": org}}).encode()
        req = urllib.request.Request("https://api.github.com/graphql", q, {"Authorization": f"Bearer {token}"})
        try: r = json.load(urllib.request.urlopen(req, timeout=20))
        except urllib.error.HTTPError as e: r = {"errors": [{"type": f"HTTP {e.code}", "message": ""}]}
        found = ((r.get("data") or {}).get("organization") or {}).get("repositories")
        print("  same through GraphQL:", f"{found['totalCount']} private repos" if found else "nothing", *[f"- {e.get('type')}: {e['message']}" for e in r.get("errors", [])])

if len(sys.argv) < 2: sys.exit(__doc__)
client, org = sys.argv[1], (sys.argv[2:] or [None])[0]
start = post("https://github.com/login/device/code", client_id=client, scope="repo notifications read:org")
if "device_code" not in start: sys.exit(f"GitHub refused to start: {start.get('error_description') or start.get('error')}. Is the client ID right and device flow enabled?")
print(f"Open {start['verification_uri']} and enter {start['user_code']}")
wait = start["interval"]
while True:
    time.sleep(wait)
    t = post("https://github.com/login/oauth/access_token", client_id=client, device_code=start["device_code"], grant_type="urn:ietf:params:oauth:grant-type:device_code")
    if "access_token" in t: break
    if t.get("error") == "slow_down": wait = t.get("interval", wait + 5)
    elif t.get("error") != "authorization_pending": sys.exit(f"Sign-in failed: {t.get('error_description') or t.get('error')}")
print(f"Signed in. Token expires in: {t.get('expires_in', 'never')} s, refresh token: {'yes' if t.get('refresh_token') else 'no'}")
check("our app", t["access_token"], org)
gh = subprocess.run(["gh", "auth", "token"], capture_output=True, text=True).stdout.strip()
if gh: check("gh login", gh, org)
