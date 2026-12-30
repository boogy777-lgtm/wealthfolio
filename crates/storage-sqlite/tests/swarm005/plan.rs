pub use wealthfolio_storage_sqlite::candle_archive::recovery::plan::*;

#[cfg(test)]
mod tests {
    use wealthfolio_storage_sqlite::candle_archive::recovery::plan::*;

    const M5: i64 = 300;
    const DAY: i64 = 86_400;
    const DEPTH: i64 = 30 * DAY;
    fn w(start: i64, end: i64) -> Window {
        Window { start, end }
    }

    #[test]
    fn day_pause_overlap_and_exclusive_end() {
        let now = 2 * DAY + 123;
        let end = 2 * DAY;
        let actual = [DAY - 600, DAY - 300];
        let p = plan(now, 0, DAY, &actual, |_| Slot::Trading, None).unwrap();
        assert_eq!(p.end, end);
        assert_eq!(p.missing, vec![w(DAY, end)]);
        assert_eq!(p.pages, vec![w(DAY - 600, DAY), w(DAY, end)]);
        assert!(page_contains(p.pages[1], end - M5));
        assert!(!page_contains(p.pages[1], end));
    }

    #[test]
    fn seven_days_breaks_unknown_and_holes() {
        let actual: Vec<_> = (0..7 * DAY / M5)
            .map(|i| i * M5)
            .filter(|&t| t != DAY + 600 && t != 3 * DAY + 300)
            .collect();
        let p = plan(
            7 * DAY,
            0,
            0,
            &actual,
            |t| {
                if t == 3 * DAY + 300 {
                    Slot::Break
                } else if (2 * DAY..2 * DAY + 600).contains(&t) {
                    Slot::Unknown
                } else {
                    Slot::Trading
                }
            },
            None,
        )
        .unwrap();
        assert_eq!(p.missing, vec![w(DAY + 600, DAY + 900)]);
        assert_eq!(p.unknown, vec![w(2 * DAY, 2 * DAY + 600)]);
        assert_eq!(
            p.pages,
            vec![w(DAY + 600, DAY + 900), w(7 * DAY - 600, 7 * DAY)]
        );
    }

    #[test]
    fn depth_partial_days_and_old_local_prefix() {
        let now = 40 * DAY + 1234;
        let p = plan(
            now,
            0,
            0,
            &[0, 300, 10 * DAY + 1500],
            |_| Slot::Trading,
            None,
        )
        .unwrap();
        assert_eq!(p.unavailable, vec![w(0, 10 * DAY + 1500)]);
        assert_eq!(p.pages.len(), 31);
        assert_eq!(p.pages[0].start, 10 * DAY + 1500);
        assert_eq!(p.pages.last().unwrap().end, 40 * DAY + 1200);
        assert!(p.pages.iter().all(|p| p.end - p.start <= DAY));
        assert_eq!(p.missing[0], w(10 * DAY + 1800, 40 * DAY + 1200));
    }

    #[test]
    fn grid_rounding_delay_negative_epoch_and_recheck() {
        let p = plan(
            86_501,
            51,
            -DAY + 1,
            &[-600, -300, 0, 300],
            |t| if t == 600 { Slot::Break } else { Slot::Trading },
            Some(w(1, 1501)),
        )
        .unwrap();
        assert_eq!(p.end, DAY);
        assert_eq!(p.missing[0], w(-DAY + 300, -600));
        assert!(p.pages.iter().all(|x| x.start % M5 == 0 && x.end % M5 == 0));
        assert!(p
            .pages
            .iter()
            .all(|x| x.start.div_euclid(DAY) == (x.end - 1).div_euclid(DAY)));
        assert!(p.pages.iter().any(|x| page_contains(*x, 300)));
    }

    #[test]
    fn recheck_outside_overlap_and_unknown_missing_requested() {
        let actual: Vec<_> = (0..DAY / M5)
            .map(|i| i * M5)
            .filter(|&t| t != 3600)
            .collect();
        let p = plan(
            DAY,
            0,
            0,
            &actual,
            |t| {
                if t == 3600 {
                    Slot::Unknown
                } else {
                    Slot::Trading
                }
            },
            Some(w(1200, 1800)),
        )
        .unwrap();
        assert_eq!(p.missing, vec![]);
        assert_eq!(p.unknown, vec![w(3600, 3900)]);
        // One bounded window per date combines recheck, unknown and overlap.
        assert_eq!(p.pages, vec![w(1200, DAY)]);
    }

    #[test]
    fn confirmed_breaks_and_unknown_even_with_observation() {
        let p = plan(
            1200,
            0,
            0,
            &[300],
            |t| match t {
                0 | 900 => Slot::Break,
                300 => Slot::Unknown,
                _ => Slot::Trading,
            },
            None,
        )
        .unwrap();
        assert_eq!(p.unknown, vec![w(300, 600)]);
        assert_eq!(p.missing, vec![w(600, 900)]);
        assert_eq!(p.pages, vec![w(300, 900)]);
    }

    #[test]
    fn recheck_is_clipped_to_depth_and_to_complete_slots() {
        let now = 40 * DAY + 1;
        let start = 10 * DAY + 300;
        let p = plan(
            now,
            0,
            40 * DAY,
            &[],
            |_| Slot::Trading,
            Some(w(9 * DAY + 1, start + 601)),
        )
        .unwrap();
        assert_eq!(p.pages, vec![w(start, start + 600)]);
        assert!(p.unavailable.is_empty());
    }

    #[test]
    fn inaccessible_prefix_tracks_only_missing_trading_slots() {
        let now = 40 * DAY;
        let depth = now - DEPTH;
        let first = depth - 900;
        let p = plan(
            now,
            0,
            first,
            &[first, first + 600],
            |t| {
                if t < depth {
                    Slot::Trading
                } else {
                    Slot::Break
                }
            },
            None,
        )
        .unwrap();
        assert_eq!(p.unavailable, vec![w(first, depth)]);
        assert_eq!(p.unavailable_missing, vec![w(first + 300, first + 600)]);
        assert!(p.pages.is_empty());
        let all = plan(
            now,
            0,
            first,
            &[first, first + 300, first + 600],
            |t| {
                if t < depth {
                    Slot::Trading
                } else {
                    Slot::Break
                }
            },
            None,
        )
        .unwrap();
        assert!(all.unavailable_missing.is_empty());
    }

    #[test]
    fn inaccessible_breaks_and_unknown_have_separate_status() {
        let now = 40 * DAY;
        let depth = now - DEPTH;
        let first = depth - 1800;
        let p = plan(
            now,
            0,
            first,
            &[first + 1200],
            |t| {
                if t == first || t == first + 900 {
                    Slot::Trading
                } else if t == first + 600 || t == first + 1200 {
                    Slot::Unknown
                } else {
                    Slot::Break
                }
            },
            None,
        )
        .unwrap();
        assert_eq!(p.unavailable, vec![w(first, depth)]);
        assert_eq!(
            p.unavailable_missing,
            vec![w(first, first + 300), w(first + 900, first + 1200)]
        );
        assert_eq!(
            p.unknown,
            vec![w(first + 600, first + 900), w(first + 1200, first + 1500)]
        );
        assert!(p.pages.is_empty());
    }

    #[test]
    fn range_limit_and_integer_edges_fail_closed() {
        let now = 40 * DAY;
        let first = now - 1_000_001 * M5;
        assert_eq!(
            plan(now, 0, first, &[], |_| Slot::Break, None),
            Err("requested horizon too large")
        );
        let end = (i64::MAX / M5) * M5;
        let p = plan(i64::MAX, 0, end - 2 * M5, &[], |_| Slot::Trading, None).unwrap();
        assert_eq!(p.end, end);
        assert_eq!(p.missing, vec![w(end - 2 * M5, end)]);
        assert!(plan(i64::MIN, 0, i64::MIN, &[], |_| Slot::Break, None).is_err());
    }

    #[test]
    fn invalid_inputs_and_integer_limits() {
        assert!(plan(0, -1, 0, &[], |_| Slot::Trading, None).is_err());
        assert!(plan(0, 0, 0, &[300, 0], |_| Slot::Trading, None).is_err());
        assert!(plan(0, 0, 0, &[1], |_| Slot::Trading, None).is_err());
        assert!(plan(i64::MIN, 1, 0, &[], |_| Slot::Trading, None).is_err());
        assert!(plan(0, 0, 0, &[], |_| Slot::Trading, Some(w(5, 5))).is_err());
    }
}
