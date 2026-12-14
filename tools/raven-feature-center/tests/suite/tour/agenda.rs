//! The steps of the family `ravenrs-widgets-scheduler`: the page Repetição.

use super::*;

#[test]
fn the_rule_of_a_bill_says_the_days_it_falls_on() {
    let mut c = Center::memory("ana");
    c.press("Repetição");
    assert!(c.says("Primeira em 10/11/2026"), "{:?}", c.texts());
    assert!(c.says("10/12/2026") && c.says("12 vencimentos em um ano"), "monthly: {:?}", c.texts());
    assert!(c.says("FREQ=MONTHLY") && c.says("COUNT=12"), "its iCalendar text: {:?}", c.texts());
}
