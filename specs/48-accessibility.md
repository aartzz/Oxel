# 48 Accessibility

**Status:** not started · **Track:** A · **Size:** one session, then a check with every new page · **Needs:** nothing

## Goal

Oxel can be used with VoiceOver, only with the keyboard, and with poor sight. `PLAN.md` has this in Stage 6.

## Today

Roles and labels are set in many places (`role(Role::TabList)` in `nav.rs`). Whether VoiceOver reads them wasn't tried. GPUI's own support is unfinished: read the present state of its issue first, and what version 0.3.0 can do.

## Build

1. **Find out for an hour** what VoiceOver gets from GPUI: tree, roles, actions, text, live messages. Write it in `docs/gpui-notes.md`. If something is missing, look for a small patch before building around it.
2. **A test over the tree** through gpui-kit's driver: every page of the demo is opened, and each thing that can be clicked needs a role, a name, a place in the tab order, and at least 24 by 24 points. A list of exceptions that may only get shorter.
3. **Reading order** of threads: each comment as an article with author and time, headings as headings, "2 of 14 checks failed" instead of icons. Diffs read "added, line 12: …". Tables with rows and columns.
4. **Live messages:** "Comment sent", "3 new comments", "Check failed", once and politely.
5. **Rotor:** headings, links, landmarks: header, navigation, main part.
6. **Keyboard:** everything the mouse does, dragging too: "Move to lane…" exists as a menu for cards. The focus never gets lost after a dialog, a deleted row or a refresh. A trap only in dialogs, Esc leaves.
7. **Sight:** contrast of 4.5 for text and 3 for shapes in all 34 themes, as a test. Nothing said by color alone: marks beside added and removed lines, forms for states. Text up to 200% without cut-off words. Follow macOS: more contrast, less transparency, less motion, bold text, color filters.
8. **Voice Control:** visible names and labels are the same.
9. Pictures: alt text, "Picture without a description" for none. An alt text can be written in 02.

## Done when

The test runs in CI. With VoiceOver, on the demo and with the screen off: read the inbox, open a pull request, read its diff, comment, approve. What GPUI can't do is written down with a link.
