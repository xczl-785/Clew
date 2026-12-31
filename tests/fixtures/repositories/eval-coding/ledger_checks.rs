mod money;
mod ledger;
#[test]
fn wide_totals_and_empty() {
    let rows = [money::Money { cents: 3_000_000_000i64 }, money::Money { cents: -1 }];
    let total: i64 = ledger::total(&rows);
    assert_eq!(total, 2_999_999_999);
    assert_eq!(ledger::total(&[]), 0);
}
