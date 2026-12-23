#!/bin/sh
# Stands in for `gh`, in tests and beside the demo GitHub. The setting `gh.path` leads to it.
#
# With a server it passes requests on, as GitHub's own app would: OXEL_GITHUB, or `server=` in a
# file `fake_gh.conf` beside it. A test makes a link to this script in a folder of its own, so
# that it can have such a file. Without a server it answers the addresses below `/canned`.
here=$(dirname "$0")
version=2.106.0 active=mona-dev others=sam-work server=${OXEL_GITHUB:-} log='' slow=''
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

case "$1 ${2:-}" in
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
  "event listen") echo one; echo two; sleep 60; exit ;;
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
