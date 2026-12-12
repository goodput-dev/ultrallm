import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import api from '@/services/api'
import type { BatchJob, CreateBatchRequest } from '@/types'

export const useBatchesStore = defineStore('batches', () => {
  const batches = ref<BatchJob[]>([])
  const currentBatch = ref<BatchJob | null>(null)
  const loading = ref(false)
  const error = ref<string | null>(null)
  const totalBatches = ref(0)
  const currentPage = ref(1)
  const perPage = ref(20)

  const totalPages = computed(() => Math.ceil(totalBatches.value / perPage.value))

  const pendingBatches = computed(() =>
    batches.value.filter((b) => b.status === 'validating' || b.status === 'in_progress')
  )
  const completedBatches = computed(() =>
    batches.value.filter((b) => b.status === 'completed')
  )
  const failedBatches = computed(() =>
    batches.value.filter((b) => b.status === 'failed' || b.status === 'expired' || b.status === 'cancelled')
  )

  async function fetchBatches(page = 1) {
    loading.value = true
    error.value = null
    try {
      const response = await api.getBatches(page, perPage.value)
      batches.value = response.data
      totalBatches.value = response.total
      currentPage.value = response.page
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch batches'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchBatch(id: string) {
    loading.value = true
    error.value = null
    try {
      currentBatch.value = await api.getBatch(id)
      return currentBatch.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch batch'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createBatch(data: CreateBatchRequest) {
    loading.value = true
    error.value = null
    try {
      const newBatch = await api.createBatch(data)
      batches.value.unshift(newBatch)
      totalBatches.value++
      return newBatch
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create batch'
      return null
    } finally {
      loading.value = false
    }
  }

  async function cancelBatch(id: string) {
    loading.value = true
    error.value = null
    try {
      const updatedBatch = await api.cancelBatch(id)
      const index = batches.value.findIndex((b) => b.id === id)
      if (index !== -1) {
        batches.value[index] = updatedBatch
      }
      if (currentBatch.value?.id === id) {
        currentBatch.value = updatedBatch
      }
      return updatedBatch
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to cancel batch'
      return null
    } finally {
      loading.value = false
    }
  }

  async function refreshBatch(id: string) {
    try {
      const updatedBatch = await api.getBatch(id)
      const index = batches.value.findIndex((b) => b.id === id)
      if (index !== -1) {
        batches.value[index] = updatedBatch
      }
      if (currentBatch.value?.id === id) {
        currentBatch.value = updatedBatch
      }
      return updatedBatch
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to refresh batch'
      return null
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    batches,
    currentBatch,
    loading,
    error,
    totalBatches,
    currentPage,
    perPage,
    totalPages,
    pendingBatches,
    completedBatches,
    failedBatches,
    fetchBatches,
    fetchBatch,
    createBatch,
    cancelBatch,
    refreshBatch,
    clearError,
  }
})
