use super::*;

#[test]
fn classify_by_range() {
    let floor = REQUEST_ID_FLOOR;
    let cases = [
        (-1, None),
        (-5, Some(WireId::Order(OrderId(-5)))),
        (0, Some(WireId::Order(OrderId(0)))),
        (floor - 1, Some(WireId::Order(OrderId(floor - 1)))),
        (floor, Some(WireId::Request(RequestId(floor)))),
        (REQUEST_ID_CEILING, Some(WireId::Request(RequestId(REQUEST_ID_CEILING)))),
        (i32::MAX, Some(WireId::Request(RequestId(i32::MAX)))),
    ];
    for (id, expected) in cases {
        assert_eq!(WireId::classify(id), expected, "id {id}");
    }
}

#[test]
fn request_id_from_raw_rejects_below_floor() {
    assert_eq!(RequestId::from_raw(REQUEST_ID_FLOOR - 1), None);
    assert_eq!(RequestId::from_raw(REQUEST_ID_FLOOR).map(RequestId::raw), Some(REQUEST_ID_FLOOR));
}

#[test]
fn order_id_checked_rejects_request_range() {
    assert_eq!(OrderId::from(REQUEST_ID_FLOOR - 1).checked().unwrap().value(), REQUEST_ID_FLOOR - 1);
    assert_eq!(OrderId::from(-5).checked().unwrap().value(), -5);

    let err = OrderId::from(REQUEST_ID_FLOOR).checked().unwrap_err();
    assert!(
        matches!(err, Error::OrderIdInRequestRange { order_id } if order_id == REQUEST_ID_FLOOR),
        "{err:?}"
    );
}

/// TWS replies for order `-1` arrive under `UNSPECIFIED_REQUEST_ID` (live 2026-11-30), so a
/// caller's `-1` is refused. Other negative ids pass: TWS creates hedge children under them.
/// `checked` stays range-only: it also guards ids TWS hands out.
#[test]
fn order_id_checked_from_caller_rejects_minus_one() {
    let err = OrderId::from(UNSPECIFIED_REQUEST_ID).checked_from_caller().unwrap_err();
    assert!(
        matches!(&err, Error::Validation(crate::builder::ValidationError::InvalidField { field: "OrderId", value, .. }) if value == "-1"),
        "{err:?}"
    );
    for id in [i32::MIN, -2, 0, 1, REQUEST_ID_FLOOR - 1] {
        assert_eq!(OrderId::from(id).checked_from_caller().unwrap().value(), id);
    }
    assert!(matches!(
        OrderId::from(REQUEST_ID_FLOOR).checked_from_caller(),
        Err(Error::OrderIdInRequestRange { .. })
    ));
}

#[test]
fn display_is_the_raw_value() {
    assert_eq!(OrderId::from(42).to_string(), "42");
    assert_eq!(RequestId(REQUEST_ID_FLOOR).to_string(), REQUEST_ID_FLOOR.to_string());
}

#[test]
fn order_id_conversions() {
    let id = OrderId::new(100);
    assert_eq!(id.value(), 100);

    let raw = 200;
    assert_eq!(OrderId::from(raw), OrderId(200));
    assert_eq!(OrderId::from(&raw), OrderId(200));

    let back: i32 = id.into();
    assert_eq!(back, 100);
}
