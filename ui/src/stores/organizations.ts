import { defineStore } from 'pinia'
import { ref } from 'vue'
import api from '@/services/api'
import type {
  Organization,
  OrganizationMember,
  CreateOrganizationRequest,
  UpdateOrganizationRequest,
  AddMemberRequest,
} from '@/types'

export const useOrganizationsStore = defineStore('organizations', () => {
  const organizations = ref<Organization[]>([])
  const currentOrganization = ref<Organization | null>(null)
  const members = ref<OrganizationMember[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)

  async function fetchOrganizations() {
    loading.value = true
    error.value = null
    try {
      organizations.value = await api.getOrganizations()
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch organizations'
      return false
    } finally {
      loading.value = false
    }
  }

  async function fetchOrganization(id: string) {
    loading.value = true
    error.value = null
    try {
      currentOrganization.value = await api.getOrganization(id)
      return currentOrganization.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch organization'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createOrganization(data: CreateOrganizationRequest) {
    loading.value = true
    error.value = null
    try {
      const newOrg = await api.createOrganization(data)
      organizations.value.unshift(newOrg)
      return newOrg
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create organization'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateOrganization(id: string, data: UpdateOrganizationRequest) {
    loading.value = true
    error.value = null
    try {
      const updatedOrg = await api.updateOrganization(id, data)
      const index = organizations.value.findIndex((o) => o.id === id)
      if (index !== -1) {
        organizations.value[index] = updatedOrg
      }
      if (currentOrganization.value?.id === id) {
        currentOrganization.value = updatedOrg
      }
      return updatedOrg
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update organization'
      return null
    } finally {
      loading.value = false
    }
  }

  async function deleteOrganization(id: string) {
    loading.value = true
    error.value = null
    try {
      await api.deleteOrganization(id)
      organizations.value = organizations.value.filter((o) => o.id !== id)
      if (currentOrganization.value?.id === id) {
        currentOrganization.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to delete organization'
      return false
    } finally {
      loading.value = false
    }
  }

  // Member management
  async function fetchMembers(orgId: string) {
    loading.value = true
    error.value = null
    try {
      members.value = await api.getOrganizationMembers(orgId)
      return members.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch members'
      return []
    } finally {
      loading.value = false
    }
  }

  async function addMember(orgId: string, data: AddMemberRequest) {
    loading.value = true
    error.value = null
    try {
      const newMember = await api.addOrganizationMember(orgId, data)
      await fetchMembers(orgId)
      return newMember
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to add member'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateMemberRole(orgId: string, userId: string, role: string) {
    loading.value = true
    error.value = null
    try {
      const updatedMember = await api.updateOrganizationMemberRole(orgId, userId, role)
      await fetchMembers(orgId)
      return updatedMember
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update member role'
      return null
    } finally {
      loading.value = false
    }
  }

  async function removeMember(orgId: string, userId: string) {
    loading.value = true
    error.value = null
    try {
      await api.removeOrganizationMember(orgId, userId)
      members.value = members.value.filter((m) => m.user_id !== userId)
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to remove member'
      return false
    } finally {
      loading.value = false
    }
  }

  function clearError() {
    error.value = null
  }

  function clearCurrent() {
    currentOrganization.value = null
    members.value = []
  }

  return {
    organizations,
    currentOrganization,
    members,
    loading,
    error,
    fetchOrganizations,
    fetchOrganization,
    createOrganization,
    updateOrganization,
    deleteOrganization,
    fetchMembers,
    addMember,
    updateMemberRole,
    removeMember,
    clearError,
    clearCurrent,
  }
})
