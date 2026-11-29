use super::*;

fn third_party(location: &str) -> HedgeShortSale {
    HedgeShortSale::ThirdParty {
        designated_location: location.into(),
    }
}

#[test]
fn hedge_short_sale_wire_round_trip() {
    // (variant, short-sale flag, slot, location)
    let cases = [
        (HedgeShortSale::No, false, ShortSaleSlot::None, ""),
        (HedgeShortSale::SlotUnset, true, ShortSaleSlot::None, ""),
        (HedgeShortSale::Broker, true, ShortSaleSlot::Broker, ""),
        (third_party("XYZ"), true, ShortSaleSlot::ThirdParty, "XYZ"),
        (third_party(""), true, ShortSaleSlot::ThirdParty, ""),
        (
            HedgeShortSale::Unknown {
                slot: 9,
                designated_location: "L".into(),
            },
            true,
            ShortSaleSlot::Unknown(9),
            "L",
        ),
    ];
    for (variant, short_sale, slot, location) in cases {
        assert_eq!(variant.to_wire(), (short_sale, slot, location), "to_wire {variant:?}");
        assert_eq!(
            HedgeShortSale::from_wire(short_sale, slot, location.into()),
            variant,
            "from_wire {variant:?}"
        );
    }
}

#[test]
fn hedge_short_sale_from_wire_ignores_slot_and_location_without_flag() {
    // TWS clears a slot sent without the short-sale flag (docs/wire-facts/orders.md).
    for slot in [ShortSaleSlot::Broker, ShortSaleSlot::ThirdParty, ShortSaleSlot::Unknown(9)] {
        assert_eq!(HedgeShortSale::from_wire(false, slot, "XYZ".into()), HedgeShortSale::No, "{slot:?}");
    }
}

#[test]
fn hedge_short_sale_from_wire_drops_location_off_third_party() {
    assert_eq!(
        HedgeShortSale::from_wire(true, ShortSaleSlot::None, "XYZ".into()),
        HedgeShortSale::SlotUnset
    );
    assert_eq!(
        HedgeShortSale::from_wire(true, ShortSaleSlot::Broker, "XYZ".into()),
        HedgeShortSale::Broker
    );
}

#[test]
fn new_sets_only_the_order_type() {
    let hedge = DeltaNeutralHedge::new(OrderType::Relative);
    assert_eq!(
        hedge,
        DeltaNeutralHedge {
            order_type: OrderType::Relative,
            aux_price: None,
            con_id: 0,
            settling_firm: String::new(),
            clearing_account: String::new(),
            clearing_intent: String::new(),
            open_close: None,
            short_sale: HedgeShortSale::No,
        }
    );
}

#[test]
fn delta_neutral_hedge_serde_round_trips() {
    let hedge = DeltaNeutralHedge {
        aux_price: Some(0.5),
        con_id: 265598,
        open_close: Some(OrderOpenClose::Open),
        short_sale: third_party("XYZ"),
        ..DeltaNeutralHedge::new(OrderType::Relative)
    };
    let json = serde_json::to_value(&hedge).unwrap();
    assert_eq!(json["order_type"], "REL");
    assert_eq!(json["open_close"], "O");
    assert_eq!(json["short_sale"]["ThirdParty"]["designated_location"], "XYZ");
    assert_eq!(serde_json::from_value::<DeltaNeutralHedge>(json).unwrap(), hedge);

    assert_eq!(serde_json::to_value(HedgeShortSale::No).unwrap(), "No");
}

#[test]
fn delta_neutral_hedge_serde_rejects_empty_open_close() {
    // 5.x JSON held "" for an unset open/close; it does not read back.
    let mut json = serde_json::to_value(DeltaNeutralHedge::new(OrderType::Market)).unwrap();
    json["open_close"] = "".into();
    assert!(
        serde_json::from_value::<DeltaNeutralHedge>(json).is_err(),
        "empty string must not deserialize"
    );
}
