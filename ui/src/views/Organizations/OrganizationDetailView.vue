<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useOrganizationsStore } from '@/stores/organizations'
import { useTeamsStore } from '@/stores/teams'
import { useUsersStore } from '@/stores/users'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UBadge, USpinner, UModal, UInput, USelect } from '@/components/base'
import { ArrowLeftIcon, PlusIcon, TrashIcon, UserGroupIcon } from '@heroicons/vue/24/outline'
import type { Team, CreateTeamRequest, AddMemberRequest } from '@/types'

const route = useRoute()
const router = useRouter()
const orgsStore = useOrganizationsStore()
const teamsStore = useTeamsStore()
const usersStore = useUsersStore()

const loading = ref(true)
const showAddMemberModal = ref(false)
const showCreateTeamModal = ref(false)
const showRemoveMemberModal = ref(false)
const selectedMemberId = ref<string | null>(null)

const memberForm = ref<AddMemberRequest>({
  user_id: '',
  role: 'org_member',
})

const teamForm = ref<CreateTeamRequest>({
  name: '',
  description: '',
})

const roleOptions = [
  { value: 'org_admin', label: 'Admin' },
  { value: 'org_member', label: 'Member' },
  { value: 'org_billing_admin', label: 'Billing Admin' },
]

onMounted(async () => {
  const orgId = route.params.id as string
  await Promise.all([
    orgsStore.fetchOrganization(orgId),
    orgsStore.fetchMembers(orgId),
    teamsStore.fetchTeams(orgId),
    usersStore.fetchUsers(),
  ])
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
  memberForm.value = { user_id: '', role: 'org_member' }
  showAddMemberModal.value = true
}

function openCreateTeamModal() {
  teamForm.value = { name: '', description: '' }
  showCreateTeamModal.value = true
}

function openRemoveMemberModal(userId: string) {
  selectedMemberId.value = userId
  showRemoveMemberModal.value = true
}

function viewTeam(team: Team) {
  router.push({ name: 'team-detail', params: { id: team.id } })
}

async function handleAddMember() {
  if (!orgsStore.currentOrganization) return
  const result = await orgsStore.addMember(orgsStore.currentOrganization.id, memberForm.value)
  if (result) {
    showAddMemberModal.value = false
  }
}

async function handleCreateTeam() {
  if (!orgsStore.currentOrganization) return
  const result = await teamsStore.createTeam(orgsStore.currentOrganization.id, teamForm.value)
  if (result) {
    showCreateTeamModal.value = false
  }
}

async function handleRemoveMember() {
  if (!orgsStore.currentOrganization || !selectedMemberId.value) return
  const success = await orgsStore.removeMember(orgsStore.currentOrganization.id, selectedMemberId.value)
  if (success) {
    showRemoveMemberModal.value = false
  }
}

async function handleRoleChange(userId: string, newRole: string) {
  if (!orgsStore.currentOrganization) return
  await orgsStore.updateMemberRole(orgsStore.currentOrganization.id, userId, newRole)
}

// Filter out users who are already members
const availableUsers = () => {
  const memberIds = new Set(orgsStore.members.map(m => m.user_id))
  return usersStore.users.filter(u => !memberIds.has(u.id))
}
</script>

<template>
  <div>
    <PageHeader
      :title="orgsStore.currentOrganization?.name || 'Organization'"
      :description="orgsStore.currentOrganization?.description || orgsStore.currentOrganization?.slug"
    >
      <template #actions>
        <UButton variant="secondary" @click="router.push('/organizations')">
          <ArrowLeftIcon class="h-5 w-5" />
          Back
        </UButton>
      </template>
    </PageHeader>

    <div v-if="loading" class="flex items-center justify-center py-12">
      <USpinner size="lg" />
    </div>

    <div v-else-if="orgsStore.currentOrganization" class="space-y-6">
      <!-- Organization Info -->
      <UCard>
        <template #header>
          <h3 class="text-lg font-semibold">Organization Details</h3>
        </template>
        <dl class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Name</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ orgsStore.currentOrganization.name }}
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Slug</dt>
            <dd class="mt-1">
              <code class="px-2 py-1 bg-slate-100 dark:bg-slate-700 rounded text-sm">
                {{ orgsStore.currentOrganization.slug }}
              </code>
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Status</dt>
            <dd class="mt-1">
              <UBadge
                :variant="orgsStore.currentOrganization.is_active ? 'success' : 'danger'"
                dot
              >
                {{ orgsStore.currentOrganization.is_active ? 'Active' : 'Inactive' }}
              </UBadge>
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Created</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ formatDate(orgsStore.currentOrganization.created_at) }}
            </dd>
          </div>
        </dl>
      </UCard>

      <!-- Members Section -->
      <UCard padding="none">
        <template #header>
          <div class="flex items-center justify-between px-6 py-4">
            <h3 class="text-lg font-semibold">Members ({{ orgsStore.members.length }})</h3>
            <UButton variant="primary" size="sm" @click="openAddMemberModal">
              <PlusIcon class="h-4 w-4" />
              Add Member
            </UButton>
          </div>
        </template>
        <div v-if="orgsStore.members.length" class="overflow-x-auto">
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
              <tr v-for="member in orgsStore.members" :key="member.id" class="table-row-hover">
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
        </div>
      </UCard>

      <!-- Teams Section -->
      <UCard padding="none">
        <template #header>
          <div class="flex items-center justify-between px-6 py-4">
            <h3 class="text-lg font-semibold">Teams ({{ teamsStore.teams.length }})</h3>
            <UButton variant="primary" size="sm" @click="openCreateTeamModal">
              <PlusIcon class="h-4 w-4" />
              Create Team
            </UButton>
          </div>
        </template>
        <div v-if="teamsStore.teams.length" class="p-4 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
          <div
            v-for="team in teamsStore.teams"
            :key="team.id"
            class="p-4 rounded-lg border border-slate-200 dark:border-slate-700 hover:border-primary-300 dark:hover:border-primary-700 cursor-pointer transition-colors"
            @click="viewTeam(team)"
          >
            <div class="flex items-start justify-between">
              <div class="flex items-center gap-3">
                <div class="flex h-10 w-10 items-center justify-center rounded-lg bg-primary-100 dark:bg-primary-900/30">
                  <UserGroupIcon class="h-5 w-5 text-primary-600 dark:text-primary-400" />
                </div>
                <div>
                  <p class="font-medium text-slate-900 dark:text-white">{{ team.name }}</p>
                  <p v-if="team.description" class="text-sm text-slate-500 truncate max-w-[200px]">
                    {{ team.description }}
                  </p>
                </div>
              </div>
              <UBadge :variant="team.is_active ? 'success' : 'danger'" dot>
                {{ team.is_active ? 'Active' : 'Inactive' }}
              </UBadge>
            </div>
          </div>
        </div>
        <div v-else class="text-center py-8">
          <p class="text-slate-500 dark:text-slate-400">No teams yet</p>
          <UButton variant="primary" size="sm" class="mt-2" @click="openCreateTeamModal">
            Create your first team
          </UButton>
        </div>
      </UCard>
    </div>

    <div v-else class="text-center py-12">
      <p class="text-slate-500 dark:text-slate-400">Organization not found</p>
      <UButton variant="primary" class="mt-4" @click="router.push('/organizations')">
        Back to Organizations
      </UButton>
    </div>

    <!-- Add Member Modal -->
    <UModal
      :open="showAddMemberModal"
      title="Add Member"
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
          :loading="orgsStore.loading"
          :disabled="!memberForm.user_id"
          @click="handleAddMember"
        >
          Add Member
        </UButton>
      </template>
    </UModal>

    <!-- Create Team Modal -->
    <UModal
      :open="showCreateTeamModal"
      title="Create Team"
      size="md"
      @close="showCreateTeamModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleCreateTeam">
        <UInput
          v-model="teamForm.name"
          type="text"
          label="Team Name"
          placeholder="Engineering"
          required
        />
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Description
          </label>
          <textarea
            v-model="teamForm.description"
            class="input-base w-full"
            rows="3"
            placeholder="Optional description..."
          />
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateTeamModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="teamsStore.loading"
          @click="handleCreateTeam"
        >
          Create Team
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
        Are you sure you want to remove this member from the organization?
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showRemoveMemberModal = false">
          Cancel
        </UButton>
        <UButton
          variant="danger"
          :loading="orgsStore.loading"
          @click="handleRemoveMember"
        >
          Remove
        </UButton>
      </template>
    </UModal>
  </div>
</template>
