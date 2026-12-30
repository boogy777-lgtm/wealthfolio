//! Independent integration QA, Linux Rust 1.99.1, no third-party packages.
use crate::{lifecycle, plan};
use lifecycle::{Lifecycle, Scope, Start, Trigger};
use plan::{plan, Slot, Window};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Barrier};
const BAR: i64 = 300;
const DAY: i64 = 86400;
fn points(v: &[Window]) -> BTreeSet<i64> {
    let mut result = BTreeSet::new();
    for w in v {
        assert_eq!((w.start % BAR, w.end % BAR), (0, 0));
        assert!(w.end > w.start);
        for t in (w.start..w.end).step_by(BAR as usize) {
            assert!(result.insert(t));
        }
    }
    result
}
#[test]
fn mixed_calendars_each_slot_is_classified_and_per_day_requests_are_unique() {
    for case in 0i64..96 {
        let now = if case % 2 == 0 {
            1798632000 + case * 227
        } else {
            -4800 - case * 227
        };
        let delay = case * 73 % 777;
        let start = now - (case % 36 + 1) * DAY - case * 97;
        let end = (now - delay).div_euclid(BAR) * BAR;
        let t0 = (start + BAR - 1).div_euclid(BAR) * BAR;
        let depth = now - 30 * DAY;
        let slot = |t: i64| match (t.div_euclid(BAR) * 29 + case * 13).rem_euclid(73) {
            0..=3 => Slot::Unknown,
            4..=19 => Slot::Break,
            _ => Slot::Trading,
        };
        let times = (t0..end).step_by(BAR as usize).collect::<Vec<_>>();
        let observed = times
            .iter()
            .copied()
            .filter(|&t| {
                slot(t) != Slot::Break && (t.div_euclid(BAR) * 13 + case).rem_euclid(17) > 2
            })
            .collect::<BTreeSet<_>>();
        let check = Window {
            start: now - 2 * DAY + case * 131,
            end: now - 2 * DAY + case * 131 + 3700,
        };
        let got = plan(
            now,
            delay,
            start,
            &observed.iter().copied().collect::<Vec<_>>(),
            slot,
            Some(check),
        )
        .unwrap();
        assert_eq!(got.end, end);
        let got_missing = points(&got.missing);
        let got_old = points(&got.unavailable_missing);
        let got_unknown = points(&got.unknown);
        let got_past = points(&got.unavailable);
        let mut per_day = BTreeMap::<i64, BTreeSet<i64>>::new();
        let latest = observed
            .iter()
            .rev()
            .take(2)
            .copied()
            .collect::<BTreeSet<_>>();
        for t in times {
            let not_held = !observed.contains(&t);
            assert_eq!(
                got_missing.contains(&t),
                not_held && slot(t) == Slot::Trading && t >= depth
            );
            assert_eq!(
                got_old.contains(&t),
                not_held && slot(t) == Slot::Trading && t < depth
            );
            assert_eq!(got_unknown.contains(&t), slot(t) == Slot::Unknown);
            assert_eq!(got_past.contains(&t), t < depth);
            if t >= depth && slot(t) != Slot::Break && (not_held || latest.contains(&t)) {
                per_day.entry(t.div_euclid(DAY)).or_default().insert(t);
            }
        }
        for t in ((check.start + BAR - 1).div_euclid(BAR) * BAR..check.end).step_by(BAR as usize) {
            if t >= depth && t + BAR <= check.end && t + BAR <= end && slot(t) != Slot::Break {
                per_day.entry(t.div_euclid(DAY)).or_default().insert(t);
            }
        }
        assert!(got.pages.len() <= 31);
        assert_eq!(per_day.len(), got.pages.len());
        for ((day, required), w) in per_day.into_iter().zip(got.pages) {
            assert_eq!(w.start.div_euclid(DAY), day);
            assert_eq!((w.end - 1).div_euclid(DAY), day);
            assert!(w.start >= depth && w.end <= end);
            assert_eq!(w.start, *required.first().unwrap());
            assert_eq!(w.end, *required.last().unwrap() + BAR);
        }
    }
}
#[test]
fn thirty_two_concurrent_starts_then_cancel_and_aba_reselect() {
    let gate = Lifecycle::new();
    let scope = |sym: &str| Scope {
        profile: "p".into(),
        db: "d".into(),
        connection: "demo".into(),
        symbol: sym.into(),
    };
    gate.select(scope("ALFA@MISX"), true);
    gate.set_foreground(true);
    gate.set_online(true);
    let latch = Arc::new(Barrier::new(32));
    let handles = (0..32)
        .map(|i| {
            let g = gate.clone();
            let latch = latch.clone();
            std::thread::spawn(move || {
                latch.wait();
                g.start(
                    if i % 2 == 0 {
                        Trigger::Manual
                    } else {
                        Trigger::ColdStart
                    },
                    0,
                )
            })
        })
        .collect::<Vec<_>>();
    let runs = handles
        .into_iter()
        .filter_map(|h| match h.join().unwrap() {
            Start::Started(r) => Some(r),
            Start::Coalesced => None,
            _ => panic!("unexpected rejection"),
        })
        .collect::<Vec<_>>();
    assert_eq!(runs.len(), 1);
    let prior = gate.begin_request(&runs[0], 1).unwrap();
    gate.invalidate();
    gate.select(scope("BETA@MISX"), true);
    gate.select(scope("ALFA@MISX"), true);
    assert!(gate.with_valid(&prior, 2, || true).is_none());
    assert!(!gate.finish(&runs[0], true));
    assert!(matches!(gate.start(Trigger::Manual, 3), Start::Started(_)));
}
