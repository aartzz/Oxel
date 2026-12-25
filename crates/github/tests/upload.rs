//! Uploading a file of a release. In a program of its own, because it measures memory.

use std::{
    cell::Cell,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::Path,
    sync::Arc,
    thread::{self, JoinHandle},
};

use github::{
    ApiError, Client,
    auth::{AuthClient, Tokens, now},
    http::{API, Upload},
    session::Session,
    vault::{MemoryVault, Vault},
};

/// What a server got: the first line, the headers, how many bytes, and their sum.
struct Got {
    line: String,
    headers: Vec<String>,
    length: u64,
    sum: u64,
}

fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().map(|b| u64::from(*b)).sum()
}

/// Answers one request without keeping its body.
fn server() -> (String, JoinHandle<Got>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let run = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut lines = vec![];
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            match line.trim_end() {
                "" => break,
                line => lines.push(line.to_string()),
            }
        }
        let promised = lines.iter().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok());
        let promised: u64 = promised.unwrap();
        let mut got = Got { line: lines.remove(0), headers: lines, length: 0, sum: 0 };
        let mut piece = vec![0; 64 << 10];
        while got.length < promised {
            match reader.read(&mut piece) {
                Ok(0) | Err(_) => return got,
                Ok(n) => (got.length, got.sum) = (got.length + n as u64, got.sum + sum(&piece[..n])),
            }
        }
        let body = r#"{"id":7,"state":"uploaded"}"#;
        let head = format!("HTTP/1.1 201 \r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
        (&stream).write_all(format!("{head}{body}").as_bytes()).unwrap();
        got
    });
    (url, run)
}

fn client(base: &str) -> Client {
    let vault = Arc::new(MemoryVault::default());
    let tokens = Tokens { access: "secret".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "".into() };
    vault.save(1, &tokens).unwrap();
    let auth = AuthClient::new("http://127.0.0.1:1");
    Client::with_base(Arc::new(Session::new(1, auth, vault, std::env::temp_dir())), base)
}

fn upload<'a>(to: &'a str, file: &'a Path) -> Upload<'a> {
    Upload { to, file, name: "a b&c.bin", label: Some("Für alle"), kind: "application/octet-stream" }
}

/// The most memory this program ever had, in bytes.
#[cfg(target_os = "linux")]
fn peak() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap();
    line.trim().trim_end_matches(" kB").parse::<u64>().unwrap() * 1024
}

#[test]
fn big_files_go_up_piece_by_piece() {
    const SIZE: u64 = 200 << 20;
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(b"start").unwrap();
    file.as_file().set_len(SIZE).unwrap();

    let (url, server) = server();
    let to = format!("{url}/uploads/repos/a/b/releases/1/assets{{?name,label}}");
    #[cfg(target_os = "linux")]
    let before = peak();
    let last = Cell::new(0);
    let hears = |sent| {
        assert!(sent >= last.replace(sent));
        true
    };
    let answer = client(&url).upload(&upload(&to, file.path()), &hears).unwrap();
    #[cfg(target_os = "linux")]
    {
        // The system counts this roughly, so it can also be a little less than before.
        let more = peak().saturating_sub(before);
        assert!(more < 20 << 20, "grew by {more} bytes");
    }

    assert!(answer.contains("uploaded"));
    // Nobody asks for more after the last piece.
    assert!(last.get() > SIZE - (1 << 20));
    let got = server.join().unwrap();
    assert_eq!((got.length, got.sum), (SIZE, sum(b"start")));
    let path = "/uploads/repos/a/b/releases/1/assets?name=a%20b%26c.bin&label=F%C3%BCr%20alle";
    assert_eq!(got.line, format!("POST {path} HTTP/1.1"));
    assert!(got.headers.iter().any(|h| h.eq_ignore_ascii_case("authorization: Bearer secret")));
    assert!(!got.headers.iter().any(|h| h.to_lowercase().starts_with("transfer-encoding")), "{:?}", got.headers);
}

#[test]
fn an_upload_stops_when_told_to() {
    // Not from a buffer in memory: that would count for the other test.
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(20 << 20).unwrap();
    let (url, server) = server();
    let to = format!("{url}/uploads/repos/a/b/releases/1/assets");
    let result = client(&url).upload(&upload(&to, file.path()), &|sent| sent < 1 << 20);
    assert!(matches!(result, Err(ApiError::Canceled)), "{result:?}");
    assert!(server.join().unwrap().length < 20 << 20);
}

#[test]
fn nothing_stops_a_file_that_is_all_there() {
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(1 << 20).unwrap();
    let (url, server) = server();
    let to = format!("{url}/uploads/repos/a/b/releases/1/assets");
    let result = client(&url).upload(&upload(&to, file.path()), &|sent| sent < 1 << 20);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(server.join().unwrap().length, 1 << 20);
}

#[test]
fn a_file_that_gets_shorter_is_an_error() {
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(20 << 20).unwrap();
    let (url, server) = server();
    let to = format!("{url}/uploads/repos/a/b/releases/1/assets");
    let (shorter, start) = (Cell::new(false), std::time::Instant::now());
    let result = client(&url).upload(&upload(&to, file.path()), &|sent| {
        if sent > 1 << 20 && !shorter.replace(true) {
            file.as_file().set_len(2 << 20).unwrap();
        }
        // Without an end, this would ask forever.
        start.elapsed().as_secs() < 5
    });
    assert!(matches!(result, Err(ApiError::Unreadable(_))), "{result:?}");
    assert!(server.join().unwrap().length < 20 << 20);
}

#[test]
fn only_github_gets_the_token() {
    let file = tempfile::NamedTempFile::new().unwrap();
    // Each of these would be asked by whoever only looks at how an address starts.
    for to in [
        "https://uploads.github.com.evil.dev/repos/a/b/releases/1/assets{?name,label}",
        "https://uploads.github.com@evil.dev/repos/a/b/releases/1/assets",
        "https://uploads.github.com:8443/repos/a/b/releases/1/assets",
        "http://uploads.github.com/repos/a/b/releases/1/assets",
        "https://uploads-github.com/repos/a/b/releases/1/assets",
        "https://uploads.github.com",
        "https://api.github.com/repos/a/b/releases/1/assets",
        "//uploads.github.com/repos/a/b/releases/1/assets",
        "",
    ] {
        let asked = Cell::new(false);
        let hears = |_| {
            asked.set(true);
            false
        };
        let result = client(API).upload(&upload(to, file.path()), &hears);
        assert!(matches!(result, Err(ApiError::Status { status: 0, .. })), "{to}: {result:?}");
        assert!(!asked.get(), "{to}");
    }
    // Everything else still goes to the API alone.
    let elsewhere = client(API).get::<serde_json::Value>("https://uploads.github.com/repos/a/b");
    assert!(matches!(elsewhere, Err(ApiError::Status { status: 0, .. })), "{elsewhere:?}");
    // Read-only means that nothing goes up.
    let to = "https://uploads.github.com/repos/a/b/releases/1/assets";
    let result = client(API).read_only(true).upload(&upload(to, file.path()), &|_| true);
    assert!(matches!(result, Err(ApiError::ReadOnly)), "{result:?}");
}
