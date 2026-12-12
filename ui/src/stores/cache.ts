import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import api from '@/services/api'
import type { CacheStats, CacheConfig } from '@/types'

export const useCacheStore = defineStore('cache', () => {
  const stats = ref<CacheStats | null>(null)
  const config = ref<CacheConfig | null>(null)
  const loading = ref(false)
  const error = ref<string | null>(null)
  const isFlushing = ref(false)

  const isEnabled = computed(() => stats.value?.enabled ?? false)
  const hitRate = computed(() => {
    if (!stats.value) return 0
    const total = stats.value.hit_count + stats.value.miss_count
    if (total === 0) return 0
    return (stats.value.hit_count / total) * 100
  })

  const formattedSize = computed(() => {
    if (!stats.value) return '0 B'
    const bytes = stats.value.total_size_bytes
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
  })

  async function fetchStats() {
    loading.value = true
    error.value = null
    try {
      stats.value = await api.getCacheStats()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch cache stats'
      return false
    } finally {
      loading.value = false
    }
  }

  async function flushCache() {
    isFlushing.value = true
    error.value = null
    try {
      await api.flushCache()
      await fetchStats()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to flush cache'
      return false
    } finally {
      isFlushing.value = false
    }
  }

  async function updateConfig(newConfig: CacheConfig) {
    loading.value = true
    error.value = null
    try {
      config.value = await api.updateCacheConfig(newConfig)
      await fetchStats()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update cache config'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    stats,
    config,
    loading,
    error,
    isFlushing,
    isEnabled,
    hitRate,
    formattedSize,
    fetchStats,
    flushCache,
    updateConfig,
    clearError,
  }
})
