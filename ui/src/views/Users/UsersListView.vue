<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useUsersStore } from '@/stores/users'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UModal, UInput, UBadge, USpinner } from '@/components/base'
import { PlusIcon, PencilIcon, TrashIcon } from '@heroicons/vue/24/outline'
import type { User, CreateUserRequest } from '@/types'

const usersStore = useUsersStore()

const showCreateModal = ref(false)
const showEditModal = ref(false)
const showDeleteModal = ref(false)
const selectedUser = ref<User | null>(null)

const formData = ref<CreateUserRequest>({
  email: '',
  username: '',
  password: '',
  is_admin: false,
})

onMounted(() => {
  usersStore.fetchUsers()
})

function openCreateModal() {
  formData.value = { email: '', username: '', password: '', is_admin: false }
  showCreateModal.value = true
}

function openEditModal(user: User) {
  selectedUser.value = user
  formData.value = {
    email: user.email,
    username: user.username,
    password: '',
    is_admin: user.is_admin,
  }
  showEditModal.value = true
}

function openDeleteModal(user: User) {
  selectedUser.value = user
  showDeleteModal.value = true
}

async function handleCreate() {
  const result = await usersStore.createUser(formData.value)
  if (result) {
    showCreateModal.value = false
  }
}

async function handleUpdate() {
  if (!selectedUser.value) return
  const updateData = {
    email: formData.value.email,
    username: formData.value.username,
    is_admin: formData.value.is_admin,
    ...(formData.value.password ? { password: formData.value.password } : {}),
  }
  const result = await usersStore.updateUser(selectedUser.value.id, updateData)
  if (result) {
    showEditModal.value = false
  }
}

async function handleDelete() {
  if (!selectedUser.value) return
  const success = await usersStore.deleteUser(selectedUser.value.id)
  if (success) {
    showDeleteModal.value = false
  }
}

function formatDate(date: string) {
  return new Date(date).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  })
}
</script>

<template>
  <div>
    <PageHeader
      title="Users"
      description="Manage user accounts and permissions"
    >
      <template #actions>
        <UButton variant="primary" @click="openCreateModal">
          <PlusIcon class="h-5 w-5" />
          Add User
        </UButton>
      </template>
    </PageHeader>

    <UCard padding="none">
      <!-- Loading State -->
      <div v-if="usersStore.loading && !usersStore.users.length" class="flex items-center justify-center py-12">
        <USpinner size="lg" />
      </div>

      <!-- Users Table -->
      <div v-else class="overflow-x-auto">
        <table class="w-full">
          <thead class="bg-slate-50 dark:bg-slate-800/50">
            <tr>
              <th class="table-header">User</th>
              <th class="table-header">Status</th>
              <th class="table-header">Role</th>
              <th class="table-header">Created</th>
              <th class="table-header">Last Login</th>
              <th class="table-header text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="user in usersStore.users"
              :key="user.id"
              class="table-row-hover"
            >
              <td class="table-cell">
                <div class="flex items-center gap-3">
                  <div class="flex h-10 w-10 items-center justify-center rounded-full bg-primary-100 dark:bg-primary-900/30">
                    <span class="text-sm font-medium text-primary-600 dark:text-primary-400">
                      {{ user.username.charAt(0).toUpperCase() }}
                    </span>
                  </div>
                  <div>
                    <p class="font-medium text-slate-900 dark:text-white">
                      {{ user.username }}
                    </p>
                    <p class="text-sm text-slate-500 dark:text-slate-400">
                      {{ user.email }}
                    </p>
                  </div>
                </div>
              </td>
              <td class="table-cell">
                <UBadge
                  :variant="user.is_active ? 'success' : 'danger'"
                  dot
                >
                  {{ user.is_active ? 'Active' : 'Inactive' }}
                </UBadge>
              </td>
              <td class="table-cell">
                <UBadge :variant="user.is_admin ? 'primary' : 'neutral'">
                  {{ user.is_admin ? 'Admin' : 'User' }}
                </UBadge>
              </td>
              <td class="table-cell text-slate-500 dark:text-slate-400">
                {{ formatDate(user.created_at) }}
              </td>
              <td class="table-cell text-slate-500 dark:text-slate-400">
                {{ user.last_login ? formatDate(user.last_login) : 'Never' }}
              </td>
              <td class="table-cell">
                <div class="flex justify-end gap-2">
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-slate-600 dark:hover:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700"
                    @click="openEditModal(user)"
                  >
                    <PencilIcon class="h-4 w-4" />
                  </button>
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
                    @click="openDeleteModal(user)"
                  >
                    <TrashIcon class="h-4 w-4" />
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <!-- Empty State -->
      <div
        v-if="!usersStore.loading && !usersStore.users.length"
        class="text-center py-12"
      >
        <p class="text-slate-500 dark:text-slate-400">No users found</p>
        <UButton variant="primary" class="mt-4" @click="openCreateModal">
          Add your first user
        </UButton>
      </div>
    </UCard>

    <!-- Create Modal -->
    <UModal
      :open="showCreateModal"
      title="Create User"
      size="md"
      @close="showCreateModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleCreate">
        <UInput
          v-model="formData.email"
          type="email"
          label="Email"
          placeholder="user@example.com"
          required
        />
        <UInput
          v-model="formData.username"
          type="text"
          label="Username"
          placeholder="johndoe"
          required
        />
        <UInput
          v-model="formData.password"
          type="password"
          label="Password"
          placeholder="Enter a strong password"
          required
        />
        <label class="flex items-center gap-2">
          <input
            v-model="formData.is_admin"
            type="checkbox"
            class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
          />
          <span class="text-sm text-slate-700 dark:text-slate-300">Admin privileges</span>
        </label>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="usersStore.loading"
          @click="handleCreate"
        >
          Create User
        </UButton>
      </template>
    </UModal>

    <!-- Edit Modal -->
    <UModal
      :open="showEditModal"
      title="Edit User"
      size="md"
      @close="showEditModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleUpdate">
        <UInput
          v-model="formData.email"
          type="email"
          label="Email"
          required
        />
        <UInput
          v-model="formData.username"
          type="text"
          label="Username"
          required
        />
        <UInput
          v-model="formData.password"
          type="password"
          label="New Password"
          placeholder="Leave blank to keep current"
        />
        <label class="flex items-center gap-2">
          <input
            v-model="formData.is_admin"
            type="checkbox"
            class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
          />
          <span class="text-sm text-slate-700 dark:text-slate-300">Admin privileges</span>
        </label>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showEditModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="usersStore.loading"
          @click="handleUpdate"
        >
          Save Changes
        </UButton>
      </template>
    </UModal>

    <!-- Delete Confirmation Modal -->
    <UModal
      :open="showDeleteModal"
      title="Delete User"
      size="sm"
      @close="showDeleteModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to delete <strong>{{ selectedUser?.username }}</strong>?
        This action cannot be undone.
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showDeleteModal = false">
          Cancel
        </UButton>
        <UButton
          variant="danger"
          :loading="usersStore.loading"
          @click="handleDelete"
        >
          Delete
        </UButton>
      </template>
    </UModal>
  </div>
</template>
