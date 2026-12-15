//! FIX50SP1 application messages on the FIXT 1.1 transport.

#[path = "../../test_support/fix.rs"]
mod support;

use fix50sp1::{APPL_VER_ID_VALUE, BEGIN_STRING, Message, app, fields};
use fixt11::session;
use serde_fix::serde::Deserialize;
use serde_fix::{Decimal, ErrorKind, from_bytes_checked};
use support::{decode_err, fix, roundtrip};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01.250|";

fn msg(msg_type: &str, body: &str) -> Vec<u8> {
    fix(BEGIN_STRING, &format!("35={msg_type}|1128={APPL_VER_ID_VALUE}|{HEADER}{body}"))
}

#[test]
fn begin_string_is_the_transport() {
    assert_eq!(BEGIN_STRING, "FIXT.1.1");
    assert_eq!(app::APPL_VER_ID, APPL_VER_ID_VALUE);
}

#[test]
fn fixt_logon() {
    // Session messages come from the fixt11 crate; DefaultApplVerID(1137) is required there.
    let input = msg("A", &format!("98=0|108=30|95=6|96=ab|c=d|141=Y|553=me|1137={APPL_VER_ID_VALUE}|"));
    let m: Message = roundtrip(&input);
    assert_eq!(m.header().appl_ver_id.as_ref().unwrap().as_str(), APPL_VER_ID_VALUE);
    let Message::Session(session::Message::Logon(logon)) = m else { panic!("{m:?}") };
    assert_eq!(logon.default_appl_ver_id, APPL_VER_ID_VALUE);
    assert_eq!(logon.raw_data.unwrap().as_bytes(), b"ab\x01c=d");
}

#[test]
fn heartbeat_with_xml_data_in_header() {
    // XmlData(213) may contain SOH: it is read by the length in XmlDataLen(212).
    let input = msg("0", "212=8|213=<a>|</a>|");
    let m: Message = roundtrip(&input);
    let Message::Session(session::Message::Heartbeat(hb)) = m else { panic!("{m:?}") };
    assert_eq!(hb.header.xml_data.unwrap().as_bytes(), b"<a>\x01</a>");
}

#[test]
fn new_order_single_with_nested_parties() {
    let input = msg(
        "D",
        "11=ORD1|453=2|448=TRADER1|447=D|452=11|802=1|523=DESK7|803=10|448=FIRM|447=D|452=1|\
         1=ACC1|21=1|18=G E|55=IBM|54=1|60=20261214-10:00:01|38=100|40=2|44=101.5|59=0|",
    );
    let m: Message = roundtrip(&input);
    let Message::App(app::Message::NewOrderSingle(order)) = m else { panic!("{m:?}") };
    assert_eq!(order.no_party_ids.len(), 2);
    assert_eq!(order.no_party_ids[0].no_party_sub_ids[0].party_sub_id, "DESK7");
    assert_eq!(order.no_party_ids[1].no_party_sub_ids, vec![]);
    assert_eq!(order.account.as_deref(), Some("ACC1"));
    assert_eq!(order.instrument.symbol.as_deref(), Some("IBM"));
    assert_eq!(order.side, fields::Side::Buy);
    assert_eq!(order.price, Some("101.5".parse::<Decimal>().unwrap()));
}

#[test]
fn execution_report() {
    let input = msg(
        "8",
        "37=OID1|11=ORD1|17=EX1|150=F|39=2|55=IBM|54=1|38=100|32=100|31=101.25|151=0|14=100|6=101.25|60=20261214-10:00:02|",
    );
    let m: Message = roundtrip(&input);
    let Message::App(app::Message::ExecutionReport(report)) = m else { panic!("{m:?}") };
    assert_eq!(report.exec_type, fields::ExecType::Trade);
    assert_eq!(report.cum_qty, Decimal::from(100));
}

#[test]
fn default_appl_ver_id_from_the_session() {
    // No ApplVerID(1128): the application version agreed at Logon applies.
    let input = fix(BEGIN_STRING, &format!("35=D|{HEADER}11=ORD1|54=1|60=20261214-10:00:01|40=1|"));
    decode_err::<Message>(&input, "there is no ApplVerID(1128) nor DefaultApplVerID");
    let mut de = serde_fix::Deserializer::new(&input).default_appl_ver_id(APPL_VER_ID_VALUE);
    let m = Message::deserialize(&mut de).unwrap();
    assert!(matches!(m, Message::App(app::Message::NewOrderSingle(_))));
    // Session messages never need it.
    let input = fix(BEGIN_STRING, &format!("35=0|{HEADER}"));
    assert!(matches!(from_bytes_checked::<Message>(&input).unwrap(), Message::Session(_)));
}

#[test]
fn errors() {
    let order = |parties: &str| msg("D", &format!("11=ORD1|{parties}1=ACC1|54=1|60=20261214-10:00:01|40=1|"));
    // Nested group shorter than its count: the parent entry's next tag is not a sub-entry.
    let input = order("453=2|448=A|802=2|523=X|448=B|");
    let e = decode_err::<Message>(&input, "fewer entries than NumInGroup: expected tag 523, found tag 448");
    assert_eq!(e.kind(), ErrorKind::GroupCount);
    let input = order("453=1|448=A|448=B|");
    decode_err::<Message>(&input, "tag 448: not a field of NewOrderSingle");
    let input = msg("0", "9999=x|");
    decode_err::<Message>(&input, "tag 9999: not a field of Heartbeat");
    let input = fix(BEGIN_STRING, &format!("35=D|1128=3|{HEADER}11=ORD1|54=1|60=20261214-10:00:01|40=1|"));
    decode_err::<Message>(&input, "ApplVerID \"3\" is not supported");
    let input = fix(BEGIN_STRING, &format!("35=0|1128=ZZ|{HEADER}"));
    decode_err::<Message>(&input, "tag 1128: \"ZZ\" is not one of the field's values");
    let input = fix("FIX.4.4", &format!("35=0|{HEADER}"));
    decode_err::<Message>(&input, "BeginString(8) is \"FIX.4.4\", expected \"FIXT.1.1\"");
}
