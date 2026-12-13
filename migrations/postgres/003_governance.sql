-- LiteLLM-compatible governance: budgets, spend and rate limits on keys, teams,
-- organisations and users (docs/VIRTUAL_KEYS.md). Spend is accumulated per entity when a
-- request is logged; budgets and limits are enforced before each LLM request.

ALTER TABLE api_keys ADD COLUMN key_alias TEXT;
ALTER TABLE api_keys ADD COLUMN metadata TEXT;
ALTER TABLE api_keys ADD COLUMN budget_duration TEXT;
ALTER TABLE api_keys ADD COLUMN max_parallel_requests INTEGER;
ALTER TABLE api_keys ADD COLUMN model_rpm_limit TEXT;
ALTER TABLE api_keys ADD COLUMN model_tpm_limit TEXT;
ALTER TABLE api_keys ADD COLUMN blocked BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE teams ADD COLUMN max_budget DOUBLE PRECISION;
ALTER TABLE teams ADD COLUMN spend DOUBLE PRECISION NOT NULL DEFAULT 0;
ALTER TABLE teams ADD COLUMN budget_duration TEXT;
ALTER TABLE teams ADD COLUMN budget_reset_at TIMESTAMPTZ;
ALTER TABLE teams ADD COLUMN tpm_limit INTEGER;
ALTER TABLE teams ADD COLUMN rpm_limit INTEGER;
ALTER TABLE teams ADD COLUMN max_parallel_requests INTEGER;
ALTER TABLE teams ADD COLUMN models TEXT;
ALTER TABLE teams ADD COLUMN model_rpm_limit TEXT;
ALTER TABLE teams ADD COLUMN model_tpm_limit TEXT;
ALTER TABLE teams ADD COLUMN blocked BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE organizations ADD COLUMN max_budget DOUBLE PRECISION;
ALTER TABLE organizations ADD COLUMN spend DOUBLE PRECISION NOT NULL DEFAULT 0;
ALTER TABLE organizations ADD COLUMN budget_duration TEXT;
ALTER TABLE organizations ADD COLUMN budget_reset_at TIMESTAMPTZ;
ALTER TABLE organizations ADD COLUMN tpm_limit INTEGER;
ALTER TABLE organizations ADD COLUMN rpm_limit INTEGER;
ALTER TABLE organizations ADD COLUMN models TEXT;

ALTER TABLE users ADD COLUMN max_budget DOUBLE PRECISION;
ALTER TABLE users ADD COLUMN spend DOUBLE PRECISION NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN budget_duration TEXT;
ALTER TABLE users ADD COLUMN budget_reset_at TIMESTAMPTZ;
ALTER TABLE users ADD COLUMN tpm_limit INTEGER;
ALTER TABLE users ADD COLUMN rpm_limit INTEGER;
ALTER TABLE users ADD COLUMN user_role TEXT;
ALTER TABLE users ADD COLUMN metadata TEXT;
