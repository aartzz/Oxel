# 39 Packages

**Status:** not started · **Track:** B · **Size:** half a session · **Needs:** 01, the scope `read:packages` (add it to `SCOPES`), `write:packages` and `delete:packages` on request

## Goal

Packages of a person, an organization and a repository, with their versions.

## What GitHub answers

- `GET /user/packages`, `/users/{username}/packages`, `/orgs/{org}/packages`, each with **`package_type`, which has to be given**: `npm`, `maven`, `rubygems`, `docker`, `nuget`, `container`. So six requests for one list.
- One: `/{package_type}/{package_name}`, `/versions` (`state=active|deleted`), `/versions/{package_version_id}`. `DELETE`, and `POST …/restore` within 30 days.
- There's no list by repository in REST. Each package names its `repository`, so filter. GraphQL `packages` covers only the older kinds.
- Container tags are in `metadata.container.tags`. Sizes and layers come from the registry `ghcr.io`, another server: left out. Download numbers aren't in the API.
- Visibility and access can't be changed: link.

## Build

1. `ProfileTab::Packages` at `?tab=packages` and `/orgs/{org}/packages`, `Route::Package { owner, org, kind, name }` at `/{owner}/{repo}/pkgs/{kind}/{name}`. In the repository's sidebar as on github.com.
2. The list by kind and words, public or private, last change. Ask for the kinds in the background budget, and show each as it comes.
3. The page: how to install it (`docker pull`, `npm install`, `<dependency>` …) to copy, versions with tags, README of the repository, details.
4. Delete a version or a package: type its name, says "can be restored for 30 days". Restore from the list of deleted ones.
5. **Tidy up:** choose untagged container versions older than some weeks, see how many, delete. One per second through the outbox, with Stop.

## Edge cases

- Names with `/` have to be encoded as `%2F`.
- A public version with more than 5,000 downloads can't be deleted: GitHub's reason is shown.
- Without the scope: the usual page with "Sign in again".

## Done when

The demo has each kind. Deleting and restoring have tests.
