#[path = "../../test_support/fix.rs"]
mod support;

use fix41::{BEGIN_STRING, Message, fields};
use serde_fix::{ErrorKind, from_bytes_checked, to_bytes};
use support::{decode_err, fix, roundtrip};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01|";

#[test]
fn begin_string() {
    assert_eq!(BEGIN_STRING, "FIX.4.1");
}

#[test]
fn logon_with_raw_data() {
    let input = fix(BEGIN_STRING, &format!("35=A|{HEADER}98=0|108=30|95=6|96=ab|c=d|141=Y|"));
    let msg: Message = roundtrip(&input);
    let Message::Logon(logon) = msg else { panic!("{msg:?}") };
    assert_eq!(logon.raw_data.unwrap().as_bytes(), b"ab\x01c=d");
    assert_eq!(logon.reset_seq_num_flag.unwrap().as_str(), "Y");
}

#[test]
fn new_order_single() {
    let input = fix(BEGIN_STRING, &format!("35=D|{HEADER}11=ORD1|1=ACC1|21=1|55=IBM|54=1|38=100|40=2|44=101.5|59=0|"));
    let msg: Message = roundtrip(&input);
    let Message::NewOrderSingle(order) = msg else { panic!("{msg:?}") };
    assert_eq!(order.cl_ord_id, "ORD1");
    assert_eq!(order.order_qty, Some(100));
    assert_eq!(order.ord_type, fields::OrdType::Limit);
}

#[test]
fn news_with_two_groups() {
    // An optional group followed by a required one.
    let input = fix(
        BEGIN_STRING,
        &format!("35=B|{HEADER}148=Market update|146=2|46=IBM|65=WI|46=MSFT|33=2|58=line one|58=line two|"),
    );
    let msg: Message = roundtrip(&input);
    let Message::News(news) = msg else { panic!("{msg:?}") };
    assert_eq!(news.headline, "Market update");
    assert_eq!(news.no_related_sym.len(), 2);
    assert_eq!(news.no_related_sym[0].symbol_sfx.as_deref(), Some("WI"));
    assert_eq!(news.no_related_sym[1].relatd_sym, "MSFT");
    let lines: Vec<&str> = news.lines_of_text.iter().map(|l| &*l.text).collect();
    assert_eq!(lines, ["line one", "line two"]);
}

#[test]
fn execution_report() {
    let input = fix(
        BEGIN_STRING,
        &format!(
            "35=8|{HEADER}37=OID1|17=EX1|20=0|150=2|39=2|55=IBM|54=1|38=100|32=100|31=101.25|151=0|14=100|6=101.25|"
        ),
    );
    let msg: Message = from_bytes_checked(&input).unwrap();
    let out = to_bytes(&msg).unwrap();
    assert_eq!(from_bytes_checked::<Message>(&out).unwrap(), msg);
}

#[test]
fn errors() {
    // LinesOfText(33) is required.
    let input = fix(BEGIN_STRING, &format!("35=B|{HEADER}148=h|"));
    let e = decode_err::<Message>(&input, "tag 33: required tag missing in News");
    assert_eq!(e.session_reject_reason(), Some(1));
    let input = fix(BEGIN_STRING, &format!("35=B|{HEADER}148=h|33=2|58=only one|"));
    decode_err::<Message>(&input, "LinesOfText: fewer entries than NumInGroup: expected tag 58, found tag 10");
    let input = fix(BEGIN_STRING, &format!("35=0|{HEADER}9999=x|"));
    let e = decode_err::<Message>(&input, "tag 9999: not a field of Heartbeat");
    assert_eq!(e.kind(), ErrorKind::UnknownTag);
}
