-- Disabled until explicitly configured. The simulator never contacts Finam.
INSERT OR IGNORE INTO market_data_providers (id, name, description, url, priority, enabled, provider_type)
VALUES ('FINAM', 'Finam (Demo)', 'Offline simulator; synthetic data only', NULL, 40, FALSE, 'builtin');
