use super::*;

#[test]
fn check_continuous_future_accepts_only_contfut() {
    assert!(check_continuous_future(&Contract::continuous_futures("ES").build()).is_ok());

    for contract in [
        Contract::futures("ES").next_quarter().build(),
        Contract::stock("AAPL").build(),
        Contract::default(),
    ] {
        let err = check_continuous_future(&contract).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(_)), "{:?}: got {err:?}", contract.security_type);
    }
}

#[test]
fn single_row_takes_exactly_one() {
    let row = |id| {
        let mut details = ContractDetails::default();
        details.contract.contract_id = id;
        details
    };

    assert_eq!(single_row(vec![row(7)], "lookup").unwrap().contract.contract_id, 7);

    for rows in [vec![], vec![row(1), row(2)]] {
        let err = single_row(rows, "lookup").unwrap_err();
        assert!(matches!(err, Error::UnexpectedResponse(_)), "got {err:?}");
    }
}

#[test]
fn by_id_query_keeps_only_id_and_exchange() {
    let mut row = ContractDetails {
        contract: Contract::continuous_futures("CL").on_exchange("NYMEX").build(),
        ..Default::default()
    };
    row.contract.contract_id = 304037396;

    let query = by_id_query(&row);
    assert_eq!(query.contract_id, 304037396);
    assert_eq!(query.exchange, "NYMEX");
    assert!(query.security_type.is_none());
    assert_eq!(query.symbol, "");
}
