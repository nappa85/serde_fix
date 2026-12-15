#[path = "../../test_support/fix.rs"]
mod support;

use fix40::components::{StandardHeader, StandardHeaderRequired};
use fix40::messages::{Heartbeat, HeartbeatRequired};
use fix40::{BEGIN_STRING, Message, fields};
use serde_fix::{Decimal, ErrorKind, UtcTimestamp, to_bytes};
use support::{decode_err, fix, roundtrip, show};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01|";

#[test]
fn begin_string() {
    assert_eq!(BEGIN_STRING, "FIX.4.0");
}

#[test]
fn logon_with_raw_data() {
    let input = fix(BEGIN_STRING, &format!("35=A|{HEADER}98=0|108=30|95=6|96=ab|c=d|"));
    let msg: Message = roundtrip(&input);
    let Message::Logon(logon) = msg else { panic!("{msg:?}") };
    assert_eq!(logon.header.sender_comp_id, "CLIENT");
    assert_eq!(logon.heart_bt_int, 30);
    assert_eq!(logon.raw_data.unwrap().as_bytes(), b"ab\x01c=d");
}

#[test]
fn new_order_single() {
    // In FIX 4.0 `char` was free text: these are strings, not chars.
    let input =
        fix(BEGIN_STRING, &format!("35=D|{HEADER}11=ORD1|1=ACC1|21=1|18=G E|55=IBM|54=1|38=100|40=2|44=101.5|59=0|"));
    let msg: Message = roundtrip(&input);
    let Message::NewOrderSingle(order) = msg else { panic!("{msg:?}") };
    assert_eq!(order.cl_ord_id, "ORD1");
    assert_eq!(order.symbol, "IBM");
    assert_eq!(order.order_qty, 100);
    assert_eq!(order.side, fields::Side::Buy);
    // ExecInst holds several values, even though the 4.0 spec declares it CHAR.
    assert_eq!(order.exec_inst.unwrap().0.len(), 2);
    assert_eq!(order.price, Some("101.5".parse::<Decimal>().unwrap()));
}

#[test]
fn execution_report_with_misc_fees_group() {
    // NetMoney(118) follows the group: it ends the last entry and belongs to the message.
    let input = fix(
        BEGIN_STRING,
        &format!(
            "35=8|{HEADER}37=OID1|11=ORD1|17=1|20=0|39=2|55=IBM|54=1|38=100|32=100|31=101.25|14=100|6=101.25|\
             136=2|137=1.5|138=USD|139=1|137=0.25|139=2|118=10123.25|"
        ),
    );
    let msg: Message = roundtrip(&input);
    let Message::ExecutionReport(report) = msg else { panic!("{msg:?}") };
    assert_eq!(report.no_misc_fees.len(), 2);
    // MiscFeeCurr is declared CHAR in 4.0, which means free text: a string, not a Currency.
    assert_eq!(report.no_misc_fees[0].misc_fee_curr.as_deref(), Some("USD"));
    assert_eq!(report.no_misc_fees[1].misc_fee_curr, None);
    assert_eq!(report.no_misc_fees[1].misc_fee_type.as_ref().unwrap().as_str(), "2");
    assert_eq!(report.net_money, Some("10123.25".parse::<Decimal>().unwrap()));
}

#[test]
fn build_a_message_in_code() {
    let header = StandardHeader::new(StandardHeaderRequired {
        sender_comp_id: "CLIENT".into(),
        target_comp_id: "VENUE".into(),
        msg_seq_num: 2,
        sending_time: "20261214-10:00:01".parse::<UtcTimestamp>().unwrap(),
    });
    let mut hb = Heartbeat::new(HeartbeatRequired { header });
    hb.test_req_id = Some("PING".into());
    let bytes = to_bytes(&Message::from(hb)).unwrap();
    assert_eq!(show(&bytes), show(&fix(BEGIN_STRING, &format!("35=0|{HEADER}112=PING|"))));
}

#[test]
fn errors() {
    let report = |fees: &str| {
        fix(
            BEGIN_STRING,
            &format!("35=8|{HEADER}37=OID1|17=1|20=0|39=2|55=IBM|54=1|38=100|32=100|31=1|14=100|6=1|{fees}118=1|"),
        )
    };
    let input = report("136=2|137=1.5|");
    let e = decode_err::<Message>(&input, "fewer entries than NumInGroup: expected tag 137, found tag 118");
    assert_eq!(e.kind(), ErrorKind::GroupCount);
    assert_eq!(e.session_reject_reason(), Some(16));

    let input = report("136=1|137=1.5|137=2|");
    let e = decode_err::<Message>(&input, "tag 137: not a field of ExecutionReport");
    assert_eq!((e.kind(), e.tag()), (ErrorKind::UnknownTag, Some(137)));

    let input = fix(BEGIN_STRING, &format!("35=0|{HEADER}9999=x|"));
    decode_err::<Message>(&input, "tag 9999: not a field of Heartbeat");

    let input = fix("FIX.4.1", &format!("35=0|{HEADER}"));
    let e = decode_err::<Message>(&input, "BeginString(8) is \"FIX.4.1\", expected \"FIX.4.0\"");
    assert_eq!(e.kind(), ErrorKind::BeginString);
}
