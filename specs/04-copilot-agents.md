# 04 Copilot agents

**Status:** tasks (1 to 5), agent merge (7) and the terminal entry (9) built, 23 December 2026, only tried on the demo GitHub; automations (6) and spaces (8) are next · **Track:** A · **Size:** two sessions, tasks first · **Needs:** 01 for starting without Copilot Business

## Goal

Hand work to Copilot and watch it from Oxel: tasks, assigning an issue, a review, automations, and letting it finish a
pull request. `PLAN.md` said there was no public API. There is one now, in public preview.

## What GitHub answers

Tried on 23 December 2026: `GET /agents/tasks` answers an ordinary OAuth login with `repo`.

| What | Request |
|---|---|
| My tasks, a repository's tasks | `GET /agents/tasks`, `GET /agents/repos/{owner}/{repo}/tasks` with `state`, `since`, `sort`, `is_archived` |
| One task with its sessions | `GET /agents/repos/{owner}/{repo}/tasks/{task_id}` |
| Start one | `POST /agents/repos/{owner}/{repo}/tasks` with `prompt`, `base_ref`, `head_ref`, `model`, `custom_agent`, `create_pull_request`. **Only with Copilot Business or Enterprise** |
| Automations | `GET`, `POST /agents/repos/{owner}/{repo}/automations`, `PATCH`, `DELETE` one, its `/revisions` and `/tasks`, `/automations/available-triggers`, `/automations/available-tools`, `/automations/configuration` |
| Agent merge | `GET`, `PUT`, `DELETE /agents/repos/{owner}/{repo}/pulls/{pull_number}/agent-merge` with `allowed_actions` |
| Copilot's settings for a repository | `GET /repos/{owner}/{repo}/copilot/cloud-agent/configuration`, `GET`, `PATCH /repos/{owner}/{repo}/copilot/code-review/settings` |
| Spaces | `GET /users/{username}/copilot-spaces`, `/orgs/{org}/copilot-spaces`, each with `/resources` and `/collaborators` |

- Ask for a review: mutation `requestCopilotCodeReview` with `pullRequestId` and `reviewEffort`.
- **Through gh, for everyone else with Copilot:** `gh agent-task create -F - -R REPO [-b BASE] [-a AGENT]`,
  `gh agent-task list --json …`, `gh agent-task view ID --log`, with `--follow` for a running one. The log is only
  available this way. gh uses a private API for it: call the command, never that API.
- Assign an issue to Copilot: `gh issue edit N --add-assignee @copilot`.

## Build

**First session: tasks**

1. `Route::Agents { repo: Option<String> }` and `Route::AgentTask { repo, id }`. Side menu entry "Agents", a repository tab
   "Agents" only when the repository's configuration says it's on. Addresses: `/copilot/agents`, `/{owner}/{repo}/agents`.
2. The list, like the workflow runs in `crates/views/src/actions/runs.rs`: state, title, repository, pull request, when.
   Filters for state and repository. Refresh while something runs, on the timer runs use.
3. A task's page: the request, its sessions, the pull request as a link, and the log. The log comes from
   `gh agent-task view --log`, drawn as text blocks. Without gh, the place for it says how to get it.
4. "New task": repository, what to do, base branch, custom agent from `.github/agents/*.md` in the repository, model if the API
   names some. Sent through REST, or through gh when REST refuses because of the subscription.
5. On an issue, "Assign to Copilot" in the assignee picker, and "Copilot" in the reviewer picker of a pull request with
   the review's effort.

**Second session: automations and the rest**

6. Automations of a repository: list, switch on and off, run now with extra context, edit prompt, triggers and tools from the
   two `available-…` answers, earlier versions, the tasks each one made.
7. Agent merge on the pull request page, beside auto-merge in `crates/views/src/thread/merge.rs`: a switch and what Copilot
   may do.
8. Spaces: list, one space with its instructions and resources, create, edit, add an issue or a file from its own menu.
9. "Ask Copilot in the terminal" in the palette: opens `gh copilot` in the user's terminal, in the clone's folder.

## Decided while building

- GitHub calls agent merge "Watch and fix", and so does the button. Copilot fixes failed checks and conflicts, but never merges.
  Forks don't get it, and only the one who turned it on may change what Copilot may do. Everyone with write access may stop it.
- "Ask Copilot in the terminal" needs a clone, because Copilot works in a folder. Without one it says so. It opens the
  program that macOS uses for `.command` files, which is Terminal unless the user chose another.

## Edge cases

- No Copilot at all: the API refuses. Show one sentence, hide the buttons, and don't ask again for a day.
- Starting a task costs the user's Copilot credits. The button's note says so. It's not `repeatable`.
- Public preview: read every field as optional, and an unknown state as its own text.
- What an agent wrote is text from outside. Draw it as a comment, never run or open anything from it.

## Done when

On the demo: start a task, watch its state change, open its pull request, stop following. Automations can be created,
switched off and run. With the real account, reading only, the list opens. `DEMO_COPILOT=none` shows the page without it.
