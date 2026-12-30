-- Intraday rows are intentionally independent of the daily quotes table.
CREATE TABLE candle_archive_revisions (
    series_key TEXT NOT NULL,
    start_utc BIGINT NOT NULL,
    revision BIGINT NOT NULL CHECK (revision > 0),
    available_at BIGINT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (series_key, start_utc, revision)
);
CREATE TABLE candle_archive_coverage (
    series_key TEXT NOT NULL,
    start_utc BIGINT NOT NULL,
    end_utc BIGINT NOT NULL CHECK (end_utc > start_utc),
    status TEXT NOT NULL,
    PRIMARY KEY (series_key, start_utc, end_utc)
);
CREATE TABLE candle_archive_checkpoint (
    series_key TEXT PRIMARY KEY NOT NULL,
    position BIGINT NOT NULL
);
