import { defineStore } from 'pinia'
import { ref } from 'vue'
import api from '@/services/api'
import type {
  Team,
  TeamMember,
  CreateTeamRequest,
  UpdateTeamRequest,
  AddMemberRequest,
} from '@/types'

export const useTeamsStore = defineStore('teams', () => {
  const teams = ref<Team[]>([])
  const currentTeam = ref<Team | null>(null)
  const members = ref<TeamMember[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)

  async function fetchTeams(orgId: string) {
    loading.value = true
    error.value = null
    try {
      teams.value = await api.getOrganizationTeams(orgId)
      return teams.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch teams'
      return []
    } finally {
      loading.value = false
    }
  }

  async function fetchTeam(teamId: string) {
    loading.value = true
    error.value = null
    try {
      currentTeam.value = await api.getTeam(teamId)
      return currentTeam.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch team'
      return null
    } finally {
      loading.value = false
    }
  }

  async function createTeam(orgId: string, data: CreateTeamRequest) {
    loading.value = true
    error.value = null
    try {
      const newTeam = await api.createTeam(orgId, data)
      teams.value.unshift(newTeam)
      return newTeam
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to create team'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateTeam(teamId: string, data: UpdateTeamRequest) {
    loading.value = true
    error.value = null
    try {
      const updatedTeam = await api.updateTeam(teamId, data)
      const index = teams.value.findIndex((t) => t.id === teamId)
      if (index !== -1) {
        teams.value[index] = updatedTeam
      }
      if (currentTeam.value?.id === teamId) {
        currentTeam.value = updatedTeam
      }
      return updatedTeam
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update team'
      return null
    } finally {
      loading.value = false
    }
  }

  async function deleteTeam(teamId: string) {
    loading.value = true
    error.value = null
    try {
      await api.deleteTeam(teamId)
      teams.value = teams.value.filter((t) => t.id !== teamId)
      if (currentTeam.value?.id === teamId) {
        currentTeam.value = null
      }
      return true
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to delete team'
      return false
    } finally {
      loading.value = false
    }
  }

  // Member management
  async function fetchMembers(teamId: string) {
    loading.value = true
    error.value = null
    try {
      members.value = await api.getTeamMembers(teamId)
      return members.value
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to fetch members'
      return []
    } finally {
      loading.value = false
    }
  }

  async function addMember(teamId: string, data: AddMemberRequest) {
    loading.value = true
    error.value = null
    try {
      const newMember = await api.addTeamMember(teamId, data)
      await fetchMembers(teamId)
      return newMember
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to add member'
      return null
    } finally {
      loading.value = false
    }
  }

  async function updateMemberRole(teamId: string, userId: string, role: string) {
    loading.value = true
    error.value = null
    try {
      const updatedMember = await api.updateTeamMemberRole(teamId, userId, role)
      await fetchMembers(teamId)
      return updatedMember
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Failed to update member role'
      return null
    } finally {
      loading.value = false
    }
  }

  async function removeMember(teamId: string, userId: string) {
    loading.value = true
    error.value = null
    try {
      await api.removeTeamMember(teamId, userId)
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
    currentTeam.value = null
    members.value = []
  }

  function clearTeams() {
    teams.value = []
  }

  return {
    teams,
    currentTeam,
    members,
    loading,
    error,
    fetchTeams,
    fetchTeam,
    createTeam,
    updateTeam,
    deleteTeam,
    fetchMembers,
    addMember,
    updateMemberRole,
    removeMember,
    clearError,
    clearCurrent,
    clearTeams,
  }
})
