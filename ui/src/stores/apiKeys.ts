import { defineStore } from 'pinia'
import { ref } from 'vue'
import api from '@/services/api'
import type { ApiKey, CreateApiKeyRequest } from '@/types'

export const useApiKeysStore = defineStore('apiKeys', () => {
  const apiKeys = ref<ApiKey[]>([])
  const currentKey = ref<ApiKey | null>(null)
  const lastCreatedKey = ref<string | null>(null)
  const loading = ref(false)
  const error = ref<string | null>(null)

  async function fetchApiKeys(userId?: string) {
    loading.value = true
    error.value = null
    try {
      apiKeys.value = await api.getApiKeys(userId)
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch API keys'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchApiKey(id: string) {
    loading.value = true
    error.value = null
    try {
      currentKey.value = await api.getApiKey(id)
      return currentKey.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch API key'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createApiKey(data: CreateApiKeyRequest) {
    loading.value = true
    error.value = null
    try {
      const response = await api.createApiKey(data)
      apiKeys.value.unshift(response.key_info)
      lastCreatedKey.value = response.api_key
      return response
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create API key'
      return null
    } finally {
      loading.value = false
    }
  }

  async function revokeApiKey(id: string) {
    loading.value = true
    error.value = null
    try {
      await api.revokeApiKey(id)
      apiKeys.value = apiKeys.value.filter((k) => k.id !== id)
      if (currentKey.value?.id === id) {
        currentKey.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to revoke API key'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearLastCreatedKey() {
    lastCreatedKey.value = null
  }

  function clearError() {
    error.value = null
  }

  return {
    apiKeys,
    currentKey,
    lastCreatedKey,
    loading,
    error,
    fetchApiKeys,
    fetchApiKey,
    createApiKey,
    revokeApiKey,
    clearLastCreatedKey,
    clearError,
  }
})
