import { defineStore } from 'pinia'
import { ref } from 'vue'
import api from '@/services/api'
import type { Webhook, WebhookDelivery } from '@/types'

export const useWebhooksStore = defineStore('webhooks', () => {
  const webhooks = ref<Webhook[]>([])
  const currentWebhook = ref<Webhook | null>(null)
  const deliveries = ref<WebhookDelivery[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)

  async function fetchWebhooks() {
    loading.value = true
    error.value = null
    try {
      webhooks.value = await api.getWebhooks()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch webhooks'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchWebhook(id: string) {
    loading.value = true
    error.value = null
    try {
      currentWebhook.value = await api.getWebhook(id)
      return currentWebhook.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch webhook'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createWebhook(data: Partial<Webhook>) {
    loading.value = true
    error.value = null
    try {
      const newWebhook = await api.createWebhook(data)
      webhooks.value.unshift(newWebhook)
      return newWebhook
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create webhook'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateWebhook(id: string, data: Partial<Webhook>) {
    loading.value = true
    error.value = null
    try {
      const updatedWebhook = await api.updateWebhook(id, data)
      const index = webhooks.value.findIndex((w) => w.id === id)
      if (index !== -1) {
        webhooks.value[index] = updatedWebhook
      }
      if (currentWebhook.value?.id === id) {
        currentWebhook.value = updatedWebhook
      }
      return updatedWebhook
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update webhook'
      return null
    } finally {
      loading.value = false
    }
  }

  async function deleteWebhook(id: string) {
    loading.value = true
    error.value = null
    try {
      await api.deleteWebhook(id)
      webhooks.value = webhooks.value.filter((w) => w.id !== id)
      if (currentWebhook.value?.id === id) {
        currentWebhook.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to delete webhook'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchDeliveries(webhookId: string) {
    loading.value = true
    error.value = null
    try {
      deliveries.value = await api.getWebhookDeliveries(webhookId)
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch deliveries'
      return false
    } finally {
      loading.value = false
    }
  }

  async function testWebhook(id: string) {
    loading.value = true
    error.value = null
    try {
      const result = await api.testWebhook(id)
      return result
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to test webhook'
      return { success: false, message: error.value }
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    webhooks,
    currentWebhook,
    deliveries,
    loading,
    error,
    fetchWebhooks,
    fetchWebhook,
    createWebhook,
    updateWebhook,
    deleteWebhook,
    fetchDeliveries,
    testWebhook,
    clearError,
  }
})
