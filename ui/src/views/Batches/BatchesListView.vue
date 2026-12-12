<script setup lang="ts">
import { ref, onMounted, onUnmounted, computed } from 'vue'
import { useBatchesStore } from '@/stores/batches'
import type { BatchJob } from '@/types'
import {
  QueueListIcon,
  ArrowPathIcon,
  PlusIcon,
  XMarkIcon,
  CheckCircleIcon,
  ClockIcon,
  ExclamationCircleIcon,
  DocumentArrowDownIcon,
  EyeIcon,
  StopIcon,
} from '@heroicons/vue/24/outline'

const batchesStore = useBatchesStore()
const showCreateModal = ref(false)
const showDetailModal = ref(false)
const selectedBatch = ref<BatchJob | null>(null)
const refreshInterval = ref<ReturnType<typeof setInterval> | null>(null)

const createForm = ref({
  input_file_id: '',
  endpoint: '/v1/chat/completions',
  completion_window: '24h',
  metadata: {} as Record<string, string>,
})

const endpointOptions = [
  { value: '/v1/chat/completions', label: 'Chat Completions' },
  { value: '/v1/embeddings', label: 'Embeddings' },
]

const statusColors: Record<string, string> = {
  validating: 'bg-blue-100 text-blue-800 dark:bg-blue-900/30 dark:text-blue-400',
  in_progress: 'bg-yellow-100 text-yellow-800 dark:bg-yellow-900/30 dark:text-yellow-400',
  completed: 'bg-green-100 text-green-800 dark:bg-green-900/30 dark:text-green-400',
  failed: 'bg-red-100 text-red-800 dark:bg-red-900/30 dark:text-red-400',
  expired: 'bg-slate-100 text-slate-800 dark:bg-slate-700 dark:text-slate-400',
  cancelling: 'bg-orange-100 text-orange-800 dark:bg-orange-900/30 dark:text-orange-400',
  cancelled: 'bg-slate-100 text-slate-800 dark:bg-slate-700 dark:text-slate-400',
}

const statusIcons: Record<string, typeof CheckCircleIcon> = {
  validating: ClockIcon,
  in_progress: ArrowPathIcon,
  completed: CheckCircleIcon,
  failed: ExclamationCircleIcon,
  expired: ClockIcon,
  cancelling: StopIcon,
  cancelled: XMarkIcon,
}

function getStatusColor(status: string) {
  return statusColors[status] || 'bg-slate-100 text-slate-800'
}

function getStatusIcon(status: string) {
  return statusIcons[status] || ClockIcon
}

function formatDate(dateStr?: string) {
  if (!dateStr) return 'N/A'
  return new Date(dateStr).toLocaleString()
}

function getProgress(batch: BatchJob) {
  const total = batch.request_counts.total
  if (total === 0) return 0
  return Math.round(((batch.request_counts.completed + batch.request_counts.failed) / total) * 100)
}

async function refresh() {
  await batchesStore.fetchBatches(batchesStore.currentPage)
}

function viewDetail(batch: BatchJob) {
  selectedBatch.value = batch
  showDetailModal.value = true
}

async function createBatch() {
  const result = await batchesStore.createBatch(createForm.value)
  if (result) {
    showCreateModal.value = false
    createForm.value = {
      input_file_id: '',
      endpoint: '/v1/chat/completions',
      completion_window: '24h',
      metadata: {},
    }
  }
}

async function cancelBatch(id: string) {
  if (!confirm('Are you sure you want to cancel this batch job?')) return
  await batchesStore.cancelBatch(id)
}

// Auto-refresh for pending batches
function startAutoRefresh() {
  stopAutoRefresh()
  refreshInterval.value = setInterval(() => {
    if (batchesStore.pendingBatches.length > 0) {
      batchesStore.pendingBatches.forEach((b) => {
        batchesStore.refreshBatch(b.id)
      })
    }
  }, 10000)
}

function stopAutoRefresh() {
  if (refreshInterval.value) {
    clearInterval(refreshInterval.value)
    refreshInterval.value = null
  }
}

onMounted(() => {
  batchesStore.fetchBatches()
  startAutoRefresh()
})

onUnmounted(() => {
  stopAutoRefresh()
})
</script>

<template>
  <div class="space-y-6">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">Batch Jobs</h1>
        <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
          Manage OpenAI-compatible batch processing jobs
        </p>
      </div>
      <div class="flex items-center gap-3">
        <button
          @click="refresh"
          :disabled="batchesStore.loading"
          class="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-700"
        >
          <ArrowPathIcon class="h-4 w-4" :class="{ 'animate-spin': batchesStore.loading }" />
          Refresh
        </button>
        <button
          @click="showCreateModal = true"
          class="inline-flex items-center gap-2 rounded-lg bg-primary-600 px-4 py-2 text-sm font-medium text-white hover:bg-primary-700"
        >
          <PlusIcon class="h-4 w-4" />
          Create Batch
        </button>
      </div>
    </div>

    <!-- Stats Cards -->
    <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4">
        <div class="flex items-center gap-3">
          <div class="bg-blue-100 dark:bg-blue-900/30 rounded-full p-2">
            <QueueListIcon class="h-5 w-5 text-blue-600 dark:text-blue-400" />
          </div>
          <div>
            <p class="text-sm text-slate-500 dark:text-slate-400">Total Batches</p>
            <p class="text-xl font-bold text-slate-900 dark:text-white">{{ batchesStore.totalBatches }}</p>
          </div>
        </div>
      </div>
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4">
        <div class="flex items-center gap-3">
          <div class="bg-yellow-100 dark:bg-yellow-900/30 rounded-full p-2">
            <ClockIcon class="h-5 w-5 text-yellow-600 dark:text-yellow-400" />
          </div>
          <div>
            <p class="text-sm text-slate-500 dark:text-slate-400">In Progress</p>
            <p class="text-xl font-bold text-slate-900 dark:text-white">{{ batchesStore.pendingBatches.length }}</p>
          </div>
        </div>
      </div>
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4">
        <div class="flex items-center gap-3">
          <div class="bg-green-100 dark:bg-green-900/30 rounded-full p-2">
            <CheckCircleIcon class="h-5 w-5 text-green-600 dark:text-green-400" />
          </div>
          <div>
            <p class="text-sm text-slate-500 dark:text-slate-400">Completed</p>
            <p class="text-xl font-bold text-slate-900 dark:text-white">{{ batchesStore.completedBatches.length }}</p>
          </div>
        </div>
      </div>
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4">
        <div class="flex items-center gap-3">
          <div class="bg-red-100 dark:bg-red-900/30 rounded-full p-2">
            <ExclamationCircleIcon class="h-5 w-5 text-red-600 dark:text-red-400" />
          </div>
          <div>
            <p class="text-sm text-slate-500 dark:text-slate-400">Failed</p>
            <p class="text-xl font-bold text-slate-900 dark:text-white">{{ batchesStore.failedBatches.length }}</p>
          </div>
        </div>
      </div>
    </div>

    <!-- Batches Table -->
    <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
      <div v-if="batchesStore.loading && !batchesStore.batches.length" class="flex items-center justify-center py-12">
        <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary-600"></div>
      </div>

      <div v-else-if="batchesStore.batches.length === 0" class="p-8 text-center">
        <QueueListIcon class="h-12 w-12 mx-auto text-slate-300 dark:text-slate-600 mb-4" />
        <p class="text-slate-500 dark:text-slate-400">No batch jobs found</p>
        <p class="text-sm text-slate-400 dark:text-slate-500 mt-1">
          Create a batch job to process multiple requests efficiently
        </p>
      </div>

      <div v-else class="overflow-x-auto">
        <table class="w-full">
          <thead class="bg-slate-50 dark:bg-slate-900/50">
            <tr>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Batch ID
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Endpoint
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Status
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Progress
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Created
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Actions
              </th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-200 dark:divide-slate-700">
            <tr
              v-for="batch in batchesStore.batches"
              :key="batch.id"
              class="hover:bg-slate-50 dark:hover:bg-slate-700/50"
            >
              <td class="px-6 py-4 whitespace-nowrap">
                <code class="text-sm text-slate-900 dark:text-white">{{ batch.id.slice(0, 12) }}...</code>
              </td>
              <td class="px-6 py-4 whitespace-nowrap text-sm text-slate-500 dark:text-slate-400">
                {{ batch.endpoint }}
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <span
                  :class="[
                    getStatusColor(batch.status),
                    'inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-xs font-medium',
                  ]"
                >
                  <component
                    :is="getStatusIcon(batch.status)"
                    class="h-3.5 w-3.5"
                    :class="{ 'animate-spin': batch.status === 'in_progress' }"
                  />
                  {{ batch.status }}
                </span>
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <div class="flex items-center gap-2">
                  <div class="flex-1 h-2 bg-slate-200 dark:bg-slate-700 rounded-full overflow-hidden max-w-[100px]">
                    <div
                      class="h-full bg-primary-600 transition-all duration-300"
                      :style="{ width: `${getProgress(batch)}%` }"
                    ></div>
                  </div>
                  <span class="text-xs text-slate-500 dark:text-slate-400">
                    {{ batch.request_counts.completed }}/{{ batch.request_counts.total }}
                  </span>
                </div>
              </td>
              <td class="px-6 py-4 whitespace-nowrap text-sm text-slate-500 dark:text-slate-400">
                {{ formatDate(batch.created_at) }}
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <div class="flex items-center gap-2">
                  <button
                    @click="viewDetail(batch)"
                    class="p-1.5 text-slate-400 hover:text-slate-600 hover:bg-slate-100 dark:hover:bg-slate-700 rounded"
                    title="View Details"
                  >
                    <EyeIcon class="h-4 w-4" />
                  </button>
                  <button
                    v-if="batch.output_file_id"
                    class="p-1.5 text-slate-400 hover:text-primary-600 hover:bg-primary-50 dark:hover:bg-primary-900/20 rounded"
                    title="Download Results"
                  >
                    <DocumentArrowDownIcon class="h-4 w-4" />
                  </button>
                  <button
                    v-if="batch.status === 'validating' || batch.status === 'in_progress'"
                    @click="cancelBatch(batch.id)"
                    class="p-1.5 text-slate-400 hover:text-red-600 hover:bg-red-50 dark:hover:bg-red-900/20 rounded"
                    title="Cancel Batch"
                  >
                    <StopIcon class="h-4 w-4" />
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <!-- Pagination -->
      <div
        v-if="batchesStore.totalPages > 1"
        class="flex items-center justify-between px-6 py-4 border-t border-slate-200 dark:border-slate-700"
      >
        <p class="text-sm text-slate-500 dark:text-slate-400">
          Page {{ batchesStore.currentPage }} of {{ batchesStore.totalPages }}
        </p>
        <div class="flex gap-2">
          <button
            :disabled="batchesStore.currentPage === 1"
            @click="batchesStore.fetchBatches(batchesStore.currentPage - 1)"
            class="px-3 py-1.5 text-sm border border-slate-300 dark:border-slate-600 rounded-lg disabled:opacity-50"
          >
            Previous
          </button>
          <button
            :disabled="batchesStore.currentPage >= batchesStore.totalPages"
            @click="batchesStore.fetchBatches(batchesStore.currentPage + 1)"
            class="px-3 py-1.5 text-sm border border-slate-300 dark:border-slate-600 rounded-lg disabled:opacity-50"
          >
            Next
          </button>
        </div>
      </div>
    </div>

    <!-- Error Alert -->
    <div
      v-if="batchesStore.error"
      class="rounded-lg bg-red-50 dark:bg-red-900/30 border border-red-200 dark:border-red-800 p-4"
    >
      <div class="flex items-center gap-2">
        <ExclamationCircleIcon class="h-5 w-5 text-red-500" />
        <p class="text-sm text-red-700 dark:text-red-300">{{ batchesStore.error }}</p>
        <button
          @click="batchesStore.clearError"
          class="ml-auto text-sm text-red-600 hover:text-red-800 dark:text-red-400"
        >
          Dismiss
        </button>
      </div>
    </div>

    <!-- Create Modal -->
    <Teleport to="body">
      <div
        v-if="showCreateModal"
        class="fixed inset-0 z-50 flex items-center justify-center p-4"
      >
        <div class="fixed inset-0 bg-black/50" @click="showCreateModal = false"></div>
        <div class="relative bg-white dark:bg-slate-800 rounded-xl shadow-xl max-w-lg w-full">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700">
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">Create Batch Job</h3>
          </div>
          <div class="p-6 space-y-4">
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Input File ID
              </label>
              <input
                v-model="createForm.input_file_id"
                type="text"
                placeholder="file-abc123..."
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
              />
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
                Upload a JSONL file first using the Files API
              </p>
            </div>
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Endpoint
              </label>
              <select
                v-model="createForm.endpoint"
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
              >
                <option v-for="opt in endpointOptions" :key="opt.value" :value="opt.value">
                  {{ opt.label }}
                </option>
              </select>
            </div>
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Completion Window
              </label>
              <select
                v-model="createForm.completion_window"
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
              >
                <option value="24h">24 hours</option>
              </select>
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
                Maximum time to process the batch (currently only 24h supported)
              </p>
            </div>
          </div>
          <div class="px-6 py-4 border-t border-slate-200 dark:border-slate-700 flex justify-end gap-3">
            <button
              @click="showCreateModal = false"
              class="px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
            >
              Cancel
            </button>
            <button
              @click="createBatch"
              :disabled="batchesStore.loading || !createForm.input_file_id"
              class="px-4 py-2 text-sm font-medium text-white bg-primary-600 hover:bg-primary-700 rounded-lg disabled:opacity-50"
            >
              {{ batchesStore.loading ? 'Creating...' : 'Create Batch' }}
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- Detail Modal -->
    <Teleport to="body">
      <div
        v-if="showDetailModal && selectedBatch"
        class="fixed inset-0 z-50 flex items-center justify-center p-4"
      >
        <div class="fixed inset-0 bg-black/50" @click="showDetailModal = false"></div>
        <div class="relative bg-white dark:bg-slate-800 rounded-xl shadow-xl max-w-2xl w-full max-h-[90vh] overflow-y-auto">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700 flex items-center justify-between">
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">Batch Details</h3>
            <button
              @click="showDetailModal = false"
              class="p-2 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
            >
              <XMarkIcon class="h-5 w-5" />
            </button>
          </div>
          <div class="p-6 space-y-4">
            <div class="grid grid-cols-2 gap-4">
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Batch ID</p>
                <code class="text-sm font-mono text-slate-900 dark:text-white">{{ selectedBatch.id }}</code>
              </div>
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Status</p>
                <span
                  :class="[
                    getStatusColor(selectedBatch.status),
                    'inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-xs font-medium',
                  ]"
                >
                  {{ selectedBatch.status }}
                </span>
              </div>
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Endpoint</p>
                <p class="text-sm text-slate-900 dark:text-white">{{ selectedBatch.endpoint }}</p>
              </div>
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Completion Window</p>
                <p class="text-sm text-slate-900 dark:text-white">{{ selectedBatch.completion_window }}</p>
              </div>
            </div>

            <div class="border-t border-slate-200 dark:border-slate-700 pt-4">
              <h4 class="font-medium text-slate-900 dark:text-white mb-3">Request Counts</h4>
              <div class="grid grid-cols-3 gap-4">
                <div class="bg-slate-50 dark:bg-slate-900/50 rounded-lg p-3 text-center">
                  <p class="text-2xl font-bold text-slate-900 dark:text-white">{{ selectedBatch.request_counts.total }}</p>
                  <p class="text-xs text-slate-500 dark:text-slate-400">Total</p>
                </div>
                <div class="bg-green-50 dark:bg-green-900/20 rounded-lg p-3 text-center">
                  <p class="text-2xl font-bold text-green-600 dark:text-green-400">{{ selectedBatch.request_counts.completed }}</p>
                  <p class="text-xs text-slate-500 dark:text-slate-400">Completed</p>
                </div>
                <div class="bg-red-50 dark:bg-red-900/20 rounded-lg p-3 text-center">
                  <p class="text-2xl font-bold text-red-600 dark:text-red-400">{{ selectedBatch.request_counts.failed }}</p>
                  <p class="text-xs text-slate-500 dark:text-slate-400">Failed</p>
                </div>
              </div>
            </div>

            <div class="border-t border-slate-200 dark:border-slate-700 pt-4">
              <h4 class="font-medium text-slate-900 dark:text-white mb-3">Timeline</h4>
              <div class="space-y-2 text-sm">
                <div class="flex justify-between">
                  <span class="text-slate-500 dark:text-slate-400">Created</span>
                  <span class="text-slate-900 dark:text-white">{{ formatDate(selectedBatch.created_at) }}</span>
                </div>
                <div v-if="selectedBatch.in_progress_at" class="flex justify-between">
                  <span class="text-slate-500 dark:text-slate-400">Started</span>
                  <span class="text-slate-900 dark:text-white">{{ formatDate(selectedBatch.in_progress_at) }}</span>
                </div>
                <div v-if="selectedBatch.completed_at" class="flex justify-between">
                  <span class="text-slate-500 dark:text-slate-400">Completed</span>
                  <span class="text-slate-900 dark:text-white">{{ formatDate(selectedBatch.completed_at) }}</span>
                </div>
                <div v-if="selectedBatch.failed_at" class="flex justify-between">
                  <span class="text-slate-500 dark:text-slate-400">Failed</span>
                  <span class="text-red-600 dark:text-red-400">{{ formatDate(selectedBatch.failed_at) }}</span>
                </div>
                <div v-if="selectedBatch.expires_at" class="flex justify-between">
                  <span class="text-slate-500 dark:text-slate-400">Expires</span>
                  <span class="text-slate-900 dark:text-white">{{ formatDate(selectedBatch.expires_at) }}</span>
                </div>
              </div>
            </div>

            <div v-if="selectedBatch.output_file_id || selectedBatch.error_file_id" class="border-t border-slate-200 dark:border-slate-700 pt-4">
              <h4 class="font-medium text-slate-900 dark:text-white mb-3">Output Files</h4>
              <div class="space-y-2">
                <div v-if="selectedBatch.output_file_id" class="flex items-center justify-between bg-slate-50 dark:bg-slate-900/50 rounded-lg p-3">
                  <div>
                    <p class="text-sm font-medium text-slate-900 dark:text-white">Results File</p>
                    <code class="text-xs text-slate-500">{{ selectedBatch.output_file_id }}</code>
                  </div>
                  <button class="text-primary-600 hover:text-primary-700 text-sm font-medium">
                    Download
                  </button>
                </div>
                <div v-if="selectedBatch.error_file_id" class="flex items-center justify-between bg-red-50 dark:bg-red-900/20 rounded-lg p-3">
                  <div>
                    <p class="text-sm font-medium text-red-700 dark:text-red-400">Error File</p>
                    <code class="text-xs text-red-500">{{ selectedBatch.error_file_id }}</code>
                  </div>
                  <button class="text-red-600 hover:text-red-700 text-sm font-medium">
                    Download
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
