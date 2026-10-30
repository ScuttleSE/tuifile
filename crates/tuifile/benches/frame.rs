#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsStr;

use criterion::{Criterion, criterion_group, criterion_main};
use ratatui::{Terminal, backend::TestBackend};
use tuifile::{app::App, ui};
use tuifile_core::{Entry, EntryKind};

fn make_app(n: usize) -> App {
    let (mut app, _rx) = App::new("/tmp".into());
    app.set_terminal_height(60);
    let tab = app.panels[0].tab_mut();
    let g = tab.begin_load(false);
    let entries: Vec<Entry> = (0..n)
        .map(|i| {
            let kind = if i % 50 == 0 {
                EntryKind::Dir
            } else {
                EntryKind::File
            };
            Entry::new(
                Box::<OsStr>::from(OsStr::new(&format!("file{i}.ext{}", i % 7))),
                kind,
                (i as u64) * 37,
                1_700_000_000 + i as i64,
                0,
                0o644,
            )
        })
        .collect();
    for chunk in entries.chunks(1024) {
        tab.apply_batch(g, chunk.to_vec(), false);
        tab.run_sort_jobs(false);
    }
    tab.finish_load(g);
    tab.move_cursor(50_000);
    tab.fix_scroll(56);
    app
}

fn bench(c: &mut Criterion) {
    let app = make_app(100_000);
    let mut term = Terminal::new(TestBackend::new(200, 60)).unwrap();
    let mut g = c.benchmark_group("frame100k");
    g.bench_function("draw_200x60", |b| {
        b.iter(|| {
            term.draw(|f| ui::draw(f, &app)).unwrap();
        })
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
