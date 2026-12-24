//! Repository dependencies from the SPDX software bill of materials.

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    rc::Rc,
};

use github::{
    insights::{Dependency, Sbom, SbomPackage},
    security::{DependabotAlert, severity_rank},
};
use gpui_kit::{prelude::*, *};
use serde::Deserialize;
use sync::{
    Want, insights as wants,
    security::{self, AlertKind},
};
use ui::{ActiveLook, Button, Input, InputEvent, InputState, Octicon, Scrollbar, color, octicon};

use super::{Part, Tries, missing, start};
use crate::{
    Route,
    bits::{EMPTY_LIST, counter, hstack, leads_to, list_box, strong, tag, vstack},
    hub, open_link,
};

const ROW: f32 = 44.;

#[derive(Deserialize)]
struct SbomReport {
    sbom_url: String,
}

#[derive(Clone)]
struct AlertMark {
    number: u64,
    severity: String,
}

/// Web page for a dependency, when its ecosystem has a known registry.
fn package_url(pkg: &SbomPackage) -> Option<String> {
    if pkg.name.is_empty() {
        return None;
    }
    match pkg.ecosystem() {
        "cargo" => Some(format!("https://crates.io/crates/{}", pkg.name)),
        "npm" => Some(format!("https://www.npmjs.com/package/{}", pkg.name)),
        "actions" => {
            // `github/codeql-action/init` is a folder in the repository.
            let repo: Vec<_> = pkg.name.splitn(3, '/').take(2).collect();
            Some(format!("https://github.com/{}", repo.join("/")))
        }
        "pypi" => Some(format!("https://pypi.org/project/{}/", pkg.name)),
        "gem" | "rubygems" => Some(format!("https://rubygems.org/gems/{}", pkg.name)),
        _ => None,
    }
}

/// Indices into `deps` matching the search query, ecosystem and directness filters.
fn filter_deps(deps: &[Dependency], query: &str, ecosystem: Option<&str>, direct_only: bool) -> Vec<usize> {
    let needle = query.trim().to_ascii_lowercase();
    deps.iter()
        .enumerate()
        .filter(|(_, d)| {
            if direct_only && !d.direct {
                return false;
            }
            if let Some(eco) = ecosystem
                && d.package.ecosystem() != eco
            {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            d.package.name.to_ascii_lowercase().contains(&needle)
                || d.package.version.to_ascii_lowercase().contains(&needle)
                || d.package.license.to_ascii_lowercase().contains(&needle)
        })
        .map(|(i, _)| i)
        .collect()
}

/// Counts of dependencies per ecosystem, sorted by count descending then name.
fn ecosystem_counts(deps: &[Dependency]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for dep in deps {
        let eco = dep.package.ecosystem();
        if !eco.is_empty() {
            *counts.entry(eco).or_default() += 1;
        }
    }
    let mut list: Vec<_> = counts.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

/// An ecosystem and a lowercased name. Alerts call some ecosystems otherwise than packages do.
type PackageKey = (String, String);

fn package_key(ecosystem: &str, name: &str) -> PackageKey {
    let ecosystem = ecosystem.to_ascii_lowercase();
    let ecosystem = match ecosystem.as_str() {
        "pip" => "pypi",
        "rust" => "cargo",
        "rubygems" => "gem",
        "go" => "golang",
        "erlang" => "hex",
        "github_actions" | "github-actions" => "actions",
        other => other,
    };
    (ecosystem.to_string(), name.to_ascii_lowercase())
}

/// The worst open Dependabot alert of each package.
fn alert_map(alerts: &[DependabotAlert]) -> HashMap<PackageKey, AlertMark> {
    let mut map: HashMap<PackageKey, AlertMark> = HashMap::new();
    for alert in alerts {
        let package = &alert.dependency.package;
        if package.name.is_empty() {
            continue;
        }
        let name = package_key(&package.ecosystem, &package.name);
        let severity = if !alert.security_advisory.severity.is_empty() {
            alert.security_advisory.severity.clone()
        } else {
            alert.security_vulnerability.severity.clone()
        };
        let replace = map.get(&name).is_none_or(|prev| severity_rank(&severity) > severity_rank(&prev.severity));
        if replace {
            map.insert(name, AlertMark { number: alert.number, severity });
        }
    }
    map
}

pub struct Dependencies {
    account: u64,
    repo: String,
    tries: Tries,
    sbom_want: Option<Want>,
    /// Tracks which saved SBOM answer was last parsed so we never re-parse on unrelated updates.
    sbom_fetched: Option<(String, u64)>,
    reading: Option<Task<()>>,
    save_error: Option<String>,
    deps: Option<Vec<Dependency>>,
    ecosystems: Vec<(String, usize)>,
    alerts: HashMap<PackageKey, AlertMark>,
    /// Places in `deps` that the filters let through. There can be thousands, so not in `render`.
    shown: Rc<Vec<usize>>,
    filter: Entity<InputState>,
    ecosystem: Option<String>,
    direct_only: bool,
    scroll: UniformListScrollHandle,
}

impl Dependencies {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter dependencies…"));
        cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.choose(cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            tries: Tries::new(),
            sbom_want: None,
            sbom_fetched: None,
            reading: None,
            save_error: None,
            deps: None,
            ecosystems: vec![],
            alerts: HashMap::new(),
            shown: Rc::default(),
            filter,
            ecosystem: None,
            direct_only: false,
            scroll: UniformListScrollHandle::new(),
        };
        start(&mut this, cx);
        this
    }

    /// Applies the filters.
    fn choose(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().to_string();
        let deps = self.deps.as_deref().unwrap_or_default();
        self.shown = Rc::new(filter_deps(deps, &query, self.ecosystem.as_deref(), self.direct_only));
        cx.notify();
    }

    /// Reads the saved list away from the window: a large one has several MB.
    fn read_list(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.sbom_want.as_ref().map(Want::key) else { return };
        let (store, account, known) = (hub(cx).read(cx).store.clone(), self.account, self.sbom_fetched.clone());
        let work = cx.background_executor().spawn(async move {
            let page = store.page(account, &key).ok().flatten()?;
            let stamp = (key, page.fetched_at);
            let is_new = known.as_ref() != Some(&stamp);
            is_new.then(|| (stamp, Sbom::parse(&page.body).map(|sbom| sbom.dependencies())))
        });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let Some((stamp, deps)) = work.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.sbom_fetched = Some(stamp);
                if let Some(deps) = deps {
                    this.ecosystems = ecosystem_counts(&deps);
                    this.deps = Some(deps);
                }
                this.choose(cx);
            });
        }));
    }

    fn export_spdx(&mut self, cx: &mut Context<Self>) {
        let Some(want) = &self.sbom_want else { return };
        let Ok(Some(page)) = hub(cx).read(cx).store.page(self.account, &want.key()) else { return };
        let downloads = std::env::home_dir().unwrap_or_default().join("Downloads");
        let name = format!("{}.spdx.json", self.repo.replace('/', "-"));
        let chosen = cx.prompt_for_new_path(&downloads, Some(&name));
        let body = page.body;
        self.save_error = None;
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = chosen.await else { return };
            let saved = cx.background_executor().spawn(async move { std::fs::write(to, body) }).await;
            let _ = this.update(cx, |this, cx| {
                this.save_error = saved.err().map(|e| format!("Couldn't save the file: {e}"));
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, idx: usize, dep: &Dependency, cx: &App) -> AnyElement {
        let p = cx.palette();
        let pkg = &dep.package;
        let name: AnyElement = match package_url(pkg) {
            Some(url) => {
                let account = self.account;
                div()
                    .id(("dep-name", idx))
                    .role(Role::Link)
                    .aria_label(pkg.name.clone())
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(p.fg_link)).underline())
                    .on_click(move |e, _, cx| {
                        cx.stop_propagation();
                        open_link(account, &url, e.modifiers().platform, cx);
                    })
                    .child(pkg.name.clone())
                    .into_any_element()
            }
            None => {
                div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(pkg.name.clone()).into_any_element()
            }
        };
        let eco = pkg.ecosystem();
        let eco_tag = (!eco.is_empty()).then(|| tag(eco.to_string(), p.fg_muted, p.border_default));
        let version = (!pkg.version.is_empty())
            .then(|| div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(pkg.version.clone()));
        let license = if pkg.license.is_empty() {
            div().min_w_0().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child("No license found")
        } else {
            div().min_w_0().truncate().text_size(px(12.)).text_color(color(p.fg_default)).child(pkg.license.clone())
        };
        let relation = div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(if dep.direct {
            "Direct"
        } else {
            "Through others"
        });

        let alert_el = self.alerts.get(&package_key(pkg.ecosystem(), &pkg.name)).map(|mark| {
            let high = severity_rank(&mark.severity) >= 3;
            let (fg, border) =
                if high { (p.fg_danger, p.border_danger_muted) } else { (p.fg_attention, p.border_attention_muted) };
            let label = format!("{} alert for {}", mark.severity, pkg.name);
            let badge = hstack(4.)
                .id(("dep-alert", idx))
                .aria_label(label)
                .flex_none()
                .px(px(7.))
                .rounded_full()
                .border_1()
                .border_color(color(border))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(color(fg))
                .child(octicon(Octicon::Alert, fg).size(px(12.)))
                .child(mark.severity.clone());
            let route = Route::Alert { repo: self.repo.clone(), kind: AlertKind::Dependabot, number: mark.number };
            leads_to(badge, self.account, route)
        });

        hstack(12.)
            .h(px(ROW))
            .w_full()
            .px(px(16.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(hstack(8.).flex_1().min_w_0().child(name).children(version).children(eco_tag).children(alert_el))
            .child(hstack(12.).flex_none().max_w(px(280.)).child(license).child(relation))
            .into_any_element()
    }
}

impl Part for Dependencies {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        let mut list = vec![wants::sbom_report(&self.repo)];
        if let Some(want) = &self.sbom_want {
            list.push(want.clone());
        }
        list.push(security::alerts(&self.repo, AlertKind::Dependabot, true));
        list
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        if let Some(report) = hub.saved::<SbomReport>(self.account, &wants::sbom_report(&self.repo)) {
            self.sbom_want = wants::sbom(&self.repo, &report.sbom_url);
        }
        let alerts_want = security::alerts(&self.repo, AlertKind::Dependabot, true);
        if let Some(list) = hub.saved::<Vec<DependabotAlert>>(self.account, &alerts_want) {
            self.alerts = alert_map(&list);
        }
        self.read_list(cx);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Dependencies {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(deps) = &self.deps else {
            let want = self.sbom_want.clone().unwrap_or_else(|| wants::sbom_report(&self.repo));
            return missing(self, &want, "No dependencies found.", cx);
        };
        let p = cx.palette();
        let shown = self.shown.clone();

        let pill = |id: ElementId, label: String, count: Option<usize>, active: bool| {
            hstack(6.)
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .flex_none()
                .px(px(10.))
                .py(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(if active { p.border_accent_emphasis } else { p.border_default }))
                .bg(color(if active { p.control_transparent_bg_selected } else { p.bg_default }))
                .text_size(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(label)
                .children(count.map(|n| counter(n, p)))
        };

        let all_btn = pill("dep-all".into(), "All".into(), Some(deps.len()), !self.direct_only).on_click(cx.listener(
            |this, _, _, cx| {
                this.direct_only = false;
                this.choose(cx);
            },
        ));
        let direct_count = deps.iter().filter(|d| d.direct).count();
        let direct_btn = pill("dep-direct".into(), "Direct".into(), Some(direct_count), self.direct_only).on_click(
            cx.listener(|this, _, _, cx| {
                this.direct_only = true;
                this.choose(cx);
            }),
        );

        let eco_btns = self.ecosystems.iter().enumerate().map(|(i, (eco, count))| {
            let active = self.ecosystem.as_deref() == Some(eco.as_str());
            let name = eco.clone();
            pill(("dep-eco", i).into(), eco.clone(), Some(*count), active).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.ecosystem =
                        if this.ecosystem.as_deref() == Some(name.as_str()) { None } else { Some(name.clone()) };
                    this.choose(cx);
                },
            ))
        });

        let export = Button::new("export-spdx")
            .small()
            .icon(Octicon::Download)
            .label("Export as SPDX")
            .on_click(cx.listener(|this, _, _, cx| this.export_spdx(cx)));

        let search_row = hstack(8.)
            .flex_none()
            .child(div().flex_1().min_w_0().child(
                Input::new(&self.filter).aria_label("Filter dependencies").prefix(octicon(Octicon::Search, p.fg_muted)),
            ))
            .child(export);

        let save_error = self
            .save_error
            .clone()
            .map(|e| div().flex_none().text_size(px(12.)).text_color(color(p.fg_danger)).child(e));

        let filters = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .child(all_btn)
            .child(direct_btn)
            .children(eco_btns);

        let list = if shown.is_empty() {
            list_box(EMPTY_LIST, p)
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(p.fg_muted))
                .child(strong("No matching dependencies."))
        } else {
            let count = shown.len();
            let rows = uniform_list(
                "dependencies-list",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    let Some(deps) = &this.deps else { return vec![] };
                    range.filter_map(|r| shown.get(r).and_then(|&i| deps.get(i)).map(|d| this.row(r, d, cx))).collect()
                }),
            );
            list_box(ROW * count as f32, p)
                .relative()
                .child(rows.track_scroll(&self.scroll).size_full())
                .child(Scrollbar::vertical(&self.scroll))
        };

        vstack(12.)
            .size_full()
            .min_h_0()
            .pb(px(24.))
            .child(search_row)
            .children(save_error)
            .child(filters)
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn dep(name: &str, version: &str, purl: &str, license: &str, direct: bool) -> Dependency {
        Dependency {
            package: SbomPackage {
                id: name.into(),
                name: name.into(),
                version: version.into(),
                license: license.into(),
                purl: purl.into(),
            },
            direct,
        }
    }

    #[test]
    fn builds_package_urls() {
        let url = |name: &str, purl: &str| package_url(&dep(name, "1.0", purl, "MIT", true).package);
        assert_eq!(url("tokio", "pkg:cargo/tokio@1.8.0").as_deref(), Some("https://crates.io/crates/tokio"));
        assert_eq!(url("lodash", "pkg:npm/lodash@4.17.20").as_deref(), Some("https://www.npmjs.com/package/lodash"));
        assert_eq!(
            url("actions/checkout", "pkg:githubactions/actions/checkout@4").as_deref(),
            Some("https://github.com/actions/checkout")
        );
        assert_eq!(
            url("github/codeql-action/init", "pkg:githubactions/github/codeql-action/init@3").as_deref(),
            Some("https://github.com/github/codeql-action")
        );
        assert_eq!(url("requests", "pkg:pypi/requests@2.31.0").as_deref(), Some("https://pypi.org/project/requests/"));
        assert_eq!(url("rails", "pkg:gem/rails@7.1.0").as_deref(), Some("https://rubygems.org/gems/rails"));
        assert_eq!(url("unknown", "pkg:golang/example.com/x@1.0"), None);
        assert_eq!(url("", "pkg:cargo/tokio@1.8.0"), None);
    }

    #[test]
    fn alerts_belong_to_the_package_of_their_ecosystem() {
        let alert = |number, ecosystem: &str, severity: &str| {
            let mut alert = DependabotAlert { number, ..Default::default() };
            alert.dependency.package.name = "Requests".into();
            alert.dependency.package.ecosystem = ecosystem.into();
            alert.security_advisory.severity = severity.into();
            alert
        };
        let map = alert_map(&[alert(1, "pip", "low"), alert(2, "pip", "high"), alert(3, "npm", "critical")]);
        let of = |purl: &str| map.get(&package_key(dep("", "", purl, "", true).package.ecosystem(), "requests"));
        assert_eq!(of("pkg:pypi/requests@2").map(|m| m.number), Some(2));
        assert_eq!(of("pkg:npm/requests@1").map(|m| m.number), Some(3));
        assert!(of("pkg:cargo/requests@1").is_none());
    }

    #[test]
    fn filters_by_text_ecosystem_and_directness() {
        let deps = vec![
            dep("tokio", "1.8.0", "pkg:cargo/tokio@1.8.0", "MIT", true),
            dep("mio", "0.7.14", "pkg:cargo/mio@0.7.14", "MIT", false),
            dep("lodash", "4.17.20", "pkg:npm/lodash@4.17.20", "MIT", true),
            dep("actions/checkout", "4", "pkg:githubactions/actions/checkout@4", "Apache-2.0", true),
        ];
        assert_eq!(filter_deps(&deps, "", None, false), vec![0, 1, 2, 3]);
        assert_eq!(filter_deps(&deps, "", None, true), vec![0, 2, 3]);
        assert_eq!(filter_deps(&deps, "", Some("cargo"), false), vec![0, 1]);
        assert_eq!(filter_deps(&deps, "", Some("cargo"), true), vec![0]);
        assert_eq!(filter_deps(&deps, "LOD", None, false), vec![2]);
        assert_eq!(filter_deps(&deps, "apache", None, false), vec![3]);
        assert_eq!(filter_deps(&deps, "", Some("actions"), false), vec![3]);
    }
}
