-- SQLite baseline schema for UltraLLM
-- This migration intentionally contains the full current schema so new
-- deployments initialize in one step.

CREATE TABLE users (
    id TEXT PRIMARY KEY,
    email TEXT UNIQUE NOT NULL,
    username TEXT UNIQUE NOT NULL,
    password_hash TEXT NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT 1,
    is_admin BOOLEAN NOT NULL DEFAULT 0,
    created_at DATETIME NOT NULL,
    updated_at DATETIME NOT NULL
);

CREATE TABLE organizations (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    description TEXT,
    is_active BOOLEAN NOT NULL DEFAULT 1,
    created_by TEXT NOT NULL,
    metadata TEXT,
    created_at DATETIME NOT NULL,
    updated_at DATETIME NOT NULL,
    FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT
);

CREATE TABLE teams (
    id TEXT PRIMARY KEY,
    organization_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    is_active BOOLEAN NOT NULL DEFAULT 1,
    created_by TEXT NOT NULL,
    metadata TEXT,
    created_at DATETIME NOT NULL,
    updated_at DATETIME NOT NULL,
    FOREIGN KEY (organization_id) REFERENCES organizations(id) ON DELETE CASCADE,
    FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE RESTRICT
);

CREATE TABLE organization_members (
    id TEXT PRIMARY KEY,
    organization_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('org_admin', 'org_member', 'org_billing_admin')),
    is_active BOOLEAN NOT NULL DEFAULT 1,
    joined_at DATETIME NOT NULL,
    created_at DATETIME NOT NULL,
    FOREIGN KEY (organization_id) REFERENCES organizations(id) ON DELETE CASCADE,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
    UNIQUE(organization_id, user_id)
);

CREATE TABLE team_members (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('team_admin', 'team_user')),
    is_active BOOLEAN NOT NULL DEFAULT 1,
    joined_at DATETIME NOT NULL,
    created_at DATETIME NOT NULL,
    FOREIGN KEY (team_id) REFERENCES teams(id) ON DELETE CASCADE,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
    UNIQUE(team_id, user_id)
);

CREATE TABLE api_keys (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    key_hash TEXT UNIQUE NOT NULL,
    key_name TEXT NOT NULL,
    permissions TEXT NOT NULL,
    rate_limit_rpm INTEGER,
    rate_limit_tpm INTEGER,
    is_active BOOLEAN NOT NULL DEFAULT 1,
    expires_at DATETIME,
    created_at DATETIME NOT NULL,
    last_used_at DATETIME,
    allowed_models TEXT,
    budget_limit REAL,
    current_spend REAL DEFAULT 0.0,
    budget_period TEXT CHECK(budget_period IN ('daily', 'weekly', 'monthly', 'total') OR budget_period IS NULL),
    budget_reset_at DATETIME,
    organization_id TEXT,
    team_id TEXT,
    scope TEXT NOT NULL DEFAULT 'user' CHECK(scope IN ('organization', 'team', 'user')),
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
    FOREIGN KEY (organization_id) REFERENCES organizations(id) ON DELETE CASCADE,
    FOREIGN KEY (team_id) REFERENCES teams(id) ON DELETE CASCADE
);

CREATE TABLE request_logs (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    api_key_id TEXT,
    model TEXT NOT NULL,
    provider TEXT NOT NULL,
    endpoint TEXT NOT NULL DEFAULT '',
    method TEXT NOT NULL DEFAULT '',
    status_code INTEGER NOT NULL,
    request_body TEXT,
    response_body TEXT,
    error_message TEXT,
    latency_ms INTEGER NOT NULL,
    input_tokens INTEGER,
    output_tokens INTEGER,
    cost REAL,
    created_at DATETIME NOT NULL,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL,
    FOREIGN KEY (api_key_id) REFERENCES api_keys(id) ON DELETE SET NULL
);

CREATE TABLE metrics_aggregates (
    id TEXT PRIMARY KEY,
    metric_type TEXT NOT NULL,
    aggregation_period TEXT NOT NULL,
    time_bucket DATETIME NOT NULL,
    model TEXT,
    provider TEXT,
    user_id TEXT,
    value REAL NOT NULL,
    count INTEGER NOT NULL,
    created_at DATETIME NOT NULL,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL
);

CREATE TABLE budget_limits (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL CHECK(entity_type IN ('User', 'Team', 'Organization', 'Model', 'Global')),
    entity_id TEXT NOT NULL,
    limit_type TEXT NOT NULL CHECK(limit_type IN ('Daily', 'Weekly', 'Monthly', 'Total')),
    limit_value REAL NOT NULL,
    current_usage REAL NOT NULL DEFAULT 0.0,
    reset_at DATETIME,
    created_at DATETIME NOT NULL,
    updated_at DATETIME NOT NULL
);

CREATE TABLE spend_records (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    api_key_id TEXT,
    model TEXT NOT NULL,
    provider TEXT NOT NULL,
    cost REAL NOT NULL,
    input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    request_id TEXT NOT NULL,
    start_time DATETIME NOT NULL,
    end_time DATETIME NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}',
    created_at DATETIME NOT NULL,
    organization_id TEXT,
    team_id TEXT,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL,
    FOREIGN KEY (api_key_id) REFERENCES api_keys(id) ON DELETE SET NULL,
    FOREIGN KEY (organization_id) REFERENCES organizations(id) ON DELETE SET NULL,
    FOREIGN KEY (team_id) REFERENCES teams(id) ON DELETE SET NULL
);

CREATE TABLE episodes (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    metadata TEXT NOT NULL DEFAULT '{}',
    inference_ids TEXT NOT NULL DEFAULT '[]',
    started_at DATETIME NOT NULL,
    ended_at DATETIME,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL
);

CREATE TABLE inferences (
    id TEXT PRIMARY KEY,
    request_log_id TEXT NOT NULL,
    episode_id TEXT,
    function_name TEXT NOT NULL,
    variant_name TEXT,
    input_hash TEXT NOT NULL,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (request_log_id) REFERENCES request_logs(id) ON DELETE CASCADE,
    FOREIGN KEY (episode_id) REFERENCES episodes(id) ON DELETE SET NULL
);

CREATE TABLE feedback (
    id TEXT PRIMARY KEY,
    inference_id TEXT,
    episode_id TEXT,
    metric_name TEXT,
    feedback_type TEXT NOT NULL CHECK(feedback_type IN ('boolean_metric', 'float_metric', 'comment', 'demonstration')),
    value TEXT NOT NULL,
    user_id TEXT,
    metadata TEXT NOT NULL DEFAULT '{}',
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (inference_id) REFERENCES inferences(id) ON DELETE CASCADE,
    FOREIGN KEY (episode_id) REFERENCES episodes(id) ON DELETE CASCADE,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL
);

CREATE TABLE batch_files (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    purpose TEXT NOT NULL,
    filename TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'uploaded',
    storage_path TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
);

CREATE TABLE batch_jobs (
    id TEXT PRIMARY KEY,
    user_id TEXT,
    api_key_id TEXT,
    endpoint TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'validating',
    input_file_id TEXT,
    output_file_id TEXT,
    error_file_id TEXT,
    request_count INTEGER NOT NULL DEFAULT 0,
    completed_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    completion_window TEXT NOT NULL DEFAULT '24h',
    metadata TEXT,
    errors TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    in_progress_at DATETIME,
    finalizing_at DATETIME,
    completed_at DATETIME,
    expires_at DATETIME,
    cancelled_at DATETIME,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
    FOREIGN KEY (api_key_id) REFERENCES api_keys(id) ON DELETE SET NULL,
    FOREIGN KEY (input_file_id) REFERENCES batch_files(id) ON DELETE SET NULL,
    FOREIGN KEY (output_file_id) REFERENCES batch_files(id) ON DELETE SET NULL,
    FOREIGN KEY (error_file_id) REFERENCES batch_files(id) ON DELETE SET NULL
);

CREATE TABLE batch_request_items (
    id TEXT PRIMARY KEY,
    batch_id TEXT NOT NULL,
    custom_id TEXT NOT NULL,
    method TEXT NOT NULL DEFAULT 'POST',
    url TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    response_status_code INTEGER,
    response_body TEXT,
    error_message TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    completed_at DATETIME,
    FOREIGN KEY (batch_id) REFERENCES batch_jobs(id) ON DELETE CASCADE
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
