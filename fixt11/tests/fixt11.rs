#[path = "../../test_support/fix.rs"]
mod support;

use fixt11::{BEGIN_STRING, Message, session};
use support::{decode_err, fix, roundtrip};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01.250|";

#[test]
fn session_messages() {
    let input = fix(BEGIN_STRING, &format!("35=A|{HEADER}98=0|108=30|1137=9|"));
    let m: Message = roundtrip(&input);
    let Message::Session(session::Message::Logon(logon)) = m else { panic!("{m:?}") };
    assert_eq!(logon.heart_bt_int, 30);

    let input = fix(BEGIN_STRING, &format!("35=2|{HEADER}7=1|16=0|"));
    let m: Message = roundtrip(&input);
    assert_eq!(m.msg_type(), "2");
}

#[test]
fn application_messages_need_an_application_crate() {
    let input = fix(BEGIN_STRING, &format!("35=D|1128=9|{HEADER}11=ORD1|"));
    decode_err::<Message>(&input, "ApplVerID \"9\" is not supported");
}
