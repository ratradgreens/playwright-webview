//! The agent's own work per protocol message, without a webview: decoding a command, encoding its
//! result and an event, and the protocol lookup. scripts/bench.sh micro runs these against a saved
//! baseline; scripts/bench.sh agent measures the whole round trip through a real webview.
use criterion::{Criterion, criterion_group, criterion_main};
use playwright_webview::bench;
use std::hint::black_box;

fn messages(c: &mut Criterion) {
    let click = br#"{"id":42,"guid":"frame@3","method":"click","params":{"selector":"internal:role=button[name=\"Save\"i]","strict":true,"timeout":30000},"metadata":{"wallTime":1764580000000,"apiName":"locator.click","internal":false,"location":{"file":"/w/tests/a.spec.ts","line":12,"column":3}}}"#;
    let evaluate = format!(
        r#"{{"id":43,"guid":"frame@3","method":"evaluateExpression","params":{{"expression":"(e) => e.textContent","isFunction":true,"arg":{{"value":{{"s":"{}"}},"handles":[]}}}}}}"#,
        "x".repeat(2000)
    );
    c.bench_function("decode click", |b| b.iter(|| bench::decode(black_box(click))));
    c.bench_function("decode evaluate, 2 KB argument", |b| b.iter(|| bench::decode(black_box(evaluate.as_bytes()))));
    c.bench_function("encode result", |b| b.iter(|| bench::result(black_box("42"), black_box(r#"{"value":{"s":"Saved"}}"#))));
    c.bench_function("encode console event", |b| {
        b.iter(|| bench::event(black_box("page@2"), black_box("console"), black_box(r#"{"type":"log","text":"hello","args":[]}"#)))
    });
    c.bench_function("protocol lookup", |b| b.iter(|| bench::has_command(black_box("Frame"), black_box("click"))));
}

criterion_group!(benches, messages);
criterion_main!(benches);
