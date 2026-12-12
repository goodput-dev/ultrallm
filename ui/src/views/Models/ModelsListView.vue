<script setup lang="ts">
import { ref, onMounted, computed } from 'vue'
import { useModelsStore } from '@/stores/models'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UModal, UInput, USelect, UBadge, USpinner } from '@/components/base'
import {
  PlusIcon,
  PencilIcon,
  TrashIcon,
  ArrowPathIcon,
  CheckCircleIcon,
  ExclamationCircleIcon,
  XCircleIcon,
  QuestionMarkCircleIcon,
} from '@heroicons/vue/24/outline'
import type { Model, CreateModelRequest } from '@/types'

const modelsStore = useModelsStore()

const showCreateModal = ref(false)
const showEditModal = ref(false)
const showDeleteModal = ref(false)
const selectedModel = ref<Model | null>(null)
const filterProvider = ref<string>('')
const filterStatus = ref<string>('')

const formData = ref<CreateModelRequest>({
  model_name: '',
  provider: '',
  api_base: '',
  api_key_env: '',
  input_cost_per_million: 0,
  output_cost_per_million: 0,
  context_window: 4096,
  supports_streaming: true,
  supports_function_calling: false,
  supports_vision: false,
  supports_audio: false,
})

const providers = [
  { value: 'openai', label: 'OpenAI' },
  { value: 'anthropic', label: 'Anthropic' },
  { value: 'google', label: 'Google AI' },
  { value: 'azure', label: 'Azure OpenAI' },
  { value: 'bedrock', label: 'AWS Bedrock' },
  { value: 'groq', label: 'Groq' },
  { value: 'mistral', label: 'Mistral' },
  { value: 'cohere', label: 'Cohere' },
  { value: 'together', label: 'Together AI' },
  { value: 'openrouter', label: 'OpenRouter' },
  { value: 'ollama', label: 'Ollama' },
  { value: 'vllm', label: 'vLLM' },
  { value: 'custom', label: 'Custom/OpenAI Compatible' },
]

const filteredModels = computed(() => {
  let result = modelsStore.models
  if (filterProvider.value) {
    result = result.filter((m) => m.provider === filterProvider.value)
  }
  if (filterStatus.value === 'active') {
    result = result.filter((m) => m.is_active)
  } else if (filterStatus.value === 'inactive') {
    result = result.filter((m) => !m.is_active)
  }
  return result
})

onMounted(async () => {
  await modelsStore.fetchModels()
  await modelsStore.fetchModelHealth()
})

function openCreateModal() {
  formData.value = {
    model_name: '',
    provider: 'openai',
    api_base: '',
    api_key_env: '',
    input_cost_per_million: 0,
    output_cost_per_million: 0,
    context_window: 4096,
    supports_streaming: true,
    supports_function_calling: false,
    supports_vision: false,
    supports_audio: false,
  }
  showCreateModal.value = true
}

function openEditModal(model: Model) {
  selectedModel.value = model
  formData.value = {
    model_name: model.model_name,
    provider: model.provider,
    api_base: model.api_base,
    api_key_env: model.api_key_env,
    input_cost_per_million: model.input_cost_per_million,
    output_cost_per_million: model.output_cost_per_million,
    context_window: model.context_window,
    supports_streaming: model.supports_streaming,
    supports_function_calling: model.supports_function_calling,
    supports_vision: model.supports_vision,
    supports_audio: model.supports_audio,
  }
  showEditModal.value = true
}

function openDeleteModal(model: Model) {
  selectedModel.value = model
  showDeleteModal.value = true
}

async function handleCreate() {
  const result = await modelsStore.createModel(formData.value)
  if (result) {
    showCreateModal.value = false
  }
}

async function handleUpdate() {
  if (!selectedModel.value) return
  const result = await modelsStore.updateModel(selectedModel.value.id, formData.value)
  if (result) {
    showEditModal.value = false
  }
}

async function handleDelete() {
  if (!selectedModel.value) return
  const success = await modelsStore.deleteModel(selectedModel.value.id)
  if (success) {
    showDeleteModal.value = false
  }
}

async function handleToggleActive(model: Model) {
  await modelsStore.toggleModelActive(model.id)
}

async function handleSyncPricing() {
  await modelsStore.syncPricing()
}

async function handleRefreshHealth() {
  await modelsStore.fetchModelHealth()
}

function getHealthStatus(model: Model) {
  const health = modelsStore.modelHealth.find((h) => h.model_id === model.id)
  return health?.status || model.health_status || 'unknown'
}

function getHealthIcon(status: string) {
  switch (status) {
    case 'healthy':
      return CheckCircleIcon
    case 'degraded':
      return ExclamationCircleIcon
    case 'unhealthy':
      return XCircleIcon
    default:
      return QuestionMarkCircleIcon
  }
}

function getHealthColor(status: string) {
  switch (status) {
    case 'healthy':
      return 'text-success-500'
    case 'degraded':
      return 'text-warning-500'
    case 'unhealthy':
      return 'text-danger-500'
    default:
      return 'text-slate-400'
  }
}

function formatCost(cost: number) {
  return `$${cost.toFixed(2)}`
}

function formatNumber(num: number) {
  if (num >= 1000000) return `${(num / 1000000).toFixed(1)}M`
  if (num >= 1000) return `${(num / 1000).toFixed(0)}K`
  return num.toString()
}

function getProviderColor(provider: string) {
  const colors: Record<string, string> = {
    openai: 'bg-emerald-100 text-emerald-800 dark:bg-emerald-900/30 dark:text-emerald-400',
    anthropic: 'bg-amber-100 text-amber-800 dark:bg-amber-900/30 dark:text-amber-400',
    google: 'bg-blue-100 text-blue-800 dark:bg-blue-900/30 dark:text-blue-400',
    azure: 'bg-sky-100 text-sky-800 dark:bg-sky-900/30 dark:text-sky-400',
    bedrock: 'bg-orange-100 text-orange-800 dark:bg-orange-900/30 dark:text-orange-400',
    groq: 'bg-purple-100 text-purple-800 dark:bg-purple-900/30 dark:text-purple-400',
    mistral: 'bg-indigo-100 text-indigo-800 dark:bg-indigo-900/30 dark:text-indigo-400',
    cohere: 'bg-pink-100 text-pink-800 dark:bg-pink-900/30 dark:text-pink-400',
  }
  return colors[provider] || 'bg-slate-100 text-slate-800 dark:bg-slate-800 dark:text-slate-300'
}
</script>

<template>
  <div>
    <PageHeader
      title="Models"
      description="Manage LLM models and their configurations"
    >
      <template #actions>
        <div class="flex items-center gap-3">
          <UButton variant="secondary" @click="handleRefreshHealth">
            <ArrowPathIcon class="h-5 w-5" :class="{ 'animate-spin': modelsStore.healthLoading }" />
            Refresh Health
          </UButton>
          <UButton variant="secondary" @click="handleSyncPricing">
            <ArrowPathIcon class="h-5 w-5" :class="{ 'animate-spin': modelsStore.loading }" />
            Sync Pricing
          </UButton>
          <UButton variant="primary" @click="openCreateModal">
            <PlusIcon class="h-5 w-5" />
            Add Model
          </UButton>
        </div>
      </template>
    </PageHeader>

    <!-- Stats Row -->
    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4 mb-6">
      <UCard>
        <div class="flex items-center gap-3">
          <div class="p-2 rounded-lg bg-primary-100 dark:bg-primary-900/30">
            <CheckCircleIcon class="h-6 w-6 text-primary-600 dark:text-primary-400" />
          </div>
          <div>
            <p class="text-2xl font-semibold text-slate-900 dark:text-white">{{ modelsStore.totalModels }}</p>
            <p class="text-sm text-slate-500 dark:text-slate-400">Total Models</p>
          </div>
        </div>
      </UCard>
      <UCard>
        <div class="flex items-center gap-3">
          <div class="p-2 rounded-lg bg-success-100 dark:bg-success-900/30">
            <CheckCircleIcon class="h-6 w-6 text-success-600 dark:text-success-400" />
          </div>
          <div>
            <p class="text-2xl font-semibold text-slate-900 dark:text-white">{{ modelsStore.activeModels.length }}</p>
            <p class="text-sm text-slate-500 dark:text-slate-400">Active</p>
          </div>
        </div>
      </UCard>
      <UCard>
        <div class="flex items-center gap-3">
          <div class="p-2 rounded-lg bg-success-100 dark:bg-success-900/30">
            <CheckCircleIcon class="h-6 w-6 text-success-600 dark:text-success-400" />
          </div>
          <div>
            <p class="text-2xl font-semibold text-slate-900 dark:text-white">{{ modelsStore.healthyModels.length }}</p>
            <p class="text-sm text-slate-500 dark:text-slate-400">Healthy</p>
          </div>
        </div>
      </UCard>
      <UCard>
        <div class="flex items-center gap-3">
          <div class="p-2 rounded-lg bg-slate-100 dark:bg-slate-800">
            <CheckCircleIcon class="h-6 w-6 text-slate-600 dark:text-slate-400" />
          </div>
          <div>
            <p class="text-2xl font-semibold text-slate-900 dark:text-white">{{ modelsStore.providers.length }}</p>
            <p class="text-sm text-slate-500 dark:text-slate-400">Providers</p>
          </div>
        </div>
      </UCard>
    </div>

    <!-- Filters -->
    <div class="flex flex-wrap items-center gap-4 mb-6">
      <USelect
        v-model="filterProvider"
        class="w-48"
        placeholder="All Providers"
      >
        <option value="">All Providers</option>
        <option v-for="provider in providers" :key="provider.value" :value="provider.value">
          {{ provider.label }}
        </option>
      </USelect>
      <USelect
        v-model="filterStatus"
        class="w-40"
        placeholder="All Status"
      >
        <option value="">All Status</option>
        <option value="active">Active</option>
        <option value="inactive">Inactive</option>
      </USelect>
    </div>

    <UCard padding="none">
      <!-- Loading State -->
      <div v-if="modelsStore.loading && !modelsStore.models.length" class="flex items-center justify-center py-12">
        <USpinner size="lg" />
      </div>

      <!-- Models Table -->
      <div v-else class="overflow-x-auto">
        <table class="w-full">
          <thead class="bg-slate-50 dark:bg-slate-800/50">
            <tr>
              <th class="table-header">Model</th>
              <th class="table-header">Provider</th>
              <th class="table-header">Health</th>
              <th class="table-header">Status</th>
              <th class="table-header">Context</th>
              <th class="table-header">Cost (per 1M)</th>
              <th class="table-header">Capabilities</th>
              <th class="table-header text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="model in filteredModels"
              :key="model.id"
              class="table-row-hover"
            >
              <td class="table-cell">
                <div class="font-medium text-slate-900 dark:text-white">
                  {{ model.model_name }}
                </div>
                <div v-if="model.api_base" class="text-xs text-slate-500 dark:text-slate-400 truncate max-w-xs">
                  {{ model.api_base }}
                </div>
              </td>
              <td class="table-cell">
                <span
                  class="inline-flex items-center px-2.5 py-0.5 rounded-full text-xs font-medium"
                  :class="getProviderColor(model.provider)"
                >
                  {{ model.provider }}
                </span>
              </td>
              <td class="table-cell">
                <div class="flex items-center gap-2">
                  <component
                    :is="getHealthIcon(getHealthStatus(model))"
                    class="h-5 w-5"
                    :class="getHealthColor(getHealthStatus(model))"
                  />
                  <span class="text-sm text-slate-600 dark:text-slate-400">
                    {{ getHealthStatus(model) }}
                  </span>
                </div>
              </td>
              <td class="table-cell">
                <UBadge
                  :variant="model.is_active ? 'success' : 'neutral'"
                  dot
                >
                  {{ model.is_active ? 'Active' : 'Inactive' }}
                </UBadge>
              </td>
              <td class="table-cell text-slate-600 dark:text-slate-400">
                {{ formatNumber(model.context_window) }}
              </td>
              <td class="table-cell">
                <div class="text-sm">
                  <div class="text-slate-600 dark:text-slate-400">
                    In: {{ formatCost(model.input_cost_per_million) }}
                  </div>
                  <div class="text-slate-500 dark:text-slate-500">
                    Out: {{ formatCost(model.output_cost_per_million) }}
                  </div>
                </div>
              </td>
              <td class="table-cell">
                <div class="flex flex-wrap gap-1">
                  <UBadge v-if="model.supports_streaming" variant="primary" size="sm">Stream</UBadge>
                  <UBadge v-if="model.supports_function_calling" variant="primary" size="sm">Tools</UBadge>
                  <UBadge v-if="model.supports_vision" variant="primary" size="sm">Vision</UBadge>
                  <UBadge v-if="model.supports_audio" variant="primary" size="sm">Audio</UBadge>
                </div>
              </td>
              <td class="table-cell">
                <div class="flex justify-end gap-2">
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-slate-600 dark:hover:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700"
                    title="Toggle Active"
                    @click="handleToggleActive(model)"
                  >
                    <component
                      :is="model.is_active ? CheckCircleIcon : XCircleIcon"
                      class="h-4 w-4"
                    />
                  </button>
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-slate-600 dark:hover:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700"
                    @click="openEditModal(model)"
                  >
                    <PencilIcon class="h-4 w-4" />
                  </button>
                  <button
                    class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
                    @click="openDeleteModal(model)"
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
        v-if="!modelsStore.loading && !filteredModels.length"
        class="text-center py-12"
      >
        <p class="text-slate-500 dark:text-slate-400">No models found</p>
        <UButton variant="primary" class="mt-4" @click="openCreateModal">
          Add your first model
        </UButton>
      </div>
    </UCard>

    <!-- Create Modal -->
    <UModal
      :open="showCreateModal"
      title="Add Model"
      size="lg"
      @close="showCreateModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleCreate">
        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model="formData.model_name"
            type="text"
            label="Model Name"
            placeholder="gpt-4-turbo"
            required
          />
          <USelect
            v-model="formData.provider"
            label="Provider"
            required
          >
            <option v-for="provider in providers" :key="provider.value" :value="provider.value">
              {{ provider.label }}
            </option>
          </USelect>
        </div>

        <UInput
          v-model="formData.api_base"
          type="text"
          label="API Base URL (Optional)"
          placeholder="https://api.openai.com/v1"
        />

        <UInput
          v-model="formData.api_key_env"
          type="text"
          label="API Key Environment Variable"
          placeholder="OPENAI_API_KEY"
        />

        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model.number="formData.input_cost_per_million"
            type="number"
            step="0.01"
            label="Input Cost (per 1M tokens)"
            placeholder="0.00"
          />
          <UInput
            v-model.number="formData.output_cost_per_million"
            type="number"
            step="0.01"
            label="Output Cost (per 1M tokens)"
            placeholder="0.00"
          />
        </div>

        <UInput
          v-model.number="formData.context_window"
          type="number"
          label="Context Window"
          placeholder="4096"
        />

        <div class="space-y-2">
          <p class="text-sm font-medium text-slate-700 dark:text-slate-300">Capabilities</p>
          <div class="flex flex-wrap gap-4">
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_streaming"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Streaming</span>
            </label>
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_function_calling"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Function Calling</span>
            </label>
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_vision"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Vision</span>
            </label>
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_audio"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Audio</span>
            </label>
          </div>
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="modelsStore.loading"
          @click="handleCreate"
        >
          Add Model
        </UButton>
      </template>
    </UModal>

    <!-- Edit Modal -->
    <UModal
      :open="showEditModal"
      title="Edit Model"
      size="lg"
      @close="showEditModal = false"
    >
      <form class="space-y-4" @submit.prevent="handleUpdate">
        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model="formData.model_name"
            type="text"
            label="Model Name"
            required
          />
          <USelect
            v-model="formData.provider"
            label="Provider"
            disabled
          >
            <option v-for="provider in providers" :key="provider.value" :value="provider.value">
              {{ provider.label }}
            </option>
          </USelect>
        </div>

        <UInput
          v-model="formData.api_base"
          type="text"
          label="API Base URL (Optional)"
        />

        <UInput
          v-model="formData.api_key_env"
          type="text"
          label="API Key Environment Variable"
        />

        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model.number="formData.input_cost_per_million"
            type="number"
            step="0.01"
            label="Input Cost (per 1M tokens)"
          />
          <UInput
            v-model.number="formData.output_cost_per_million"
            type="number"
            step="0.01"
            label="Output Cost (per 1M tokens)"
          />
        </div>

        <UInput
          v-model.number="formData.context_window"
          type="number"
          label="Context Window"
        />

        <div class="space-y-2">
          <p class="text-sm font-medium text-slate-700 dark:text-slate-300">Capabilities</p>
          <div class="flex flex-wrap gap-4">
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_streaming"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Streaming</span>
            </label>
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_function_calling"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Function Calling</span>
            </label>
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_vision"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Vision</span>
            </label>
            <label class="flex items-center gap-2">
              <input
                v-model="formData.supports_audio"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">Audio</span>
            </label>
          </div>
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showEditModal = false">
          Cancel
        </UButton>
        <UButton
          variant="primary"
          :loading="modelsStore.loading"
          @click="handleUpdate"
        >
          Save Changes
        </UButton>
      </template>
    </UModal>

    <!-- Delete Confirmation Modal -->
    <UModal
      :open="showDeleteModal"
      title="Delete Model"
      size="sm"
      @close="showDeleteModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to delete <strong>{{ selectedModel?.model_name }}</strong>?
        This action cannot be undone.
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showDeleteModal = false">
          Cancel
        </UButton>
        <UButton
          variant="danger"
          :loading="modelsStore.loading"
          @click="handleDelete"
        >
          Delete
        </UButton>
      </template>
    </UModal>
  </div>
</template>
