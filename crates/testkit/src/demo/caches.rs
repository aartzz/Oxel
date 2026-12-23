//! What the demo's workflows keep between runs.

use serde_json::{Value, json};

use super::data::ago;

pub fn build() -> Vec<Value> {
    let kinds = [("cargo", 812_000_000_u64), ("target", 394_500_000), ("sccache", 121_300_000)];
    let mut all = vec![];
    for n in 0..18_u64 {
        let (kind, size) = kinds[n as usize % 3];
        let system = if n.is_multiple_of(2) { "macOS" } else { "Linux" };
        let place = ["refs/heads/main", "refs/heads/main", "refs/pull/42/merge", "refs/heads/fix/valve-timing"];
        all.push(json!({
            "id": 700 + n, "ref": place[n as usize % 4],
            "key": format!("{system}-{kind}-{:08x}", (n + 1).wrapping_mul(0x9e37_79b9) as u32),
            "version": "f1", "size_in_bytes": size + n * 1_234_567,
            "last_accessed_at": ago(n * n * 1800 + 600), "created_at": ago(n * 40_000 + 90_000),
        }));
    }
    all
}

pub fn usage(caches: &[Value]) -> Value {
    let size: u64 = caches.iter().filter_map(|c| c["size_in_bytes"].as_u64()).sum();
    json!({
        "full_name": "acme/rocket", "active_caches_size_in_bytes": size, "active_caches_count": caches.len(),
    })
}
