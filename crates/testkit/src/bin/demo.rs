use std::io::{self, Write};
use std::thread;

fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(4810);
    let _gh = testkit::demo::start_on(port);
    println!("demo on http://127.0.0.1:{port}");
    let _ = io::stdout().flush();
    loop {
        thread::park();
    }
}
