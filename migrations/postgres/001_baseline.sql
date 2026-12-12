-- PostgreSQL baseline schema for UltraLLM
-- This migration intentionally contains the full current schema so new
-- deployments initialize in one step.

CREATE EXTENSION IF NOT EXISTS "uuid-ossp";

CREATE TABLE users (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    email VARCHAR(255) UNIQUE NOT NULL,
    username VARCHAR(255) UNIQUE NOT NULL,
    password_hash VARCHAR(255) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT true,
    is_admin BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE organizations (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    name VARCHAR(255) NOT NULL,
    slug VARCHAR(255) NOT NULL UNIQUE,
    description TEXT,
    is_active BOOLEAN NOT NULL DEFAULT true,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    metadata TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE teams (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name VARCHAR(255) NOT NULL,
    description TEXT,
    is_active BOOLEAN NOT NULL DEFAULT true,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    metadata TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE organization_members (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role VARCHAR(32) NOT NULL CHECK(role IN ('org_admin', 'org_member', 'org_billing_admin')),
    is_active BOOLEAN NOT NULL DEFAULT true,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(organization_id, user_id)
);

CREATE TABLE team_members (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role VARCHAR(32) NOT NULL CHECK(role IN ('team_admin', 'team_user')),
    is_active BOOLEAN NOT NULL DEFAULT true,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(team_id, user_id)
);

CREATE TABLE api_keys (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key_hash VARCHAR(255) UNIQUE NOT NULL,
    key_name VARCHAR(255) NOT NULL,
    permissions TEXT NOT NULL,
    rate_limit_rpm INTEGER,
    rate_limit_tpm INTEGER,
    is_active BOOLEAN NOT NULL DEFAULT true,
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at TIMESTAMPTZ,
    allowed_models TEXT,
    budget_limit DOUBLE PRECISION,
    current_spend DOUBLE PRECISION DEFAULT 0.0,
    budget_period TEXT CHECK(budget_period IN ('daily', 'weekly', 'monthly', 'total') OR budget_period IS NULL),
    budget_reset_at TIMESTAMPTZ,
    organization_id UUID REFERENCES organizations(id) ON DELETE CASCADE,
    team_id UUID REFERENCES teams(id) ON DELETE CASCADE,
    scope TEXT NOT NULL DEFAULT 'user' CHECK(scope IN ('organization', 'team', 'user'))
);

CREATE TABLE request_logs (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    api_key_id UUID REFERENCES api_keys(id) ON DELETE SET NULL,
    model VARCHAR(255) NOT NULL,
    provider VARCHAR(255) NOT NULL,
    endpoint VARCHAR(255) NOT NULL DEFAULT '',
    method VARCHAR(16) NOT NULL DEFAULT '',
    status_code INTEGER NOT NULL,
    request_body TEXT,
    response_body TEXT,
    error_message TEXT,
    latency_ms INTEGER NOT NULL,
    input_tokens INTEGER,
    output_tokens INTEGER,
    cost DOUBLE PRECISION,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE metrics_aggregates (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    metric_type VARCHAR(64) NOT NULL,
    aggregation_period VARCHAR(32) NOT NULL,
    time_bucket TIMESTAMPTZ NOT NULL,
    model VARCHAR(255),
    provider VARCHAR(255),
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    value DOUBLE PRECISION NOT NULL,
    count INTEGER NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE budget_limits (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    entity_type VARCHAR(32) NOT NULL CHECK(entity_type IN ('User', 'Team', 'Organization', 'Model', 'Global')),
    entity_id VARCHAR(255) NOT NULL,
    limit_type VARCHAR(32) NOT NULL CHECK(limit_type IN ('Daily', 'Weekly', 'Monthly', 'Total')),
    limit_value DOUBLE PRECISION NOT NULL,
    current_usage DOUBLE PRECISION NOT NULL DEFAULT 0.0,
    reset_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE spend_records (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    api_key_id UUID REFERENCES api_keys(id) ON DELETE SET NULL,
    model VARCHAR(255) NOT NULL,
    provider VARCHAR(255) NOT NULL,
    cost DOUBLE PRECISION NOT NULL,
    input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    request_id VARCHAR(255) NOT NULL,
    start_time TIMESTAMPTZ NOT NULL,
    end_time TIMESTAMPTZ NOT NULL,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    organization_id UUID REFERENCES organizations(id) ON DELETE SET NULL,
    team_id UUID REFERENCES teams(id) ON DELETE SET NULL
);

CREATE TABLE episodes (
    id UUID PRIMARY KEY,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    inference_ids TEXT[] NOT NULL DEFAULT ARRAY[]::text[],
    started_at TIMESTAMPTZ NOT NULL,
    ended_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE inferences (
    id UUID PRIMARY KEY,
    request_log_id UUID NOT NULL REFERENCES request_logs(id) ON DELETE CASCADE,
    episode_id UUID REFERENCES episodes(id) ON DELETE SET NULL,
    function_name VARCHAR(255) NOT NULL,
    variant_name VARCHAR(255),
    input_hash VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE feedback (
    id UUID PRIMARY KEY,
    inference_id UUID REFERENCES inferences(id) ON DELETE CASCADE,
    episode_id UUID REFERENCES episodes(id) ON DELETE CASCADE,
    metric_name VARCHAR(255),
    feedback_type VARCHAR(64) NOT NULL CHECK(feedback_type IN ('boolean_metric', 'float_metric', 'comment', 'demonstration')),
    value TEXT NOT NULL,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Batch IDs are string-prefixed values (e.g. "batch_xxx"), so they are stored
-- as text in PostgreSQL to match the runtime repositories.
CREATE TABLE batch_files (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    purpose VARCHAR(64) NOT NULL,
    filename TEXT NOT NULL,
    bytes BIGINT NOT NULL,
    status VARCHAR(32) NOT NULL DEFAULT 'uploaded',
    storage_path TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE batch_jobs (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    api_key_id TEXT,
    endpoint TEXT NOT NULL,
    status VARCHAR(32) NOT NULL DEFAULT 'validating',
    input_file_id TEXT REFERENCES batch_files(id) ON DELETE SET NULL,
    output_file_id TEXT REFERENCES batch_files(id) ON DELETE SET NULL,
    error_file_id TEXT REFERENCES batch_files(id) ON DELETE SET NULL,
    request_count INTEGER NOT NULL DEFAULT 0,
    completed_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    completion_window VARCHAR(16) NOT NULL DEFAULT '24h',
    metadata TEXT,
    errors TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    in_progress_at TIMESTAMPTZ,
    finalizing_at TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ,
    cancelled_at TIMESTAMPTZ
);

CREATE TABLE batch_request_items (
    id TEXT PRIMARY KEY,
    batch_id TEXT NOT NULL REFERENCES batch_jobs(id) ON DELETE CASCADE,
    custom_id TEXT NOT NULL,
    method VARCHAR(16) NOT NULL DEFAULT 'POST',
    url TEXT NOT NULL,
    body TEXT NOT NULL,
    status VARCHAR(32) NOT NULL DEFAULT 'pending',
    response_status_code INTEGER,
    response_body TEXT,
    error_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ
);

CREATE INDEX idx_users_email ON users(email);
CREATE INDEX idx_users_username ON users(username);

CREATE INDEX idx_api_keys_hash ON api_keys(key_hash);
CREATE INDEX idx_api_keys_user_id ON api_keys(user_id);
CREATE INDEX idx_api_keys_user_active ON api_keys(user_id, is_active);
CREATE INDEX idx_api_keys_expires_at ON api_keys(expires_at) WHERE expires_at IS NOT NULL;
CREATE INDEX idx_api_keys_budget_reset ON api_keys(budget_period, budget_reset_at) WHERE budget_period IS NOT NULL;
CREATE INDEX idx_api_keys_budget_limit ON api_keys(budget_limit) WHERE budget_limit IS NOT NULL;
CREATE INDEX idx_api_keys_organization_id ON api_keys(organization_id);
CREATE INDEX idx_api_keys_team_id ON api_keys(team_id);
CREATE INDEX idx_api_keys_scope ON api_keys(scope);

CREATE INDEX idx_request_logs_user_id ON request_logs(user_id);
CREATE INDEX idx_request_logs_created_at ON request_logs(created_at);
CREATE INDEX idx_request_logs_model_provider ON request_logs(model, provider);

CREATE INDEX idx_metrics_type_time ON metrics_aggregates(metric_type, time_bucket);

CREATE INDEX idx_budget_limits_entity ON budget_limits(entity_type, entity_id);
CREATE INDEX idx_budget_limits_type ON budget_limits(limit_type);
CREATE INDEX idx_budget_limits_reset_at ON budget_limits(reset_at);

CREATE INDEX idx_spend_records_user_id ON spend_records(user_id);
CREATE INDEX idx_spend_records_api_key_id ON spend_records(api_key_id);
CREATE INDEX idx_spend_records_model ON spend_records(model);
CREATE INDEX idx_spend_records_provider ON spend_records(provider);
CREATE INDEX idx_spend_records_created_at ON spend_records(created_at);
CREATE INDEX idx_spend_records_start_time ON spend_records(start_time);
CREATE INDEX idx_spend_records_organization_id ON spend_records(organization_id);
CREATE INDEX idx_spend_records_team_id ON spend_records(team_id);
CREATE INDEX idx_spend_records_user_date ON spend_records(user_id, created_at);

CREATE INDEX idx_organizations_slug ON organizations(slug);
CREATE INDEX idx_organizations_created_by ON organizations(created_by);
CREATE INDEX idx_organizations_is_active ON organizations(is_active);

CREATE INDEX idx_teams_organization_id ON teams(organization_id);
CREATE INDEX idx_teams_created_by ON teams(created_by);
CREATE INDEX idx_teams_is_active ON teams(is_active);

CREATE INDEX idx_org_members_organization_id ON organization_members(organization_id);
CREATE INDEX idx_org_members_user_id ON organization_members(user_id);
CREATE INDEX idx_org_members_role ON organization_members(role);

CREATE INDEX idx_team_members_team_id ON team_members(team_id);
CREATE INDEX idx_team_members_user_id ON team_members(user_id);
CREATE INDEX idx_team_members_role ON team_members(role);

CREATE INDEX idx_episodes_user_id ON episodes(user_id);
CREATE INDEX idx_episodes_started_at ON episodes(started_at);
CREATE INDEX idx_episodes_ended_at ON episodes(ended_at);

CREATE INDEX idx_inferences_request_log_id ON inferences(request_log_id);
CREATE INDEX idx_inferences_episode_id ON inferences(episode_id);
CREATE INDEX idx_inferences_function_name ON inferences(function_name);
CREATE INDEX idx_inferences_created_at ON inferences(created_at);
CREATE INDEX idx_inferences_input_hash ON inferences(input_hash);

CREATE INDEX idx_feedback_inference_id ON feedback(inference_id);
CREATE INDEX idx_feedback_episode_id ON feedback(episode_id);
CREATE INDEX idx_feedback_metric_name ON feedback(metric_name);
CREATE INDEX idx_feedback_feedback_type ON feedback(feedback_type);
CREATE INDEX idx_feedback_user_id ON feedback(user_id);
CREATE INDEX idx_feedback_created_at ON feedback(created_at);
CREATE INDEX idx_feedback_metric_time ON feedback(metric_name, created_at);
CREATE INDEX idx_feedback_positive ON feedback(metric_name, value) WHERE value IN ('true', '1');
CREATE INDEX idx_feedback_metadata ON feedback USING GIN (metadata);
CREATE INDEX idx_episodes_metadata ON episodes USING GIN (metadata);

CREATE INDEX idx_batch_files_user_id ON batch_files(user_id);
CREATE INDEX idx_batch_files_purpose ON batch_files(purpose);
CREATE INDEX idx_batch_files_status ON batch_files(status);

CREATE INDEX idx_batch_jobs_user_id ON batch_jobs(user_id);
CREATE INDEX idx_batch_jobs_status ON batch_jobs(status);
CREATE INDEX idx_batch_jobs_created_at ON batch_jobs(created_at);
CREATE INDEX idx_batch_jobs_input_file ON batch_jobs(input_file_id);

CREATE INDEX idx_batch_request_items_batch_id ON batch_request_items(batch_id);
CREATE INDEX idx_batch_request_items_status ON batch_request_items(status);
CREATE INDEX idx_batch_request_items_custom_id ON batch_request_items(custom_id);
