<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useTeamsStore } from '@/stores/teams'
import { useOrganizationsStore } from '@/stores/organizations'
import { useUsersStore } from '@/stores/users'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UBadge, USpinner, UModal, USelect } from '@/components/base'
import { ArrowLeftIcon, PlusIcon, TrashIcon } from '@heroicons/vue/24/outline'
import type { AddMemberRequest } from '@/types'

const route = useRoute()
const router = useRouter()
const teamsStore = useTeamsStore()
const orgsStore = useOrganizationsStore()
const usersStore = useUsersStore()

const loading = ref(true)
const showAddMemberModal = ref(false)
const showRemoveMemberModal = ref(false)
const selectedMemberId = ref<string | null>(null)

const memberForm = ref<AddMemberRequest>({
  user_id: '',
  role: 'team_user',
})

const roleOptions = [
  { value: 'team_admin', label: 'Admin' },
  { value: 'team_user', label: 'User' },
]

onMounted(async () => {
  const teamId = route.params.id as string
  await teamsStore.fetchTeam(teamId)

  if (teamsStore.currentTeam) {
    await Promise.all([
      teamsStore.fetchMembers(teamId),
      orgsStore.fetchOrganization(teamsStore.currentTeam.organization_id),
      usersStore.fetchUsers(),
    ])
  }
  loading.value = false
})

function formatDate(date: string) {
  return new Date(date).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  })
}


function openAddMemberModal() {
  memberForm.value = { user_id: '', role: 'team_user' }
  showAddMemberModal.value = true
}

function openRemoveMemberModal(userId: string) {
  selectedMemberId.value = userId
  showRemoveMemberModal.value = true
}

function goBackToOrg() {
  if (teamsStore.currentTeam) {
    router.push({ name: 'organization-detail', params: { id: teamsStore.currentTeam.organization_id } })
  } else {
    router.push('/organizations')
  }
}

async function handleAddMember() {
  if (!teamsStore.currentTeam) return
  const result = await teamsStore.addMember(teamsStore.currentTeam.id, memberForm.value)
  if (result) {
    showAddMemberModal.value = false
  }
}

async function handleRemoveMember() {
  if (!teamsStore.currentTeam || !selectedMemberId.value) return
  const success = await teamsStore.removeMember(teamsStore.currentTeam.id, selectedMemberId.value)
  if (success) {
    showRemoveMemberModal.value = false
  }
}

async function handleRoleChange(userId: string, newRole: string) {
  if (!teamsStore.currentTeam) return
  await teamsStore.updateMemberRole(teamsStore.currentTeam.id, userId, newRole)
}

// Filter out users who are already members
const availableUsers = () => {
  const memberIds = new Set(teamsStore.members.map(m => m.user_id))
  return usersStore.users.filter(u => !memberIds.has(u.id))
}
</script>

<template>
  <div>
    <PageHeader
      :title="teamsStore.currentTeam?.name || 'Team'"
      :description="teamsStore.currentTeam?.description"
    >
      <template #actions>
        <UButton variant="secondary" @click="goBackToOrg">
          <ArrowLeftIcon class="h-5 w-5" />
          Back to Organization
        </UButton>
      </template>
    </PageHeader>

    <!-- Breadcrumb -->
    <nav v-if="orgsStore.currentOrganization" class="mb-6">
      <ol class="flex items-center gap-2 text-sm">
        <li>
          <router-link to="/organizations" class="text-slate-500 hover:text-slate-700 dark:hover:text-slate-300">
            Organizations
          </router-link>
        </li>
        <li class="text-slate-400">/</li>
        <li>
          <router-link
            :to="{ name: 'organization-detail', params: { id: orgsStore.currentOrganization.id } }"
            class="text-slate-500 hover:text-slate-700 dark:hover:text-slate-300"
          >
            {{ orgsStore.currentOrganization.name }}
          </router-link>
        </li>
        <li class="text-slate-400">/</li>
        <li class="text-slate-900 dark:text-white font-medium">
          {{ teamsStore.currentTeam?.name }}
        </li>
      </ol>
    </nav>

    <div v-if="loading" class="flex items-center justify-center py-12">
      <USpinner size="lg" />
    </div>

    <div v-else-if="teamsStore.currentTeam" class="space-y-6">
      <!-- Team Info -->
      <UCard>
        <template #header>
          <h3 class="text-lg font-semibold">Team Details</h3>
        </template>
        <dl class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Name</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ teamsStore.currentTeam.name }}
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Organization</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ orgsStore.currentOrganization?.name || '-' }}
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Status</dt>
            <dd class="mt-1">
              <UBadge
                :variant="teamsStore.currentTeam.is_active ? 'success' : 'danger'"
                dot
              >
                {{ teamsStore.currentTeam.is_active ? 'Active' : 'Inactive' }}
              </UBadge>
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Created</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ formatDate(teamsStore.currentTeam.created_at) }}
            </dd>
          </div>
          <div v-if="teamsStore.currentTeam.description" class="sm:col-span-2 lg:col-span-4">
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Description</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ teamsStore.currentTeam.description }}
            </dd>
          </div>
        </dl>
      </UCard>

      <!-- Members Section -->
      <UCard padding="none">
        <template #header>
          <div class="flex items-center justify-between px-6 py-4">
            <h3 class="text-lg font-semibold">Members ({{ teamsStore.members.length }})</h3>
            <UButton variant="primary" size="sm" @click="openAddMemberModal">
              <PlusIcon class="h-4 w-4" />
              Add Member
            </UButton>
          </div>
        </template>
        <div v-if="teamsStore.members.length" class="overflow-x-auto">
          <table class="w-full">
            <thead class="bg-slate-50 dark:bg-slate-800/50">
              <tr>
                <th class="table-header">User</th>
                <th class="table-header">Role</th>
                <th class="table-header">Joined</th>
                <th class="table-header text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="member in teamsStore.members" :key="member.id" class="table-row-hover">
                <td class="table-cell">
                  <div class="flex items-center gap-3">
                    <div class="flex h-8 w-8 items-center justify-center rounded-full bg-slate-100 dark:bg-slate-700">
                      <span class="text-xs font-medium">
                        {{ member.user.email.charAt(0).toUpperCase() }}
                      </span>
                    </div>
                    <div>
                      <p class="font-medium text-slate-900 dark:text-white">
                        {{ member.user.name || member.user.email }}
                      </p>
                      <p class="text-xs text-slate-500">{{ member.user.email }}</p>
                    </div>
                  </div>
                </td>
                <td class="table-cell">
                  <USelect
                    :model-value="member.role"
                    :options="roleOptions"
                    size="sm"
                    @update:model-value="(val) => handleRoleChange(member.user_id, String(val))"
                  />
                </td>
                <td class="table-cell text-slate-500">
                  {{ formatDate(member.joined_at) }}
                </td>
                <td class="table-cell">
                  <div class="flex justify-end">
                    <button
                      class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
                      @click="openRemoveMemberModal(member.user_id)"
                    >
                      <TrashIcon class="h-4 w-4" />
                    </button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <div v-else class="text-center py-8">
          <p class="text-slate-500 dark:text-slate-400">No members yet</p>
          <UButton variant="primary" size="sm" class="mt-2" @click="openAddMemberModal">
            Add your first member
          </UButton>
        </div>
      </UCard>
    </div>

    <div v-else class="text-center py-12">
      <p class="text-slate-500 dark:text-slate-400">Team not found</p>
      <UButton variant="primary" class="mt-4" @click="router.push('/organizations')">
        Back to Organizations
      </UButton>
    </div>

    <!-- Add Member Modal -->
    <UModal
      :open="showAddMemberModal"
      title="Add Team Member"
      size="md"
      @close="showAddMemberModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleAddMember">
        <USelect
          v-model="memberForm.user_id"
          label="User"
          :options="availableUsers().map(u => ({ value: u.id, label: `${u.username} (${u.email})` }))"
          placeholder="Select a user"
          required
        />
        <USelect
          v-model="memberForm.role"
          label="Role"
          :options="roleOptions"
          required
        />
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showAddMemberModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="teamsStore.loading"
          :disabled="!memberForm.user_id"
          @click="handleAddMember"
        >
          Add Member
        </UButton>
      </template>
    </UModal>

    <!-- Remove Member Confirmation Modal -->
    <UModal
      :open="showRemoveMemberModal"
      title="Remove Member"
      size="sm"
      @close="showRemoveMemberModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to remove this member from the team?
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showRemoveMemberModal = false">
          Cancel
        </UButton>
        <UButton
          variant="danger"
          :loading="teamsStore.loading"
          @click="handleRemoveMember"
        >
          Remove
        </UButton>
      </template>
    </UModal>
  </div>
</template>
