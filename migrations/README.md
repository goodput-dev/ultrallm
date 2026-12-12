# Database Migrations

UltraLLM now initializes databases from a single baseline migration per backend.

## Active Migration Files

- `migrations/sqlite/001_baseline.sql`
- `migrations/postgres/001_baseline.sql`

The migration runner in `src/proxy/database/migrations.rs` only applies these baseline files.

## How It Works

1. On startup, UltraLLM creates `_migrations` if needed.
2. It checks whether `001_baseline` is already recorded.
3. If not, it applies the baseline SQL and records it.

This setup is intended for fresh deployments where no external clients depend on legacy migration history.

## Resetting Locally

- SQLite: remove the database file and restart.
- PostgreSQL: drop and recreate the database/schema, then restart.

## Notes

- Legacy incremental migration files were intentionally removed.
- If incremental migrations are needed in the future, add `002_*.sql` onward for both backends and register them in `src/proxy/database/migrations.rs`.
