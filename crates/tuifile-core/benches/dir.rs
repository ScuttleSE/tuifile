#![allow(clippy::unwrap_used, clippy::expect_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use tuifile_core::{Entry, LocalVfs, SortCache, SortKey, SortOrder, Vfs, sort_indices};

async fn read_all(path: &std::path::Path) -> Vec<Entry> {
    let mut rx = LocalVfs.read_dir(path, 1024);
    let mut out = Vec::new();
    while let Some(b) = rx.recv().await {
        out.extend(b.unwrap());
    }
    out
}

fn bench(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..100_000 {
        let p = dir.path().join(format!("file{i}.ext{}", i % 7));
        if i % 50 == 0 {
            std::fs::create_dir(p).unwrap();
        } else {
            std::fs::write(p, b"").unwrap();
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    let entries = rt.block_on(read_all(dir.path()));
    let mut g = c.benchmark_group("dir100k");
    g.sample_size(10);
    g.bench_function("read_dir", |b| {
        b.iter(|| rt.block_on(read_all(dir.path())).len())
    });
    let by_name = SortOrder {
        key: SortKey::Name,
        descending: false,
    };
    g.bench_function("cache_and_sort_name", |b| {
        b.iter(|| {
            let cache = SortCache::new(&entries);
            sort_indices(&entries, &cache, by_name)
        })
    });
    let cache = SortCache::new(&entries);
    let by_size = SortOrder {
        key: SortKey::Size,
        descending: false,
    };
    g.bench_function("sort_size", |b| {
        b.iter(|| sort_indices(&entries, &cache, by_size))
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
