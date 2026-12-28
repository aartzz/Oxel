use super::*;
use core::prelude::v1::test;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn five_thousand_entries() {
    let entries: Vec<_> = (0..5000)
        .map(|i| {
            Entry::new(
                format!("Fix the command palette for repository {i}"),
                Octicon::Repo,
                0,
                Pick::Go(Route::Repo(i.to_string())),
            )
        })
        .collect();
    let mut uses = Uses::default();
    uses.record(serde_json::to_string(&Route::Repo("42".into())).unwrap(), store::now());
    let best = (0..5)
        .map(|_| {
            let start = Instant::now();
            let rows = ranked(entries.iter(), &Query::new("cmm palette"), &uses, 30);
            assert_eq!(rows.len(), 30);
            start.elapsed()
        })
        .min()
        .unwrap();
    assert!(best < Duration::from_millis(16), "{best:?}");
}

#[gpui_kit::test]
fn palette_in_a_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    cx.executor().allow_parking();
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    let user = serde_json::json!({"id":1,"login":"mona","avatar_url":""});
    store.save_account(&serde_json::from_value(user).unwrap()).unwrap();
    let repo = "o/r";
    store
        .save_items(
            1,
            &[Item { repo: repo.into(), number: 1, title: "Fix".into(), author: "mona".into(), ..Default::default() }],
        )
        .unwrap();
    store
        .save_page(
            1,
            &sync::code::tree(repo, "HEAD", true).key(),
            r#"{"tree":[{"type":"blob","path":"lib.rs"}]}"#,
            None,
            None,
        )
        .unwrap();
    store
        .save_page(
            1,
            &sync::code::branches(repo, "HEAD").key(),
            r#"{"repository":{"refs":{"nodes":[{"name":"main"}]}}}"#,
            None,
            None,
        )
        .unwrap();
    let mut config = sync::Config::new(dir.into());
    (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
    config.gh = Some("/nowhere/gh".into());
    let engine = Arc::new(sync::Engine::start(store.clone(), Arc::new(github::vault::MemoryVault::default()), config));
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        views::Hub::install(store.clone(), engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
    });
    let route = Route::Code { repo: repo.into(), rev: String::new(), path: "lib.rs".into() };
    let (palette, cx) =
        cx.add_window_view(|window, cx| Palette::new(window, cx).at(Place { account: 1, route: route.clone() }));
    cx.update(|window, cx| {
        palette.update(cx, |this, cx| {
            this.focus(window, cx);
            this.symbols.file = Some(vec![NamedSymbol {
                name: "test".into(),
                kind: ui::SymbolKind::Function,
                path: "lib.rs".into(),
                line: 1,
                route,
            }]);
            this.search("#123", cx);
            assert!(matches!(&*this.groups[0].1[0].1,Pick::Go(Route::Issue{repo:r,number:123}) if r==repo));
            assert_eq!(this.groups[0].1.len(), 1);
            let one =
                |number, title: &str| Item { repo: repo.into(), number, title: title.into(), ..Default::default() };
            let items = [one(123, "a"), one(12, "A long title that makes the match weaker")];
            this.entries.items = items.map(|i| Entry::item(i, cx.palette())).into();
            this.search("#12", cx);
            let first = |this: &Palette| this.groups[0].1[0].1.clone();
            assert!(matches!(&*first(this), Pick::Go(Route::Issue { number: 12, .. })), "this number, not #123");
            assert_eq!(this.groups[0].1.len(), 2);
            this.search("new gist", cx);
            assert_eq!(this.groups[0].0, "Actions");
            this.search("O/R", cx);
            assert_eq!(this.groups[0].0, "Repositories");
            for (text, group) in [
                (">", "Actions"),
                ("@", "People"),
                ("#", "Pull requests and issues"),
                ("/", "Files"),
                ("!", "Branches"),
                (":10-20", "Lines"),
                ("$test", "In this file"),
                ("?", "Help"),
            ] {
                this.search(text, cx);
                assert_eq!(this.groups.len(), 1, "{text}");
                assert_eq!(this.groups[0].0, group);
            }
        });
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| palette.update(cx, |this, cx| this.confirm(IndexPath::new(0), window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        palette.update(cx, |this, cx| {
            assert_eq!(this.state.read(cx).query(cx), ">");
            this.confirm(IndexPath::new(3), window, cx);
            let next = cx.new(|cx| Palette::new(window, cx));
            next.update(cx, |next, cx| {
                next.search(">", cx);
                assert_eq!(next.groups[0].1[0].2, "New gist");
            });
            this.state.update(cx, |s, cx| s.set_query("", window, cx));
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let this = palette.read(cx);
        let section = this.groups.iter().position(|g| g.0 == "Repositories").unwrap();
        let state = this.state.clone();
        state.update(cx, |s, cx| s.set_selected_index(Some(IndexPath::new(0).section(section)), window, cx));
    });
    cx.simulate_keystrokes("tab");
    cx.update(|_, cx| {
        let this = palette.read(cx);
        assert_eq!(this.level.as_deref(), Some(repo));
        let groups: Vec<_> = this.groups.iter().map(|g| g.0.as_ref()).collect();
        assert_eq!(groups, ["Pages", "Files", "Branches"]);
        assert_eq!(this.groups[0].1.len(), 10);
    });
    store
        .save_page(
            1,
            &sync::code::tree(repo, "HEAD", true).key(),
            r#"{"tree":[{"type":"blob","path":"lib.rs"},{"type":"blob","path":"new.rs"}]}"#,
            None,
            None,
        )
        .unwrap();
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(palette.read(cx).groups[1].1.len(), 2));
    cx.simulate_keystrokes("backspace");
    cx.update(|_, cx| assert!(palette.read(cx).level.is_none()));
    store.save_page(1, "/repos/o/r/issues/77", r#"{"body":"A café nearby"}"#, None, None).unwrap();
    cx.update(|_, cx| {
        palette.update(cx, |this, cx| {
            this.search("nearby", cx);
            this.search("cafe repo:o/r", cx);
        })
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    cx.update(|_, cx| {
        let groups = &palette.read(cx).groups;
        let local: Vec<_> = groups.iter().filter(|g| g.0 == ui::mac!("On this Mac")).collect();
        assert_eq!(local.len(), 1);
        assert!(matches!(&*local[0].1[0].1,Pick::Go(Route::Issue{repo,number:77}) if repo=="o/r"));
    });
}
