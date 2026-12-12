import { defineStore } from 'pinia'
import { ref } from 'vue'
import api from '@/services/api'
import type { Budget } from '@/types'

export const useBudgetsStore = defineStore('budgets', () => {
  const budgets = ref<Budget[]>([])
  const currentBudget = ref<Budget | null>(null)
  const loading = ref(false)
  const error = ref<string | null>(null)

  async function fetchBudgets() {
    loading.value = true
    error.value = null
    try {
      budgets.value = await api.getBudgets()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch budgets'
      return false
    } finally {
      loading.value = false
    }
  }

  async function createBudget(data: Partial<Budget>) {
    loading.value = true
    error.value = null
    try {
      const newBudget = await api.createBudget(data)
      budgets.value.unshift(newBudget)
      return newBudget
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create budget'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateBudget(id: string, data: Partial<Budget>) {
    loading.value = true
    error.value = null
    try {
      const updatedBudget = await api.updateBudget(id, data)
      const index = budgets.value.findIndex((b) => b.id === id)
      if (index !== -1) {
        budgets.value[index] = updatedBudget
      }
      if (currentBudget.value?.id === id) {
        currentBudget.value = updatedBudget
      }
      return updatedBudget
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update budget'
      return null
    } finally {
      loading.value = false
    }
  }

  async function deleteBudget(id: string) {
    loading.value = true
    error.value = null
    try {
      await api.deleteBudget(id)
      budgets.value = budgets.value.filter((b) => b.id !== id)
      if (currentBudget.value?.id === id) {
        currentBudget.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to delete budget'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    budgets,
    currentBudget,
    loading,
    error,
    fetchBudgets,
    createBudget,
    updateBudget,
    deleteBudget,
    clearError,
  }
})
