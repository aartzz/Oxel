#!/bin/sh
# Stands in for `gh`, in tests and beside the demo GitHub. The setting `gh.path` leads to it.
#
# With a server it passes requests on, as GitHub's own app would: OXEL_GITHUB, or `server=` in a
# file `fake_gh.conf` beside it. A test makes a link to this script in a folder of its own, so
# that it can have such a file. Without a server it answers the addresses below `/canned`.
here=$(dirname "$0")
version=2.106.0 active=mona-dev others=sam-work server=${OXEL_GITHUB:-} log='' slow=''
# Uploads can go wrong: `none` and `second` refuse files, `lost` does everything and then breaks
# off, `away` has no connection.
upload=''
# Events: `off` fails, `full` stalls on retry, empty prints two lines, a path follows that file.
events=${OXEL_GH_EVENTS:-}
# shellcheck source=/dev/null
[ -f "$here/fake_gh.conf" ] && . "$here/fake_gh.conf"
[ -n "$log" ] && echo "${GH_TOKEN:+(token) }$*" >>"$log"
[ -n "$slow" ] && sleep "$slow"

fail() {
  echo "$1" >&2
  exit "${2:-1}"
}

# Names a login's token. The demo GitHub knows these.
token() { echo "fake-gh-$1"; }

answer() { # status, body, further headers
  printf 'HTTP/2.0 %s \nContent-Type: application/json\r\n' "$1"
  [ -n "${3:-}" ] && printf '%s\r\n' "$3"
  printf '\r\n%s' "$2"
  [ "$1" -lt 300 ] || fail "gh: HTTP $1"
  exit 0
}

# A comment, an issue or a pull request with files. The text comes on stdin.
attach() {
  what="$1 $2"
  shift 2
  number='' repo='' title='' head='' base='' draft=false files=''
  for arg in "$@"; do
    case $arg in
      --repo=*) repo=${arg#*=} ;;
      --title=*) title=${arg#*=} ;;
      --head=*) head=${arg#*=} ;;
      --base=*) base=${arg#*=} ;;
      --draft=*) draft=${arg#*=} ;;
      --body-file=-) ;;
      --attach=*) files="$files ${arg#*=}" ;;
      -*) fail "unknown flag: $arg" ;;
      *) number=$arg ;;
    esac
  done
  [ -n "$repo" ] && [ -n "$files" ] || fail "nothing to do"
  text=$(cat) trouble='' done=0
  for file in $files; do
    [ -s "$file" ] || fail "$file: no such file or directory"
    [ "$upload" = away ] && fail "failed to upload $file: Post \"https://uploads.github.com/x\": dial tcp: no such host
no comment was posted"
    if [ "$upload" = none ] || { [ "$upload" = second ] && [ "$done" = 1 ]; }; then
      trouble="could not upload $file: attaching files requires write access to the repository"
      break
    fi
    address=$(curl -s --fail -H 'Expect:' --data-binary "@$file" "$server/upload?name=$(basename "$file")") ||
      fail "failed to upload $file: Post \"$server\": dial tcp: connection refused"
    done=$((done + 1))
    # Names have no letters that mean something here.
    text=$(printf '%s' "$text" | sed "s|$file|$address|g")
  done
  [ "$done" = 0 ] && fail "$trouble
no comment was posted"
  case $what in
    "issue comment" | "pr comment") method=POST path="issues/$number/comments" ;;
    "issue edit" | "pr edit") method=PATCH path="issues/$number" ;;
    "issue create") method=POST path=issues ;;
    "pr create") method=POST path=pulls ;;
  esac
  body=$(printf '{"title":"%s","head":"%s","base":"%s","draft":%s,"body":"%s"}' "$(quoted "$title")" "$head" "$base" "$draft" "$(quoted "$text")")
  [ "$what" = "issue edit" ] || [ "$what" = "pr edit" ] && body="{\"body\":\"$(quoted "$text")\"}"
  said=$(printf '%s' "$body" | curl -s --fail -X "$method" -H 'Expect:' -H "Authorization: Bearer ${GH_TOKEN:-$(token "$active")}" \
    --data-binary @- "$server/repos/$repo/$path") || fail "GraphQL: something went wrong"
  [ "$upload" = lost ] && fail 'Post "https://api.github.com/graphql": EOF'
  [ -n "$number" ] || number=$(echo "$said" | grep -o '"number":[0-9]*' | head -1 | cut -d: -f2)
  echo "https://github.com/$repo/issues/$number"
  [ -z "$trouble" ] || fail "$trouble"
  exit 0
}

# `gh agent-task create`: the task comes on stdin.
agent_create() {
  repo='' base='' agent=''
  for arg in "$@"; do
    case $arg in
      --repo=*) repo=${arg#*=} ;;
      --base=*) base=${arg#*=} ;;
      --custom-agent=*) agent=${arg#*=} ;;
      --from-file=-) ;;
      *) fail "unknown flag: $arg" ;;
    esac
  done
  body=$(printf '{"prompt":"%s","base_ref":"%s","custom_agent":"%s"}' "$(quoted "$(cat)")" "$base" "$agent")
  printf '%s' "$body" | curl -s --fail -X POST -H 'Expect:' -H "Authorization: Bearer ${GH_TOKEN:-$(token "$active")}" \
    --data-binary @- "$server/agents/repos/$repo/tasks" >/dev/null || fail "failed to create agent task: 403"
  echo "job 123 queued. View progress: https://github.com/copilot/agents"
  exit
}

# `gh agent-task view SESSION --log [--follow]`. The demo's last line says whether more comes.
agent_log() {
  session=$1 seen=0
  while :; do
    text=$(curl -s --fail -H "Authorization: Bearer ${GH_TOKEN:-$(token "$active")}" "$server/agent-log/$session") ||
      fail "session not found"
    # The demo answers with a string in JSON.
    text=$(printf '%s' "$text" | sed -e 's/^"//' -e 's/"$//' -e 's/\\"/"/g' -e 's/\\n/\
/g')
    printf '%s\n' "$text" | sed '$d' | tail -n "+$((seen + 1))"
    seen=$(printf '%s\n' "$text" | sed '$d' | wc -l)
    [ "${3:-}" = --follow ] && [ "$(printf '%s\n' "$text" | tail -n 1)" = running ] || exit 0
    sleep 1
  done
}

# For a string in JSON.
quoted() {
  printf '%s' "$1" | tr -d '\r' | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/	/\\t/g' | awk '{ printf "%s%s", gap, $0; gap = "\\n" }'
}

case "$*" in
  "issue edit "*" --add-assignee=@copilot")
    curl -s --fail -X POST -H 'Expect:' -H "Authorization: Bearer ${GH_TOKEN:-$(token "$active")}" \
      -d '{"assignees":["copilot-swe-agent[bot]"]}' "$server/repos/${4#*=}/issues/$3/assignees" >/dev/null ||
      fail "failed to update"
    exit
    ;;
esac

case "$1 ${2:-}" in
  "attestation verify")
    # `gh attestation verify FILE -R REPO --format json`, about a file that is there.
    [ -f "$3" ] || fail "no such file: $3"
    printf '[{"verificationResult":{"signature":{"certificate":{"buildConfigURI":"%s","sourceRepositoryDigest":"abc123"}}}}]' \
      "https://github.com/$5/.github/workflows/release.yml@refs/tags/v1.4.0"
    exit
    ;;
  "agent-task create") shift 2; agent_create "$@" ;;
  "agent-task view") shift 2; agent_log "$@" ;;
  "issue comment" | "issue create" | "issue edit" | "pr comment" | "pr create" | "pr edit") attach "$@" ;;
  "--version ") echo "gh version $version (2026-11-25)"; exit ;;
  "config get") echo "$active"; exit ;;
  "auth token")
    for arg in "$@"; do login=${arg#--user=}; done
    for known in $active $others; do [ "$known" = "$login" ] && token "$login" && exit; done
    fail "no oauth token found for github.com account $login"
    ;;
  "auth status")
    printf '{"hosts":{"github.com":[{"active":true,"host":"github.com","login":"%s","state":"success","scopes":"gist, read:org, repo, workflow"}' "$active"
    for login in $others; do
      printf ',{"active":false,"host":"github.com","login":"%s","state":"success","scopes":"repo"}' "$login"
    done
    echo ']}}'
    exit
    ;;
  "codespace "*)
    case "$*" in
      *no-scope*)
        fail 'error getting codespace: HTTP 403: Must have admin rights to Repository. This API operation needs the "codespace" scope. To request it, run:  gh auth refresh -h github.com -s codespace'
        ;;
      "codespace ports -c "*" --json "*)
        printf '[{"browseUrl":"https://%s-3000.app.github.dev","label":"web","sourcePort":3000,"visibility":"private"},' "$4"
        printf '{"browseUrl":"https://%s-8080.app.github.dev","label":"","sourcePort":8080,"visibility":"org"}]' "$4"
        ;;
      "codespace ports visibility "* | "codespace rebuild "*) ;;
      *) fail "unknown command \"$*\" for \"gh codespace\"" ;;
    esac
    exit
    ;;
  "event listen")
    case $events in
      off) fail "event subscriptions are in preview and not enabled for this account" ;;
      full) echo "Could not create the subscription, retrying: too many subscriptions" >&2; exec sleep 60 ;;
      '') echo "Listening for events on a new subscription" >&2; echo one; echo two; sleep 60; exit ;;
      *) echo "Listening for events on a new subscription" >&2; touch "$events"; exec tail -n +1 -f "$events" ;;
    esac
    ;;
  "api "*) shift ;;
  *) fail "unknown command \"$1\" for \"gh\"" ;;
esac

# Turns the arguments of `gh api` into curl's.
left=$# path='' tag='' method=GET
while [ "$left" -gt 0 ]; do
  arg=$1
  shift
  left=$((left - 1))
  case $arg in
    -i) ;;
    --allow-escape-sequences) case $version in 2.8*) fail "unknown flag: $arg" ;; esac ;;
    -X | -H)
      case "$arg $1" in
        "-X "*) method=$1 ;;
        "-H If-None-Match: "*) tag=${1#If-None-Match: } ;;
      esac
      set -- "$@" "$arg" "$1"
      shift
      left=$((left - 1))
      ;;
    --input)
      shift
      left=$((left - 1))
      set -- "$@" --data-binary @-
      ;;
    -*) fail "unknown flag: $arg" ;;
    *) path=$arg ;;
  esac
done
as=${GH_TOKEN:-$(token "$active")}

if [ -n "$server" ]; then
  curl -s -i --fail-with-body -H 'Expect:' -H "Authorization: Bearer $as" "$@" "$server/${path#/}"
  case $? in
    0) exit ;;
    22) fail "gh: HTTP error" ;;
    *) fail "$(echo "$method" | cut -c1)$(echo "$method" | cut -c2- | tr '[:upper:]' '[:lower:]') \"$server\": dial tcp: connection refused" ;;
  esac
fi

case $path in
  "/canned/list")
    [ "$tag" = '"one"' ] && answer 304 ''
    answer 200 '[1,2]' "$(printf 'Etag: "one"\r\nLink: <https://api.github.com/canned/list?page=2>; rel="next"')"
    ;;
  "/canned/list?page=2") answer 200 '[3]' ;;
  "/canned/who") answer 200 "\"$as\"" ;;
  "/canned/log") answer 200 "$(printf 'a \033[31mred\033[0m word')" ;;
  "/canned/hang") sleep 60 ;;
  "/canned/away") fail 'Get "https://api.github.com/canned/away": dial tcp: lookup api.github.com: no such host' ;;
  "/canned/broken") fail 'Post "https://api.github.com/canned/broken": EOF' ;;
  "/canned/signed-out") fail 'To get started with GitHub CLI, please run:  gh auth login' 4 ;;
  "/canned/expired") answer 401 '{"message":"Bad credentials"}' ;;
  "/canned/echo" | graphql) answer 200 "$(cat)" ;;
  *) answer 404 '{"message":"Not Found"}' ;;
esac
