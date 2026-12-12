<script setup lang="ts">
import { ref, onMounted, computed } from 'vue'
import { useCacheStore } from '@/stores/cache'
import {
  CircleStackIcon,
  ArrowPathIcon,
  TrashIcon,
  CheckCircleIcon,
  XCircleIcon,
  ChartBarIcon,
  ClockIcon,
  ServerIcon,
  ExclamationTriangleIcon,
} from '@heroicons/vue/24/outline'

const cacheStore = useCacheStore()
const showFlushConfirm = ref(false)
const showConfigModal = ref(false)
const isRefreshing = ref(false)

// Config form
const configForm = ref({
  enabled: true,
  type: 'local' as 'local' | 'redis' | 'semantic',
  ttl_seconds: 3600,
  max_size_mb: 100,
  redis_url: '',
  similarity_threshold: 0.9,
})

const cacheTypeOptions = [
  { value: 'local', label: 'Local (In-Memory)', description: 'Fast, single-instance caching' },
  { value: 'redis', label: 'Redis', description: 'Distributed caching across instances' },
  { value: 'semantic', label: 'Semantic', description: 'Similarity-based caching for similar prompts' },
]

async function refresh() {
  isRefreshing.value = true
  await cacheStore.fetchStats()
  isRefreshing.value = false
}

async function flushCache() {
  await cacheStore.flushCache()
  showFlushConfirm.value = false
}

function openConfigModal() {
  if (cacheStore.stats) {
    configForm.value = {
      enabled: cacheStore.stats.enabled,
      type: cacheStore.stats.type,
      ttl_seconds: cacheStore.stats.ttl_seconds,
      max_size_mb: 100,
      redis_url: '',
      similarity_threshold: 0.9,
    }
  }
  showConfigModal.value = true
}

async function saveConfig() {
  await cacheStore.updateConfig(configForm.value)
  showConfigModal.value = false
}

function formatNumber(num: number) {
  return num.toLocaleString()
}

function formatDate(dateStr?: string) {
  if (!dateStr) return 'Never'
  return new Date(dateStr).toLocaleString()
}

onMounted(() => {
  cacheStore.fetchStats()
})
</script>

<template>
  <div class="space-y-6">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">Cache Management</h1>
        <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
          Monitor and manage response caching for improved performance
        </p>
      </div>
      <div class="flex items-center gap-3">
        <button
          @click="openConfigModal"
          class="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-700"
        >
          <ServerIcon class="h-4 w-4" />
          Configure
        </button>
        <button
          @click="showFlushConfirm = true"
          :disabled="!cacheStore.isEnabled || cacheStore.isFlushing"
          class="inline-flex items-center gap-2 rounded-lg border border-red-300 dark:border-red-700 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-900/20 disabled:opacity-50"
        >
          <TrashIcon class="h-4 w-4" />
          Flush Cache
        </button>
        <button
          @click="refresh"
          :disabled="isRefreshing"
          class="inline-flex items-center gap-2 rounded-lg bg-primary-600 px-4 py-2 text-sm font-medium text-white hover:bg-primary-700 disabled:opacity-50"
        >
          <ArrowPathIcon class="h-4 w-4" :class="{ 'animate-spin': isRefreshing }" />
          Refresh
        </button>
      </div>
    </div>

    <!-- Loading State -->
    <div v-if="cacheStore.loading && !cacheStore.stats" class="flex items-center justify-center py-12">
      <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary-600"></div>
    </div>

    <template v-else-if="cacheStore.stats">
      <!-- Status Overview -->
      <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
        <!-- Cache Status -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
          <div class="flex items-center gap-3">
            <div
              :class="[
                cacheStore.isEnabled
                  ? 'bg-green-100 dark:bg-green-900/30'
                  : 'bg-slate-100 dark:bg-slate-700',
                'rounded-full p-2',
              ]"
            >
              <CheckCircleIcon
                v-if="cacheStore.isEnabled"
                class="h-6 w-6 text-green-500"
              />
              <XCircleIcon v-else class="h-6 w-6 text-slate-400" />
            </div>
            <div>
              <p class="text-sm font-medium text-slate-600 dark:text-slate-400">Status</p>
              <p class="text-xl font-bold text-slate-900 dark:text-white">
                {{ cacheStore.isEnabled ? 'Enabled' : 'Disabled' }}
              </p>
            </div>
          </div>
        </div>

        <!-- Cache Type -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
          <div class="flex items-center gap-3">
            <div class="bg-purple-100 dark:bg-purple-900/30 rounded-full p-2">
              <CircleStackIcon class="h-6 w-6 text-purple-500" />
            </div>
            <div>
              <p class="text-sm font-medium text-slate-600 dark:text-slate-400">Type</p>
              <p class="text-xl font-bold text-slate-900 dark:text-white capitalize">
                {{ cacheStore.stats.type }}
              </p>
            </div>
          </div>
        </div>

        <!-- Hit Rate -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
          <div class="flex items-center gap-3">
            <div class="bg-blue-100 dark:bg-blue-900/30 rounded-full p-2">
              <ChartBarIcon class="h-6 w-6 text-blue-500" />
            </div>
            <div>
              <p class="text-sm font-medium text-slate-600 dark:text-slate-400">Hit Rate</p>
              <p
                :class="[
                  'text-xl font-bold',
                  cacheStore.hitRate >= 70
                    ? 'text-green-600 dark:text-green-400'
                    : cacheStore.hitRate >= 40
                    ? 'text-yellow-600 dark:text-yellow-400'
                    : 'text-red-600 dark:text-red-400',
                ]"
              >
                {{ cacheStore.hitRate.toFixed(1) }}%
              </p>
            </div>
          </div>
        </div>

        <!-- TTL -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
          <div class="flex items-center gap-3">
            <div class="bg-amber-100 dark:bg-amber-900/30 rounded-full p-2">
              <ClockIcon class="h-6 w-6 text-amber-500" />
            </div>
            <div>
              <p class="text-sm font-medium text-slate-600 dark:text-slate-400">TTL</p>
              <p class="text-xl font-bold text-slate-900 dark:text-white">
                {{ Math.round(cacheStore.stats.ttl_seconds / 60) }} min
              </p>
            </div>
          </div>
        </div>
      </div>

      <!-- Detailed Stats -->
      <div class="grid grid-cols-1 lg:grid-cols-2 gap-6">
        <!-- Cache Statistics -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700">
            <h2 class="text-lg font-semibold text-slate-900 dark:text-white">Cache Statistics</h2>
          </div>
          <div class="p-6 space-y-4">
            <div class="flex justify-between items-center">
              <span class="text-slate-600 dark:text-slate-400">Total Hits</span>
              <span class="text-lg font-semibold text-green-600 dark:text-green-400">
                {{ formatNumber(cacheStore.stats.hit_count) }}
              </span>
            </div>
            <div class="flex justify-between items-center">
              <span class="text-slate-600 dark:text-slate-400">Total Misses</span>
              <span class="text-lg font-semibold text-slate-900 dark:text-white">
                {{ formatNumber(cacheStore.stats.miss_count) }}
              </span>
            </div>
            <div class="flex justify-between items-center">
              <span class="text-slate-600 dark:text-slate-400">Total Entries</span>
              <span class="text-lg font-semibold text-slate-900 dark:text-white">
                {{ formatNumber(cacheStore.stats.entry_count) }}
              </span>
            </div>
            <div class="flex justify-between items-center">
              <span class="text-slate-600 dark:text-slate-400">Total Size</span>
              <span class="text-lg font-semibold text-slate-900 dark:text-white">
                {{ cacheStore.formattedSize }}
              </span>
            </div>
            <div class="flex justify-between items-center">
              <span class="text-slate-600 dark:text-slate-400">Last Flush</span>
              <span class="text-sm text-slate-500 dark:text-slate-400">
                {{ formatDate(cacheStore.stats.last_flush) }}
              </span>
            </div>
          </div>
        </div>

        <!-- Hit Rate Visualization -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700">
            <h2 class="text-lg font-semibold text-slate-900 dark:text-white">Hit Rate Distribution</h2>
          </div>
          <div class="p-6">
            <div class="relative pt-1">
              <div class="flex mb-2 items-center justify-between">
                <div>
                  <span class="text-xs font-semibold inline-block py-1 px-2 uppercase rounded-full text-green-600 bg-green-200 dark:bg-green-900/30">
                    Hits
                  </span>
                </div>
                <div class="text-right">
                  <span class="text-xs font-semibold inline-block text-green-600 dark:text-green-400">
                    {{ cacheStore.hitRate.toFixed(1) }}%
                  </span>
                </div>
              </div>
              <div class="overflow-hidden h-4 mb-4 text-xs flex rounded-full bg-slate-200 dark:bg-slate-700">
                <div
                  :style="{ width: `${cacheStore.hitRate}%` }"
                  class="shadow-none flex flex-col text-center whitespace-nowrap text-white justify-center bg-green-500 transition-all duration-500"
                ></div>
                <div
                  :style="{ width: `${100 - cacheStore.hitRate}%` }"
                  class="shadow-none flex flex-col text-center whitespace-nowrap text-white justify-center bg-slate-400 dark:bg-slate-600"
                ></div>
              </div>
              <div class="flex justify-between text-xs text-slate-500 dark:text-slate-400">
                <span>{{ formatNumber(cacheStore.stats.hit_count) }} hits</span>
                <span>{{ formatNumber(cacheStore.stats.miss_count) }} misses</span>
              </div>
            </div>

            <!-- Redis Status (if applicable) -->
            <div v-if="cacheStore.stats.type === 'redis'" class="mt-6 pt-4 border-t border-slate-200 dark:border-slate-700">
              <div class="flex items-center gap-2">
                <span class="text-slate-600 dark:text-slate-400">Redis Connection:</span>
                <span
                  :class="[
                    'inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-xs font-medium',
                    cacheStore.stats.redis_connected
                      ? 'bg-green-100 text-green-800 dark:bg-green-900/30 dark:text-green-400'
                      : 'bg-red-100 text-red-800 dark:bg-red-900/30 dark:text-red-400',
                  ]"
                >
                  <CheckCircleIcon v-if="cacheStore.stats.redis_connected" class="h-3 w-3" />
                  <XCircleIcon v-else class="h-3 w-3" />
                  {{ cacheStore.stats.redis_connected ? 'Connected' : 'Disconnected' }}
                </span>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Cache Tips -->
      <div class="rounded-xl bg-blue-50 dark:bg-blue-900/20 border border-blue-200 dark:border-blue-800 p-6">
        <h3 class="text-sm font-medium text-blue-800 dark:text-blue-300 mb-2">Cache Optimization Tips</h3>
        <ul class="text-sm text-blue-700 dark:text-blue-400 space-y-1 list-disc list-inside">
          <li v-if="cacheStore.hitRate < 40">
            Low hit rate detected. Consider increasing TTL or enabling semantic caching for similar prompts.
          </li>
          <li v-if="cacheStore.stats.entry_count > 10000">
            Large number of cache entries. Consider reducing TTL or setting a max size limit.
          </li>
          <li v-if="cacheStore.stats.type === 'local'">
            Using local cache. For multi-instance deployments, consider switching to Redis.
          </li>
          <li v-if="cacheStore.hitRate >= 70">
            Great hit rate! Your caching strategy is working well.
          </li>
        </ul>
      </div>
    </template>

    <!-- Error Alert -->
    <div
      v-if="cacheStore.error"
      class="rounded-lg bg-red-50 dark:bg-red-900/30 border border-red-200 dark:border-red-800 p-4"
    >
      <div class="flex items-center gap-2">
        <ExclamationTriangleIcon class="h-5 w-5 text-red-500" />
        <p class="text-sm text-red-700 dark:text-red-300">{{ cacheStore.error }}</p>
        <button
          @click="cacheStore.clearError"
          class="ml-auto text-sm text-red-600 hover:text-red-800 dark:text-red-400"
        >
          Dismiss
        </button>
      </div>
    </div>

    <!-- Flush Confirmation Modal -->
    <Teleport to="body">
      <div
        v-if="showFlushConfirm"
        class="fixed inset-0 z-50 flex items-center justify-center p-4"
      >
        <div class="fixed inset-0 bg-black/50" @click="showFlushConfirm = false"></div>
        <div class="relative bg-white dark:bg-slate-800 rounded-xl shadow-xl max-w-md w-full p-6">
          <div class="flex items-center gap-3 mb-4">
            <div class="bg-red-100 dark:bg-red-900/30 rounded-full p-2">
              <TrashIcon class="h-6 w-6 text-red-600 dark:text-red-400" />
            </div>
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">Flush Cache</h3>
          </div>
          <p class="text-slate-600 dark:text-slate-400 mb-6">
            Are you sure you want to flush the entire cache? This will remove all cached responses
            and may temporarily increase response times and costs.
          </p>
          <div class="flex gap-3 justify-end">
            <button
              @click="showFlushConfirm = false"
              class="px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
            >
              Cancel
            </button>
            <button
              @click="flushCache"
              :disabled="cacheStore.isFlushing"
              class="px-4 py-2 text-sm font-medium text-white bg-red-600 hover:bg-red-700 rounded-lg disabled:opacity-50"
            >
              {{ cacheStore.isFlushing ? 'Flushing...' : 'Flush Cache' }}
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- Config Modal -->
    <Teleport to="body">
      <div
        v-if="showConfigModal"
        class="fixed inset-0 z-50 flex items-center justify-center p-4"
      >
        <div class="fixed inset-0 bg-black/50" @click="showConfigModal = false"></div>
        <div class="relative bg-white dark:bg-slate-800 rounded-xl shadow-xl max-w-lg w-full">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700">
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">Cache Configuration</h3>
          </div>
          <div class="p-6 space-y-4">
            <!-- Enabled -->
            <div class="flex items-center justify-between">
              <div>
                <label class="text-sm font-medium text-slate-700 dark:text-slate-300">Enable Cache</label>
                <p class="text-xs text-slate-500 dark:text-slate-400">Turn caching on or off</p>
              </div>
              <button
                @click="configForm.enabled = !configForm.enabled"
                :class="[
                  'relative inline-flex h-6 w-11 items-center rounded-full transition-colors',
                  configForm.enabled ? 'bg-primary-600' : 'bg-slate-300 dark:bg-slate-600',
                ]"
              >
                <span
                  :class="[
                    'inline-block h-4 w-4 transform rounded-full bg-white transition-transform',
                    configForm.enabled ? 'translate-x-6' : 'translate-x-1',
                  ]"
                />
              </button>
            </div>

            <!-- Cache Type -->
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Cache Type
              </label>
              <div class="space-y-2">
                <label
                  v-for="option in cacheTypeOptions"
                  :key="option.value"
                  class="flex items-center gap-3 p-3 rounded-lg border cursor-pointer"
                  :class="[
                    configForm.type === option.value
                      ? 'border-primary-500 bg-primary-50 dark:bg-primary-900/20'
                      : 'border-slate-200 dark:border-slate-700 hover:bg-slate-50 dark:hover:bg-slate-700/50',
                  ]"
                >
                  <input
                    type="radio"
                    v-model="configForm.type"
                    :value="option.value"
                    class="text-primary-600"
                  />
                  <div>
                    <p class="font-medium text-slate-900 dark:text-white">{{ option.label }}</p>
                    <p class="text-xs text-slate-500 dark:text-slate-400">{{ option.description }}</p>
                  </div>
                </label>
              </div>
            </div>

            <!-- TTL -->
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                TTL (seconds)
              </label>
              <input
                v-model.number="configForm.ttl_seconds"
                type="number"
                min="60"
                max="86400"
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2 text-slate-900 dark:text-white"
              />
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
                {{ Math.round(configForm.ttl_seconds / 60) }} minutes
              </p>
            </div>

            <!-- Redis URL (conditional) -->
            <div v-if="configForm.type === 'redis'">
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Redis URL
              </label>
              <input
                v-model="configForm.redis_url"
                type="text"
                placeholder="redis://localhost:6379"
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2 text-slate-900 dark:text-white"
              />
            </div>

            <!-- Similarity Threshold (conditional) -->
            <div v-if="configForm.type === 'semantic'">
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Similarity Threshold
              </label>
              <input
                v-model.number="configForm.similarity_threshold"
                type="number"
                min="0.5"
                max="1.0"
                step="0.05"
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2 text-slate-900 dark:text-white"
              />
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
                Higher values require more similar prompts for cache hits
              </p>
            </div>
          </div>
          <div class="px-6 py-4 border-t border-slate-200 dark:border-slate-700 flex justify-end gap-3">
            <button
              @click="showConfigModal = false"
              class="px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
            >
              Cancel
            </button>
            <button
              @click="saveConfig"
              :disabled="cacheStore.loading"
              class="px-4 py-2 text-sm font-medium text-white bg-primary-600 hover:bg-primary-700 rounded-lg disabled:opacity-50"
            >
              {{ cacheStore.loading ? 'Saving...' : 'Save Configuration' }}
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
