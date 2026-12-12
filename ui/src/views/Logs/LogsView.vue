<script setup lang="ts">
import { ref, onMounted, computed, watch } from 'vue'
import { useMetricsStore } from '@/stores/metrics'
import { PageHeader } from '@/components/layout'
import { UCard, UButton, USelect, UBadge, USpinner } from '@/components/base'
import {
  MagnifyingGlassIcon,
  ArrowPathIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  DocumentDuplicateIcon,
  EyeIcon,
  UserIcon,
  CpuChipIcon,
  ChatBubbleLeftRightIcon,
} from '@heroicons/vue/24/outline'
import type { RequestLog } from '@/types'

const metricsStore = useMetricsStore()
const loading = ref(true)

const searchQuery = ref('')
const statusFilter = ref('')
const providerFilter = ref('')
const currentPage = ref(1)
const expandedRows = ref<Set<string>>(new Set())
const selectedLog = ref<RequestLog | null>(null)
const showDetailModal = ref(false)

const statusOptions = [
  { value: '', label: 'All Statuses' },
  { value: 'success', label: 'Success' },
  { value: 'error', label: 'Error' },
  { value: 'timeout', label: 'Timeout' },
]

const providerOptions = [
  { value: '', label: 'All Providers' },
  { value: 'openai', label: 'OpenAI' },
  { value: 'anthropic', label: 'Anthropic' },
  { value: 'groq', label: 'Groq' },
  { value: 'mistral', label: 'Mistral' },
  { value: 'google', label: 'Google' },
  { value: 'cohere', label: 'Cohere' },
]

// Use API data from store
const logs = computed(() => metricsStore.logs)

const filteredLogs = computed(() => {
  return logs.value.filter(log => {
    const matchesSearch = !searchQuery.value ||
      log.model.toLowerCase().includes(searchQuery.value.toLowerCase())
    const matchesStatus = !statusFilter.value || log.status === statusFilter.value
    const matchesProvider = !providerFilter.value || log.provider === providerFilter.value
    return matchesSearch && matchesStatus && matchesProvider
  })
})

// Group logs by session
const groupedLogs = computed(() => {
  const groups: Record<string, RequestLog[]> = {}
  for (const log of filteredLogs.value) {
    const sessionId = log.session_id || 'ungrouped'
    if (!groups[sessionId]) {
      groups[sessionId] = []
    }
    groups[sessionId].push(log)
  }
  return groups
})

async function fetchData() {
  loading.value = true
  await metricsStore.fetchLogs({
    page: currentPage.value,
    per_page: 50,
    status: statusFilter.value || undefined,
    provider: providerFilter.value || undefined,
    model: searchQuery.value || undefined,
  })
  loading.value = false
}

// Refetch when filters change
watch([statusFilter, providerFilter], () => {
  currentPage.value = 1
  fetchData()
})

onMounted(() => fetchData())

async function refresh() {
  await fetchData()
}

function toggleRow(id: string) {
  if (expandedRows.value.has(id)) {
    expandedRows.value.delete(id)
  } else {
    expandedRows.value.add(id)
  }
}

function viewDetail(log: RequestLog) {
  selectedLog.value = log
  showDetailModal.value = true
}

function closeModal() {
  showDetailModal.value = false
  selectedLog.value = null
}

function copyToClipboard(text: string) {
  navigator.clipboard.writeText(text)
}

function formatDate(date: string) {
  const d = new Date(date)
  return d.toLocaleString('en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  })
}

function formatFullDate(date: string) {
  return new Date(date).toLocaleString()
}

function getStatusVariant(status: string) {
  switch (status) {
    case 'success': return 'success'
    case 'error': return 'danger'
    case 'timeout': return 'warning'
    default: return 'neutral'
  }
}

function getProviderColor(provider: string) {
  const colors: Record<string, string> = {
    openai: 'text-green-600 dark:text-green-400',
    anthropic: 'text-amber-600 dark:text-amber-400',
    groq: 'text-purple-600 dark:text-purple-400',
    mistral: 'text-orange-600 dark:text-orange-400',
    google: 'text-blue-600 dark:text-blue-400',
    cohere: 'text-pink-600 dark:text-pink-400',
  }
  return colors[provider] || 'text-slate-600 dark:text-slate-400'
}

function getRoleColor(role: string) {
  switch (role) {
    case 'system':
      return 'bg-purple-100 text-purple-800 dark:bg-purple-900/30 dark:text-purple-400'
    case 'user':
      return 'bg-blue-100 text-blue-800 dark:bg-blue-900/30 dark:text-blue-400'
    case 'assistant':
      return 'bg-green-100 text-green-800 dark:bg-green-900/30 dark:text-green-400'
    default:
      return 'bg-slate-100 text-slate-800 dark:bg-slate-700 dark:text-slate-400'
  }
}

function getRoleIcon(role: string) {
  switch (role) {
    case 'system':
      return CpuChipIcon
    case 'user':
      return UserIcon
    case 'assistant':
      return ChatBubbleLeftRightIcon
    default:
      return ChatBubbleLeftRightIcon
  }
}

function truncateText(text: string, maxLength = 100) {
  if (text.length <= maxLength) return text
  return text.slice(0, maxLength) + '...'
}
</script>

<template>
  <div>
    <PageHeader
      title="Request Logs"
      description="View and search through API request history with full message content"
    >
      <template #actions>
        <UButton variant="secondary" @click="refresh">
          <ArrowPathIcon class="h-5 w-5" :class="{ 'animate-spin': loading }" />
          Refresh
        </UButton>
      </template>
    </PageHeader>

    <!-- Filters -->
    <UCard class="mb-6" padding="md">
      <div class="flex flex-col sm:flex-row gap-4">
        <div class="flex-1">
          <div class="relative">
            <MagnifyingGlassIcon class="absolute left-3 top-1/2 -translate-y-1/2 h-5 w-5 text-slate-400" />
            <input
              v-model="searchQuery"
              type="text"
              placeholder="Search by model..."
              class="input-base pl-10"
            />
          </div>
        </div>
        <div class="flex gap-3">
          <USelect
            v-model="statusFilter"
            :options="statusOptions"
            placeholder="Status"
          />
          <USelect
            v-model="providerFilter"
            :options="providerOptions"
            placeholder="Provider"
          />
        </div>
      </div>
    </UCard>

    <UCard padding="none">
      <div v-if="loading" class="flex items-center justify-center py-12">
        <USpinner size="lg" />
      </div>

      <div v-else class="overflow-x-auto">
        <table class="w-full">
          <thead class="bg-slate-50 dark:bg-slate-800/50">
            <tr>
              <th class="table-header w-10"></th>
              <th class="table-header">Time</th>
              <th class="table-header">Model</th>
              <th class="table-header">Provider</th>
              <th class="table-header">Tokens</th>
              <th class="table-header">Cost</th>
              <th class="table-header">Latency</th>
              <th class="table-header">Status</th>
              <th class="table-header w-20">Actions</th>
            </tr>
          </thead>
          <tbody>
            <template v-for="log in filteredLogs" :key="log.id">
              <!-- Main Row -->
              <tr
                class="table-row-hover cursor-pointer"
                @click="toggleRow(log.id)"
              >
                <td class="table-cell">
                  <button class="p-1 hover:bg-slate-100 dark:hover:bg-slate-700 rounded">
                    <ChevronDownIcon
                      v-if="expandedRows.has(log.id)"
                      class="h-4 w-4 text-slate-400"
                    />
                    <ChevronRightIcon v-else class="h-4 w-4 text-slate-400" />
                  </button>
                </td>
                <td class="table-cell font-mono text-sm text-slate-500 dark:text-slate-400">
                  {{ formatDate(log.created_at) }}
                </td>
                <td class="table-cell">
                  <code class="px-2 py-1 rounded bg-slate-100 dark:bg-slate-800 text-sm">
                    {{ log.model }}
                  </code>
                </td>
                <td class="table-cell">
                  <span :class="['font-medium capitalize', getProviderColor(log.provider)]">
                    {{ log.provider }}
                  </span>
                </td>
                <td class="table-cell">
                  <div class="text-sm">
                    <span class="text-slate-900 dark:text-white">{{ log.input_tokens.toLocaleString() }}</span>
                    <span class="text-slate-400"> / </span>
                    <span class="text-slate-900 dark:text-white">{{ log.output_tokens.toLocaleString() }}</span>
                  </div>
                </td>
                <td class="table-cell font-mono">
                  ${{ log.cost.toFixed(4) }}
                </td>
                <td class="table-cell">
                  {{ log.latency_ms.toLocaleString() }}ms
                </td>
                <td class="table-cell">
                  <UBadge :variant="getStatusVariant(log.status)" dot>
                    {{ log.status }}
                  </UBadge>
                </td>
                <td class="table-cell" @click.stop>
                  <button
                    @click="viewDetail(log)"
                    class="p-1.5 hover:bg-slate-100 dark:hover:bg-slate-700 rounded text-slate-500 hover:text-slate-700 dark:text-slate-400"
                    title="View Details"
                  >
                    <EyeIcon class="h-4 w-4" />
                  </button>
                </td>
              </tr>

              <!-- Expanded Detail Row -->
              <tr v-if="expandedRows.has(log.id)" class="bg-slate-50 dark:bg-slate-800/30">
                <td colspan="9" class="px-6 py-4">
                  <div class="space-y-4">
                    <!-- Request Messages -->
                    <div v-if="log.request_messages?.length">
                      <h4 class="text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                        Request Messages
                      </h4>
                      <div class="space-y-2">
                        <div
                          v-for="(msg, idx) in log.request_messages"
                          :key="idx"
                          class="rounded-lg border border-slate-200 dark:border-slate-700 p-3"
                        >
                          <div class="flex items-center gap-2 mb-2">
                            <span :class="[getRoleColor(msg.role), 'inline-flex items-center gap-1 px-2 py-0.5 rounded text-xs font-medium']">
                              <component :is="getRoleIcon(msg.role)" class="h-3 w-3" />
                              {{ msg.role }}
                            </span>
                            <span v-if="msg.name" class="text-xs text-slate-500">{{ msg.name }}</span>
                          </div>
                          <p class="text-sm text-slate-600 dark:text-slate-300 whitespace-pre-wrap">
                            {{ msg.content }}
                          </p>
                        </div>
                      </div>
                    </div>

                    <!-- Response Content -->
                    <div v-if="log.response_content">
                      <div class="flex items-center justify-between mb-2">
                        <h4 class="text-sm font-medium text-slate-700 dark:text-slate-300">
                          Response
                        </h4>
                        <button
                          @click="copyToClipboard(log.response_content)"
                          class="p-1 hover:bg-slate-200 dark:hover:bg-slate-600 rounded text-slate-500"
                          title="Copy to clipboard"
                        >
                          <DocumentDuplicateIcon class="h-4 w-4" />
                        </button>
                      </div>
                      <div class="rounded-lg border border-slate-200 dark:border-slate-700 p-3 bg-white dark:bg-slate-900">
                        <p class="text-sm text-slate-600 dark:text-slate-300 whitespace-pre-wrap">
                          {{ log.response_content }}
                        </p>
                      </div>
                    </div>

                    <!-- Error Message -->
                    <div v-if="log.error_message" class="rounded-lg border border-red-200 dark:border-red-800 bg-red-50 dark:bg-red-900/20 p-3">
                      <h4 class="text-sm font-medium text-red-700 dark:text-red-400 mb-1">Error</h4>
                      <p class="text-sm text-red-600 dark:text-red-300">{{ log.error_message }}</p>
                    </div>

                    <!-- Metadata -->
                    <div v-if="log.metadata && Object.keys(log.metadata).length" class="text-sm">
                      <h4 class="font-medium text-slate-700 dark:text-slate-300 mb-2">Metadata</h4>
                      <div class="grid grid-cols-2 gap-2">
                        <div v-for="(value, key) in log.metadata" :key="key" class="flex justify-between">
                          <span class="text-slate-500 dark:text-slate-400">{{ key }}:</span>
                          <span class="text-slate-900 dark:text-white">{{ value }}</span>
                        </div>
                      </div>
                    </div>

                    <!-- Session ID -->
                    <div v-if="log.session_id" class="text-sm text-slate-500 dark:text-slate-400">
                      Session: <code class="px-1.5 py-0.5 bg-slate-100 dark:bg-slate-800 rounded">{{ log.session_id }}</code>
                    </div>

                    <!-- No message content available -->
                    <div
                      v-if="!log.request_messages?.length && !log.response_content"
                      class="text-sm text-slate-500 dark:text-slate-400 italic"
                    >
                      Message content not stored. Enable "Store prompts in logs" in Settings to capture request/response content.
                    </div>
                  </div>
                </td>
              </tr>
            </template>
          </tbody>
        </table>
      </div>

      <div
        v-if="!loading && !filteredLogs.length"
        class="text-center py-12"
      >
        <p class="text-slate-500 dark:text-slate-400">No logs found matching your filters</p>
      </div>

      <!-- Pagination -->
      <div v-if="metricsStore.totalLogs > 50" class="flex items-center justify-between px-6 py-4 border-t border-slate-200 dark:border-slate-700">
        <p class="text-sm text-slate-500 dark:text-slate-400">
          Showing {{ ((currentPage - 1) * 50) + 1 }} - {{ Math.min(currentPage * 50, metricsStore.totalLogs) }} of {{ metricsStore.totalLogs }} logs
        </p>
        <div class="flex gap-2">
          <button
            :disabled="currentPage === 1"
            @click="currentPage--; fetchData()"
            class="px-3 py-1.5 text-sm border border-slate-300 dark:border-slate-600 rounded-lg disabled:opacity-50 hover:bg-slate-50 dark:hover:bg-slate-700"
          >
            Previous
          </button>
          <button
            :disabled="currentPage * 50 >= metricsStore.totalLogs"
            @click="currentPage++; fetchData()"
            class="px-3 py-1.5 text-sm border border-slate-300 dark:border-slate-600 rounded-lg disabled:opacity-50 hover:bg-slate-50 dark:hover:bg-slate-700"
          >
            Next
          </button>
        </div>
      </div>
    </UCard>

    <!-- Detail Modal -->
    <Teleport to="body">
      <div
        v-if="showDetailModal && selectedLog"
        class="fixed inset-0 z-50 flex items-center justify-center p-4"
      >
        <div class="fixed inset-0 bg-black/50" @click="closeModal"></div>
        <div class="relative bg-white dark:bg-slate-800 rounded-xl shadow-xl max-w-4xl w-full max-h-[90vh] overflow-hidden">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700 flex items-center justify-between">
            <div>
              <h3 class="text-lg font-semibold text-slate-900 dark:text-white">Request Details</h3>
              <p class="text-sm text-slate-500 dark:text-slate-400">{{ formatFullDate(selectedLog.created_at) }}</p>
            </div>
            <button
              @click="closeModal"
              class="p-2 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
            >
              <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M6 18L18 6M6 6l12 12" />
              </svg>
            </button>
          </div>
          <div class="p-6 overflow-y-auto max-h-[calc(90vh-80px)]">
            <!-- Summary -->
            <div class="grid grid-cols-2 md:grid-cols-4 gap-4 mb-6">
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Model</p>
                <p class="font-medium text-slate-900 dark:text-white">{{ selectedLog.model }}</p>
              </div>
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Provider</p>
                <p :class="['font-medium capitalize', getProviderColor(selectedLog.provider)]">{{ selectedLog.provider }}</p>
              </div>
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Tokens (in/out)</p>
                <p class="font-medium text-slate-900 dark:text-white">{{ selectedLog.input_tokens }} / {{ selectedLog.output_tokens }}</p>
              </div>
              <div>
                <p class="text-sm text-slate-500 dark:text-slate-400">Cost</p>
                <p class="font-medium text-slate-900 dark:text-white">${{ selectedLog.cost.toFixed(6) }}</p>
              </div>
            </div>

            <!-- Messages -->
            <div v-if="selectedLog.request_messages?.length" class="mb-6">
              <h4 class="text-sm font-medium text-slate-700 dark:text-slate-300 mb-3">Request Messages</h4>
              <div class="space-y-3">
                <div
                  v-for="(msg, idx) in selectedLog.request_messages"
                  :key="idx"
                  class="rounded-lg border border-slate-200 dark:border-slate-700 p-4"
                >
                  <div class="flex items-center gap-2 mb-2">
                    <span :class="[getRoleColor(msg.role), 'inline-flex items-center gap-1 px-2.5 py-1 rounded text-xs font-medium']">
                      <component :is="getRoleIcon(msg.role)" class="h-3.5 w-3.5" />
                      {{ msg.role }}
                    </span>
                    <button
                      @click="copyToClipboard(msg.content)"
                      class="ml-auto p-1 hover:bg-slate-100 dark:hover:bg-slate-700 rounded text-slate-400"
                    >
                      <DocumentDuplicateIcon class="h-4 w-4" />
                    </button>
                  </div>
                  <pre class="text-sm text-slate-600 dark:text-slate-300 whitespace-pre-wrap font-sans">{{ msg.content }}</pre>
                </div>
              </div>
            </div>

            <!-- Response -->
            <div v-if="selectedLog.response_content" class="mb-6">
              <div class="flex items-center justify-between mb-3">
                <h4 class="text-sm font-medium text-slate-700 dark:text-slate-300">Response</h4>
                <button
                  @click="copyToClipboard(selectedLog.response_content!)"
                  class="p-1 hover:bg-slate-100 dark:hover:bg-slate-700 rounded text-slate-400"
                >
                  <DocumentDuplicateIcon class="h-4 w-4" />
                </button>
              </div>
              <div class="rounded-lg border border-slate-200 dark:border-slate-700 p-4 bg-slate-50 dark:bg-slate-900">
                <pre class="text-sm text-slate-600 dark:text-slate-300 whitespace-pre-wrap font-sans">{{ selectedLog.response_content }}</pre>
              </div>
            </div>

            <!-- Error -->
            <div v-if="selectedLog.error_message" class="rounded-lg border border-red-200 dark:border-red-800 bg-red-50 dark:bg-red-900/20 p-4">
              <h4 class="text-sm font-medium text-red-700 dark:text-red-400 mb-2">Error Message</h4>
              <p class="text-sm text-red-600 dark:text-red-300">{{ selectedLog.error_message }}</p>
            </div>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
