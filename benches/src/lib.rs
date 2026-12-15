//! Benchmarks only: see `benches/codec.rs`.

/// Builds a framed message from a body written with `|` as SOH, starting at MsgType(35).
#[must_use]
pub fn fix(begin_string: &str, body: &str) -> Vec<u8> {
    let body = body.replace('|', "\x01");
    let mut msg = format!("8={begin_string}\x019={}\x01{body}", body.len()).into_bytes();
    let sum = serde_fix::checksum(&msg);
    msg.extend(format!("10={sum:03}\x01").bytes());
    msg
}

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01.250|";

/// Sample messages: (name, `BeginString`, body).
#[must_use]
pub fn samples() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("fix44/heartbeat", fix("FIX.4.4", &format!("35=0|{HEADER}112=PING|"))),
        (
            "fix44/new_order_single",
            fix(
                "FIX.4.4",
                &format!(
                    "35=D|{HEADER}11=ORD1|453=2|448=TRADER1|447=D|452=11|802=1|523=DESK7|803=10|448=FIRM|447=D|452=1|\
                     1=ACC1|21=1|18=G E|55=AAPL|54=1|60=20261214-10:00:01|38=100|40=2|44=187.25|59=0|"
                ),
            ),
        ),
        (
            "fix44/execution_report",
            fix(
                "FIX.4.4",
                &format!(
                    "35=8|{HEADER}37=OID1|11=ORD1|17=EXEC1|150=F|39=2|55=AAPL|54=1|38=100|44=187.25|\
                     32=100|31=187.20|151=0|14=100|6=187.20|60=20261214-10:00:02.500|"
                ),
            ),
        ),
        (
            "fix50sp2/execution_report",
            fix(
                "FIXT.1.1",
                &format!(
                    "35=8|1128=9|{HEADER}37=OID1|11=ORD1|17=EXEC1|150=F|39=2|55=AAPL|54=1|38=100|44=187.25|\
                     32=100|31=187.20|151=0|14=100|6=187.20|60=20261214-10:00:02.500|"
                ),
            ),
        ),
    ]
}
