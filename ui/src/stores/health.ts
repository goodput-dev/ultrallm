import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import api from '@/services/api'
import type { HealthStatus, ProviderHealth, ModelHealth } from '@/types'

export const useHealthStore = defineStore('health', () => {
  const systemHealth = ref<HealthStatus | null>(null)
  const modelHealth = ref<ModelHealth[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)
  const lastRefresh = ref<Date | null>(null)
  const autoRefreshEnabled = ref(false)
  const autoRefreshInterval = ref<ReturnType<typeof setInterval> | null>(null)

  const isHealthy = computed(() => systemHealth.value?.status === 'healthy')
  const isDegraded = computed(() => systemHealth.value?.status === 'degraded')
  const isUnhealthy = computed(() => systemHealth.value?.status === 'unhealthy')

  const healthyProviders = computed(() =>
    systemHealth.value?.providers.filter((p) => p.status === 'healthy') || []
  )
  const unhealthyProviders = computed(() =>
    systemHealth.value?.providers.filter((p) => p.status === 'unhealthy') || []
  )
  const degradedProviders = computed(() =>
    systemHealth.value?.providers.filter((p) => p.status === 'degraded') || []
  )

  const healthyModels = computed(() =>
    modelHealth.value.filter((m) => m.status === 'healthy')
  )
  const unhealthyModels = computed(() =>
    modelHealth.value.filter((m) => m.status === 'unhealthy')
  )
  const degradedModels = computed(() =>
    modelHealth.value.filter((m) => m.status === 'degraded')
  )

  const uptimeFormatted = computed(() => {
    const seconds = systemHealth.value?.uptime_seconds
    // Older servers sent no uptime_seconds; never render NaN.
    if (typeof seconds !== 'number' || !Number.isFinite(seconds) || seconds < 0) return 'N/A'
    const days = Math.floor(seconds / 86400)
    const hours = Math.floor((seconds % 86400) / 3600)
    const minutes = Math.floor((seconds % 3600) / 60)
    if (days > 0) return `${days}d ${hours}h ${minutes}m`
    if (hours > 0) return `${hours}h ${minutes}m`
    if (minutes > 0) return `${minutes}m`
    return `${Math.floor(seconds)}s`
  })

  const averageLatency = computed(() => {
    const latencies = modelHealth.value
      .filter((m) => m.latency_ms !== undefined)
      .map((m) => m.latency_ms as number)
    if (latencies.length === 0) return null
    return Math.round(latencies.reduce((a, b) => a + b, 0) / latencies.length)
  })

  async function fetchSystemHealth() {
    loading.value = true
    error.value = null
    try {
      // /health has no database field; /ready reports the database check.
      const [health, ready] = await Promise.all([
        api.getHealth(),
        api.getReady().catch(() => null),
      ])
      const dbCheck = ready?.checks?.database
      systemHealth.value = {
        ...health,
        providers: health.providers ?? [],
        database:
          health.database ?? (dbCheck === undefined ? undefined : dbCheck ? 'connected' : 'disconnected'),
      } as HealthStatus
      lastRefresh.value = new Date()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch system health'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchModelHealth() {
    loading.value = true
    error.value = null
    try {
      modelHealth.value = await api.getModelHealth()
      lastRefresh.value = new Date()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch model health'
      return false
    } finally {
      loading.value = false
    }
  }

  async function checkModelHealth(id: string) {
    try {
      const health = await api.checkModelHealth(id)
      const index = modelHealth.value.findIndex((h) => h.model_id === id)
      if (index !== -1) {
        modelHealth.value[index] = health
      } else {
        modelHealth.value.push(health)
      }
      return health
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to check model health'
      return null
    }
  }

  async function refreshAll() {
    loading.value = true
    error.value = null
    try {
      await Promise.all([fetchSystemHealth(), fetchModelHealth()])
      lastRefresh.value = new Date()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to refresh health data'
      return false
    } finally {
      loading.value = false
    }
  }

  function startAutoRefresh(intervalMs = 30000) {
    stopAutoRefresh()
    autoRefreshEnabled.value = true
    autoRefreshInterval.value = setInterval(() => {
      refreshAll()
    }, intervalMs)
  }

  function stopAutoRefresh() {
    autoRefreshEnabled.value = false
    if (autoRefreshInterval.value) {
      clearInterval(autoRefreshInterval.value)
      autoRefreshInterval.value = null
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    systemHealth,
    modelHealth,
    loading,
    error,
    lastRefresh,
    autoRefreshEnabled,
    isHealthy,
    isDegraded,
    isUnhealthy,
    healthyProviders,
    unhealthyProviders,
    degradedProviders,
    healthyModels,
    unhealthyModels,
    degradedModels,
    uptimeFormatted,
    averageLatency,
    fetchSystemHealth,
    fetchModelHealth,
    checkModelHealth,
    refreshAll,
    startAutoRefresh,
    stopAutoRefresh,
    clearError,
  }
})
