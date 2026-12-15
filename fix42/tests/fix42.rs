#[path = "../../test_support/fix.rs"]
mod support;

use fix42::{BEGIN_STRING, Message};
use serde_fix::{Decimal, ErrorKind, from_bytes_checked, to_bytes, value_to_string};
use support::{decode_err, fix, roundtrip};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01.250|";

#[test]
fn begin_string() {
    assert_eq!(BEGIN_STRING, "FIX.4.2");
}

#[test]
fn logon_with_raw_data_and_msg_types_group() {
    let input =
        fix(BEGIN_STRING, &format!("35=A|{HEADER}98=0|108=30|95=6|96=ab|c=d|141=Y|384=2|372=D|385=R|372=8|385=S|"));
    let msg: Message = roundtrip(&input);
    let Message::Logon(logon) = msg else { panic!("{msg:?}") };
    assert_eq!(logon.reset_seq_num_flag, Some(true));
    assert_eq!(logon.no_msg_types.len(), 2);
    assert_eq!(logon.no_msg_types[1].ref_msg_type, "8");
}

#[test]
fn new_order_single_with_two_groups() {
    let input = fix(
        BEGIN_STRING,
        &format!(
            "35=D|{HEADER}11=ORD1|1=ACC1|78=2|79=A1|80=60|79=A2|80=40|21=1|18=G E|386=1|336=DAY|\
             55=IBM|54=1|60=20261214-10:00:01|38=100|40=2|44=101.5|59=0|"
        ),
    );
    let msg: Message = roundtrip(&input);
    let Message::NewOrderSingle(order) = msg else { panic!("{msg:?}") };
    let allocs: Vec<_> = order.no_allocs.iter().map(|a| (&*a.alloc_account, a.alloc_shares.unwrap())).collect();
    assert_eq!(allocs, [("A1", Decimal::from(60)), ("A2", Decimal::from(40))]);
    assert_eq!(order.no_trading_sessions[0].trading_session_id, "DAY");
    assert_eq!(value_to_string(&order.exec_inst).unwrap(), "G E");
    assert_eq!(order.symbol, "IBM");
}

#[test]
fn execution_report() {
    let input = fix(
        BEGIN_STRING,
        &format!(
            "35=8|{HEADER}37=OID1|11=ORD1|17=EX1|20=0|150=2|39=2|55=IBM|54=1|38=100|32=100|31=101.25|151=0|14=100|6=101.25|60=20261214-10:00:02|"
        ),
    );
    let msg: Message = from_bytes_checked(&input).unwrap();
    let Message::ExecutionReport(report) = &msg else { panic!("{msg:?}") };
    assert_eq!(report.leaves_qty, Decimal::ZERO);
    let out = to_bytes(&msg).unwrap();
    assert_eq!(from_bytes_checked::<Message>(&out).unwrap(), msg);
}

#[test]
fn errors() {
    let order = |allocs: &str| {
        fix(BEGIN_STRING, &format!("35=D|{HEADER}11=ORD1|{allocs}21=1|55=IBM|54=1|60=20261214-10:00:01|40=1|"))
    };
    let input = order("78=2|79=A1|");
    decode_err::<Message>(&input, "fewer entries than NumInGroup: expected tag 79, found tag 21");
    let input = order("78=1|79=A1|79=A2|");
    decode_err::<Message>(&input, "tag 79: not a field of NewOrderSingle");
    let input = order("78=1|79=A1|80=lots|");
    let e = decode_err::<Message>(&input, "tag 80: invalid value string \"lots\"");
    assert_eq!((e.kind(), e.session_reject_reason()), (ErrorKind::InvalidFormat, Some(6)));
    let input = order("78=1|79=A1|80=|");
    let e = decode_err::<Message>(&input, "tag 80: tag specified without a value");
    assert_eq!(e.session_reject_reason(), Some(4));
}
