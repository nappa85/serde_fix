#[path = "../../test_support/fix.rs"]
mod support;

use fix_message::{Fixt, Message};
use serde_fix::serde::Deserialize;
use support::{decode_err, fix, roundtrip};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01|";

#[test]
fn every_version_through_one_type() {
    for begin_string in ["FIX.4.0", "FIX.4.1", "FIX.4.2", "FIX.4.3", "FIX.4.4"] {
        let input = fix(begin_string, &format!("35=0|{HEADER}112=PING|"));
        let m: Message = roundtrip(&input);
        assert_eq!((m.begin_string(), m.msg_type()), (begin_string, "0"));
    }
    let input = fix("FIX.4.2", &format!("35=D|{HEADER}11=ORD1|21=1|55=IBM|54=1|60=20261214-10:00:01|40=1|"));
    let m: Message = roundtrip(&input);
    assert!(matches!(m, Message::Fix42(fix42::Message::NewOrderSingle(_))));
}

#[test]
fn fixt_session_with_several_application_versions() {
    let order = |appl_ver_id: &str| {
        fix("FIXT.1.1", &format!("35=D|1128={appl_ver_id}|{HEADER}11=ORD1|54=1|60=20261214-10:00:01|40=1|"))
    };
    let (a, b, c) = (order("7"), order("8"), order("9"));
    let m: Message = roundtrip(&a);
    assert!(matches!(m, Message::Fixt11(Fixt::Fix50(fix50::app::Message::NewOrderSingle(_)))));
    let m: Message = roundtrip(&b);
    assert!(matches!(m, Message::Fixt11(Fixt::Fix50Sp1(_))));
    let m: Message = roundtrip(&c);
    let Message::Fixt11(fixt) = &m else { panic!() };
    assert_eq!(fixt.header().sender_comp_id, "CLIENT");
    assert!(matches!(fixt, Fixt::Fix50Sp2(_)));

    let input = fix("FIXT.1.1", &format!("35=A|{HEADER}98=0|108=30|1137=9|"));
    let m: Message = roundtrip(&input);
    assert!(matches!(m, Message::Fixt11(Fixt::Session(fixt11::session::Message::Logon(_)))));

    // Without ApplVerID(1128), the DefaultApplVerID agreed at Logon decides.
    let input = fix("FIXT.1.1", &format!("35=D|{HEADER}11=ORD1|54=1|60=20261214-10:00:01|40=1|"));
    let mut de = serde_fix::Deserializer::new(&input).default_appl_ver_id("8");
    assert!(matches!(Message::deserialize(&mut de).unwrap(), Message::Fixt11(Fixt::Fix50Sp1(_))));
}

#[test]
fn unsupported_version() {
    let input = fix("FIX.4.5", &format!("35=0|{HEADER}"));
    decode_err::<Message>(&input, "BeginString(8) \"FIX.4.5\" is not a supported version");
}

#[test]
fn owned_messages_outlive_the_buffer() {
    let owned: Message<'static> = {
        let input = fix("FIX.4.4", &format!("35=0|{HEADER}112=PING|"));
        serde_fix::from_bytes::<Message>(&input).unwrap().into_owned()
    };
    assert_eq!(owned.msg_type(), "0");
}
