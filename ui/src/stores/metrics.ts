import { defineStore } from 'pinia'
import { ref } from 'vue'
import api from '@/services/api'
import type { MetricsSummary, RequestLog, RequestLogFilters, SpendAnalytics, TopSpender } from '@/types'

export const useMetricsStore = defineStore('metrics', () => {
  const summary = ref<MetricsSummary | null>(null)
  const logs = ref<RequestLog[]>([])
  const spendAnalytics = ref<SpendAnalytics | null>(null)
  const topSpenders = ref<TopSpender[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)
  const totalLogs = ref(0)
  const currentPage = ref(1)

  async function fetchSummary() {
    loading.value = true
    error.value = null
    try {
      summary.value = await api.getMetrics()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch metrics'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchLogs(filters?: RequestLogFilters) {
    loading.value = true
    error.value = null
    try {
      const response = await api.getRequestLogs(filters)
      logs.value = response.data
      totalLogs.value = response.total
      currentPage.value = response.page
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch logs'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchSpendAnalytics(startDate?: string, endDate?: string) {
    loading.value = true
    error.value = null
    try {
      spendAnalytics.value = await api.getSpendAnalytics(startDate, endDate)
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch spend analytics'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchTopSpenders(limit = 10) {
    loading.value = true
    error.value = null
    try {
      topSpenders.value = await api.getTopSpenders(limit)
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch top spenders'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    summary,
    logs,
    spendAnalytics,
    topSpenders,
    loading,
    error,
    totalLogs,
    currentPage,
    fetchSummary,
    fetchLogs,
    fetchSpendAnalytics,
    fetchTopSpenders,
    clearError,
  }
})
