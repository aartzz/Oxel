//! Demo starter workflows from `actions/starter-workflows` (4 workflows in 2 folders).

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};

struct Starter {
    folder: &'static str,
    stem: &'static str,
    name: &'static str,
    description: &'static str,
    yaml: &'static str,
}

const STARTERS: &[Starter] = &[
    Starter {
        folder: "ci",
        stem: "rust",
        name: "Rust",
        description: "Build and test a Rust project.",
        yaml: "\
name: Rust

on:
  push:
    branches: [ \"$default-branch\" ]
  pull_request:
    branches: [ \"$default-branch\" ]

env:
  CARGO_TERM_COLOR: always

jobs:
  build:
    runs-on: ubuntu-latest

    steps:
      - uses: actions/checkout@v4
      - name: Build
        run: cargo build --verbose
      - name: Run tests
        run: cargo test --verbose
",
    },
    Starter {
        folder: "ci",
        stem: "node.js",
        name: "Node.js",
        description: "Build and test a Node.js project with npm.",
        yaml: "\
name: Node.js CI

on:
  push:
    branches: [ \"$default-branch\" ]
  pull_request:
    branches: [ \"$default-branch\" ]
  schedule:
    - cron: '$cron-weekly'

jobs:
  build:
    runs-on: ubuntu-latest

    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: 20
      - run: npm ci
      - run: npm test
",
    },
    Starter {
        folder: "deployments",
        stem: "docker-publish",
        name: "Publish Docker container",
        description: "Build and push a Docker image to GitHub Packages.",
        yaml: "\
name: Docker

on:
  schedule:
    - cron: '$cron-daily'
  push:
    branches: [ \"$default-branch\" ]

jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build image
        run: docker build . --tag app:latest
",
    },
    Starter {
        folder: "deployments",
        stem: "gh-pages",
        name: "GitHub Pages",
        description: "Build and deploy a static site to GitHub Pages.",
        yaml: "\
name: Deploy to Pages

on:
  push:
    branches: [ \"$protected-branches\" ]
  workflow_dispatch:

jobs:
  deploy:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Upload artifact
        uses: actions/upload-pages-artifact@v3
",
    },
];

const FOLDERS: &[&str] = &["ci", "deployments", "automation", "code-scanning", "pages"];

pub fn handle(method: &str, segs: &[&str], accept: Option<&str>) -> Option<(u16, Value)> {
    if method != "GET" {
        return None;
    }
    let ["repos", "actions", "starter-workflows", "contents", rest @ ..] = segs else {
        return None;
    };
    let want_raw = accept.is_some_and(|a| a.contains("raw+json"));

    match rest {
        [folder] if FOLDERS.contains(folder) => {
            let entries: Vec<Value> = STARTERS
                .iter()
                .filter(|s| s.folder == *folder)
                .map(|s| {
                    let name = format!("{}.yml", s.stem);
                    let path = format!("{}/{name}", s.folder);
                    json!({
                        "name": name,
                        "path": path,
                        "sha": format!("starter-{}", s.stem),
                        "size": s.yaml.len(),
                        "type": "file",
                        "html_url": format!("https://github.com/actions/starter-workflows/blob/main/{path}"),
                    })
                })
                .collect();
            Some((200, Value::Array(entries)))
        }
        [folder, file] => {
            let stem = file.strip_suffix(".yml")?;
            let starter = STARTERS.iter().find(|s| s.folder == *folder && s.stem == stem)?;
            if want_raw {
                Some((200, Value::String(starter.yaml.to_string())))
            } else {
                let path = format!("{folder}/{file}");
                Some((
                    200,
                    json!({
                        "name": file,
                        "path": path,
                        "sha": format!("starter-{}", starter.stem),
                        "size": starter.yaml.len(),
                        "type": "file",
                        "encoding": "base64",
                        "content": BASE64_STANDARD.encode(starter.yaml),
                    }),
                ))
            }
        }
        [folder, "properties", file] => {
            let stem = file.strip_suffix(".properties.json")?;
            let starter = STARTERS.iter().find(|s| s.folder == *folder && s.stem == stem)?;
            let body = json!({
                "name": starter.name,
                "description": starter.description,
            })
            .to_string();
            if want_raw {
                Some((200, Value::String(body)))
            } else {
                let path = format!("{folder}/properties/{file}");
                Some((
                    200,
                    json!({
                        "name": file,
                        "path": path,
                        "sha": format!("props-{}", starter.stem),
                        "size": body.len(),
                        "type": "file",
                        "encoding": "base64",
                        "content": BASE64_STANDARD.encode(&body),
                    }),
                ))
            }
        }
        _ => Some((404, json!({"message": "Not Found"}))),
    }
}
