# 34 Security

**Status:** not started · **Track:** B · **Size:** two sessions, alerts first · **Needs:** nothing, `repo` covers it

## Goal

The tab "Security": alerts of every kind with what can be done about them, advisories, and the policy.

## What GitHub answers

| What | Read | Change |
|---|---|---|
| Dependabot | `GET /repos/{owner}/{repo}/dependabot/alerts`, one by number | `PATCH`: `state`, `dismissed_reason`, `dismissed_comment`, `assignees` |
| Code scanning | `GET /repos/{owner}/{repo}/code-scanning/alerts`, `/instances`, `/analyses`, `/default-setup` | `PATCH`: also `create_request`. `POST …/autofix`, `POST …/autofix/commits` |
| Secret scanning | `GET /repos/{owner}/{repo}/secret-scanning/alerts`, `/locations` | `PATCH`: `state`, `resolution`, `resolution_comment`, `assignee` |
| Code quality | `GET /repos/{owner}/{repo}/code-quality/findings`, `/code-quality/setup` | `PATCH` the setup |
| Advisories of the repository | `GET /repos/{owner}/{repo}/security-advisories` | `POST`, `PATCH`, `/cve`, `/forks`, `/comments`, and `/reports` for everyone |
| All advisories | `GET /advisories`, `GET /advisories/{ghsa_id}` | none |
| Private reports | `GET /repos/{owner}/{repo}/private-vulnerability-reporting` | `PUT`, `DELETE` |
| Switches | `security_and_analysis` in `GET /repos/{owner}/{repo}`, `/vulnerability-alerts`, `/automated-security-fixes` | `PATCH`, `PUT`, `DELETE` |
| Policy | `SECURITY.md` in the root, `.github` or `docs` | spec 09 |

A switched-off feature answers 403 or 404 with a message that says so.

## Build

**First session**

1. `Route::Security { repo, page, query }` at `/security`, `/security/dependabot`, `/security/code-scanning`, `/security/secret-scanning`, `/security/advisories`, `/security/policy`, `/security/quality`, and `Route::Alert { repo, kind, number }`. Pages at the left with counts. The tab only for people who
   can see something there: others get policy and advisories.
2. **Lists** with GitHub's filters as words, sort, groups by package or rule, and choosing several to dismiss with one reason.
3. **Dependabot alert:** what, how bad (CVSS, EPSS), which versions, how it gets in, fixed in, its pull request or "Create security update" (that's only on github.com: link), dismiss with reason, assign.
4. **Code scanning alert:** the lines with the path of the data step by step, the rule's help as text, on which branches, "Generate fix" with its diff and "Commit to a branch".
5. **Secret:** kind, where (with links), whether it's still valid. **The secret itself is hidden** until a click, isn't written to the cache (ask with `hide_secret=true`, and read it only for the click), and never goes to the clipboard history.
6. The inbox opens alerts here. A line above the files of a repository says "2 high alerts", for those who may see it.

**Second session**

7. **Advisories:** list, one with its comments, new draft with a CVSS calculator, people, ask for a CVE, private fork, publish (asks). "Report a vulnerability" for others' repositories.
8. **Advisory database** as a page of its own: `Route::Advisories { query }` at `/advisories`, with ecosystem, severity, package.
9. **Overview** with the switches, for admins.
10. **Push protection:** when a push is refused because of a secret, the git client shows which one and where, and offers GitHub's three reasons to let it through
    (`POST /repos/{owner}/{repo}/secret-scanning/push-protection-bypasses`).
11. All my repositories in one list: ask by repository for those the user administers, in the background, at most once an hour.

## Edge cases

- Alerts are private. They don't go in Mac alerts with details unless the user wants it.
- `severity` and `security_severity_level` aren't the same thing. Show the second one if it's there.
- Dismissing asks for a reason. Reopening is always offered.

## Done when

The demo has four alerts of each kind, one repository with everything off, and an account without rights. Tests cover each change. The saved pages hold no secret: a test looks for it in the database file.
