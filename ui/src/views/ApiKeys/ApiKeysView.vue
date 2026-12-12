<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useApiKeysStore } from '@/stores/apiKeys'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UModal, UInput, UBadge, USpinner } from '@/components/base'
import {
  PlusIcon,
  TrashIcon,
  ClipboardDocumentIcon,
  CheckIcon,
} from '@heroicons/vue/24/outline'
import type { ApiKey } from '@/types'

const apiKeysStore = useApiKeysStore()

const showCreateModal = ref(false)
const showKeyModal = ref(false)
const showRevokeModal = ref(false)
const selectedKey = ref<ApiKey | null>(null)
const copiedKeyId = ref<string | null>(null)

const formData = ref({
  key_name: '',
  permissions: ['chat_completions', 'read_models'],
  expires_days: 30,
  max_budget: undefined as number | undefined,
  rate_limit_rpm: undefined as number | undefined,
})

const availablePermissions = [
  { value: 'chat_completions', label: 'Chat Completions' },
  { value: 'completions', label: 'Completions' },
  { value: 'embeddings', label: 'Embeddings' },
  { value: 'read_models', label: 'Read Models' },
  { value: 'images', label: 'Image Generation' },
]

onMounted(() => {
  apiKeysStore.fetchApiKeys()
})

function openCreateModal() {
  formData.value = {
    key_name: '',
    permissions: ['chat_completions', 'read_models'],
    expires_days: 30,
    max_budget: undefined,
    rate_limit_rpm: undefined,
  }
  showCreateModal.value = true
}

function openRevokeModal(key: ApiKey) {
  selectedKey.value = key
  showRevokeModal.value = true
}

async function handleCreate() {
  const result = await apiKeysStore.createApiKey({
    key_name: formData.value.key_name,
    permissions: formData.value.permissions,
    expires_days: formData.value.expires_days,
    max_budget: formData.value.max_budget,
    rate_limit_rpm: formData.value.rate_limit_rpm,
  })
  if (result) {
    showCreateModal.value = false
    showKeyModal.value = true
  }
}

async function handleRevoke() {
  if (!selectedKey.value) return
  const success = await apiKeysStore.revokeApiKey(selectedKey.value.id)
  if (success) {
    showRevokeModal.value = false
  }
}

async function copyToClipboard(text: string, keyId: string) {
  await navigator.clipboard.writeText(text)
  copiedKeyId.value = keyId
  setTimeout(() => {
    copiedKeyId.value = null
  }, 2000)
}

function closeKeyModal() {
  showKeyModal.value = false
  apiKeysStore.clearLastCreatedKey()
}

function formatDate(date: string) {
  return new Date(date).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  })
}

function getExpiryStatus(expiresAt?: string) {
  if (!expiresAt) return { variant: 'neutral' as const, label: 'Never' }
  const expiry = new Date(expiresAt)
  const now = new Date()
  const daysUntil = Math.ceil((expiry.getTime() - now.getTime()) / (1000 * 60 * 60 * 24))

  if (daysUntil < 0) return { variant: 'danger' as const, label: 'Expired' }
  if (daysUntil < 7) return { variant: 'warning' as const, label: `${daysUntil}d left` }
  return { variant: 'success' as const, label: formatDate(expiresAt) }
}

function togglePermission(permission: string) {
  const index = formData.value.permissions.indexOf(permission)
  if (index > -1) {
    formData.value.permissions.splice(index, 1)
  } else {
    formData.value.permissions.push(permission)
  }
}
</script>

<template>
  <div>
    <PageHeader
      title="API Keys"
      description="Create and manage API keys for accessing the LLM proxy"
    >
      <template #actions>
        <UButton variant="primary" @click="openCreateModal">
          <PlusIcon class="h-5 w-5" />
          Create API Key
        </UButton>
      </template>
    </PageHeader>

    <UCard padding="none">
      <!-- Loading State -->
      <div v-if="apiKeysStore.loading && !apiKeysStore.apiKeys.length" class="flex items-center justify-center py-12">
        <USpinner size="lg" />
      </div>

      <!-- API Keys Table -->
      <div v-else class="overflow-x-auto">
        <table class="w-full">
          <thead class="bg-slate-50 dark:bg-slate-800/50">
            <tr>
              <th class="table-header">Name</th>
              <th class="table-header">Key</th>
              <th class="table-header">Status</th>
              <th class="table-header">Expires</th>
              <th class="table-header">Spend</th>
              <th class="table-header">Last Used</th>
              <th class="table-header text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="key in apiKeysStore.apiKeys"
              :key="key.id"
              class="table-row-hover"
            >
              <td class="table-cell">
                <p class="font-medium text-slate-900 dark:text-white">
                  {{ key.key_name }}
                </p>
                <p class="text-xs text-slate-500 dark:text-slate-400">
                  {{ key.permissions.join(', ') }}
                </p>
              </td>
              <td class="table-cell">
                <div class="flex items-center gap-2">
                  <code class="px-2 py-1 rounded bg-slate-100 dark:bg-slate-800 text-sm font-mono">
                    {{ key.key_prefix }}...
                  </code>
                  <button
                    class="p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-300"
                    @click="copyToClipboard(key.key_prefix + '...', key.id)"
                  >
                    <CheckIcon v-if="copiedKeyId === key.id" class="h-4 w-4 text-success-500" />
                    <ClipboardDocumentIcon v-else class="h-4 w-4" />
                  </button>
                </div>
              </td>
              <td class="table-cell">
                <UBadge
                  :variant="key.is_active ? 'success' : 'danger'"
                  dot
                >
                  {{ key.is_active ? 'Active' : 'Revoked' }}
                </UBadge>
              </td>
              <td class="table-cell">
                <UBadge :variant="getExpiryStatus(key.expires_at).variant">
                  {{ getExpiryStatus(key.expires_at).label }}
                </UBadge>
              </td>
              <td class="table-cell">
                <div>
                  <span class="text-slate-900 dark:text-white">
                    ${{ key.current_spend.toFixed(2) }}
                  </span>
                  <span v-if="key.max_budget" class="text-slate-500 dark:text-slate-400">
                    / ${{ key.max_budget.toFixed(2) }}
                  </span>
                </div>
              </td>
              <td class="table-cell text-slate-500 dark:text-slate-400">
                {{ key.last_used_at ? formatDate(key.last_used_at) : 'Never' }}
              </td>
              <td class="table-cell">
                <div class="flex justify-end gap-2">
                  <button
                    v-if="key.is_active"
                    class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
                    @click="openRevokeModal(key)"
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
        v-if="!apiKeysStore.loading && !apiKeysStore.apiKeys.length"
        class="text-center py-12"
      >
        <p class="text-slate-500 dark:text-slate-400">No API keys found</p>
        <UButton variant="primary" class="mt-4" @click="openCreateModal">
          Create your first API key
        </UButton>
      </div>
    </UCard>

    <!-- Create Modal -->
    <UModal
      :open="showCreateModal"
      title="Create API Key"
      size="lg"
      @close="showCreateModal = false"
    >
      <form class="space-y-5" @submit.prevent="handleCreate">
        <UInput
          v-model="formData.key_name"
          label="Key Name"
          placeholder="e.g., Production API Key"
          required
          hint="A descriptive name for this API key"
        />

        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
            Permissions
          </label>
          <div class="grid grid-cols-2 gap-2">
            <label
              v-for="permission in availablePermissions"
              :key="permission.value"
              class="flex items-center gap-2 p-3 rounded-lg border border-slate-200 dark:border-slate-700 cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/50"
              :class="{
                'border-primary-500 bg-primary-50 dark:bg-primary-900/20': formData.permissions.includes(permission.value)
              }"
            >
              <input
                type="checkbox"
                :checked="formData.permissions.includes(permission.value)"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
                @change="togglePermission(permission.value)"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">
                {{ permission.label }}
              </span>
            </label>
          </div>
        </div>

        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model.number="formData.expires_days"
            type="number"
            label="Expiry (days)"
            placeholder="30"
            hint="Number of days until key expires"
          />
          <UInput
            v-model.number="formData.max_budget"
            type="number"
            label="Max Budget ($)"
            placeholder="100"
            hint="Optional spending limit"
          />
        </div>

        <UInput
          v-model.number="formData.rate_limit_rpm"
          type="number"
          label="Rate Limit (requests/min)"
          placeholder="60"
          hint="Optional rate limit per minute"
        />
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="apiKeysStore.loading"
          :disabled="!formData.key_name"
          @click="handleCreate"
        >
          Create Key
        </UButton>
      </template>
    </UModal>

    <!-- Show Key Modal -->
    <UModal
      :open="showKeyModal"
      title="API Key Created"
      size="md"
      :closable="false"
      @close="closeKeyModal"
    >
      <div class="space-y-4">
        <div class="p-4 rounded-lg bg-warning-50 dark:bg-warning-900/20 border border-warning-200 dark:border-warning-800">
          <p class="text-sm text-warning-700 dark:text-warning-400">
            <strong>Important:</strong> Copy this API key now. You won't be able to see it again!
          </p>
        </div>

        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
            Your API Key
          </label>
          <div class="flex items-center gap-2">
            <code class="flex-1 px-3 py-2 rounded-lg bg-slate-100 dark:bg-slate-800 text-sm font-mono break-all">
              {{ apiKeysStore.lastCreatedKey }}
            </code>
            <UButton
              variant="secondary"
              size="sm"
              @click="copyToClipboard(apiKeysStore.lastCreatedKey || '', 'new-key')"
            >
              <CheckIcon v-if="copiedKeyId === 'new-key'" class="h-4 w-4 text-success-500" />
              <ClipboardDocumentIcon v-else class="h-4 w-4" />
            </UButton>
          </div>
        </div>
      </div>
      <template #footer>
        <UButton variant="primary" @click="closeKeyModal">
          I've copied the key
        </UButton>
      </template>
    </UModal>

    <!-- Revoke Modal -->
    <UModal
      :open="showRevokeModal"
      title="Revoke API Key"
      size="sm"
      @close="showRevokeModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to revoke <strong>{{ selectedKey?.key_name }}</strong>?
        This action cannot be undone and any applications using this key will stop working.
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showRevokeModal = false">
          Cancel
        </UButton>
        <UButton
          variant="danger"
          :loading="apiKeysStore.loading"
          @click="handleRevoke"
        >
          Revoke Key
        </UButton>
      </template>
    </UModal>
  </div>
</template>
