# 06 Projects: views and fields

**Status:** not started · **Track:** A · **Size:** two sessions, views and fields first · **Needs:** the scope `project`, already asked for

## Goal

Everything around a project that opens github.com today happens in Oxel.

## Today

`crates/views/src/project/` has the table, board and roadmap with editing, dragging, adding items and drafts. Changes are
`Action::Project`, the queries are in `crates/sync/src/projects.graphql`. "Projects: what is left" in `NEXT.md` says that views,
fields, charts, workflows, status updates and the archive open on github.com. The API has grown since:

| What | Mutations: |
|---|---|
| Projects | `createProjectV2`, `copyProjectV2`, `updateProjectV2`, `deleteProjectV2`, `markProjectV2AsTemplate`, `unmarkProjectV2AsTemplate` |
| Views | `createProjectV2View` (`projectId`, `name`, `layout`, `configuration.visibleFieldIds`), `updateProjectV2View` (also `filter`), `deleteProjectV2View` |
| Fields | `createProjectV2Field` (`dataType`, `name`, options, iterations), `updateProjectV2Field`, `deleteProjectV2Field` |
| Items | `updateProjectV2ItemPosition` (`itemId`, `afterId`), `archiveProjectV2Item`, `unarchiveProjectV2Item`, `convertProjectV2DraftIssueItemToIssue` |
| Status | `createProjectV2StatusUpdate` (`status`, `body`, `startDate`, `targetDate`), `updateProjectV2StatusUpdate`, `deleteProjectV2StatusUpdate` |
| Links, people | `linkProjectV2ToRepository`, `unlinkProjectV2FromRepository`, `linkProjectV2ToTeam`, `unlinkProjectV2FromTeam`, `updateProjectV2Collaborators` |
| Workflows | `deleteProjectV2Workflow`. They can be read, not created or switched on |

Still not in the API: a view's sorting, grouping, slicing and column widths can be read but not set, and charts can't be
read at all.

## Build

**First session**

1. **Views:** the tab's menu gets New view (table, board, roadmap), Rename, Duplicate, Delete, and "Save filter to view" when the
   filter differs from the saved one. Hidden fields through `visibleFieldIds`.
2. **What the API can't save** (sorting, grouping, slicing, widths) is kept on this Mac, per view, in the store setting
   `project_view:<view id>`, with a dot on the tab and "Only on this Mac" in the menu. Reset goes back to GitHub's.
3. **Fields:** a page "Fields" in the project's settings: add, rename, delete, order of the options, colors and descriptions of a
   single select, iterations with length and breaks. **An update of options replaces them all.** Send every option with its
   `id`, or items lose their values. Write that test first.
4. **Dragging rows** in the table when it isn't sorted, and **bars in the roadmap**, both ends and as a whole. `ops.rs` decides,
   as it does for the board.
5. Setting a status from an item's menu opens the picker at the item.

**Second session**

6. **Status updates:** the latest one beside the title as a colored tag, a list with a form, dates included.
7. **Archive:** a page with search, restore and delete. "Archive all" in a lane.
8. **New project** from the lists: blank, or a copy of one, with or without drafts. Settings: title, short description, README, public or
   not, close, delete (type the name to confirm), template, linked repositories, people with access.
9. **Workflows:** a read-only list with on or off, and a link for the rest.
10. **Charts:** Oxel draws its own from the loaded items: items by field, over the last weeks by closing date, as bars or a stack.
    They stay on this Mac. The page says that github.com's saved charts can't be read.
11. Convert a draft into an issue. More than 30 projects in a list. Closing a tab with unsaved text in a draft asks.
12. A message when GitHub adds an item but refuses its field.

## Edge cases

- Fields that belong to the issue (`isIssueField`), assignees, labels and milestones: edit them through the issue's own actions
  (`Edit::Assignees` and so on), and patch the project's saved pages too.
- Two people change options at once: read the field again right before sending. If its options differ in any way from those the user
  started with, added ones too, stop and show both. Otherwise the new option and its values would be lost.
- More than 2,000 items: say how many are missing, and don't draw charts from part of the data without saying so.

## Done when

Each row of the table above has a test on the demo GitHub that sends it and one that takes it back. The page was looked at in
light and dark. Read with the real account, once the user signed in again: "To check" in `NEXT.md` is answered.
