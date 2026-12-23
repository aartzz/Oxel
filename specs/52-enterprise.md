# 52 Enterprise Server and ghe.com

**Status:** not started · **Track:** A · **Size:** two sessions · **Needs:** everything else, and a server to test with

## Goal

Accounts on a company's own GitHub, or on `NAME.ghe.com`, beside those on github.com.

## Today

`Config` in `crates/sync/src/lib.rs` has one `web` and one `api` address for all accounts. The client ID belongs to github.com. Addresses of pages start with `https://github.com`.

## What differs

- **Server:** API at `https://HOST/api/v3`, GraphQL at `https://HOST/api/graphql`, pictures and uploads elsewhere. `GET /meta` has `installed_version`. Features come later or never. Certificates of their own.
- **ghe.com:** `https://api.NAME.ghe.com`. Up to date, users managed by the company.
- **Signing in:** our client ID isn't known there. Ways: the user makes an OAuth app on their server and gives its ID, a personal access token, or the login of `gh` for that host. That last one goes through `gh api --hostname HOST` as in spec 01: Oxel never keeps gh's token.

## Build

1. **Host by account:** a type `Host { web, api, graphql, uploads, version }`, kept in the account, not in `Config`. `Client` takes it from its session. The check in `Client::open` that a token only goes to its own server becomes stricter, not looser: one host, one token. Test with two hosts.
2. **Addresses:** `Route` gets no host. A place is account and route, and `url()` takes the host. `from_url` finds the account by the host. Hunt for `github.com` in all crates and turn it into the account's.
3. **Database:** accounts are numbered by GitHub's user IDs, which can be the same on two servers. The account needs its own number. That's a migration: see "Who may change the database" in the [README](README.md).
4. **What a server can do:** `Features` by version, read from `/meta` and from the GraphQL schema (`__type`), saved for a day. Queries leave out what isn't there. Pages say "Needs Enterprise Server 3.20" instead of failing.
5. **Signing in** with the three ways. A token typed in goes into the Keychain and nowhere else. The certificate check is never switched off: use macOS's trust store.
6. Company proxy settings from macOS. A server only reachable by VPN: offline for this account, not for the others.
7. Limits may be switched off: no `X-RateLimit` in the answers.

## Done when

`testkit` runs as a second host with an older version, and both accounts work side by side, with the same user ID. No request of one goes to the other: a test counts them. A real server was tried by someone who has one.
