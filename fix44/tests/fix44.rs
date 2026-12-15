#[path = "../../test_support/fix.rs"]
mod support;

use std::borrow::Cow;
use std::str::FromStr;

use fix44::components::{StandardHeader, StandardHeaderRequired};
use fix44::messages::{self, NewOrderSingle, NewOrderSingleRequired};
use fix44::{BEGIN_STRING, Message, fields, groups};
use serde_fix::serde::Deserialize;
use serde_fix::{Decimal, ErrorKind, UtcTimestamp, from_bytes, from_bytes_checked, to_bytes};
use support::{decode_err, fix, roundtrip, show};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01.250|";

fn msg(body: &str) -> Vec<u8> {
    fix(BEGIN_STRING, body)
}

#[test]
fn logon_with_raw_data_containing_soh() {
    // RawData(96) holds "ab<SOH>c=d": 6 bytes, announced by RawDataLength(95).
    let input = msg(&format!("35=A|{HEADER}98=0|108=30|95=6|96=ab|c=d|141=Y|553=me|"));
    let msg: Message = roundtrip(&input);
    let Message::Logon(logon) = &msg else { panic!("not a Logon: {msg:?}") };
    assert_eq!(logon.encrypt_method, fields::EncryptMethod::None);
    assert_eq!(logon.heart_bt_int, 30);
    assert_eq!(logon.raw_data.as_ref().unwrap().as_bytes(), b"ab\x01c=d");
    assert_eq!(logon.reset_seq_num_flag, Some(true));
    assert_eq!(logon.username.as_deref(), Some("me"));
    assert_eq!(msg.header().sending_time.to_string(), "20261214-10:00:01.250");
}

#[test]
fn new_order_single_with_nested_groups() {
    let input = msg(&format!(
        "35=D|{HEADER}11=ORD1|\
         453=2|448=TRADER1|447=D|452=11|802=1|523=DESK7|803=10|448=FIRM|447=D|452=1|\
         1=ACC1|21=1|18=G E|55=AAPL|54=1|60=20261214-10:00:01|38=100|40=2|44=187.25|59=0|"
    ));
    let msg: Message = roundtrip(&input);
    let Message::NewOrderSingle(order) = &msg else { panic!("not a NewOrderSingle: {msg:?}") };

    assert_eq!(order.no_party_ids.len(), 2);
    let trader = &order.no_party_ids[0];
    assert_eq!(trader.party_id, "TRADER1");
    assert_eq!(trader.party_id_source, Some(fields::PartyIdSource::Proprietary));
    assert_eq!(trader.party_role.as_ref().unwrap().as_str(), "11");
    assert_eq!(trader.no_party_sub_ids.len(), 1);
    assert_eq!(trader.no_party_sub_ids[0].party_sub_id, "DESK7");
    let firm = &order.no_party_ids[1];
    assert_eq!(firm.party_role, Some(fields::PartyRole::ExecutingFirm));
    assert_eq!(firm.no_party_sub_ids, vec![]);

    // Account(1) follows the group: it ends the second entry and belongs to the message.
    assert_eq!(order.account.as_deref(), Some("ACC1"));
    assert_eq!(order.exec_inst.as_ref().unwrap().0, [fields::ExecInst::AllOrNone, fields::ExecInst::DoNotIncrease]);
    // Symbol(55) is in the Instrument component, OrderQty(38) in OrderQtyData.
    assert_eq!(order.instrument.symbol.as_deref(), Some("AAPL"));
    assert_eq!(order.order_qty_data.order_qty, Some(Decimal::from(100)));
    assert_eq!(order.side, fields::Side::Buy);
    assert_eq!(order.ord_type, fields::OrdType::Limit);
    assert_eq!(order.price, Some(Decimal::from_str("187.25").unwrap()));
    assert_eq!(order.time_in_force, Some(fields::TimeInForce::Day));
}

#[test]
fn strings_borrow_from_the_input() {
    let input = msg(&format!("35=D|{HEADER}11=ORD1|54=1|60=20261214-10:00:01|40=1|"));
    let decoded: Message = from_bytes(&input).unwrap();
    let Message::NewOrderSingle(order) = &decoded else { panic!() };
    assert!(matches!(order.cl_ord_id, Cow::Borrowed("ORD1")));

    // into_owned detaches the message from the buffer.
    let owned: Message<'static> = decoded.clone().into_owned();
    drop(input);
    let Message::NewOrderSingle(order) = &owned else { panic!() };
    assert!(matches!(order.cl_ord_id, Cow::Owned(_)));
    assert_eq!(order.cl_ord_id, "ORD1");
}

#[test]
fn build_an_order_in_code() {
    let header = StandardHeader::new(StandardHeaderRequired {
        sender_comp_id: "CLIENT".into(),
        target_comp_id: "VENUE".into(),
        msg_seq_num: 2,
        sending_time: UtcTimestamp::from_str("20261214-10:00:01.250").unwrap(),
    });
    let mut order = NewOrderSingle::new(NewOrderSingleRequired {
        header,
        cl_ord_id: "ORD1".into(),
        side: fields::Side::Sell,
        transact_time: UtcTimestamp::from_str("20261214-10:00:01").unwrap(),
        ord_type: fields::OrdType::Limit,
    });
    order.instrument.symbol = Some("AAPL".into());
    order.order_qty_data.order_qty = Some(Decimal::from(5));
    order.price = Some(Decimal::from_str("187.25").unwrap());
    order
        .no_party_ids
        .push(groups::parties::NoPartyIds::new(groups::parties::NoPartyIdsRequired { party_id: "FIRM".into() }));

    let bytes = to_bytes(&Message::from(order)).unwrap();
    assert_eq!(
        show(&bytes),
        show(&msg(&format!(
            "35=D|{HEADER}11=ORD1|453=1|448=FIRM|55=AAPL|54=2|60=20261214-10:00:01|38=5|40=2|44=187.25|"
        )))
    );
}

#[test]
fn execution_report_fields_out_of_spec_order() {
    // Body fields in an order different from the spec: accepted, re-encoded in spec order.
    let input = msg(&format!(
        "35=8|{HEADER}37=OID1|11=ORD1|17=EXEC1|150=F|39=2|55=AAPL|54=1|38=100|44=187.25|\
         32=100|31=187.20|151=0|14=100|6=187.20|60=20261214-10:00:02.5|"
    ));
    let msg: Message = from_bytes_checked(&input).unwrap();
    let Message::ExecutionReport(report) = &msg else { panic!("not an ExecutionReport: {msg:?}") };
    assert_eq!(report.exec_type, fields::ExecType::Trade);
    assert_eq!(report.ord_status, fields::OrdStatus::Filled);
    assert_eq!(report.last_px, Some(Decimal::from_str("187.20").unwrap()));
    assert_eq!(report.leaves_qty, Decimal::ZERO);

    let out = to_bytes(&msg).unwrap();
    assert_eq!(from_bytes_checked::<Message>(&out).unwrap(), msg);
}

#[test]
fn modify_and_reencode() {
    let input = msg(&format!("35=0|{HEADER}112=PING|"));
    let mut decoded: Message = from_bytes(&input).unwrap();
    decoded.header_mut().msg_seq_num = 3;
    let Message::Heartbeat(hb) = &mut decoded else { panic!() };
    hb.test_req_id = None;
    let out = to_bytes(&decoded).unwrap();
    assert_eq!(show(&out), show(&msg("35=0|49=CLIENT|56=VENUE|34=3|52=20261214-10:00:01.250|")));
}

#[test]
fn struct_alone_has_no_framing() {
    let input = msg(&format!("35=0|{HEADER}"));
    let Message::Heartbeat(hb) = from_bytes(&input).unwrap() else { panic!() };
    let bytes = to_bytes::<messages::Heartbeat>(&hb).unwrap();
    assert_eq!(show(&bytes), HEADER);
}

#[test]
fn json_interop() {
    // The generated impls are plain serde: any format works, with tags as keys.
    let input = msg(&format!("35=D|{HEADER}11=ORD1|453=1|448=FIRM|55=AAPL|54=1|60=20261214-10:00:01|40=1|"));
    let order: NewOrderSingle = from_bytes(&input).unwrap();
    let json = serde_json::to_value(&order).unwrap();
    assert_eq!(json["11"], "ORD1");
    assert_eq!(json["49"], "CLIENT");
    assert_eq!(json["453"][0]["448"], "FIRM");
    // Borrowing types deserialize from borrowed input (`&Value`, `from_str`), not from
    // `from_value`/`from_reader`, which need owned-only types; into_owned() detaches.
    let back = NewOrderSingle::deserialize(&json).unwrap().into_owned();
    assert_eq!(back, order);
    let text = serde_json::to_string(&order).unwrap();
    assert_eq!(serde_json::from_str::<NewOrderSingle>(&text).unwrap(), order);
}

#[test]
fn errors() {
    let order = |parties: &str| msg(&format!("35=D|{HEADER}11=ORD1|{parties}1=ACC1|54=1|60=20261214-10:00:01|40=1|"));
    let input = order("453=2|448=A|452=1|");
    decode_err::<Message>(&input, "fewer entries than NumInGroup: expected tag 448, found tag 1");
    // Count lower than the entries present: the extra entry lands at message level.
    let input = order("453=1|448=A|452=1|448=B|");
    decode_err::<Message>(&input, "tag 448: not a field of NewOrderSingle");

    let input = msg(&format!("35=D|{HEADER}11=ORD1|54=Z|60=20261214-10:00:01|40=1|"));
    let e = decode_err::<Message>(&input, "tag 54: \"Z\" is not one of the field's values");
    assert_eq!((e.tag(), e.session_reject_reason()), (Some(54), Some(5)));

    let input = msg(&format!("35=D|{HEADER}11=ORD1|60=20261214-10:00:01|40=1|"));
    decode_err::<Message>(&input, "tag 54: required tag missing in NewOrderSingle");

    let input = msg(&format!("35=D|{HEADER}11=ORD1|11=ORD2|54=1|60=20261214-10:00:01|40=1|"));
    let e = decode_err::<Message>(&input, "tag 11: tag appears more than once");
    assert_eq!(e.session_reject_reason(), Some(13));

    let input = msg(&format!("35=D|{HEADER}11=ORD1|54=1|60=2026-12-14|40=1|"));
    let e = decode_err::<Message>(&input, "tag 60: invalid value");
    assert_eq!(e.kind(), ErrorKind::InvalidFormat);

    let input = msg(&format!("35=ZZ|{HEADER}"));
    let e = decode_err::<Message>(&input, "MsgType(35) \"ZZ\" is not a message of this dictionary");
    assert_eq!(e.session_reject_reason(), Some(11));

    let input = msg(&format!("35=A|{HEADER}98=0|108=30|95=50|96=short|"));
    decode_err::<Message>(&input, "expected 50 bytes of data");

    let mut bad = msg(&format!("35=0|{HEADER}"));
    let n = bad.len();
    bad[n - 2] = if bad[n - 2] == b'0' { b'1' } else { b'0' };
    assert_eq!(decode_err::<Message>(&bad, "CheckSum(10)").kind(), ErrorKind::CheckSum);

    let other = fix("FIX.4.2", &format!("35=0|{HEADER}"));
    let e = from_bytes::<Message>(&other).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::BeginString);

    let input = msg(&format!("35=0|{HEADER}9999=x|"));
    let e = decode_err::<Message>(&input, "tag 9999: not a field of Heartbeat");
    assert_eq!(e.session_reject_reason(), Some(2));
}

#[test]
fn malformed_input_is_an_error_not_a_panic() {
    let good = msg(&format!("35=A|{HEADER}98=0|108=30|95=6|96=ab|c=d|"));
    for end in 0..good.len() {
        let _ = from_bytes::<Message>(&good[..end]);
        let _ = from_bytes_checked::<Message>(&good[..end]);
    }
    for bad in [&b"8=FIX.4.4\x019=99999999999999999999\x01"[..], b"=\x01", b"8\x01", b"08=FIX.4.4\x01", b"\x01\x01"] {
        assert!(from_bytes_checked::<Message>(bad).is_err());
    }
    let huge = msg(&format!("35=A|{HEADER}98=0|108=30|95=18446744073709551615|96=x|"));
    assert!(from_bytes::<Message>(&huge).is_err());
}

#[test]
fn raw_view_as_map() {
    let input = msg(&format!("35=0|{HEADER}"));
    let map: std::collections::BTreeMap<String, String> = from_bytes(&input).unwrap();
    assert_eq!(map["35"], "0");
    assert_eq!(map["49"], "CLIENT");
    assert_eq!(map.len(), 8);
}
