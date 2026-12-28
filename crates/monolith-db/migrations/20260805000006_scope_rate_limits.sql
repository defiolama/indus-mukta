-- Production hardening: configurable request-rate budgets for each runtime
-- scope. Existing installations retain the controller default of 10 req/s.

ALTER TABLE providers ADD COLUMN requests_per_second REAL NOT NULL DEFAULT 10.0 CHECK(requests_per_second > 0.0);
ALTER TABLE models ADD COLUMN requests_per_second REAL NOT NULL DEFAULT 10.0 CHECK(requests_per_second > 0.0);
ALTER TABLE collaboration_policies ADD COLUMN requests_per_second REAL NOT NULL DEFAULT 10.0 CHECK(requests_per_second > 0.0);
