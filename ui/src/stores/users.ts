import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import api from '@/services/api'
import type { User, CreateUserRequest, UpdateUserRequest } from '@/types'

export const useUsersStore = defineStore('users', () => {
  const users = ref<User[]>([])
  const currentUser = ref<User | null>(null)
  const loading = ref(false)
  const error = ref<string | null>(null)
  const totalUsers = ref(0)
  const currentPage = ref(1)
  const perPage = ref(20)

  const totalPages = computed(() => Math.ceil(totalUsers.value / perPage.value))

  async function fetchUsers(page = 1) {
    loading.value = true
    error.value = null
    try {
      const response = await api.getUsers(page, perPage.value)
      users.value = response.data
      totalUsers.value = response.total
      currentPage.value = response.page
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch users'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchUser(id: string) {
    loading.value = true
    error.value = null
    try {
      currentUser.value = await api.getUser(id)
      return currentUser.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch user'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createUser(data: CreateUserRequest) {
    loading.value = true
    error.value = null
    try {
      const newUser = await api.createUser(data)
      users.value.unshift(newUser)
      totalUsers.value++
      return newUser
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create user'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateUser(id: string, data: UpdateUserRequest) {
    loading.value = true
    error.value = null
    try {
      const updatedUser = await api.updateUser(id, data)
      const index = users.value.findIndex((u) => u.id === id)
      if (index !== -1) {
        users.value[index] = updatedUser
      }
      if (currentUser.value?.id === id) {
        currentUser.value = updatedUser
      }
      return updatedUser
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update user'
      return null
    } finally {
      loading.value = false
    }
  }

  async function deleteUser(id: string) {
    loading.value = true
    error.value = null
    try {
      await api.deleteUser(id)
      users.value = users.value.filter((u) => u.id !== id)
      totalUsers.value--
      if (currentUser.value?.id === id) {
        currentUser.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to delete user'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  return {
    users,
    currentUser,
    loading,
    error,
    totalUsers,
    currentPage,
    perPage,
    totalPages,
    fetchUsers,
    fetchUser,
    createUser,
    updateUser,
    deleteUser,
    clearError,
  }
})
