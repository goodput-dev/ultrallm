import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import api from '@/services/api'
import type { Model, ModelHealth, CreateModelRequest, UpdateModelRequest } from '@/types'

export const useModelsStore = defineStore('models', () => {
  const models = ref<Model[]>([])
  const currentModel = ref<Model | null>(null)
  const modelHealth = ref<ModelHealth[]>([])
  const loading = ref(false)
  const healthLoading = ref(false)
  const error = ref<string | null>(null)
  const totalModels = ref(0)
  const currentPage = ref(1)
  const perPage = ref(50)

  const totalPages = computed(() => Math.ceil(totalModels.value / perPage.value))

  const activeModels = computed(() => models.value.filter((m) => m.is_active))
  const inactiveModels = computed(() => models.value.filter((m) => !m.is_active))

  const modelsByProvider = computed(() => {
    const grouped: Record<string, Model[]> = {}
    for (const model of models.value) {
      if (!grouped[model.provider]) {
        grouped[model.provider] = []
      }
      grouped[model.provider].push(model)
    }
    return grouped
  })

  const providers = computed(() => [...new Set(models.value.map((m) => m.provider))])

  const healthyModels = computed(() => modelHealth.value.filter((h) => h.status === 'healthy'))
  const unhealthyModels = computed(() => modelHealth.value.filter((h) => h.status === 'unhealthy'))

  async function fetchModels(page = 1) {
    loading.value = true
    error.value = null
    try {
      const response = await api.getModels(page, perPage.value)
      models.value = response.data
      totalModels.value = response.total
      currentPage.value = response.page
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch models'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchModel(id: string) {
    loading.value = true
    error.value = null
    try {
      currentModel.value = await api.getModel(id)
      return currentModel.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch model'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createModel(data: CreateModelRequest) {
    loading.value = true
    error.value = null
    try {
      const newModel = await api.createModel(data)
      models.value.unshift(newModel)
      totalModels.value++
      return newModel
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create model'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateModel(id: string, data: UpdateModelRequest) {
    loading.value = true
    error.value = null
    try {
      const updatedModel = await api.updateModel(id, data)
      const index = models.value.findIndex((m) => m.id === id)
      if (index !== -1) {
        models.value[index] = updatedModel
      }
      if (currentModel.value?.id === id) {
        currentModel.value = updatedModel
      }
      return updatedModel
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update model'
      return null
    } finally {
      loading.value = false
    }
  }

  async function deleteModel(id: string) {
    loading.value = true
    error.value = null
    try {
      await api.deleteModel(id)
      models.value = models.value.filter((m) => m.id !== id)
      totalModels.value--
      if (currentModel.value?.id === id) {
        currentModel.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to delete model'
      return false
    } finally {
      loading.value = false
    }
  }

  async function toggleModelActive(id: string) {
    const model = models.value.find((m) => m.id === id)
    if (!model) return false
    return updateModel(id, { is_active: !model.is_active })
  }

  async function fetchModelHealth() {
    healthLoading.value = true
    try {
      modelHealth.value = await api.getModelHealth()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch model health'
      return false
    } finally {
      healthLoading.value = false
    }
  }

  async function checkModelHealth(id: string) {
    healthLoading.value = true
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
    } finally {
      healthLoading.value = false
    }
  }

  async function syncPricing() {
    loading.value = true
    error.value = null
    try {
      await api.syncModelPricing()
      await fetchModels(currentPage.value)
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to sync pricing'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    models,
    currentModel,
    modelHealth,
    loading,
    healthLoading,
    error,
    totalModels,
    currentPage,
    perPage,
    totalPages,
    activeModels,
    inactiveModels,
    modelsByProvider,
    providers,
    healthyModels,
    unhealthyModels,
    fetchModels,
    fetchModel,
    createModel,
    updateModel,
    deleteModel,
    toggleModelActive,
    fetchModelHealth,
    checkModelHealth,
    syncPricing,
    clearError,
  }
})
