//! The values to share.

use ravenrs_progress::{Count, Fraction};

#[test]
fn a_fraction_stays_between_nothing_and_all_and_what_is_not_a_number_is_nothing() {
    for (given, kept) in [(0.5, 0.5), (-0.1, 0.0), (1.1, 1.0), (f32::NAN, 0.0), (f32::INFINITY, 1.0)] {
        assert_eq!(Fraction::new(given, "x").done(), Some(kept), "{given}");
    }
    assert_eq!(Fraction::default(), Fraction::doing(""));
}

#[test]
fn a_count_says_how_far_it_is_even_with_no_total_or_with_too_many() {
    for (count, far) in [((3, 12), 0.25), ((0, 0), 0.0), ((5, 0), 0.0), ((13, 12), 1.0), ((12, 12), 1.0)] {
        assert_eq!(Count::new(count.0, count.1).fraction(), far, "{count:?}");
    }
}
