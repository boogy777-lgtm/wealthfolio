pub use wealthfolio_storage_sqlite::candle_archive::recovery::analytics::*;

#[cfg(test)]
mod tests {
    use wealthfolio_storage_sqlite::candle_archive::recovery::analytics::*;
    use wealthfolio_storage_sqlite::candle_archive::{
        finam::M5Day, recovery::plan::Slot, SeriesKey, StoredCandle,
    };

    fn key(live: bool) -> SeriesKey {
        let mut key = M5Day::new(live, "ALFA@MISX", "2026-12-28")
            .unwrap()
            .batch(vec![], 0)
            .series;
        key.calendar_version = "swarm-005-v1".into();
        key
    }
    fn row(start: i64, close: i32, live: bool) -> StoredCandle {
        serde_json::from_value(serde_json::json!({"revision": 1, "candle": {
            "start": start, "end": start + 300, "open": close.to_string(),
            "high": close.to_string(), "low": close.to_string(), "close": close.to_string(),
            "volume": "1", "price_unit": if live {"native"} else {"RUB"},
            "volume_unit": if live {"native"} else {"units"},
            "state": if live {"elapsed"} else {"closed"}, "available_at": start + 300
        }}))
        .unwrap()
    }
    fn input(closes: &[i32], live: bool) -> Vec<StoredCandle> {
        closes
            .iter()
            .enumerate()
            .map(|(i, v)| row(i as i64 * 300, *v, live))
            .collect()
    }
    #[test]
    fn native_wf06_and_chain_and_revisions() {
        let config = r#"{"schema":1,"variants":[{"id":"A","revision":2,"stages":[{"id":"first","method":"EMA","period":3,"input":"close"},{"id":"next","method":"SMA","period":2,"input":"first"}]},{"id":"B","revision":1,"stages":[{"id":"first","method":"SMA","period":3,"input":"close"}]}]}"#;
        let result = calculate(
            &key(false),
            &input(&[100, 100, 100, 104, 101], false),
            1500,
            |_| Slot::Trading,
            Some(config),
        )
        .unwrap();
        assert_eq!(result.a.revision, 2);
        assert_eq!(result.b.revision, 1);
        assert_eq!(result.a.required, 4);
        let v = &result.a.stages["next"];
        assert_eq!(v[3].value, Some(101.0));
        assert_eq!(v[4].value, Some(101.75));
        assert_eq!(result.a.status, "ready");
        let compact = result.compact();
        assert_eq!(compact["a"]["stages"]["next"]["value"], 101.75);
        assert!(compact["a"]["stages"]["next"].is_object());
    }
    #[test]
    fn gaps_reset_but_breaks_retain_warmup_and_elapsed_is_preview() {
        let rows = vec![
            row(0, 100, false),
            row(600, 100, false),
            row(900, 100, false),
        ];
        let broken = calculate(&key(false), &rows, 1200, |_| Slot::Trading, None).unwrap();
        assert_eq!(
            broken.gaps,
            vec![Gap {
                start: 300,
                end: 600,
                kind: "missing".into()
            }]
        );
        assert_eq!(broken.a.status, "warming");
        let resumed = calculate(
            &key(false),
            &rows,
            1200,
            |t| if t == 300 { Slot::Break } else { Slot::Trading },
            None,
        )
        .unwrap();
        assert_eq!(resumed.a.latest, Some(100.0));
        assert!(resumed.gaps.is_empty());
        let live = calculate(
            &key(true),
            &input(&[100, 100, 100], true),
            900,
            |_| Slot::Trading,
            None,
        )
        .unwrap();
        assert_eq!(live.a.status, "unconfirmed");
        assert!(!live.a.stages["first"][2].confirmed);
    }
    #[test]
    fn rejects_bad_configuration_and_availability() {
        let rows = input(&[100, 100, 100], false);
        assert!(calculate(&key(false), &rows, 899, |_| Slot::Trading, None).is_err());
        assert!(calculate(
            &key(false),
            &rows,
            900,
            |_| Slot::Trading,
            Some("{\"schema\":2}")
        )
        .is_err());
        let mut corrupt = rows.clone();
        corrupt[1].candle.high = Default::default();
        assert!(calculate(&key(false), &corrupt, 900, |_| Slot::Trading, None).is_err());
        assert!(calculate(&key(true), &rows, 900, |_| Slot::Trading, None).is_err());
    }
    #[test]
    fn rejects_wrong_series_nonpositive_prices_break_rows_and_absurd_gaps() {
        let rows = input(&[100, 100, 100], false);
        let mut wrong = key(false);
        wrong.venue = "OTHER".into();
        assert!(calculate(&wrong, &rows, 900, |_| Slot::Trading, None).is_err());
        wrong = key(false);
        wrong.instrument = "OTHER@MISX".into();
        assert!(calculate(&wrong, &rows, 900, |_| Slot::Trading, None).is_err());
        let mut invalid = rows.clone();
        invalid[0].candle.open = Default::default();
        assert!(calculate(&key(false), &invalid, 900, |_| Slot::Trading, None).is_err());
        assert!(calculate(&key(false), &rows, 900, |_| Slot::Break, None).is_err());
        let huge = vec![row(0, 100, false), row(300 * 1_000_002, 100, false)];
        assert!(calculate(&key(false), &huge, 300 * 1_000_003, |_| Slot::Trading, None).is_err());
    }
    #[test]
    fn supports_more_than_wasm_limit_without_truncating_seed() {
        let rows: Vec<_> = (0..20_001)
            .map(|i| row(i * 300, if i == 0 { 103 } else { 100 }, false))
            .collect();
        let result = calculate(&key(false), &rows, 20_001 * 300, |_| Slot::Trading, None).unwrap();
        assert_eq!(result.a.stages["first"].len(), 20_001);
        assert_eq!(result.a.available, 20_001);
        assert_eq!(result.a.stages["first"][2].value, Some(101.0));
    }
}
