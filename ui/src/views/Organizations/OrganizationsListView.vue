<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import { useOrganizationsStore } from '@/stores/organizations'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UModal, UInput, UBadge, USpinner } from '@/components/base'
import { PlusIcon, PencilIcon, TrashIcon } from '@heroicons/vue/24/outline'
import type { Organization, CreateOrganizationRequest } from '@/types'

const router = useRouter()
const orgsStore = useOrganizationsStore()

const showCreateModal = ref(false)
const showEditModal = ref(false)
const showDeleteModal = ref(false)
const selectedOrg = ref<Organization | null>(null)

const formData = ref<CreateOrganizationRequest>({
  name: '',
  slug: '',
  description: '',
})

onMounted(() => {
  orgsStore.fetchOrganizations()
})

function openCreateModal() {
  formData.value = { name: '', slug: '', description: '' }
  showCreateModal.value = true
}

function openEditModal(org: Organization) {
  selectedOrg.value = org
  formData.value = {
    name: org.name,
    slug: org.slug,
    description: org.description || '',
  }
  showEditModal.value = true
}

function openDeleteModal(org: Organization) {
  selectedOrg.value = org
  showDeleteModal.value = true
}

function viewOrganization(org: Organization) {
  router.push({ name: 'organization-detail', params: { id: org.id } })
}

async function handleCreate() {
  const result = await orgsStore.createOrganization(formData.value)
  if (result) {
    showCreateModal.value = false
  }
}

async function handleUpdate() {
  if (!selectedOrg.value) return
  const result = await orgsStore.updateOrganization(selectedOrg.value.id, {
    name: formData.value.name,
    description: formData.value.description || undefined,
  })
  if (result) {
    showEditModal.value = false
  }
}

async function handleDelete() {
  if (!selectedOrg.value) return
  const success = await orgsStore.deleteOrganization(selectedOrg.value.id)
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

function generateSlug(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')
}

function onNameChange() {
  if (!formData.value.slug || formData.value.slug === generateSlug(selectedOrg.value?.name || '')) {
    formData.value.slug = generateSlug(formData.value.name)
  }
}
</script>

<template>
  <div>
    <PageHeader
      title="Organizations"
      description="Manage organizations and their teams"
    >
      <template #actions>
        <UButton variant="primary" @click="openCreateModal">
          <PlusIcon class="h-5 w-5" />
          Create Organization
        </UButton>
      </template>
    </PageHeader>

    <UCard padding="none">
      <!-- Loading State -->
      <div v-if="orgsStore.loading && !orgsStore.organizations.length" class="flex items-center justify-center py-12">
        <USpinner size="lg" />
      </div>

      <!-- Organizations Table -->
      <div v-else class="overflow-x-auto">
        <table class="w-full">
          <thead class="bg-slate-50 dark:bg-slate-800/50">
            <tr>
              <th class="table-header">Organization</th>
              <th class="table-header">Slug</th>
              <th class="table-header">Status</th>
              <th class="table-header">Created</th>
              <th class="table-header text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="org in orgsStore.organizations"
              :key="org.id"
              class="table-row-hover cursor-pointer"
              @click="viewOrganization(org)"
            >
              <td class="table-cell">
                <div class="flex items-center gap-3">
                  <div class="flex h-10 w-10 items-center justify-center rounded-lg bg-primary-100 dark:bg-primary-900/30">
                    <span class="text-sm font-medium text-primary-600 dark:text-primary-400">
                      {{ org.name.charAt(0).toUpperCase() }}
                    </span>
                  </div>
                  <div>
                    <p class="font-medium text-slate-900 dark:text-white">
                      {{ org.name }}
                    </p>
                    <p v-if="org.description" class="text-sm text-slate-500 dark:text-slate-400 truncate max-w-xs">
                      {{ org.description }}
                    </p>
                  </div>
                </div>
              </td>
              <td class="table-cell">
                <code class="px-2 py-1 bg-slate-100 dark:bg-slate-700 rounded text-sm">
                  {{ org.slug }}
                </code>
              </td>
              <td class="table-cell">
                <UBadge
                  :variant="org.is_active ? 'success' : 'danger'"
                  dot
                >
                  {{ org.is_active ? 'Active' : 'Inactive' }}
                </UBadge>
              </td>
              <td class="table-cell text-slate-500 dark:text-slate-400">
                {{ formatDate(org.created_at) }}
              </td>
              <td class="table-cell" @click.stop>
                <div class="flex justify-end gap-2">
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-slate-600 dark:hover:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700"
                    @click="openEditModal(org)"
                  >
                    <PencilIcon class="h-4 w-4" />
                  </button>
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
                    @click="openDeleteModal(org)"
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
        v-if="!orgsStore.loading && !orgsStore.organizations.length"
        class="text-center py-12"
      >
        <p class="text-slate-500 dark:text-slate-400">No organizations found</p>
        <UButton variant="primary" class="mt-4" @click="openCreateModal">
          Create your first organization
        </UButton>
      </div>
    </UCard>

    <!-- Create Modal -->
    <UModal
      :open="showCreateModal"
      title="Create Organization"
      size="md"
      @close="showCreateModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleCreate">
        <UInput
          v-model="formData.name"
          type="text"
          label="Name"
          placeholder="My Organization"
          required
          @input="onNameChange"
        />
        <UInput
          v-model="formData.slug"
          type="text"
          label="Slug"
          placeholder="my-organization"
          required
        />
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Description
          </label>
          <textarea
            v-model="formData.description"
            class="input-base w-full"
            rows="3"
            placeholder="Optional description..."
          />
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="orgsStore.loading"
          @click="handleCreate"
        >
          Create Organization
        </UButton>
      </template>
    </UModal>

    <!-- Edit Modal -->
    <UModal
      :open="showEditModal"
      title="Edit Organization"
      size="md"
      @close="showEditModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleUpdate">
        <UInput
          v-model="formData.name"
          type="text"
          label="Name"
          required
        />
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Slug
          </label>
          <code class="px-3 py-2 bg-slate-100 dark:bg-slate-700 rounded block">
            {{ selectedOrg?.slug }}
          </code>
          <p class="text-xs text-slate-500 mt-1">Slug cannot be changed after creation</p>
        </div>
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Description
          </label>
          <textarea
            v-model="formData.description"
            class="input-base w-full"
            rows="3"
            placeholder="Optional description..."
          />
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showEditModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="orgsStore.loading"
          @click="handleUpdate"
        >
          Save Changes
        </UButton>
      </template>
    </UModal>

    <!-- Delete Confirmation Modal -->
    <UModal
      :open="showDeleteModal"
      title="Delete Organization"
      size="sm"
      @close="showDeleteModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to delete <strong>{{ selectedOrg?.name }}</strong>?
        This will also delete all teams and memberships. This action cannot be undone.
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showDeleteModal = false">
          Cancel
        </UButton>
        <UButton
          variant="danger"
          :loading="orgsStore.loading"
          @click="handleDelete"
        >
          Delete Organization
        </UButton>
      </template>
    </UModal>
  </div>
</template>
