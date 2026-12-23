# 37 Repository settings: automation

**Status:** not started · **Track:** B · **Size:** two sessions, secrets and variables first · **Needs:** 35

## Goal

Secrets, variables, environments, Actions, runners, webhooks, deploy keys, Pages, autolinks and custom properties.

## What GitHub answers

| Page | Requests under `/repos/{owner}/{repo}` |
|---|---|
| Secrets | `GET /actions/secrets`, `/actions/secrets/public-key`, `PUT`, `DELETE /actions/secrets/{secret_name}`. The same under `/dependabot`, `/codespaces`, `/agents` |
| Variables | `GET`, `POST /actions/variables`, `PATCH`, `DELETE /actions/variables/{name}`. Also under `/agents` |
| Environments | `GET /environments`, `PUT`, `DELETE /environments/{environment_name}` (`wait_timer`, `reviewers`, `prevent_self_review`, `deployment_branch_policy`), `/deployment-branch-policies`, `/deployment_protection_rules`, own `/secrets` and `/variables` |
| Actions | `GET`, `PUT /actions/permissions`, `/actions/permissions/selected-actions`, `/actions/permissions/workflow`, `/actions/permissions/access`, `/actions/permissions/artifact-and-log-retention`, `/actions/permissions/fork-pr-contributor-approval`, `/actions/cache/retention-limit`, `/actions/cache/storage-limit` |
| Runners | `GET /actions/runners`, `POST /actions/runners/registration-token`, `DELETE /actions/runners/{runner_id}`, `/labels` |
| Webhooks | `GET`, `POST /hooks`, `PATCH`, `DELETE /hooks/{hook_id}`, `POST /hooks/{hook_id}/pings`, `/deliveries`, `/deliveries/{delivery_id}`, `/deliveries/{delivery_id}/attempts` |
| Deploy keys | `GET`, `POST /keys` (`title`, `key`, `read_only`), `DELETE /keys/{key_id}` |
| Pages | `GET`, `POST`, `PUT`, `DELETE /pages` (`source`, `build_type`, `cname`, `https_enforced`), `/pages/builds`, `/pages/health` |
| Autolinks | `GET`, `POST /autolinks` (`key_prefix`, `url_template`, `is_alphanumeric`), `DELETE /autolinks/{autolink_id}` |
| Custom properties | `GET`, `PATCH /properties/values` |

Organizations have the same shapes under `/orgs/{org}/actions/…`, `/hooks`. Write the pages so that 24 can use them with another path.

## Build

1. **Secrets:** a value can only be written, never read. Encrypt it here with a sealed box (`crypto_box` crate: X25519, XSalsa20-Poly1305, `seal`) with the repository's public key, and send `encrypted_value` and `key_id`.
   **A secret never goes into the outbox, the store, a log or an error.** So these changes don't go through `Action`: a function on `Engine` sends them directly, only online, and the field is emptied at once. Clear the memory with `zeroize`.
2. Many at once: paste a `.env` file, a table shows what's new and what changes, values hidden.
3. Which workflows use a secret or variable: search `.github/workflows` for its name, and mark those nobody uses.
4. **Environments** with their rules, secrets and variables, and who may approve.
5. **Actions:** what's allowed, default rights of the token, approval for people from outside, how long logs stay. **Runners:** state, labels, "New runner" with the commands to copy. The token in them lasts an hour and isn't saved.
6. **Webhooks:** events with search, the last deliveries with what was sent and answered (JSON in the code view), "Send again", ping. The secret is treated as in step 1.
7. **Deploy keys:** paste one, or make a pair here with `ssh-keygen` and save the private part where the user says.
8. **Pages:** source, own domain with a check of its DNS entries, https, last builds, "Visit site".
9. Autolinks with an example, which Oxel also uses when it draws text. Custom properties by their kinds.

## Edge cases

- Names of secrets: letters, digits, `_`, not starting with `GITHUB_`. Check while typing.
- A secret of the organization with the same name: show which one counts.
- After signing out there must be nothing left of it: test the database file and the log for the value.

## Done when

Encryption is tested against a known pair: seal here, open with `crypto_box`. The demo decrypts and shows a hash. Tests for each row of the table. No secret in any file under `OXEL_HOME`.
