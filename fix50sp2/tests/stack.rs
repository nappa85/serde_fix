//! FIX 5.0 SP2 has the largest records: decoding, converting and encoding them
//! must not need a big stack, even in unoptimized builds.

#[path = "../../test_support/fix.rs"]
mod support;

#[test]
fn largest_messages_fit_in_a_small_stack() {
    let worker = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let input = support::fix(
                "FIXT.1.1",
                "35=8|1128=9|49=C|56=V|34=2|52=20261214-10:00:01|37=O|11=C|17=E|150=F|39=2|55=IBM|54=1|38=100|32=100|31=1|151=0|14=100|6=1|60=20261214-10:00:02|",
            );
            let decoded: fix50sp2::Message = serde_fix::from_bytes_checked(&input).unwrap();
            let owned = decoded.clone().into_owned();
            assert_eq!(serde_fix::to_bytes(&owned).unwrap(), input);
        })
        .unwrap();
    worker.join().unwrap();
}
