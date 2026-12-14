import axios, { type AxiosInstance, type AxiosError } from 'axios'
import type {
  LoginRequest,
  LoginResponse,
  RegisterRequest,
  User,
  CreateUserRequest,
  UpdateUserRequest,
  ApiKey,
  CreateApiKeyRequest,
  CreateApiKeyResponse,
  MetricsSummary,
  RequestLog,
  RequestLogFilters,
  SpendAnalytics,
  TopSpender,
  Budget,
  BudgetStatus,
  Webhook,
  WebhookDelivery,
  HealthStatus,
  PaginatedResponse,
  ApiError,
  Organization,
  OrganizationMember,
  CreateOrganizationRequest,
  UpdateOrganizationRequest,
  Team,
  TeamMember,
  CreateTeamRequest,
  UpdateTeamRequest,
  AddMemberRequest,
  Model,
  ModelHealth,
  CreateModelRequest,
  UpdateModelRequest,
  CacheStats,
  CacheConfig,
  BatchJob,
  CreateBatchRequest,
} from '@/types'

const API_BASE_URL = import.meta.env.VITE_API_URL || '/api'

type JsonMap = Record<string, unknown>

function isJsonMap(value: unknown): value is JsonMap {
  return typeof value === 'object' && value !== null
}

function unwrapSuccessPayload<T>(payload: unknown): T {
  if (isJsonMap(payload) && 'success' in payload && 'data' in payload) {
    return payload.data as T
  }
  return payload as T
}

function toPaginated<T>(payload: unknown, page: number, perPage: number): PaginatedResponse<T> {
  const data = unwrapSuccessPayload<unknown>(payload)
  if (isJsonMap(data) && Array.isArray(data.data)) {
    return {
      data: data.data as T[],
      total: Number(data.total ?? data.data.length),
      page: Number(data.page ?? page),
      per_page: Number(data.per_page ?? perPage),
      total_pages: Number(data.total_pages ?? 1),
    }
  }

  const rows = Array.isArray(data) ? (data as T[]) : []
  return {
    data: rows,
    total: rows.length,
    page,
    per_page: perPage,
    total_pages: 1,
  }
}

function normalizeUser(raw: unknown): User {
  const data = unwrapSuccessPayload<JsonMap>(raw)
  const id = String(data?.id ?? '')
  return {
    id,
    email: String(data?.email ?? ''),
    username: String(data?.username ?? ''),
    is_admin: Boolean(data?.is_admin),
    is_active: data?.is_active === undefined ? true : Boolean(data?.is_active),
    created_at: String(data?.created_at ?? new Date().toISOString()),
    updated_at: String(data?.updated_at ?? data?.created_at ?? new Date().toISOString()),
    last_login: data?.last_login ? String(data.last_login) : undefined,
    total_spend: data?.total_spend !== undefined ? Number(data.total_spend) : undefined,
  }
}

function normalizeApiKey(raw: unknown): ApiKey {
  const data = unwrapSuccessPayload<JsonMap>(raw)
  const keyPrefix = String(data?.key_prefix ?? '')
  return {
    id: String(data?.id ?? ''),
    user_id: String(data?.user_id ?? ''),
    key_name: String(data?.key_name ?? ''),
    key_hash: String(data?.key_hash ?? ''),
    key_prefix: keyPrefix,
    permissions: Array.isArray(data?.permissions) ? data.permissions.map((p) => String(p)) : [],
    rate_limit_rpm: data?.rate_limit_rpm !== undefined ? Number(data.rate_limit_rpm) : undefined,
    rate_limit_tpm: data?.rate_limit_tpm !== undefined ? Number(data.rate_limit_tpm) : undefined,
    max_budget:
      data?.max_budget !== undefined
        ? Number(data.max_budget)
        : data?.budget_limit !== undefined
          ? Number(data.budget_limit)
          : undefined,
    current_spend: Number(data?.current_spend ?? 0),
    is_active: data?.is_active === undefined ? true : Boolean(data?.is_active),
    expires_at: data?.expires_at ? String(data.expires_at) : undefined,
    created_at: String(data?.created_at ?? new Date().toISOString()),
    last_used_at: data?.last_used_at ? String(data.last_used_at) : undefined,
  }
}

function normalizeBudget(raw: unknown): Budget {
  const data = unwrapSuccessPayload<JsonMap>(raw)
  return {
    id: String(data?.id ?? ''),
    name: String(data?.name ?? 'Budget'),
    limit_type: String(data?.limit_type ?? 'global') as Budget['limit_type'],
    limit_amount: Number(data?.limit_amount ?? 0),
    current_spend: Number(data?.current_spend ?? 0),
    period: String(data?.period ?? 'monthly') as Budget['period'],
    reset_at: String(data?.reset_at ?? new Date().toISOString()),
    alert_threshold: data?.alert_threshold !== undefined ? Number(data.alert_threshold) : undefined,
    is_active: data?.is_active === undefined ? true : Boolean(data.is_active),
    created_at: String(data?.created_at ?? new Date().toISOString()),
  }
}

function fromApiWebhookEvent(event: string): string {
  const mapping: Record<string, string> = {
    request_completed: 'request.completed',
    request_failed: 'request.failed',
    budget_exceeded: 'budget.exceeded',
    budget_warning: 'budget.warning',
    user_created: 'user.created',
    api_key_created: 'api_key.created',
    api_key_revoked: 'api_key.revoked',
  }
  return mapping[event] ?? event
}

function toApiWebhookEvent(event: string): string {
  const mapping: Record<string, string> = {
    'request.completed': 'request_completed',
    'request.failed': 'request_failed',
    'budget.exceeded': 'budget_exceeded',
    'budget.warning': 'budget_warning',
    'user.created': 'user_created',
    'api_key.created': 'api_key_created',
    'api_key.revoked': 'api_key_revoked',
  }
  return mapping[event] ?? event.replace(/\./g, '_')
}

function normalizeWebhook(raw: unknown, fallbackId?: string): Webhook {
  const data = unwrapSuccessPayload<JsonMap>(raw)
  const id = String(data?.id ?? data?.webhook_id ?? fallbackId ?? '')
  return {
    id,
    name: String(data?.name ?? (id || 'Webhook')),
    url: String(data?.url ?? ''),
    events: Array.isArray(data?.events)
      ? data.events.map((e) => fromApiWebhookEvent(String(e)))
      : [],
    secret: data?.secret ? String(data.secret) : undefined,
    is_active: data?.is_active === undefined ? Boolean(data?.active ?? true) : Boolean(data?.is_active),
    created_at: String(data?.created_at ?? new Date().toISOString()),
    last_triggered_at: data?.last_triggered_at ? String(data.last_triggered_at) : undefined,
    failure_count: Number(data?.failure_count ?? 0),
  }
}

function normalizeOrganizationMember(raw: unknown, fallbackOrgId?: string): OrganizationMember {
  const data = unwrapSuccessPayload<JsonMap>(raw)
  const userData = isJsonMap(data?.user) ? data.user : {}
  const userId = String(data?.user_id ?? userData?.id ?? '')
  const email = String(data?.email ?? userData?.email ?? '')
  const username = String(data?.username ?? userData?.name ?? '')
  const role = String(data?.role ?? userData?.role ?? 'org_member') as OrganizationMember['role']

  return {
    id: String(data?.id ?? ''),
    organization_id: String(data?.organization_id ?? fallbackOrgId ?? ''),
    user_id: userId,
    role,
    is_active: data?.is_active === undefined ? true : Boolean(data?.is_active),
    joined_at: String(data?.joined_at ?? data?.created_at ?? new Date().toISOString()),
    user: {
      id: userId,
      email,
      name: username || undefined,
      role,
    },
  }
}

function normalizeTeamMember(raw: unknown, fallbackTeamId?: string): TeamMember {
  const data = unwrapSuccessPayload<JsonMap>(raw)
  const userData = isJsonMap(data?.user) ? data.user : {}
  const userId = String(data?.user_id ?? userData?.id ?? '')
  const email = String(data?.email ?? userData?.email ?? '')
  const username = String(data?.username ?? userData?.name ?? '')
  const role = String(data?.role ?? userData?.role ?? 'team_user') as TeamMember['role']

  return {
    id: String(data?.id ?? ''),
    team_id: String(data?.team_id ?? fallbackTeamId ?? ''),
    user_id: userId,
    role,
    is_active: data?.is_active === undefined ? true : Boolean(data?.is_active),
    joined_at: String(data?.joined_at ?? data?.created_at ?? new Date().toISOString()),
    user: {
      id: userId,
      email,
      name: username || undefined,
      role,
    },
  }
}

function logStatus(code?: number): RequestLog['status'] {
  if (code === undefined || code < 400) return 'success'
  if (code === 408 || code === 504) return 'timeout'
  return 'error'
}

class ApiService {
  private client: AxiosInstance

  constructor() {
    this.client = axios.create({
      baseURL: API_BASE_URL,
      headers: {
        'Content-Type': 'application/json',
      },
    })

    // Request interceptor to add auth token
    this.client.interceptors.request.use(
      (config) => {
        const token = localStorage.getItem('token')
        if (token) {
          config.headers.Authorization = `Bearer ${token}`
        }
        return config
      },
      (error) => Promise.reject(error)
    )

    // Response interceptor to handle errors
    this.client.interceptors.response.use(
      (response) => response,
      (error: AxiosError<ApiError>) => {
        const payload = error.response?.data as unknown
        const message =
          (isJsonMap(payload) &&
            ((isJsonMap(payload.error) && payload.error.message) || payload.message)) ||
          undefined
        if (message) {
          error.message = String(message)
        }

        if (error.response?.status === 401) {
          localStorage.removeItem('token')
          window.location.href = '/login'
        }
        return Promise.reject(error)
      }
    )
  }

  setAuthToken(token: string | null) {
    if (token) {
      localStorage.setItem('token', token)
    } else {
      localStorage.removeItem('token')
    }
  }

  // Auth endpoints
  async login(data: LoginRequest): Promise<LoginResponse> {
    const response = await this.client.post('/auth/login', data)
    const payload = unwrapSuccessPayload<LoginResponse>(response.data)
    this.setAuthToken(payload.token)
    return payload
  }

  async register(data: RegisterRequest): Promise<User> {
    const response = await this.client.post('/auth/register', data)
    const payload = unwrapSuccessPayload<JsonMap>(response.data)
    return normalizeUser(payload.user ?? payload)
  }

  async logout(): Promise<void> {
    this.setAuthToken(null)
  }

  async getCurrentUser(): Promise<User> {
    const response = await this.client.get('/auth/me')
    return normalizeUser(response.data)
  }

  async updateProfile(data: { email?: string; username?: string }): Promise<User> {
    const response = await this.client.put('/auth/me', data)
    return normalizeUser(response.data)
  }

  async changePassword(data: { current_password: string; new_password: string }): Promise<void> {
    await this.client.post('/auth/change-password', data)
  }

  async deleteAccount(): Promise<void> {
    await this.client.delete('/auth/me')
  }

  // User management endpoints
  async getUsers(page = 1, perPage = 20): Promise<PaginatedResponse<User>> {
    const response = await this.client.get('/admin/users', {
      params: { page, per_page: perPage },
    })
    const paged = toPaginated<JsonMap>(response.data, page, perPage)
    return {
      ...paged,
      data: paged.data.map((user) => normalizeUser(user)),
    }
  }

  async getUser(id: string): Promise<User> {
    const response = await this.client.get(`/admin/users/${id}`)
    return normalizeUser(response.data)
  }

  async createUser(data: CreateUserRequest): Promise<User> {
    const response = await this.client.post('/admin/users', data)
    return normalizeUser(response.data)
  }

  async updateUser(id: string, data: UpdateUserRequest): Promise<User> {
    const response = await this.client.put(`/admin/users/${id}`, data)
    return normalizeUser(response.data)
  }

  async deleteUser(id: string): Promise<void> {
    await this.client.delete(`/admin/users/${id}`)
  }

  // API Key endpoints
  async getApiKeys(userId?: string): Promise<ApiKey[]> {
    const response = await this.client.get('/admin/api-keys', {
      params: userId ? { user_id: userId } : undefined,
    })
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) {
      return payload.map((row) => normalizeApiKey(row))
    }
    if (isJsonMap(payload) && Array.isArray(payload.data)) {
      return payload.data.map((row) => normalizeApiKey(row))
    }
    return []
  }

  async getApiKey(id: string): Promise<ApiKey> {
    const response = await this.client.get(`/admin/api-keys/${id}`)
    return normalizeApiKey(response.data)
  }

  async createApiKey(data: CreateApiKeyRequest): Promise<CreateApiKeyResponse> {
    const requestBody: Record<string, unknown> = {
      key_name: data.key_name,
      permissions: data.permissions,
      max_budget: data.max_budget,
      rate_limit_rpm: data.rate_limit_rpm,
      rate_limit_tpm: data.rate_limit_tpm,
    }

    const dataMap = data as unknown as JsonMap
    if (typeof dataMap.user_id === 'string' && dataMap.user_id) {
      requestBody.user_id = dataMap.user_id
    }
    if (typeof dataMap.expires_days === 'number' && dataMap.expires_days > 0) {
      const expiresAt = new Date(Date.now() + dataMap.expires_days * 24 * 60 * 60 * 1000)
      requestBody.expires_at = expiresAt.toISOString()
    }

    const response = await this.client.post('/admin/api-keys', requestBody)
    const payload = unwrapSuccessPayload<JsonMap>(response.data)

    if (typeof payload.api_key === 'string' && isJsonMap(payload.key_info)) {
      return {
        api_key: payload.api_key,
        key_info: normalizeApiKey(payload.key_info),
      }
    }

    const apiKey = String(payload.key ?? payload.api_key ?? '')
    const keyId = payload.id ? String(payload.id) : ''

    let keyInfo: ApiKey
    if (keyId) {
      try {
        keyInfo = await this.getApiKey(keyId)
      } catch {
        keyInfo = normalizeApiKey(payload)
      }
    } else {
      keyInfo = normalizeApiKey(payload)
    }

    if (!keyInfo.key_prefix && apiKey) {
      keyInfo.key_prefix = apiKey.slice(0, 12)
    }

    return {
      api_key: apiKey,
      key_info: keyInfo,
    }
  }

  async revokeApiKey(id: string): Promise<void> {
    await this.client.delete(`/admin/api-keys/${id}`)
  }

  // Metrics endpoints
  async getMetrics(): Promise<MetricsSummary> {
    const response = await this.client.get('/admin/metrics')
    return unwrapSuccessPayload<MetricsSummary>(response.data)
  }

  async getRequestLogs(filters?: RequestLogFilters): Promise<PaginatedResponse<RequestLog>> {
    const response = await this.client.get('/admin/logs', {
      params: filters,
    })
    const page = filters?.page ?? 1
    const perPage = filters?.per_page ?? 20
    const paged = toPaginated<RequestLog & { status_code?: number }>(response.data, page, perPage)
    // The gateway returns an HTTP status_code; the UI shows success, error or timeout.
    paged.data = paged.data.map((log) => ({ ...log, status: log.status ?? logStatus(log.status_code) }))
    return paged
  }

  // Spend analytics endpoints
  async getSpendAnalytics(startDate?: string, endDate?: string): Promise<SpendAnalytics> {
    const response = await this.client.get('/spend/analytics', {
      params: { start: startDate, end: endDate },
    })
    return unwrapSuccessPayload<SpendAnalytics>(response.data)
  }

  async getSpendTrend(days = 30): Promise<SpendAnalytics['trend']> {
    const end = new Date()
    const start = new Date(end.getTime() - days * 24 * 60 * 60 * 1000)
    const response = await this.client.get('/spend/trend', {
      params: { start: start.toISOString(), end: end.toISOString(), granularity: 'day' },
    })
    return unwrapSuccessPayload<SpendAnalytics['trend']>(response.data)
  }

  async getTopSpenders(limit = 10): Promise<TopSpender[]> {
    const response = await this.client.get('/spend/top-spenders', {
      params: { limit },
    })
    return unwrapSuccessPayload<TopSpender[]>(response.data)
  }

  // Budget endpoints
  async getBudgets(): Promise<Budget[]> {
    const response = await this.client.get('/admin/budgets')
    const paged = toPaginated<JsonMap>(response.data, 1, 100)
    return paged.data.map((budget) => normalizeBudget(budget))
  }

  async getBudgetStatus(id: string): Promise<BudgetStatus> {
    const response = await this.client.get(`/budget/status/${id}`)
    return unwrapSuccessPayload<BudgetStatus>(response.data)
  }

  async createBudget(data: Partial<Budget>): Promise<Budget> {
    const response = await this.client.post('/admin/budgets', data)
    return normalizeBudget(response.data)
  }

  async updateBudget(id: string, data: Partial<Budget>): Promise<Budget> {
    const response = await this.client.put(`/admin/budgets/${id}`, data)
    return normalizeBudget(response.data)
  }

  async deleteBudget(id: string): Promise<void> {
    await this.client.delete(`/admin/budgets/${id}`)
  }

  // Webhook endpoints
  async getWebhooks(): Promise<Webhook[]> {
    const response = await this.client.get('/admin/webhooks')
    const payload = unwrapSuccessPayload<unknown>(response.data)

    if (Array.isArray(payload)) {
      return payload.map((row) => normalizeWebhook(row))
    }
    if (isJsonMap(payload) && Array.isArray(payload.webhooks)) {
      return payload.webhooks.map((row) => normalizeWebhook(row))
    }
    if (isJsonMap(payload) && isJsonMap(payload.webhooks)) {
      return Object.entries(payload.webhooks).map(([id, config]) =>
        normalizeWebhook(config, id)
      )
    }
    return []
  }

  async getWebhook(id: string): Promise<Webhook> {
    const response = await this.client.get(`/admin/webhooks/${id}`)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (isJsonMap(payload) && isJsonMap(payload.webhook)) {
      return normalizeWebhook(payload.webhook, id)
    }
    return normalizeWebhook(payload, id)
  }

  async createWebhook(data: Partial<Webhook>): Promise<Webhook> {
    const requestBody = {
      url: data.url,
      secret: data.secret,
      events: (data.events ?? []).map((event) => toApiWebhookEvent(event)),
      headers: undefined,
      timeout_seconds: undefined,
      retry_count: undefined,
      retry_delay_seconds: undefined,
      active: data.is_active ?? true,
    }

    const response = await this.client.post('/admin/webhooks', requestBody)
    const payload = unwrapSuccessPayload<JsonMap>(response.data)
    const webhookId = payload.webhook_id ? String(payload.webhook_id) : undefined
    if (webhookId) {
      try {
        return await this.getWebhook(webhookId)
      } catch {
        return normalizeWebhook({ ...requestBody, id: webhookId, name: data.name }, webhookId)
      }
    }
    return normalizeWebhook({ ...requestBody, name: data.name })
  }

  async updateWebhook(id: string, data: Partial<Webhook>): Promise<Webhook> {
    const requestBody = {
      url: data.url,
      secret: data.secret,
      events: (data.events ?? []).map((event) => toApiWebhookEvent(event)),
      headers: undefined,
      timeout_seconds: undefined,
      retry_count: undefined,
      retry_delay_seconds: undefined,
      active: data.is_active ?? true,
    }
    await this.client.put(`/admin/webhooks/${id}`, requestBody)
    try {
      return await this.getWebhook(id)
    } catch {
      return normalizeWebhook({ ...requestBody, id, name: data.name }, id)
    }
  }

  async deleteWebhook(id: string): Promise<void> {
    await this.client.delete(`/admin/webhooks/${id}`)
  }

  async getWebhookDeliveries(webhookId: string): Promise<WebhookDelivery[]> {
    const response = await this.client.get(
      `/admin/webhooks/${webhookId}/deliveries`
    )
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) {
      return payload as WebhookDelivery[]
    }
    if (isJsonMap(payload) && Array.isArray(payload.deliveries)) {
      return payload.deliveries as WebhookDelivery[]
    }
    return []
  }

  async testWebhook(id: string): Promise<{ success: boolean; message: string }> {
    const response = await this.client.post(
      `/admin/webhooks/${id}/test`
    )
    return unwrapSuccessPayload<{ success: boolean; message: string }>(response.data)
  }

  // Organization endpoints
  async getOrganizations(): Promise<Organization[]> {
    const response = await this.client.get('/v1/organizations')
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) return payload as Organization[]
    if (isJsonMap(payload) && Array.isArray(payload.data)) return payload.data as Organization[]
    return []
  }

  async getOrganization(id: string): Promise<Organization> {
    const response = await this.client.get(`/v1/organizations/${id}`)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return (isJsonMap(payload) && payload.data ? payload.data : payload) as Organization
  }

  async createOrganization(data: CreateOrganizationRequest): Promise<Organization> {
    const response = await this.client.post('/v1/organizations', data)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return (isJsonMap(payload) && payload.data ? payload.data : payload) as Organization
  }

  async updateOrganization(id: string, data: UpdateOrganizationRequest): Promise<Organization> {
    const response = await this.client.patch(`/v1/organizations/${id}`, data)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return (isJsonMap(payload) && payload.data ? payload.data : payload) as Organization
  }

  async deleteOrganization(id: string): Promise<void> {
    await this.client.delete(`/v1/organizations/${id}`)
  }

  // Organization Member endpoints
  async getOrganizationMembers(orgId: string): Promise<OrganizationMember[]> {
    const response = await this.client.get(`/v1/organizations/${orgId}/members`)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) return payload.map((member) => normalizeOrganizationMember(member, orgId))
    if (isJsonMap(payload) && Array.isArray(payload.data)) {
      return payload.data.map((member) => normalizeOrganizationMember(member, orgId))
    }
    return []
  }

  async addOrganizationMember(orgId: string, data: AddMemberRequest): Promise<OrganizationMember> {
    const response = await this.client.post(`/v1/organizations/${orgId}/members`, data)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return normalizeOrganizationMember(payload, orgId)
  }

  async updateOrganizationMemberRole(orgId: string, userId: string, role: string): Promise<OrganizationMember> {
    const response = await this.client.patch(`/v1/organizations/${orgId}/members/${userId}`, { role })
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return normalizeOrganizationMember(payload, orgId)
  }

  async removeOrganizationMember(orgId: string, userId: string): Promise<void> {
    await this.client.delete(`/v1/organizations/${orgId}/members/${userId}`)
  }

  // Team endpoints
  async getOrganizationTeams(orgId: string): Promise<Team[]> {
    const response = await this.client.get(`/v1/organizations/${orgId}/teams`)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) return payload as Team[]
    if (isJsonMap(payload) && Array.isArray(payload.data)) return payload.data as Team[]
    return []
  }

  async getTeam(teamId: string): Promise<Team> {
    const response = await this.client.get(`/v1/teams/${teamId}`)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return (isJsonMap(payload) && payload.data ? payload.data : payload) as Team
  }

  async createTeam(orgId: string, data: CreateTeamRequest): Promise<Team> {
    const response = await this.client.post(`/v1/organizations/${orgId}/teams`, data)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return (isJsonMap(payload) && payload.data ? payload.data : payload) as Team
  }

  async updateTeam(teamId: string, data: UpdateTeamRequest): Promise<Team> {
    const response = await this.client.patch(`/v1/teams/${teamId}`, data)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return (isJsonMap(payload) && payload.data ? payload.data : payload) as Team
  }

  async deleteTeam(teamId: string): Promise<void> {
    await this.client.delete(`/v1/teams/${teamId}`)
  }

  // Team Member endpoints
  async getTeamMembers(teamId: string): Promise<TeamMember[]> {
    const response = await this.client.get(`/v1/teams/${teamId}/members`)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) return payload.map((member) => normalizeTeamMember(member, teamId))
    if (isJsonMap(payload) && Array.isArray(payload.data)) {
      return payload.data.map((member) => normalizeTeamMember(member, teamId))
    }
    return []
  }

  async addTeamMember(teamId: string, data: AddMemberRequest): Promise<TeamMember> {
    const response = await this.client.post(`/v1/teams/${teamId}/members`, data)
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return normalizeTeamMember(payload, teamId)
  }

  async updateTeamMemberRole(teamId: string, userId: string, role: string): Promise<TeamMember> {
    const response = await this.client.patch(`/v1/teams/${teamId}/members/${userId}`, { role })
    const payload = unwrapSuccessPayload<unknown>(response.data)
    return normalizeTeamMember(payload, teamId)
  }

  async removeTeamMember(teamId: string, userId: string): Promise<void> {
    await this.client.delete(`/v1/teams/${teamId}/members/${userId}`)
  }

  // Model endpoints
  async getModels(page = 1, perPage = 50): Promise<PaginatedResponse<Model>> {
    const response = await this.client.get('/admin/models', { params: { page, per_page: perPage } })
    return toPaginated<Model>(response.data, page, perPage)
  }

  async getModel(id: string): Promise<Model> {
    const response = await this.client.get(`/admin/models/${id}`)
    return unwrapSuccessPayload<Model>(response.data)
  }

  async createModel(data: CreateModelRequest): Promise<Model> {
    const response = await this.client.post('/admin/models', data)
    return unwrapSuccessPayload<Model>(response.data)
  }

  async updateModel(id: string, data: UpdateModelRequest): Promise<Model> {
    const response = await this.client.put(`/admin/models/${id}`, data)
    return unwrapSuccessPayload<Model>(response.data)
  }

  async deleteModel(id: string): Promise<void> {
    await this.client.delete(`/admin/models/${id}`)
  }

  async getModelHealth(): Promise<ModelHealth[]> {
    const response = await this.client.get('/admin/models/health')
    const payload = unwrapSuccessPayload<unknown>(response.data)
    if (Array.isArray(payload)) return payload as ModelHealth[]
    if (isJsonMap(payload) && Array.isArray(payload.data)) return payload.data as ModelHealth[]
    return []
  }

  async checkModelHealth(id: string): Promise<ModelHealth> {
    const response = await this.client.post(`/admin/models/${id}/health-check`)
    return unwrapSuccessPayload<ModelHealth>(response.data)
  }

  async syncModelPricing(): Promise<void> {
    await this.client.post('/admin/models/sync-pricing')
  }

  // Cache endpoints
  async getCacheStats(): Promise<CacheStats> {
    const response = await this.client.get('/admin/cache/stats')
    return unwrapSuccessPayload<CacheStats>(response.data)
  }

  async flushCache(): Promise<void> {
    await this.client.post('/admin/cache/flush')
  }

  async updateCacheConfig(config: CacheConfig): Promise<CacheConfig> {
    const response = await this.client.put('/admin/cache/config', config)
    return unwrapSuccessPayload<CacheConfig>(response.data)
  }

  // Batch endpoints
  async getBatches(page = 1, perPage = 20): Promise<PaginatedResponse<BatchJob>> {
    const response = await this.client.get('/v1/batches', { params: { page, per_page: perPage } })
    return toPaginated<BatchJob>(response.data, page, perPage)
  }

  async getBatch(id: string): Promise<BatchJob> {
    const response = await this.client.get(`/v1/batches/${id}`)
    return unwrapSuccessPayload<BatchJob>(response.data)
  }

  async createBatch(data: CreateBatchRequest): Promise<BatchJob> {
    const response = await this.client.post('/v1/batches', data)
    return unwrapSuccessPayload<BatchJob>(response.data)
  }

  async cancelBatch(id: string): Promise<BatchJob> {
    const response = await this.client.post(`/v1/batches/${id}/cancel`)
    return unwrapSuccessPayload<BatchJob>(response.data)
  }

  // Health endpoints
  async getHealth(): Promise<HealthStatus> {
    const response = await this.client.get('/health')
    return unwrapSuccessPayload<HealthStatus>(response.data)
  }

  async getReady(): Promise<{ ready: boolean; checks?: Record<string, boolean> }> {
    const response = await this.client.get('/ready')
    return unwrapSuccessPayload<{ ready: boolean; checks?: Record<string, boolean> }>(response.data)
  }

  // Chat completions (for playground)
  async chatCompletion(
    model: string,
    messages: { role: string; content: string }[],
    options?: {
      temperature?: number
      max_tokens?: number
      stream?: boolean
    }
  ): Promise<Response> {
    const response = await fetch(`${API_BASE_URL}/v1/chat/completions`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Authorization: `Bearer ${localStorage.getItem('token')}`,
      },
      body: JSON.stringify({
        model,
        messages,
        ...options,
      }),
    })
    return response
  }
}

export const api = new ApiService()
export default api
