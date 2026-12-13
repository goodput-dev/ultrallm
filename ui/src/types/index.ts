// User types
export interface User {
  id: string
  email: string
  username: string
  is_admin: boolean
  is_active: boolean
  created_at: string
  updated_at: string
  last_login?: string
  total_spend?: number
}

export interface CreateUserRequest {
  email: string
  username: string
  password: string
  is_admin?: boolean
}

export interface UpdateUserRequest {
  email?: string
  username?: string
  password?: string
  is_admin?: boolean
  is_active?: boolean
}

// API Key types
export interface ApiKey {
  id: string
  user_id: string
  key_name: string
  key_hash: string
  key_prefix: string
  permissions: string[]
  rate_limit_rpm?: number
  rate_limit_tpm?: number
  max_budget?: number
  current_spend: number
  is_active: boolean
  expires_at?: string
  created_at: string
  last_used_at?: string
}

export interface CreateApiKeyRequest {
  key_name: string
  permissions: string[]
  expires_days?: number
  max_budget?: number
  rate_limit_rpm?: number
  rate_limit_tpm?: number
}

export interface CreateApiKeyResponse {
  api_key: string
  key_info: ApiKey
}

// Auth types
export interface LoginRequest {
  email: string
  password: string
}

export interface LoginResponse {
  token: string
  user: User
}

export interface RegisterRequest {
  email: string
  username: string
  password: string
}

// Metrics types
export interface MetricsSummary {
  total_requests: number
  total_tokens: number
  total_cost: number
  avg_latency_ms: number
  success_rate: number
  active_users: number
  active_keys: number
}

export interface RequestLog {
  id: string
  user_id?: string
  api_key_id?: string
  model: string
  provider: string
  input_tokens: number
  output_tokens: number
  cost: number
  latency_ms: number
  status: 'success' | 'error' | 'timeout'
  error_message?: string
  created_at: string
  // Enhanced logging fields
  request_messages?: ChatMessage[]
  response_content?: string
  session_id?: string
  metadata?: Record<string, unknown>
}

export interface ChatMessage {
  role: 'system' | 'user' | 'assistant'
  content: string
  name?: string
}

export interface RequestLogFilters {
  user_id?: string
  api_key_id?: string
  model?: string
  provider?: string
  status?: string
  start_date?: string
  end_date?: string
  page?: number
  per_page?: number
}

// Spend analytics types
export interface SpendAnalytics {
  total_spend: number
  period_spend: number
  by_model: Record<string, number>
  by_provider: Record<string, number>
  by_user: Record<string, number>
  trend: SpendTrendPoint[]
}

export interface SpendTrendPoint {
  date: string
  spend: number
  requests: number
  tokens: number
}

export interface TopSpender {
  user_id: string
  username: string
  email: string
  total_spend: number
  request_count: number
}

// Budget types
export interface Budget {
  id: string
  name: string
  limit_type: 'user' | 'team' | 'global' | 'api_key'
  limit_amount: number
  current_spend: number
  period: 'daily' | 'weekly' | 'monthly' | 'yearly'
  reset_at: string
  alert_threshold?: number
  is_active: boolean
  created_at: string
}

export interface BudgetStatus {
  budget: Budget
  percentage_used: number
  remaining: number
  projected_spend?: number
  will_exceed?: boolean
}

// Webhook types
export interface Webhook {
  id: string
  name: string
  url: string
  events: string[]
  secret?: string
  is_active: boolean
  created_at: string
  last_triggered_at?: string
  failure_count: number
}

export interface WebhookDelivery {
  id: string
  webhook_id: string
  event_type: string
  payload: Record<string, unknown>
  response_status?: number
  response_body?: string
  success: boolean
  created_at: string
}

// Model types
export interface ModelInfo {
  model: string
  provider: string
  input_cost_per_token: number
  output_cost_per_token: number
  context_window: number
  max_output_tokens?: number
  supports_streaming: boolean
  supports_function_calling: boolean
  supports_vision: boolean
}

export interface Model {
  id: string
  model_name: string
  provider: string
  api_base?: string
  api_key_env?: string
  is_active: boolean
  input_cost_per_million: number
  output_cost_per_million: number
  context_window: number
  max_output_tokens?: number
  supports_streaming: boolean
  supports_function_calling: boolean
  supports_vision: boolean
  supports_audio: boolean
  rpm_limit?: number
  tpm_limit?: number
  created_at: string
  updated_at: string
  health_status?: 'healthy' | 'degraded' | 'unhealthy' | 'unknown'
  last_health_check?: string
  avg_latency_ms?: number
}

export interface CreateModelRequest {
  model_name: string
  provider: string
  api_base?: string
  api_key?: string
  api_key_env?: string
  input_cost_per_million?: number
  output_cost_per_million?: number
  context_window?: number
  max_output_tokens?: number
  supports_streaming?: boolean
  supports_function_calling?: boolean
  supports_vision?: boolean
  supports_audio?: boolean
  rpm_limit?: number
  tpm_limit?: number
}

export interface UpdateModelRequest {
  model_name?: string
  api_base?: string
  api_key?: string
  api_key_env?: string
  is_active?: boolean
  input_cost_per_million?: number
  output_cost_per_million?: number
  context_window?: number
  max_output_tokens?: number
  supports_streaming?: boolean
  supports_function_calling?: boolean
  supports_vision?: boolean
  supports_audio?: boolean
  rpm_limit?: number
  tpm_limit?: number
}

export interface ModelHealth {
  model_id: string
  model_name: string
  provider: string
  status: 'healthy' | 'degraded' | 'unhealthy' | 'unknown'
  latency_ms?: number
  last_check: string
  error_message?: string
  success_rate?: number
  requests_last_hour?: number
}

// Health types
export interface HealthStatus {
  status: 'healthy' | 'degraded' | 'unhealthy'
  version: string
  uptime?: string
  uptime_seconds?: number
  database?: 'connected' | 'disconnected'
  providers: ProviderHealth[]
}

export interface ProviderHealth {
  provider: string
  status: 'healthy' | 'degraded' | 'unhealthy'
  latency_ms?: number
  last_check: string
}

// Pagination types
export interface PaginatedResponse<T> {
  data: T[]
  total: number
  page: number
  per_page: number
  total_pages: number
}

// API Error type
export interface ApiError {
  error: string
  message: string
  status: number
}

// Chart data types
export interface ChartDataPoint {
  name: string
  value: number
}

export interface TimeSeriesPoint {
  timestamp: string
  value: number
}

// Settings types
export interface Settings {
  theme: 'light' | 'dark' | 'system'
  notifications_enabled: boolean
  default_model?: string
  timezone: string
}

// Organization types
export interface Organization {
  id: string
  name: string
  slug: string
  description?: string
  is_active: boolean
  created_by: string
  metadata?: Record<string, unknown>
  created_at: string
  updated_at: string
}

export interface OrganizationMember {
  id: string
  organization_id: string
  user_id: string
  role: 'org_admin' | 'org_member' | 'org_billing_admin'
  is_active: boolean
  joined_at: string
  user: {
    id: string
    email: string
    name?: string
    role: string
  }
}

export interface CreateOrganizationRequest {
  name: string
  slug?: string
  description?: string
  metadata?: Record<string, unknown>
}

export interface UpdateOrganizationRequest {
  name?: string
  description?: string
  is_active?: boolean
  metadata?: Record<string, unknown>
}

// Team types
export interface Team {
  id: string
  organization_id: string
  name: string
  description?: string
  is_active: boolean
  created_by: string
  metadata?: Record<string, unknown>
  created_at: string
  updated_at: string
}

export interface TeamMember {
  id: string
  team_id: string
  user_id: string
  role: 'team_admin' | 'team_user'
  is_active: boolean
  joined_at: string
  user: {
    id: string
    email: string
    name?: string
    role: string
  }
}

export interface CreateTeamRequest {
  name: string
  description?: string
  metadata?: Record<string, unknown>
}

export interface UpdateTeamRequest {
  name?: string
  description?: string
  is_active?: boolean
  metadata?: Record<string, unknown>
}

export interface AddMemberRequest {
  user_id: string
  role: string
}

// Batch types
export interface BatchJob {
  id: string
  input_file_id: string
  endpoint: string
  completion_window: string
  status: 'validating' | 'in_progress' | 'completed' | 'failed' | 'expired' | 'cancelling' | 'cancelled'
  output_file_id?: string
  error_file_id?: string
  created_at: string
  in_progress_at?: string
  expires_at?: string
  finalizing_at?: string
  completed_at?: string
  failed_at?: string
  expired_at?: string
  cancelling_at?: string
  cancelled_at?: string
  request_counts: {
    total: number
    completed: number
    failed: number
  }
  metadata?: Record<string, string>
}

export interface CreateBatchRequest {
  input_file_id: string
  endpoint: string
  completion_window?: string
  metadata?: Record<string, string>
}

// Cache types
export interface CacheStats {
  enabled: boolean
  type: 'local' | 'redis' | 'semantic'
  hit_count: number
  miss_count: number
  hit_rate: number
  total_size_bytes: number
  entry_count: number
  ttl_seconds: number
  last_flush?: string
  redis_connected?: boolean
}

export interface CacheConfig {
  enabled: boolean
  type: 'local' | 'redis' | 'semantic'
  ttl_seconds: number
  max_size_mb?: number
  redis_url?: string
  similarity_threshold?: number
}

// SSO types
export interface SSOProvider {
  id: string
  name: string
  type: 'saml' | 'oidc'
  is_active: boolean
  issuer_url?: string
  client_id?: string
  metadata_url?: string
  created_at: string
  updated_at: string
}

export interface SSOConfig {
  enabled: boolean
  default_provider_id?: string
  auto_create_users: boolean
  allowed_domains: string[]
  role_mapping: Record<string, string>
}
