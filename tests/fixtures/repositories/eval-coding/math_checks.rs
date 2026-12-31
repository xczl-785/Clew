mod math;
#[test]
fn discount_boundaries() {
    for total in [0, 1, 10, u64::MAX] {
        for discount in [0, 1, 10, u64::MAX] {
            assert_eq!(math::discounted(total, discount), total.saturating_sub(discount));
        }
    }
}
