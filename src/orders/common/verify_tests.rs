use super::*;
use crate::client::ids::REQUEST_ID_FLOOR;
use crate::orders::common::test_tables::ORDER_PARAM_GATES;

fn assert_rejected(result: Result<OrderId, Error>, what: &str) {
    assert!(matches!(result, Err(Error::OrderIdInRequestRange { .. })), "{what}: {result:?}");
}

#[test]
fn verify_order_ids_accepts_order_range() {
    let order = Order {
        parent_id: 7,
        preset_stop_loss_order_id: Some(8),
        preset_profit_taker_order_id: Some(9),
        ..Order::default()
    };
    assert_eq!(
        verify_order_ids(OrderId::from(REQUEST_ID_FLOOR - 1), &order).unwrap(),
        OrderId::from(REQUEST_ID_FLOOR - 1)
    );
    // `parent_id` 0 means no parent.
    assert!(verify_order_ids(OrderId::from(1), &Order::default()).is_ok());
}

#[test]
fn order_id_after_passes_every_carried_id() {
    let carrying = |parent_id, stop_loss, profit_taker| Order {
        parent_id,
        preset_stop_loss_order_id: stop_loss,
        preset_profit_taker_order_id: profit_taker,
        ..Order::default()
    };
    let cases = [
        ("no carried ids", 7, Order::default(), 8),
        ("presets above the order id", 10, carrying(0, Some(12), Some(11)), 13),
        ("order id above the presets", 20, carrying(0, Some(12), Some(11)), 21),
        ("parent above the order id", 10, carrying(50, None, None), 51),
    ];
    for (label, order_id, order, expected) in cases {
        assert_eq!(order_id_after(OrderId::from(order_id), &order), OrderId::from(expected), "{label}");
    }
}

#[test]
fn verify_and_reserve_order_ids_moves_the_generator_past_the_order() {
    let ids = ClientIdManager::new(1).unwrap();
    let bracket = Order {
        preset_stop_loss_order_id: Some(30),
        preset_profit_taker_order_id: Some(25),
        ..Order::default()
    };

    let checked = verify_and_reserve_order_ids(&ids, server_versions::ATTACHED_ORDERS, OrderId::from(20), &bracket).unwrap();

    assert_eq!(checked, OrderId::from(20));
    assert_eq!(ids.next_order_id(), OrderId::from(31));
}

#[test]
fn verify_and_reserve_order_ids_leaves_the_generator_when_a_check_fails() {
    let ids = ClientIdManager::new(1).unwrap();
    let out_of_range = Order {
        preset_profit_taker_order_id: Some(REQUEST_ID_FLOOR),
        ..Order::default()
    };

    let result = verify_and_reserve_order_ids(&ids, server_versions::ATTACHED_ORDERS, OrderId::from(20), &out_of_range);

    assert_rejected(result, "preset_profit_taker_order_id");
    assert_eq!(ids.next_order_id(), OrderId::from(1), "a rejected order reserves nothing");
}

#[test]
fn prepare_place_orders_returns_nothing_when_a_later_order_fails() {
    let ids = ClientIdManager::new(1).unwrap();
    let contract = Contract::default();
    let order = Order::default();

    let ok = prepare_place_orders(
        &ids,
        server_versions::ATTACHED_ORDERS,
        &[(OrderId::from(1), &contract, &order), (OrderId::from(2), &contract, &order)],
    );
    assert_eq!(ok.expect("both orders prepare").len(), 2);

    let result = prepare_place_orders(
        &ids,
        server_versions::ATTACHED_ORDERS,
        &[
            (OrderId::from(3), &contract, &order),
            (OrderId::from(REQUEST_ID_FLOOR), &contract, &order),
        ],
    );
    assert!(matches!(result, Err(Error::OrderIdInRequestRange { .. })), "{result:?}");
}

/// TWS applies a repeated id as a silent modify of the earlier order (live 2026-11-30), and
/// creates attached orders under the preset ids, so those count. Table: the third order of a
/// batch whose first two are ids 5 and 6.
#[test]
fn prepare_place_orders_rejects_a_repeated_id_before_reserving() {
    let plain = Order::default();
    let stop_loss_on_5 = Order {
        preset_stop_loss_order_id: Some(5),
        ..Order::default()
    };
    let profit_taker_on_6 = Order {
        preset_profit_taker_order_id: Some(6),
        ..Order::default()
    };
    let cases = [
        ("paired id repeats", 5, &plain, "5"),
        ("preset stop-loss id repeats", 7, &stop_loss_on_5, "5"),
        ("preset profit-taker id repeats", 7, &profit_taker_on_6, "6"),
    ];
    let contract = Contract::default();
    for (label, third_id, third, rejected) in cases {
        let ids = ClientIdManager::new(1).unwrap();

        let result = prepare_place_orders(
            &ids,
            server_versions::ATTACHED_ORDERS,
            &[
                (OrderId::from(5), &contract, &plain),
                (OrderId::from(6), &contract, &plain),
                (OrderId::from(third_id), &contract, third),
            ],
        );

        assert!(
            matches!(&result, Err(Error::Validation(ValidationError::InvalidField { field: "OrderId", value, .. })) if value == rejected),
            "{label}: {result:?}"
        );
        assert_eq!(ids.next_order_id(), OrderId::from(1), "{label}: a rejected batch reserves nothing");
    }
}

/// `parent_id` names another order, so a child naming an earlier order in the batch is the point.
#[test]
fn prepare_place_orders_accepts_a_parent_id_from_the_batch() {
    let ids = ClientIdManager::new(1).unwrap();
    let contract = Contract::default();
    let parent = Order::default();
    let child = Order {
        parent_id: 5,
        ..Order::default()
    };

    let requests = prepare_place_orders(
        &ids,
        server_versions::ATTACHED_ORDERS,
        &[(OrderId::from(5), &contract, &parent), (OrderId::from(6), &contract, &child)],
    );

    assert_eq!(requests.expect("batch prepares").len(), 2);
}

#[test]
fn prepare_place_orders_accepts_an_empty_batch() {
    let ids = ClientIdManager::new(1).unwrap();
    assert!(prepare_place_orders(&ids, server_versions::ATTACHED_ORDERS, &[]).unwrap().is_empty());
}

/// TWS answers order id 0 with 10149 "Invalid order id: 0" (live 2026-11-30).
#[test]
fn verify_order_ids_rejects_order_id_zero() {
    let result = verify_order_ids(OrderId::from(0), &Order::default());
    assert!(
        matches!(&result, Err(Error::Validation(ValidationError::InvalidField { field: "OrderId", value, .. })) if value == "0"),
        "{result:?}"
    );
}

/// TWS replies for order `-1` arrive under its "no id" value and can't route back (live
/// 2026-11-30), whether `-1` is the order's own id or one the order carries. Other negative ids
/// pass: TWS creates hedge children under them.
#[test]
fn verify_order_ids_rejects_minus_one() {
    let cases = [
        ("own id", -1, Order::default()),
        (
            "parent_id",
            1,
            Order {
                parent_id: -1,
                ..Order::default()
            },
        ),
        (
            "preset_stop_loss_order_id",
            1,
            Order {
                preset_stop_loss_order_id: Some(-1),
                ..Order::default()
            },
        ),
        (
            "preset_profit_taker_order_id",
            1,
            Order {
                preset_profit_taker_order_id: Some(-1),
                ..Order::default()
            },
        ),
    ];
    for (label, order_id, order) in cases {
        let result = verify_order_ids(OrderId::from(order_id), &order);
        assert!(
            matches!(&result, Err(Error::Validation(ValidationError::InvalidField { field: "OrderId", value, .. })) if value == "-1"),
            "{label}: {result:?}"
        );
    }

    let hedge_child_parent = Order {
        parent_id: -2,
        ..Order::default()
    };
    assert!(verify_order_ids(OrderId::from(-2), &Order::default()).is_ok());
    assert!(verify_order_ids(OrderId::from(1), &hedge_child_parent).is_ok());
}

#[test]
fn number_oca_orders_numbers_and_groups_every_order() {
    let elsewhere = Order {
        order_id: 7,
        oca_group: "Other".into(),
        oca_type: OcaType::ReduceWithBlock,
        ..Order::default()
    };
    let orders = vec![(Contract::default(), Order::default()), (Contract::default(), elsewhere)];
    let mut next = 100;

    let numbered = number_oca_orders("MyOCA".into(), OcaType::CancelWithBlock, orders, || {
        next += 1;
        next - 1
    })
    .expect("non-empty group");

    for (i, (_, order)) in numbered.iter().enumerate() {
        assert_eq!(order.order_id, 100 + i as i32, "order {i}: the new id overwrites any set");
        assert_eq!(order.oca_group, "MyOCA", "order {i}: the given group overwrites any set");
        assert_eq!(order.oca_type, OcaType::CancelWithBlock);
    }
}

#[test]
fn number_oca_orders_rejects_an_empty_group_before_taking_ids() {
    let mut calls = 0;

    let result = number_oca_orders(
        String::new(),
        OcaType::CancelWithBlock,
        vec![(Contract::default(), Order::default())],
        || {
            calls += 1;
            calls
        },
    );

    assert!(
        matches!(
            result,
            Err(ValidationError::InvalidField {
                field: "Order::oca_group",
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(calls, 0);
}

/// Every order id an `Order` carries is checked: TWS routes frames for the
/// attached orders by their ids (#789).
#[test]
fn verify_order_ids_rejects_request_range() {
    let floor = REQUEST_ID_FLOOR;
    assert_rejected(verify_order_ids(OrderId::from(floor), &Order::default()), "order id");

    let parent = Order {
        parent_id: floor,
        ..Order::default()
    };
    assert_rejected(verify_order_ids(OrderId::from(1), &parent), "parent_id");

    let stop_loss = Order {
        preset_stop_loss_order_id: Some(floor),
        ..Order::default()
    };
    assert_rejected(verify_order_ids(OrderId::from(1), &stop_loss), "preset_stop_loss_order_id");

    let profit_taker = Order {
        preset_profit_taker_order_id: Some(floor),
        ..Order::default()
    };
    assert_rejected(verify_order_ids(OrderId::from(1), &profit_taker), "preset_profit_taker_order_id");
}

/// `Order::order_id` is not sent: set, it must be the id the order goes out under, or its
/// children's `parent_id` (taken from the field) names another order.
#[test]
fn verify_order_ids_checks_the_order_id_field() {
    let cases = [
        ("unset", 0, 7, true),
        ("matching", 7, 7, true),
        ("above the argument", 8, 7, false),
        ("below the argument", 6, 7, false),
        ("negative", -1, 7, false),
        ("in the request range", REQUEST_ID_FLOOR, 7, false),
    ];
    for (label, order_id, argument, accepted) in cases {
        let order = Order {
            order_id,
            ..Order::default()
        };
        match (verify_order_ids(OrderId::from(argument), &order), accepted) {
            (Ok(checked), true) => assert_eq!(checked, OrderId::from(argument), "{label}"),
            (Err(Error::Validation(ValidationError::InvalidField { field, value, reason })), false) => {
                assert_eq!(field, "Order::order_id", "{label}");
                assert_eq!(value, order_id.to_string(), "{label}");
                assert_eq!(
                    reason,
                    format!("must be 0 (unset) or the id the order is placed under, {argument}"),
                    "{label}"
                );
            }
            (other, accepted) => panic!("{label}: got {other:?}, accepted {accepted}"),
        }
    }
}

/// Each field above the connection floor passes at its feature's minimum
/// server version and fails one below it with that feature's version and
/// message in the error.
#[test]
fn verify_order_gates_fields_above_the_floor() {
    for gate in ORDER_PARAM_GATES {
        let name = gate.name;
        let mut order = Order::default();
        (gate.set)(&mut order);
        assert!(verify_order(gate.version, &order).is_ok(), "{name} at its minimum version");
        match verify_order(gate.version - 1, &order) {
            Err(Error::ServerVersion {
                required,
                actual,
                feature: message,
            }) => assert_eq!(
                (required, actual, message.as_str()),
                (gate.version, gate.version - 1, gate.feature),
                "{name}"
            ),
            other => panic!("{name} below its minimum version: {other:?}"),
        }
    }
    assert!(verify_order(server_versions::PROTOBUF_REST_MESSAGES_3, &Order::default()).is_ok());
}

/// Values from the 2026-11-14 paper probe (server 226, AAPL): TWS accepted the first
/// set on orders and cancels; the second drew 201 on orders, wedged cancels in
/// PendingCancel, or (non-ASCII) drew 10363.
#[test]
fn verify_ext_operator_matches_probed_set() {
    let alnum = |n: usize| "T1".repeat(n).chars().take(n).collect::<String>();
    let accepted = ["", "T", "TRADER7", "Trader7", "trader7", "12345", &alnum(EXT_OPERATOR_MAX_LEN)];
    for value in accepted {
        assert!(verify_ext_operator("f", value).is_ok(), "{value:?}");
    }
    let rejected = [
        "TRADER_7",
        "TRADER.7",
        "TRADER 7",
        "TRADER/7",
        "TRADER@7",
        "probe-op",
        " TRADER7",
        " ",
        "TRADÉR7",
        &alnum(EXT_OPERATOR_MAX_LEN + 1),
        &alnum(64),
        // TWS accepts 65+, but verify_ext_operator rejects it (see its docs).
        &alnum(65),
    ];
    for value in rejected {
        match verify_ext_operator("Order::ext_operator", value) {
            Err(Error::Validation(ValidationError::InvalidField { field, value: rejected, .. })) => {
                assert_eq!(field, "Order::ext_operator");
                assert_eq!(rejected, value);
            }
            other => panic!("{value:?}: expected InvalidField, got {other:?}"),
        }
    }
}

#[test]
fn verify_order_and_cancel_ext_operator() {
    let order = Order {
        ext_operator: "probe-op".to_owned(),
        ..Order::default()
    };
    assert!(matches!(
        verify_order_ext_operator(&order),
        Err(Error::Validation(ValidationError::InvalidField { .. }))
    ));
    assert!(verify_order_ext_operator(&Order::default()).is_ok());
    let cancel = OrderCancel {
        ext_operator: "probe-cxl".to_owned(),
        ..OrderCancel::default()
    };
    assert!(matches!(
        verify_order_cancel(&cancel),
        Err(Error::Validation(ValidationError::InvalidField { .. }))
    ));
    assert!(verify_order_cancel(&OrderCancel::default()).is_ok());
}

#[test]
fn number_oca_orders_rejects_a_type_with_wire_code_0_before_taking_ids() {
    // `Unknown(0)` goes out as `None` does: left off the wire.
    for oca_type in [OcaType::None, OcaType::Unknown(0)] {
        let mut calls = 0;

        let result = number_oca_orders("MyOCA".into(), oca_type, vec![(Contract::default(), Order::default())], || {
            calls += 1;
            calls
        });

        assert!(
            matches!(
                result,
                Err(ValidationError::InvalidField {
                    field: "Order::oca_type",
                    ..
                })
            ),
            "{oca_type:?}: {result:?}"
        );
        assert_eq!(calls, 0, "{oca_type:?}");
    }
}

/// A named group with a type of wire code 0 is left off the wire as no type, which TWS takes as
/// `ReduceWithoutBlock` (live 2026-12-02). Every place-order path sends through this check.
#[test]
fn verify_and_reserve_order_ids_checks_the_oca_type_of_a_grouped_order() {
    let rejected = |oca_group: &str, oca_type: OcaType| {
        let ids = ClientIdManager::new(1).unwrap();
        let order = Order {
            oca_group: oca_group.into(),
            oca_type,
            ..Order::default()
        };
        let result = verify_and_reserve_order_ids(&ids, server_versions::PROTOBUF_REST_MESSAGES_3, OrderId::from(20), &order);
        match result {
            Ok(_) => false,
            Err(Error::Validation(ValidationError::InvalidField {
                field: "Order::oca_type", ..
            })) => {
                assert_eq!(ids.next_order_id(), OrderId::from(1), "a rejected order reserves nothing");
                true
            }
            Err(other) => panic!("{oca_group:?} {oca_type:?}: {other:?}"),
        }
    };

    assert!(rejected("G", OcaType::None));
    assert!(rejected("G", OcaType::Unknown(0)));
    // An echoed order with no group comes back as type 3; with type 0 it is the default.
    assert!(!rejected("", OcaType::None));
    assert!(!rejected("", OcaType::ReduceWithoutBlock));
    for oca_type in [
        OcaType::CancelWithBlock,
        OcaType::ReduceWithBlock,
        OcaType::ReduceWithoutBlock,
        OcaType::Unknown(7),
    ] {
        assert!(!rejected("G", oca_type), "{oca_type:?}");
    }
}
