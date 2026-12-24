//! The file tree sidebar on the Files changed tab.

use std::{collections::BTreeMap, ops::Range, rc::Rc};

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, color, octicon};

use super::{File, bar::BAR};
use crate::{
    bits::{gutter, hstack, row_height},
    thread::ThreadPage,
};

pub(super) const TREE: f32 = 296.;

/// One line of the file list on the left.
pub(super) enum Branch {
    Folder { name: String, depth: usize },
    Leaf { file: usize, name: String, depth: usize },
}

/// Folders first, and folders with a single folder inside on one line, as on github.com.
pub(super) fn tree(files: &[File]) -> Vec<Branch> {
    #[derive(Default)]
    struct Folder<'a> {
        folders: BTreeMap<&'a str, Folder<'a>>,
        files: Vec<(&'a str, usize)>,
    }
    fn walk(folder: &Folder, depth: usize, out: &mut Vec<Branch>) {
        for (name, mut inner) in &folder.folders {
            let mut name = name.to_string();
            while let (true, Some((next, deeper))) =
                (inner.files.is_empty() && inner.folders.len() == 1, inner.folders.iter().next())
            {
                name = format!("{name}/{next}");
                inner = deeper;
            }
            out.push(Branch::Folder { name, depth });
            walk(inner, depth + 1, out);
        }
        out.extend(folder.files.iter().map(|(name, file)| Branch::Leaf { file: *file, name: (*name).into(), depth }));
    }
    let mut root = Folder::default();
    for (i, file) in files.iter().enumerate() {
        let (folders, name) = file.info.filename.rsplit_once('/').unwrap_or(("", &file.info.filename));
        let mut at = &mut root;
        for part in folders.split('/').filter(|p| !p.is_empty()) {
            at = at.folders.entry(part).or_default();
        }
        at.files.push((name, i));
    }
    let mut out = vec![];
    walk(&root, 0, &mut out);
    out
}

impl ThreadPage {
    pub(super) fn file_tree(
        &self,
        tree: Rc<Vec<Branch>>,
        current: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette();
        let count = tree.len();
        let rows = cx.processor(move |this, range: Range<usize>, _, cx: &mut Context<Self>| {
            let p = cx.palette();
            range
                .map(|i| {
                    let row = |depth: usize| {
                        hstack(8.)
                            .w_full()
                            .h(row_height(32., 26., cx))
                            .pl(px(8. + 12. * depth as f32))
                            .pr(px(8.))
                            .rounded(px(6.))
                    };
                    match &tree[i] {
                        Branch::Folder { name, depth } => row(*depth)
                            .text_color(color(p.fg_muted))
                            .child(octicon(Octicon::FileDirectoryFill, p.fg_muted))
                            .child(div().min_w_0().truncate().child(name.clone()))
                            .into_any_element(),
                        Branch::Leaf { file, name, depth } => {
                            let file = *file;
                            let info = this.files.as_ref().and_then(|s| s.files.get(file)).map(|f| &f.info);
                            let status = info.map_or("", |i| i.status.as_str());
                            let viewed = info.is_some_and(|i| this.model.viewed.contains(&i.filename));
                            let (icon, tint) = match status {
                                "added" => (Octicon::FileAdded, p.fg_success),
                                "removed" => (Octicon::FileRemoved, p.fg_danger),
                                "renamed" => (Octicon::FileMoved, p.fg_muted),
                                _ => (Octicon::FileDiff, p.fg_attention),
                            };
                            row(*depth)
                                .id(("leaf", i))
                                .role(Role::Button)
                                .aria_label(name.clone())
                                .cursor_pointer()
                                .when(viewed, |d| d.text_color(color(p.fg_muted)))
                                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                                .when(current == Some(file), |d| d.bg(color(p.control_transparent_bg_selected)))
                                .on_click(cx.listener(move |this, _, _, cx| this.go_to_file(file, cx)))
                                .child(octicon(icon, tint))
                                .child(div().min_w_0().truncate().child(name.clone()))
                                .into_any_element()
                        }
                    }
                })
                .collect::<Vec<_>>()
        });
        div()
            .absolute()
            .top(self.covered() + BAR)
            .bottom_0()
            .left_0()
            .w(px(TREE))
            .bg(color(p.bg_default))
            .py(px(8.))
            .pl(gutter(window) - px(8.))
            .pr(px(8.))
            .border_r_1()
            .border_color(color(p.border_default))
            .child(uniform_list("file-tree", count, rows).size_full())
    }
}

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;
    use std::sync::Arc;

    use github::models::PullFile;
    use render::diff::FileDiff;

    use super::*;

    fn file(name: &str) -> File {
        let info = PullFile { filename: name.into(), ..Default::default() };
        File { info, diff: Arc::new(FileDiff::parse("".into())), pairs: vec![], colors: None, asked: false }
    }

    #[test]
    fn folders_with_one_folder_share_a_line() {
        let files = ["a/b/c/x.rs", "a/b/c/y.rs", "z.md", "a/d.rs"].map(file);
        let lines: Vec<_> = tree(&files)
            .iter()
            .map(|b| match b {
                Branch::Folder { name, depth } => format!("{depth} {name}/"),
                Branch::Leaf { name, depth, file } => format!("{depth} {name} {file}"),
            })
            .collect();
        assert_eq!(lines, ["0 a/", "1 b/c/", "2 x.rs 0", "2 y.rs 1", "1 d.rs 3", "0 z.md 2"]);
    }
}
