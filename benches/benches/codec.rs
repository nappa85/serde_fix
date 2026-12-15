use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use serde_fix::{from_bytes, from_bytes_checked, to_bytes};
use serde_fix_benches::samples;

fn codec(c: &mut Criterion) {
    let mut group = c.benchmark_group("decode");
    for (name, input) in samples() {
        group.throughput(Throughput::Bytes(input.len() as u64));
        if name.starts_with("fix44") {
            group.bench_with_input(BenchmarkId::from_parameter(name), &input, |b, input| {
                b.iter(|| from_bytes::<fix44::Message>(input).unwrap());
            });
        } else {
            group.bench_with_input(BenchmarkId::from_parameter(name), &input, |b, input| {
                b.iter(|| from_bytes::<fix50sp2::Message>(input).unwrap());
            });
        }
    }
    group.finish();

    let mut group = c.benchmark_group("decode_checked_owned");
    for (name, input) in samples().into_iter().filter(|(n, _)| n.starts_with("fix44")) {
        group.throughput(Throughput::Bytes(input.len() as u64));
        group.bench_with_input(BenchmarkId::from_parameter(name), &input, |b, input| {
            b.iter(|| from_bytes_checked::<fix44::Message>(input).unwrap().into_owned());
        });
    }
    group.finish();

    let mut group = c.benchmark_group("encode");
    for (name, input) in samples() {
        group.throughput(Throughput::Bytes(input.len() as u64));
        if name.starts_with("fix44") {
            let msg: fix44::Message = from_bytes(&input).unwrap();
            group.bench_with_input(BenchmarkId::from_parameter(name), &msg, |b, msg| b.iter(|| to_bytes(msg).unwrap()));
        } else {
            let msg: fix50sp2::Message = from_bytes(&input).unwrap();
            group.bench_with_input(BenchmarkId::from_parameter(name), &msg, |b, msg| b.iter(|| to_bytes(msg).unwrap()));
        }
    }
    group.finish();
}

criterion_group!(benches, codec);
criterion_main!(benches);
