//! What a view looks like on this Mac only. GitHub's API can read a view's sorting, grouping and
//! column widths, but not change them.

use std::collections::HashMap;

use github::projects::View;
use serde::{Deserialize, Serialize};

/// `None` leaves something as it is on GitHub.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalView {
    /// `(field, descending)`.
    pub sort: Option<Vec<(String, bool)>>,
    pub group: Option<Vec<String>>,
    /// The field that makes a board's columns.
    pub columns: Option<Vec<String>>,
    pub widths: HashMap<String, f32>,
}

/// The store setting of a view.
pub fn key(view: &str) -> String {
    format!("project_view:{view}")
}

impl LocalView {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Forgets what says the same as GitHub.
    pub fn against(mut self, view: &View) -> Self {
        self.sort.take_if(|sort| *sort == view.sort_by);
        self.group.take_if(|group| *group == view.group_by);
        self.columns.take_if(|columns| *columns == view.columns_by);
        self
    }

    pub fn apply(&self, view: &mut View) {
        for (mine, theirs) in [(&self.group, &mut view.group_by), (&self.columns, &mut view.columns_by)] {
            if let Some(mine) = mine {
                theirs.clone_from(mine);
            }
        }
        if let Some(sort) = &self.sort {
            view.sort_by.clone_from(sort);
        }
    }

    /// How a copy of `view` has to look here, because GitHub copies neither sorting nor grouping.
    pub fn of(view: &View, widths: HashMap<String, f32>) -> Self {
        let some = |list: &Vec<String>| (!list.is_empty()).then(|| list.clone());
        Self {
            sort: (!view.sort_by.is_empty()).then(|| view.sort_by.clone()),
            group: some(&view.group_by),
            columns: some(&view.columns_by),
            widths,
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn only_differences_from_github_are_kept() {
        let github = View { sort_by: vec![("F".into(), true)], group_by: vec!["G".into()], ..Default::default() };
        let mine = LocalView { sort: Some(vec![]), group: Some(vec!["G".into()]), ..Default::default() };
        let mine = mine.against(&github);
        assert_eq!(mine, LocalView { sort: Some(vec![]), ..Default::default() });
        let mut shown = github.clone();
        mine.apply(&mut shown);
        assert!(shown.sort_by.is_empty() && shown.group_by == ["G"]);

        let back = LocalView { sort: Some(vec![("F".into(), true)]), ..Default::default() }.against(&github);
        assert!(back.is_empty());

        let copy = LocalView::of(&github, HashMap::new());
        let mut plain = View::default();
        copy.apply(&mut plain);
        assert_eq!((plain.sort_by, plain.group_by), (github.sort_by, github.group_by));
    }

    #[test]
    fn older_settings_still_open() {
        assert!(serde_json::from_str::<LocalView>("{}").unwrap().is_empty());
    }
}
