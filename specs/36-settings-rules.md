# 36 Repository settings: rules

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** 35

## Goal

Rulesets and branch protection can be read by everyone who may, and changed by admins.

## What GitHub answers

- `GET`, `POST /repos/{owner}/{repo}/rulesets`, `GET`, `PUT`, `DELETE /repos/{owner}/{repo}/rulesets/{ruleset_id}`: `name`, `target` (branch, tag, push), `enforcement` (active, evaluate, disabled), `bypass_actors`, `conditions.ref_name { include, exclude }`, `rules`.
- Rules by `type`: `creation`, `update`, `deletion`, `required_linear_history`, `required_signatures`, `non_fast_forward`, `pull_request` (approvals, code owners, stale reviews, last push, threads, allowed methods), `required_status_checks`, `required_deployments`, `merge_queue`,
  `code_scanning`, `copilot_code_review`, patterns for commit messages, authors, branch and tag names, and for pushes: file paths, extensions, sizes.
- Earlier versions: `/rulesets/{ruleset_id}/history`, `/history/{version_id}`. What was checked: `/rulesets/rule-suites`, `/rule-suites/{rule_suite_id}`.
- What holds for a branch, for everyone who can read: `GET /repos/{owner}/{repo}/rules/branches/{branch}`.
- The older kind: `GET`, `PUT`, `DELETE /repos/{owner}/{repo}/branches/{branch}/protection`. GraphQL `branchProtectionRules` lists them with their patterns.
- Tag protection by itself is gone, rulesets replace it.

## Build

1. Page `/settings/rules`: list with target, state and what it covers, those of the organization marked as fixed. `/rules` for people who can only read.
2. **Editing one:** name, state, who may bypass, which branches with patterns and a live list of the branches it catches, then each rule with its own fields. Required checks have a picker with those seen lately (`GET /repos/{owner}/{repo}/commits/{ref}/check-runs`).
3. **Try before switching on:** "Evaluate" explained, and the history of what would have been refused.
4. History of versions with a diff in words, and "Restore". Import and export as JSON, in GitHub's format.
5. `/settings/branches`: the older rules, with every switch, and "Copy to a ruleset", which shows the result before it's made.
6. **"Why can't I push?"** on the branches page and in the git client: the rules of a branch in words. The merge box uses the same words (16).

## Edge cases

- Read the ruleset again right before sending. If `updated_at` changed, stop and show what the other person did.
- `PUT` replaces the whole ruleset. **Rules Oxel doesn't know must survive:** keep the JSON as it came, change only the fields shown, and test that with an invented rule.
- `fnmatch` patterns with `~DEFAULT_BRANCH` and `~ALL`. Test the preview with GitHub's own examples.
- Private repositories on a free plan: rules can't be used. GitHub says so with a 403.
- A rule that shuts out the admin who writes it: warn.

## Done when

Create, change, restore and delete on the demo, with an unknown rule that stays. A public repository's rules were read with the real account.
