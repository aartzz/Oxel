//! Which servers a patch is fetched from, and with what.

use github::{
    Client,
    auth::{AuthClient, Tokens, now},
    session::Session,
    vault::{MemoryVault, Vault},
};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::Arc,
    thread::{self, JoinHandle},
};

/// Answers one request after the other, and returns what each asked for.
fn server(answers: impl FnOnce(&str) -> Vec<String>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let answers = answers(&url);
    let run = thread::spawn(move || {
        let mut asked = vec![];
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            let mut text = String::new();
            let mut reader = BufReader::new(&stream);
            while !text.ends_with("\r\n\r\n") {
                reader.read_line(&mut text).unwrap();
            }
            asked.push(text);
            // A client that has enough hangs up.
            let _ = (&stream).write_all(answer.as_bytes());
        }
        asked
    });
    (url, run)
}

fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

fn moved(to: &str) -> String {
    format!("HTTP/1.1 301 Moved\r\nConnection: close\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n")
}

fn client(base: &str) -> Client {
    let vault = Arc::new(MemoryVault::default());
    let tokens = Tokens { access: "secret".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "".into() };
    vault.save(1, &tokens).unwrap();
    let auth = AuthClient::new("http://127.0.0.1:1");
    Client::with_base(Arc::new(Session::new(1, auth, vault, std::env::temp_dir())), base)
}

const ADDRESS: &str = "https://github.com/o/r/pull/7.patch";

#[test]
fn a_renamed_repository_is_followed_inside_the_api() {
    let (url, run) = server(|url| vec![moved(&format!("{url}/repositories/1/pulls/7")), ok("From me")]);
    assert_eq!(client(&url).patch(ADDRESS, 100).unwrap(), b"From me");
    let asked = run.join().unwrap();
    assert!(asked[0].starts_with("GET /repos/o/r/pulls/7 "));
    assert!(asked[0].to_lowercase().contains("accept: application/vnd.github.patch\r\n"));
    assert!(asked[1].starts_with("GET /repositories/1/pulls/7 "));
}

#[test]
fn another_server_is_never_asked() {
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let elsewhere = format!("http://{}/x.patch", other.local_addr().unwrap());
    let (url, run) = server(|_| vec![moved(&elsewhere)]);
    client(&url).patch(ADDRESS, 100).unwrap_err();
    run.join().unwrap();
    assert!(other.accept().is_err());
}

#[test]
fn too_much_is_refused() {
    let (url, run) = server(|_| vec![ok(&"x".repeat(101))]);
    assert!(client(&url).patch(ADDRESS, 100).unwrap_err().to_string().contains("larger"));
    run.join().unwrap();
}
