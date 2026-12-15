#[path = "../../test_support/fix.rs"]
mod support;

use serde_fix::from_bytes_checked;
use support::{decode_err, fix, roundtrip};
use venue_example::{Message, fields};

const HEADER: &str = "49=CLIENT|56=VENUE|34=2|52=20261214-10:00:01|";

fn msg(body: &str) -> Vec<u8> {
    fix("FIX.4.4", body)
}

#[test]
fn custom_fields_and_group_on_standard_message() {
    let input = msg(&format!(
        "35=D|{HEADER}11=ORD1|54=1|60=20261214-10:00:01|40=1|\
         20001=tag-42|20003=TWAP|20004=2|20005=start|20006=10:00|20005=end|20006=11:00|"
    ));
    let m: Message = roundtrip(&input);
    let Message::NewOrderSingle(order) = &m else { panic!("{m:?}") };
    assert_eq!(order.venue_order_tag.as_deref(), Some("tag-42"));
    // VenueStrategy has a required field, so the optional component is an Option.
    let strategy = order.venue_strategy.as_ref().unwrap();
    assert_eq!(strategy.venue_strategy_name, "TWAP");
    assert_eq!(strategy.no_venue_strategy_params.len(), 2);
    assert_eq!(strategy.no_venue_strategy_params[1].venue_strategy_param_name, "end");
}

#[test]
fn custom_message() {
    let input = msg(&format!("35=U1|{HEADER}11=ORD1|20002=R|58=price band|"));
    let m: Message = roundtrip(&input);
    let Message::VenueOrderAck(ack) = &m else { panic!("{m:?}") };
    assert_eq!(ack.venue_ack_status, fields::VenueAckStatus::Rejected);
}

#[test]
fn open_enum_keeps_unlisted_values() {
    let input = msg(&format!("35=U1|{HEADER}11=ORD1|20002=P|"));
    let m: Message = roundtrip(&input);
    let Message::VenueOrderAck(ack) = &m else { panic!("{m:?}") };
    assert_eq!(ack.venue_ack_status, fields::VenueAckStatus::Unknown("P".into()));
}

#[test]
fn messages_outside_the_selection_are_rejected() {
    // Quote (S) exists in FIX44 but was not selected in build.rs.
    let input = msg(&format!("35=S|{HEADER}117=Q1|"));
    decode_err::<Message>(&input, "MsgType(35) \"S\" is not a message of this dictionary");
}

#[test]
fn undocumented_tags_are_skipped() {
    // 29999 is in neither spec; this crate is generated with allow_unknown_fields().
    let input = msg(&format!("35=U1|{HEADER}11=ORD1|29999=whatever|20002=A|"));
    let Message::VenueOrderAck(ack) = from_bytes_checked(&input).unwrap() else { panic!() };
    assert_eq!(ack.venue_ack_status, fields::VenueAckStatus::Accepted);
}

#[test]
fn undocumented_tags_inside_a_group_entry_do_not_end_it() {
    // 29999 is declared by no record: it stays in the entry, which skips it, and
    // PartyRole(452) after it still belongs to the first entry.
    let input = msg(&format!("35=D|{HEADER}11=ORD1|453=2|448=A|29999=x|452=1|448=B|54=1|60=20261214-10:00:01|40=1|"));
    let Message::NewOrderSingle(order) = from_bytes_checked(&input).unwrap() else { panic!() };
    assert_eq!(order.no_party_ids.len(), 2);
    assert_eq!(order.no_party_ids[0].party_role, Some(fields::PartyRole::ExecutingFirm));
    assert_eq!(order.no_party_ids[1].party_id, "B");
}

#[test]
fn undeclared_length_prefixed_field_is_skipped_whole() {
    // EncodedText (354/355) is in the dictionary but not in VenueOrderAck; its data
    // contains SOH and "20002=X", which must not be read as a field.
    let input = msg(&format!("35=U1|{HEADER}11=ORD1|354=9|355=a|20002=X|20002=A|"));
    let Message::VenueOrderAck(ack) = from_bytes_checked(&input).unwrap() else { panic!() };
    assert_eq!(ack.venue_ack_status, fields::VenueAckStatus::Accepted);
}
