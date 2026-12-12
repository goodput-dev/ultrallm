<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useWebhooksStore } from '@/stores/webhooks'
import { PageHeader } from '@/components/layout'
import { UCard, UButton, UModal, UInput, UBadge, USpinner } from '@/components/base'
import {
  PlusIcon,
  PencilIcon,
  TrashIcon,
  PlayIcon,
} from '@heroicons/vue/24/outline'

const webhooksStore = useWebhooksStore()

const showCreateModal = ref(false)
const showEditModal = ref(false)
const showDeleteModal = ref(false)
const selectedWebhook = ref<any>(null)
const submitting = ref(false)
const testingId = ref<string | null>(null)

const webhooks = computed(() => webhooksStore.webhooks)
const loading = computed(() => webhooksStore.loading)

const formData = ref({
  name: '',
  url: '',
  events: [] as string[],
  secret: '',
})

onMounted(() => {
  webhooksStore.fetchWebhooks()
})

function resetForm() {
  formData.value = {
    name: '',
    url: '',
    events: [],
    secret: '',
  }
}

async function createWebhook() {
  submitting.value = true
  const result = await webhooksStore.createWebhook({
    name: formData.value.name,
    url: formData.value.url,
    events: formData.value.events,
    secret: formData.value.secret || undefined,
    is_active: true,
  })
  submitting.value = false
  if (result) {
    showCreateModal.value = false
    resetForm()
  }
}

async function deleteWebhook() {
  if (!selectedWebhook.value) return
  submitting.value = true
  const success = await webhooksStore.deleteWebhook(selectedWebhook.value.id)
  submitting.value = false
  if (success) {
    showDeleteModal.value = false
    selectedWebhook.value = null
  }
}

async function testWebhook(webhook: any) {
  testingId.value = webhook.id
  await webhooksStore.testWebhook(webhook.id)
  testingId.value = null
}

const availableEvents = [
  { value: 'request.completed', label: 'Request Completed' },
  { value: 'request.failed', label: 'Request Failed' },
  { value: 'budget.warning', label: 'Budget Warning' },
  { value: 'budget.exceeded', label: 'Budget Exceeded' },
  { value: 'user.created', label: 'User Created' },
  { value: 'api_key.created', label: 'API Key Created' },
  { value: 'api_key.revoked', label: 'API Key Revoked' },
]

function toggleEvent(event: string) {
  const index = formData.value.events.indexOf(event)
  if (index > -1) {
    formData.value.events.splice(index, 1)
  } else {
    formData.value.events.push(event)
  }
}

function openDeleteModal(webhook: any) {
  selectedWebhook.value = webhook
  showDeleteModal.value = true
}

function openEditModal(webhook: any) {
  selectedWebhook.value = webhook
  formData.value = {
    name: webhook.name,
    url: webhook.url,
    events: [...webhook.events],
    secret: '',  // Don't pre-fill secret for security
  }
  showEditModal.value = true
}

async function updateWebhook() {
  if (!selectedWebhook.value) return
  submitting.value = true
  const updateData: any = {
    name: formData.value.name,
    url: formData.value.url,
    events: formData.value.events,
  }
  // Only include secret if it was changed
  if (formData.value.secret) {
    updateData.secret = formData.value.secret
  }
  const result = await webhooksStore.updateWebhook(selectedWebhook.value.id, updateData)
  submitting.value = false
  if (result) {
    showEditModal.value = false
    selectedWebhook.value = null
    resetForm()
  }
}

function formatDate(date: string | null | undefined) {
  if (!date) return 'Never'
  return new Date(date).toLocaleString('en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  })
}
</script>

<template>
  <div>
    <PageHeader
      title="Webhooks"
      description="Configure webhook endpoints for event notifications"
    >
      <template #actions>
        <UButton variant="primary" @click="showCreateModal = true">
          <PlusIcon class="h-5 w-5" />
          Add Webhook
        </UButton>
      </template>
    </PageHeader>

    <div v-if="loading" class="flex items-center justify-center py-12">
      <USpinner size="lg" />
    </div>

    <div v-else-if="!webhooks.length" class="text-center py-12">
      <p class="text-slate-500 dark:text-slate-400">No webhooks configured yet</p>
      <UButton variant="primary" class="mt-4" @click="showCreateModal = true">
        <PlusIcon class="h-5 w-5" />
        Add your first webhook
      </UButton>
    </div>

    <div v-else class="space-y-4">
      <UCard
        v-for="webhook in webhooks"
        :key="webhook.id"
        padding="md"
      >
        <div class="flex items-start justify-between">
          <div class="flex-1">
            <div class="flex items-center gap-3 mb-2">
              <h3 class="font-semibold text-slate-900 dark:text-white">
                {{ webhook.name }}
              </h3>
              <UBadge
                :variant="webhook.is_active ? 'success' : 'neutral'"
                dot
              >
                {{ webhook.is_active ? 'Active' : 'Inactive' }}
              </UBadge>
              <UBadge
                v-if="webhook.failure_count > 0"
                variant="danger"
              >
                {{ webhook.failure_count }} failures
              </UBadge>
            </div>
            <p class="text-sm text-slate-500 dark:text-slate-400 font-mono mb-3">
              {{ webhook.url }}
            </p>
            <div class="flex flex-wrap gap-2">
              <UBadge
                v-for="event in webhook.events"
                :key="event"
                variant="primary"
                size="sm"
              >
                {{ event }}
              </UBadge>
            </div>
          </div>
          <div class="flex items-center gap-2">
            <span class="text-xs text-slate-400 dark:text-slate-500 mr-2">
              Last: {{ formatDate(webhook.last_triggered_at) }}
            </span>
            <button
              class="p-2 rounded-lg text-slate-400 hover:text-primary-600 hover:bg-primary-50 dark:hover:bg-primary-900/20"
              :class="{ 'animate-pulse': testingId === webhook.id }"
              :disabled="testingId === webhook.id"
              title="Test webhook"
              @click="testWebhook(webhook)"
            >
              <PlayIcon class="h-4 w-4" />
            </button>
            <button
              class="p-2 rounded-lg text-slate-400 hover:text-slate-600 dark:hover:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700"
              @click="openEditModal(webhook)"
            >
              <PencilIcon class="h-4 w-4" />
            </button>
            <button
              class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
              @click="openDeleteModal(webhook)"
            >
              <TrashIcon class="h-4 w-4" />
            </button>
          </div>
        </div>
      </UCard>
    </div>

    <!-- Create Modal -->
    <UModal
      :open="showCreateModal"
      title="Add Webhook"
      size="lg"
      @close="showCreateModal = false"
    >
      <form class="space-y-4">
        <UInput
          v-model="formData.name"
          label="Webhook Name"
          placeholder="e.g., Slack Notifications"
          required
        />
        <UInput
          v-model="formData.url"
          type="url"
          label="Webhook URL"
          placeholder="https://..."
          required
        />
        <UInput
          v-model="formData.secret"
          type="password"
          label="Secret (optional)"
          placeholder="Used to sign payloads"
          hint="If provided, payloads will be signed with HMAC-SHA256"
        />
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
            Events
          </label>
          <div class="grid grid-cols-2 gap-2">
            <label
              v-for="event in availableEvents"
              :key="event.value"
              class="flex items-center gap-2 p-3 rounded-lg border border-slate-200 dark:border-slate-700 cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/50"
              :class="{
                'border-primary-500 bg-primary-50 dark:bg-primary-900/20': formData.events.includes(event.value)
              }"
            >
              <input
                type="checkbox"
                :checked="formData.events.includes(event.value)"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
                @change="toggleEvent(event.value)"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">
                {{ event.label }}
              </span>
            </label>
          </div>
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateModal = false" :disabled="submitting">
          Cancel
        </UButton>
        <UButton variant="primary" :loading="submitting" @click="createWebhook">
          Add Webhook
        </UButton>
      </template>
    </UModal>

    <!-- Edit Modal -->
    <UModal
      :open="showEditModal"
      title="Edit Webhook"
      size="lg"
      @close="showEditModal = false; resetForm()"
    >
      <form class="space-y-4">
        <UInput
          v-model="formData.name"
          label="Webhook Name"
          placeholder="e.g., Slack Notifications"
          required
        />
        <UInput
          v-model="formData.url"
          type="url"
          label="Webhook URL"
          placeholder="https://..."
          required
        />
        <UInput
          v-model="formData.secret"
          type="password"
          label="New Secret (leave empty to keep current)"
          placeholder="Enter new secret to change"
          hint="If provided, payloads will be signed with HMAC-SHA256"
        />
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
            Events
          </label>
          <div class="grid grid-cols-2 gap-2">
            <label
              v-for="event in availableEvents"
              :key="event.value"
              class="flex items-center gap-2 p-3 rounded-lg border border-slate-200 dark:border-slate-700 cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/50"
              :class="{
                'border-primary-500 bg-primary-50 dark:bg-primary-900/20': formData.events.includes(event.value)
              }"
            >
              <input
                type="checkbox"
                :checked="formData.events.includes(event.value)"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
                @change="toggleEvent(event.value)"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">
                {{ event.label }}
              </span>
            </label>
          </div>
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showEditModal = false; resetForm()" :disabled="submitting">
          Cancel
        </UButton>
        <UButton variant="primary" :loading="submitting" @click="updateWebhook">
          Save Changes
        </UButton>
      </template>
    </UModal>

    <!-- Delete Modal -->
    <UModal
      :open="showDeleteModal"
      title="Delete Webhook"
      size="sm"
      @close="showDeleteModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to delete <strong>{{ selectedWebhook?.name }}</strong>?
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showDeleteModal = false" :disabled="submitting">
          Cancel
        </UButton>
        <UButton variant="danger" :loading="submitting" @click="deleteWebhook">
          Delete
        </UButton>
      </template>
    </UModal>
  </div>
</template>
