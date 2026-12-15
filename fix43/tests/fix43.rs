#[path = "../../test_support/fix.rs"]
mod support;

use fix43::{BEGIN_STRING, Message, fields};
use serde_fix::{ErrorKind, from_bytes_checked, to_bytes};
use support::{decode_err, fix, roundtrip};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01.250|";

#[test]
fn begin_string() {
    assert_eq!(BEGIN_STRING, "FIX.4.3");
}

#[test]
fn logon_with_raw_data() {
    let input = fix(BEGIN_STRING, &format!("35=A|{HEADER}98=0|108=30|95=6|96=ab|c=d|141=Y|553=me|554=secret|"));
    let msg: Message = roundtrip(&input);
    let Message::Logon(logon) = msg else { panic!("{msg:?}") };
    assert_eq!(logon.raw_data.unwrap().as_bytes(), b"ab\x01c=d");
    assert_eq!(logon.password.as_deref(), Some("secret"));
}

#[test]
fn new_order_single_with_parties_component() {
    // Parties is a component that only wraps its group: the group is the field.
    // PartySubID(523) is still a plain field in 4.3.
    let input = fix(
        BEGIN_STRING,
        &format!(
            "35=D|{HEADER}11=ORD1|453=2|448=TRADER1|447=D|452=11|523=DESK7|448=FIRM|447=D|452=1|1=ACC1|21=1|\
             55=IBM|54=1|60=20261214-10:00:01|38=100|40=2|44=101.5|59=0|"
        ),
    );
    let msg: Message = roundtrip(&input);
    let Message::NewOrderSingle(order) = msg else { panic!("{msg:?}") };
    assert_eq!(order.no_party_ids.len(), 2);
    assert_eq!(order.no_party_ids[0].party_sub_id.as_deref(), Some("DESK7"));
    assert_eq!(order.no_party_ids[1].party_sub_id, None);
    assert_eq!(order.no_party_ids[1].party_role, Some(fields::PartyRole::ExecutingFirm));
    assert_eq!(order.account.as_deref(), Some("ACC1"));
    // Symbol is in the Instrument component.
    assert_eq!(order.instrument.symbol.as_deref(), Some("IBM"));
}

#[test]
fn execution_report() {
    let input = fix(
        BEGIN_STRING,
        &format!(
            "35=8|{HEADER}37=OID1|11=ORD1|17=EX1|150=2|39=2|55=IBM|54=1|38=100|32=100|31=101.25|151=0|14=100|6=101.25|"
        ),
    );
    let msg: Message = from_bytes_checked(&input).unwrap();
    let out = to_bytes(&msg).unwrap();
    assert_eq!(from_bytes_checked::<Message>(&out).unwrap(), msg);
}

#[test]
fn errors() {
    let order = |parties: &str| {
        fix(BEGIN_STRING, &format!("35=D|{HEADER}11=ORD1|{parties}1=ACC1|21=1|54=1|60=20261214-10:00:01|40=1|"))
    };
    let input = order("453=2|448=A|");
    decode_err::<Message>(&input, "fewer entries than NumInGroup: expected tag 448, found tag 1");
    let input = order("453=1|448=A|448=B|");
    decode_err::<Message>(&input, "tag 448: not a field of NewOrderSingle");
    let input = order("453=1|448=A|452=999|");
    let e = decode_err::<Message>(&input, "tag 452: \"999\" is not one of the field's values");
    assert_eq!((e.kind(), e.session_reject_reason()), (ErrorKind::ValueOutOfRange, Some(5)));
    // An entry field before the delimiter.
    let input = order("453=1|452=1|448=A|");
    let e = decode_err::<Message>(&input, "entry must start with tag 448, found tag 452");
    assert_eq!(e.session_reject_reason(), Some(15));
}
