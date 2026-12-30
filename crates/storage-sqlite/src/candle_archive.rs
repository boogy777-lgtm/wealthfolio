//! Local intraday archive. It does not participate in quote or device sync.
//!
//! Times are UTC epoch seconds and ranges are half-open. The caller supplies
//! session-calendar coverage and is responsible for permission checks.
pub mod finam;
pub mod recovery;

use crate::db::{get_connection, DbPool, WriteHandle};
use crate::errors::DieselErrorExt;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Text};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use wealthfolio_core::errors::{DatabaseError, Error, Result, ValidationError};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesKey {
    pub source: String,
    pub instrument: String,
    pub venue: String,
    pub trading_mode: String,
    pub price_kind: String,
    pub adjustment: String,
    pub interval: String,
    pub calendar_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candle {
    pub start: i64,
    pub end: i64,
    #[serde(with = "rust_decimal::serde::str")]
    pub open: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub high: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub low: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub close: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub volume: Decimal,
    pub price_unit: String,
    pub volume_unit: String,
    pub available_at: i64,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCandle {
    pub candle: Candle,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub start: i64,
    pub end: i64,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchiveBatch {
    pub series: SeriesKey,
    pub candles: Vec<Candle>,
    pub coverage: Vec<Coverage>,
    /// A durable, monotonically non-decreasing position in the caller's history scan.
    /// None leaves the prior checkpoint unchanged.
    pub checkpoint: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteStats {
    pub inserted: usize,
    pub corrected: usize,
    pub unchanged: usize,
}

#[derive(Clone)]
pub struct CandleArchive {
    pool: Arc<DbPool>,
    writer: WriteHandle,
}

#[derive(QueryableByName)]
struct RevisionRow {
    #[diesel(sql_type = BigInt)]
    revision: i64,
    #[diesel(sql_type = Text)]
    payload: String,
}

#[derive(QueryableByName)]
struct CoverageRow {
    #[diesel(sql_type = BigInt)]
    start_utc: i64,
    #[diesel(sql_type = BigInt)]
    end_utc: i64,
    #[diesel(sql_type = Text)]
    status: String,
}

#[derive(QueryableByName)]
struct CheckpointRow {
    #[diesel(sql_type = BigInt)]
    position: i64,
}

fn invalid(message: &str) -> Error {
    Error::Validation(ValidationError::InvalidInput(message.to_owned()))
}

fn db_error(message: impl std::fmt::Display) -> Error {
    Error::Database(DatabaseError::QueryFailed(message.to_string()))
}

fn series_key(series: &SeriesKey) -> Result<String> {
    if [
        &series.source,
        &series.instrument,
        &series.venue,
        &series.trading_mode,
        &series.price_kind,
        &series.adjustment,
        &series.interval,
        &series.calendar_version,
    ]
    .iter()
    .any(|value| value.trim().is_empty())
    {
        return Err(invalid("candle series fields must not be empty"));
    }
    serde_json::to_string(series).map_err(db_error)
}

fn validate_range(start: i64, end: i64) -> Result<()> {
    if start >= end {
        return Err(invalid("candle range must be nonempty"));
    }
    Ok(())
}

fn validate_candle(candle: &Candle) -> Result<()> {
    validate_range(candle.start, candle.end)?;
    if candle.price_unit.trim().is_empty()
        || candle.volume_unit.trim().is_empty()
        || candle.state.trim().is_empty()
        || candle.volume < Decimal::ZERO
        || candle.high < candle.low
        || candle.high < candle.open
        || candle.high < candle.close
        || candle.low > candle.open
        || candle.low > candle.close
    {
        return Err(invalid("invalid candle values or metadata"));
    }
    Ok(())
}

fn decode(row: RevisionRow) -> Result<StoredCandle> {
    Ok(StoredCandle {
        candle: serde_json::from_str(&row.payload).map_err(db_error)?,
        revision: row.revision,
    })
}

fn same_content(a: &Candle, b: &Candle) -> bool {
    let mut previous = a.clone();
    previous.available_at = b.available_at;
    previous == *b
}

// Apply a newer coverage report to its interval, retaining unaffected fragments.
// Adjacent equal statuses coalesce, so pagination does not change coverage bounds.
fn apply_coverage(conn: &mut SqliteConnection, key: &str, part: Coverage) -> Result<()> {
    let rows = diesel::sql_query("SELECT start_utc,end_utc,status FROM candle_archive_coverage WHERE series_key=? AND start_utc<=? AND end_utc>=? ORDER BY start_utc")
        .bind::<Text,_>(key).bind::<BigInt,_>(part.end).bind::<BigInt,_>(part.start)
        .load::<CoverageRow>(conn).map_err(DieselErrorExt::into_core_error)?;
    let mut segments = vec![part.clone()];
    for row in rows {
        diesel::sql_query(
            "DELETE FROM candle_archive_coverage WHERE series_key=? AND start_utc=? AND end_utc=?",
        )
        .bind::<Text, _>(key)
        .bind::<BigInt, _>(row.start_utc)
        .bind::<BigInt, _>(row.end_utc)
        .execute(conn)
        .map_err(DieselErrorExt::into_core_error)?;
        if row.start_utc < part.start {
            segments.push(Coverage {
                start: row.start_utc,
                end: row.end_utc.min(part.start),
                status: row.status.clone(),
            });
        }
        if row.end_utc > part.end {
            segments.push(Coverage {
                start: row.start_utc.max(part.end),
                end: row.end_utc,
                status: row.status,
            });
        }
    }
    segments.sort_by_key(|row| row.start);
    let mut merged: Vec<Coverage> = Vec::new();
    for segment in segments {
        if let Some(last) = merged.last_mut() {
            if last.end == segment.start && last.status == segment.status {
                last.end = segment.end;
                continue;
            }
        }
        merged.push(segment);
    }
    for segment in merged {
        diesel::sql_query("INSERT INTO candle_archive_coverage (series_key,start_utc,end_utc,status) VALUES (?,?,?,?)")
            .bind::<Text,_>(key).bind::<BigInt,_>(segment.start).bind::<BigInt,_>(segment.end)
            .bind::<Text,_>(segment.status).execute(conn).map_err(DieselErrorExt::into_core_error)?;
    }
    Ok(())
}

impl CandleArchive {
    pub fn new(pool: Arc<DbPool>, writer: WriteHandle) -> Self {
        Self { pool, writer }
    }

    /// Commits candles, coverage and checkpoint as one writer-queue transaction.
    /// Guard must be cheap and must not perform I/O. It is checked twice; caller
    /// owns coordination of profile lifecycle with transaction commit.
    pub async fn write_batch<F>(&self, batch: ArchiveBatch, guard: F) -> Result<WriteStats>
    where
        F: Fn() -> bool + Send + 'static,
    {
        let key = series_key(&batch.series)?;
        for candle in &batch.candles {
            validate_candle(candle)?;
        }
        for part in &batch.coverage {
            validate_range(part.start, part.end)?;
            if part.status.trim().is_empty() {
                return Err(invalid("coverage status must not be empty"));
            }
        }
        self.writer.exec(move |conn| {
            if !guard() { return Err(invalid("stale candle request")); }
            let mut stats = WriteStats::default();
            for candle in batch.candles {
                let prior = diesel::sql_query("SELECT revision, payload FROM candle_archive_revisions WHERE series_key = ? AND start_utc = ? ORDER BY revision DESC LIMIT 1")
                    .bind::<Text,_>(&key).bind::<BigInt,_>(candle.start)
                    .get_result::<RevisionRow>(conn).optional().map_err(DieselErrorExt::into_core_error)?
                    .map(decode).transpose()?;
                let revision = match prior {
                    None => { stats.inserted += 1; 1 },
                    Some(previous) if same_content(&previous.candle, &candle) => { stats.unchanged += 1; continue; },
                    Some(previous) => {
                        if candle.available_at <= previous.candle.available_at {
                            return Err(invalid("correction must have a later availability time"));
                        }
                        stats.corrected += 1;
                        previous.revision.checked_add(1).ok_or_else(|| invalid("candle revision overflow"))?
                    }
                };
                let payload = serde_json::to_string(&candle).map_err(db_error)?;
                diesel::sql_query("INSERT INTO candle_archive_revisions (series_key,start_utc,revision,available_at,payload) VALUES (?,?,?,?,?)")
                    .bind::<Text,_>(&key).bind::<BigInt,_>(candle.start).bind::<BigInt,_>(revision)
                    .bind::<BigInt,_>(candle.available_at).bind::<Text,_>(payload)
                    .execute(conn).map_err(DieselErrorExt::into_core_error)?;
            }
            for part in batch.coverage {
                apply_coverage(conn, &key, part)?;
            }
            if let Some(position) = batch.checkpoint {
                diesel::sql_query("INSERT INTO candle_archive_checkpoint (series_key,position) VALUES (?,?) ON CONFLICT(series_key) DO UPDATE SET position=MAX(position,excluded.position)")
                    .bind::<Text,_>(&key).bind::<BigInt,_>(position).execute(conn).map_err(DieselErrorExt::into_core_error)?;
            }
            if !guard() { return Err(invalid("stale candle request")); }
            Ok(stats)
        }).await
    }

    /// Current revisions in [start,end), ordered by candle start.
    pub fn read(&self, series: &SeriesKey, start: i64, end: i64) -> Result<Vec<StoredCandle>> {
        self.read_at(series, start, end, None)
    }

    /// Reconstructs what was known at the supplied local availability time.
    pub fn read_at(
        &self,
        series: &SeriesKey,
        start: i64,
        end: i64,
        as_of: Option<i64>,
    ) -> Result<Vec<StoredCandle>> {
        read_on(
            &mut *get_connection(&self.pool)?,
            &series_key(series)?,
            start,
            end,
            as_of,
        )
    }

    /// Returns normalized coverage segments intersecting [start,end).
    pub fn coverage(&self, series: &SeriesKey, start: i64, end: i64) -> Result<Vec<Coverage>> {
        coverage_on(
            &mut *get_connection(&self.pool)?,
            &series_key(series)?,
            start,
            end,
        )
    }

    pub fn checkpoint(&self, series: &SeriesKey) -> Result<Option<i64>> {
        checkpoint_on(&mut *get_connection(&self.pool)?, &series_key(series)?)
    }

    pub fn view(
        &self,
        series: &SeriesKey,
        start: i64,
        end: i64,
        as_of: Option<i64>,
    ) -> Result<ArchiveView> {
        ArchiveView::load(&mut *get_connection(&self.pool)?, series, start, end, as_of)
    }
}

/// A single SQLite snapshot. Only candle revisions are time-versioned.
/// Coverage and checkpoint describe the current scan, never proof of past completeness.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveView {
    pub rows: Vec<StoredCandle>,
    pub coverage: Vec<Coverage>,
    pub checkpoint: Option<i64>,
}

impl ArchiveView {
    /// Also usable in an existing writer transaction to recheck the inputs before publication.
    pub fn load(
        conn: &mut SqliteConnection,
        series: &SeriesKey,
        start: i64,
        end: i64,
        as_of: Option<i64>,
    ) -> Result<Self> {
        let key = series_key(series)?;
        conn.transaction::<_, crate::StorageError, _>(|conn| {
            Ok(Self {
                rows: read_on(conn, &key, start, end, as_of)?,
                coverage: coverage_on(conn, &key, start, end)?,
                checkpoint: checkpoint_on(conn, &key)?,
            })
        })
        .map_err(Into::into)
    }
}
fn read_on(
    conn: &mut SqliteConnection,
    key: &str,
    start: i64,
    end: i64,
    as_of: Option<i64>,
) -> Result<Vec<StoredCandle>> {
    validate_range(start, end)?;
    let rows = diesel::sql_query("SELECT r.revision,r.payload FROM candle_archive_revisions r WHERE r.series_key=? AND r.start_utc>=? AND r.start_utc<? AND r.available_at<=? AND r.revision=(SELECT MAX(v.revision) FROM candle_archive_revisions v WHERE v.series_key=r.series_key AND v.start_utc=r.start_utc AND v.available_at<=?) ORDER BY r.start_utc")
            .bind::<Text,_>(key).bind::<BigInt,_>(start).bind::<BigInt,_>(end)
            .bind::<BigInt,_>(as_of.unwrap_or(i64::MAX)).bind::<BigInt,_>(as_of.unwrap_or(i64::MAX))
            .load::<RevisionRow>(conn).map_err(DieselErrorExt::into_core_error)?;
    rows.into_iter().map(decode).collect()
}

fn coverage_on(
    conn: &mut SqliteConnection,
    key: &str,
    start: i64,
    end: i64,
) -> Result<Vec<Coverage>> {
    validate_range(start, end)?;
    let rows = diesel::sql_query("SELECT start_utc,end_utc,status FROM candle_archive_coverage WHERE series_key=? AND start_utc<? AND end_utc>? ORDER BY start_utc,end_utc")
            .bind::<Text,_>(key).bind::<BigInt,_>(end).bind::<BigInt,_>(start)
            .load::<CoverageRow>(conn).map_err(DieselErrorExt::into_core_error)?;
    Ok(rows
        .into_iter()
        .map(|r| Coverage {
            start: r.start_utc,
            end: r.end_utc,
            status: r.status,
        })
        .collect())
}

fn checkpoint_on(conn: &mut SqliteConnection, key: &str) -> Result<Option<i64>> {
    Ok(
        diesel::sql_query("SELECT position FROM candle_archive_checkpoint WHERE series_key=?")
            .bind::<Text, _>(key)
            .get_result::<CheckpointRow>(conn)
            .optional()
            .map_err(DieselErrorExt::into_core_error)?
            .map(|row| row.position),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{write_actor::spawn_writer, DbAccess};
    use diesel::connection::SimpleConnection;
    use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TEST_MIGRATIONS: EmbeddedMigrations = embed_migrations!();

    fn series() -> SeriesKey {
        SeriesKey {
            source: "synthetic".into(),
            instrument: "TEST".into(),
            venue: "TESTX".into(),
            trading_mode: "regular".into(),
            price_kind: "trade".into(),
            adjustment: "raw".into(),
            interval: "M5".into(),
            calendar_version: "test-v1".into(),
        }
    }
    fn candle(start: i64) -> Candle {
        Candle {
            start,
            end: start + 300,
            open: Decimal::new(10001, 2),
            high: Decimal::new(102, 0),
            low: Decimal::new(99, 0),
            close: Decimal::new(101, 0),
            volume: Decimal::new(1, 0),
            price_unit: "unit".into(),
            volume_unit: "lot".into(),
            available_at: 10_000,
            state: "closed".into(),
        }
    }
    fn batch(s: SeriesKey, starts: &[i64], checkpoint: i64) -> ArchiveBatch {
        ArchiveBatch {
            series: s,
            candles: starts.iter().map(|&s| candle(s)).collect(),
            coverage: vec![Coverage {
                start: starts[0],
                end: checkpoint,
                status: "covered".into(),
            }],
            checkpoint: Some(checkpoint),
        }
    }
    fn setup() -> (tempfile::TempDir, DbAccess, CandleArchive) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let access = DbAccess::plaintext(path.to_str().unwrap());
        access.prepare().unwrap();
        access.run_migrations().unwrap();
        let pool = access.create_pool().unwrap();
        let writer = spawn_writer(pool.as_ref().clone()).unwrap();
        let archive = CandleArchive::new(pool, writer);
        (dir, access, archive)
    }

    #[tokio::test]
    async fn ranges_replay_correction_isolation_and_offline_reopen() {
        let (_dir, access, archive) = setup();
        let s = series();
        archive
            .write_batch(batch(s.clone(), &[0, 300, 600], 900), || true)
            .await
            .unwrap();
        archive
            .write_batch(batch(s.clone(), &[900, 1200], 1500), || true)
            .await
            .unwrap();
        assert_eq!(archive.read(&s, 0, 900).unwrap().len(), 3);
        assert_eq!(archive.read(&s, 900, 1500).unwrap().len(), 2);
        assert_eq!(
            archive
                .write_batch(batch(s.clone(), &[900, 1200], 1500), || true)
                .await
                .unwrap()
                .unchanged,
            2
        );
        assert_eq!(
            archive
                .write_batch(batch(s.clone(), &[0, 300, 600], 900), || true)
                .await
                .unwrap()
                .unchanged,
            3
        );
        assert_eq!(archive.checkpoint(&s).unwrap(), Some(1500));
        let mut correction = candle(900);
        correction.close = Decimal::new(1015, 1);
        correction.available_at = 10_001;
        let change = ArchiveBatch {
            series: s.clone(),
            candles: vec![correction.clone()],
            coverage: vec![],
            checkpoint: None,
        };
        assert_eq!(
            archive
                .write_batch(change, || true)
                .await
                .unwrap()
                .corrected,
            1
        );
        assert_eq!(archive.read(&s, 0, 1500).unwrap().len(), 5);
        assert_eq!(archive.read(&s, 900, 1200).unwrap()[0].revision, 2);
        assert_eq!(
            archive.read_at(&s, 900, 1200, Some(10_000)).unwrap()[0]
                .candle
                .close,
            Decimal::new(101, 0)
        );
        for variant in 0..3 {
            let mut other = s.clone();
            match variant {
                0 => other.source = "other".into(),
                1 => other.interval = "M15".into(),
                _ => other.trading_mode = "other".into(),
            }
            archive
                .write_batch(batch(other.clone(), &[0], 300), || true)
                .await
                .unwrap();
            assert_eq!(archive.read(&other, 0, 1500).unwrap().len(), 1);
        }
        assert_eq!(archive.read(&s, 0, 1500).unwrap().len(), 5);
        assert_eq!(
            archive.coverage(&s, 0, 1500).unwrap(),
            vec![Coverage {
                start: 0,
                end: 1500,
                status: "covered".into()
            }]
        );
        archive.writer.shutdown().await;
        drop(archive);
        let pool = access.create_pool().unwrap();
        let writer = spawn_writer(pool.as_ref().clone()).unwrap();
        let reopened = CandleArchive::new(pool, writer);
        assert_eq!(reopened.read(&s, 0, 1500).unwrap().len(), 5);
        assert_eq!(reopened.checkpoint(&s).unwrap(), Some(1500));
        reopened.writer.shutdown().await;
    }

    #[tokio::test]
    async fn guard_failure_rolls_back_candles_coverage_and_checkpoint() {
        let (_dir, _access, archive) = setup();
        let s = series();
        archive
            .write_batch(batch(s.clone(), &[0], 300), || true)
            .await
            .unwrap();
        let checks = Arc::new(AtomicUsize::new(0));
        let observed = checks.clone();
        let result = archive
            .write_batch(batch(s.clone(), &[300], 600), move || {
                observed.fetch_add(1, Ordering::SeqCst) == 0
            })
            .await;
        assert!(result.is_err());
        assert_eq!(checks.load(Ordering::SeqCst), 2);
        assert_eq!(archive.read(&s, 0, 600).unwrap().len(), 1);
        assert_eq!(archive.coverage(&s, 0, 600).unwrap().len(), 1);
        assert_eq!(archive.checkpoint(&s).unwrap(), Some(300));
        archive.writer.shutdown().await;
    }

    #[tokio::test]
    async fn coverage_gap_is_split_then_healed_without_changing_outer_bounds() {
        let (_dir, _access, archive) = setup();
        let s = series();
        let write_coverage = |part| ArchiveBatch {
            series: s.clone(),
            candles: vec![],
            coverage: vec![part],
            checkpoint: None,
        };
        archive
            .write_batch(
                write_coverage(Coverage {
                    start: 0,
                    end: 1500,
                    status: "covered".into(),
                }),
                || true,
            )
            .await
            .unwrap();
        archive
            .write_batch(
                write_coverage(Coverage {
                    start: 300,
                    end: 600,
                    status: "gap".into(),
                }),
                || true,
            )
            .await
            .unwrap();
        assert_eq!(
            archive.coverage(&s, 0, 1500).unwrap(),
            vec![
                Coverage {
                    start: 0,
                    end: 300,
                    status: "covered".into()
                },
                Coverage {
                    start: 300,
                    end: 600,
                    status: "gap".into()
                },
                Coverage {
                    start: 600,
                    end: 1500,
                    status: "covered".into()
                },
            ]
        );
        archive
            .write_batch(
                write_coverage(Coverage {
                    start: 300,
                    end: 600,
                    status: "covered".into(),
                }),
                || true,
            )
            .await
            .unwrap();
        assert_eq!(
            archive.coverage(&s, 0, 1500).unwrap(),
            vec![Coverage {
                start: 0,
                end: 1500,
                status: "covered".into()
            }]
        );
        archive.writer.shutdown().await;
    }

    #[test]
    fn migration_preserves_daily_price_and_portfolio_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prior.db");
        let access = DbAccess::plaintext(path.to_str().unwrap());
        access.run_migrations().unwrap();
        let mut conn = access.connect().unwrap();
        conn.revert_last_migration(TEST_MIGRATIONS).unwrap();
        conn.batch_execute("INSERT INTO portfolios(id,name) VALUES ('synthetic','Synthetic');
            INSERT INTO assets(id,kind,quote_mode,quote_ccy) VALUES ('asset','OTHER','MANUAL','USD');
            INSERT INTO quotes(id,asset_id,day,source,close,currency,created_at,timestamp) VALUES ('quote','asset','2026-01-01','MANUAL','42.125','USD','2026-01-01','2026-01-01');").unwrap();
        drop(conn);
        access.run_migrations().unwrap();
        access.run_migrations().unwrap();
        let mut conn = access.connect().unwrap();
        #[derive(QueryableByName)]
        struct Values {
            #[diesel(sql_type = Text)]
            value: String,
        }
        let price = diesel::sql_query("SELECT close AS value FROM quotes WHERE id='quote'")
            .get_result::<Values>(&mut conn)
            .unwrap();
        let name = diesel::sql_query("SELECT name AS value FROM portfolios WHERE id='synthetic'")
            .get_result::<Values>(&mut conn)
            .unwrap();
        assert_eq!(price.value, "42.125");
        assert_eq!(name.value, "Synthetic");
    }
}
