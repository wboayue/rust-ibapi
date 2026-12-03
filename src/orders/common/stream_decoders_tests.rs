use crate::common::test_utils::helpers::test_notice;
use crate::orders::CancelOrder;
use crate::subscriptions::{DecoderContext, StreamDecoder};

#[test]
fn cancel_order_ends_only_on_a_cancel_refusal() {
    let cases = [
        ("10147 not found", 10147, false),
        ("10148 cannot be cancelled", 10148, false),
        ("161 not cancellable", 161, false),
        ("201 refused modify", 201, true),
        ("388 refused modify, size", 388, true),
        ("104 modify of a finished order", 104, true),
        ("105 modify does not match", 105, true),
        ("321 modify validation", 321, true),
    ];
    for (label, code, continues) in cases {
        let notice = test_notice(code, "");
        assert_eq!(
            CancelOrder::error_continues_request(&notice, &DecoderContext::default()),
            continues,
            "{label}"
        );
    }
}
