<script setup lang="ts">
import { ref, onMounted, onUnmounted, computed } from 'vue'
import { useHealthStore } from '@/stores/health'
import { useModelsStore } from '@/stores/models'
import {
  HeartIcon,
  ServerIcon,
  ClockIcon,
  ArrowPathIcon,
  CheckCircleIcon,
  ExclamationCircleIcon,
  ExclamationTriangleIcon,
  SignalIcon,
  CubeIcon,
} from '@heroicons/vue/24/outline'

const healthStore = useHealthStore()
const modelsStore = useModelsStore()

const refreshInterval = ref(30)
const isRefreshing = ref(false)

const statusColor = computed(() => {
  if (healthStore.isHealthy) return 'text-green-500'
  if (healthStore.isDegraded) return 'text-yellow-500'
  return 'text-red-500'
})

const statusBgColor = computed(() => {
  if (healthStore.isHealthy) return 'bg-green-100 dark:bg-green-900/30'
  if (healthStore.isDegraded) return 'bg-yellow-100 dark:bg-yellow-900/30'
  return 'bg-red-100 dark:bg-red-900/30'
})

const statusIcon = computed(() => {
  if (healthStore.isHealthy) return CheckCircleIcon
  if (healthStore.isDegraded) return ExclamationTriangleIcon
  return ExclamationCircleIcon
})

async function refresh() {
  isRefreshing.value = true
  await healthStore.refreshAll()
  isRefreshing.value = false
}

function toggleAutoRefresh() {
  if (healthStore.autoRefreshEnabled) {
    healthStore.stopAutoRefresh()
  } else {
    healthStore.startAutoRefresh(refreshInterval.value * 1000)
  }
}

function getProviderStatusColor(status: string) {
  switch (status) {
    case 'healthy':
      return 'bg-green-100 text-green-800 dark:bg-green-900/30 dark:text-green-400'
    case 'degraded':
      return 'bg-yellow-100 text-yellow-800 dark:bg-yellow-900/30 dark:text-yellow-400'
    case 'unhealthy':
      return 'bg-red-100 text-red-800 dark:bg-red-900/30 dark:text-red-400'
    default:
      return 'bg-slate-100 text-slate-800 dark:bg-slate-700 dark:text-slate-400'
  }
}

function getModelStatusIcon(status: string) {
  switch (status) {
    case 'healthy':
      return CheckCircleIcon
    case 'degraded':
      return ExclamationTriangleIcon
    case 'unhealthy':
      return ExclamationCircleIcon
    default:
      return SignalIcon
  }
}

function formatLatency(ms?: number) {
  if (!ms) return 'N/A'
  if (ms < 1000) return `${ms}ms`
  return `${(ms / 1000).toFixed(2)}s`
}

function formatTime(dateStr?: string) {
  if (!dateStr) return 'Never'
  const date = new Date(dateStr)
  return date.toLocaleString()
}

onMounted(async () => {
  await healthStore.refreshAll()
  healthStore.startAutoRefresh(refreshInterval.value * 1000)
})

onUnmounted(() => {
  healthStore.stopAutoRefresh()
})
</script>

<template>
  <div class="space-y-6">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">System Health</h1>
        <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
          Monitor system, provider, and model health status
        </p>
      </div>
      <div class="flex items-center gap-3">
        <label class="flex items-center gap-2">
          <input
            type="checkbox"
            :checked="healthStore.autoRefreshEnabled"
            @change="toggleAutoRefresh"
            class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
          />
          <span class="text-sm text-slate-600 dark:text-slate-400">Auto-refresh</span>
        </label>
        <select
          v-model="refreshInterval"
          @change="healthStore.autoRefreshEnabled && healthStore.startAutoRefresh(refreshInterval * 1000)"
          class="rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-3 py-2 text-sm"
        >
          <option :value="10">10s</option>
          <option :value="30">30s</option>
          <option :value="60">60s</option>
        </select>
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

    <!-- Last Refresh -->
    <div v-if="healthStore.lastRefresh" class="text-sm text-slate-500 dark:text-slate-400">
      Last updated: {{ healthStore.lastRefresh.toLocaleString() }}
    </div>

    <!-- System Status Card -->
    <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
      <!-- Overall Status -->
      <div :class="[statusBgColor, 'rounded-xl p-6']">
        <div class="flex items-center gap-3">
          <component :is="statusIcon" :class="[statusColor, 'h-10 w-10']" />
          <div>
            <p class="text-sm font-medium text-slate-600 dark:text-slate-400">System Status</p>
            <p :class="[statusColor, 'text-2xl font-bold capitalize']">
              {{ healthStore.systemHealth?.status || 'Unknown' }}
            </p>
          </div>
        </div>
      </div>

      <!-- Uptime -->
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
        <div class="flex items-center gap-3">
          <ClockIcon class="h-10 w-10 text-blue-500" />
          <div>
            <p class="text-sm font-medium text-slate-600 dark:text-slate-400">Uptime</p>
            <p class="text-2xl font-bold text-slate-900 dark:text-white">
              {{ healthStore.uptimeFormatted }}
            </p>
          </div>
        </div>
      </div>

      <!-- Version -->
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
        <div class="flex items-center gap-3">
          <ServerIcon class="h-10 w-10 text-purple-500" />
          <div>
            <p class="text-sm font-medium text-slate-600 dark:text-slate-400">Version</p>
            <p class="text-2xl font-bold text-slate-900 dark:text-white">
              {{ healthStore.systemHealth?.version || 'N/A' }}
            </p>
          </div>
        </div>
      </div>

      <!-- Database -->
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
        <div class="flex items-center gap-3">
          <div
            :class="[
              healthStore.systemHealth?.database === 'connected'
                ? 'bg-green-100 dark:bg-green-900/30'
                : 'bg-red-100 dark:bg-red-900/30',
              'rounded-full p-2',
            ]"
          >
            <CheckCircleIcon
              v-if="healthStore.systemHealth?.database === 'connected'"
              class="h-6 w-6 text-green-500"
            />
            <ExclamationCircleIcon v-else class="h-6 w-6 text-red-500" />
          </div>
          <div>
            <p class="text-sm font-medium text-slate-600 dark:text-slate-400">Database</p>
            <p class="text-2xl font-bold text-slate-900 dark:text-white capitalize">
              {{ healthStore.systemHealth?.database || 'Unknown' }}
            </p>
          </div>
        </div>
      </div>
    </div>

    <!-- Provider Health -->
    <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
      <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700">
        <h2 class="text-lg font-semibold text-slate-900 dark:text-white">Provider Health</h2>
        <p class="text-sm text-slate-500 dark:text-slate-400">
          Status of connected LLM providers
        </p>
      </div>
      <div class="p-6">
        <div
          v-if="healthStore.systemHealth?.providers?.length"
          class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-4"
        >
          <div
            v-for="provider in healthStore.systemHealth.providers"
            :key="provider.provider"
            class="rounded-lg border border-slate-200 dark:border-slate-700 p-4"
          >
            <div class="flex items-center justify-between mb-2">
              <h3 class="font-medium text-slate-900 dark:text-white capitalize">
                {{ provider.provider }}
              </h3>
              <span
                :class="[
                  getProviderStatusColor(provider.status),
                  'inline-flex items-center rounded-full px-2.5 py-0.5 text-xs font-medium',
                ]"
              >
                {{ provider.status }}
              </span>
            </div>
            <div class="space-y-1 text-sm text-slate-500 dark:text-slate-400">
              <p>Latency: {{ formatLatency(provider.latency_ms) }}</p>
              <p>Last Check: {{ formatTime(provider.last_check) }}</p>
            </div>
          </div>
        </div>
        <div v-else class="text-center py-8 text-slate-500 dark:text-slate-400">
          No provider health data available
        </div>
      </div>
    </div>

    <!-- Model Health -->
    <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
      <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700 flex items-center justify-between">
        <div>
          <h2 class="text-lg font-semibold text-slate-900 dark:text-white">Model Health</h2>
          <p class="text-sm text-slate-500 dark:text-slate-400">
            Health status of individual models
          </p>
        </div>
        <div class="flex items-center gap-4 text-sm">
          <span class="flex items-center gap-1">
            <CheckCircleIcon class="h-4 w-4 text-green-500" />
            {{ healthStore.healthyModels.length }} healthy
          </span>
          <span class="flex items-center gap-1">
            <ExclamationTriangleIcon class="h-4 w-4 text-yellow-500" />
            {{ healthStore.degradedModels.length }} degraded
          </span>
          <span class="flex items-center gap-1">
            <ExclamationCircleIcon class="h-4 w-4 text-red-500" />
            {{ healthStore.unhealthyModels.length }} unhealthy
          </span>
        </div>
      </div>
      <div class="overflow-x-auto">
        <table v-if="healthStore.modelHealth.length" class="min-w-full divide-y divide-slate-200 dark:divide-slate-700">
          <thead class="bg-slate-50 dark:bg-slate-900/50">
            <tr>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Model
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Provider
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Status
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Latency
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Success Rate
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Requests/hr
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Last Check
              </th>
              <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase tracking-wider">
                Actions
              </th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-200 dark:divide-slate-700">
            <tr
              v-for="model in healthStore.modelHealth"
              :key="model.model_id"
              class="hover:bg-slate-50 dark:hover:bg-slate-700/50"
            >
              <td class="px-6 py-4 whitespace-nowrap">
                <div class="flex items-center gap-2">
                  <CubeIcon class="h-5 w-5 text-slate-400" />
                  <span class="text-sm font-medium text-slate-900 dark:text-white">
                    {{ model.model_name }}
                  </span>
                </div>
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <span class="text-sm text-slate-500 dark:text-slate-400 capitalize">
                  {{ model.provider }}
                </span>
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <span
                  :class="[
                    getProviderStatusColor(model.status),
                    'inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-xs font-medium',
                  ]"
                >
                  <component :is="getModelStatusIcon(model.status)" class="h-3.5 w-3.5" />
                  {{ model.status }}
                </span>
              </td>
              <td class="px-6 py-4 whitespace-nowrap text-sm text-slate-500 dark:text-slate-400">
                {{ formatLatency(model.latency_ms) }}
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <span
                  v-if="model.success_rate !== undefined"
                  :class="[
                    model.success_rate >= 99
                      ? 'text-green-600 dark:text-green-400'
                      : model.success_rate >= 95
                      ? 'text-yellow-600 dark:text-yellow-400'
                      : 'text-red-600 dark:text-red-400',
                    'text-sm font-medium',
                  ]"
                >
                  {{ model.success_rate.toFixed(1) }}%
                </span>
                <span v-else class="text-sm text-slate-400">N/A</span>
              </td>
              <td class="px-6 py-4 whitespace-nowrap text-sm text-slate-500 dark:text-slate-400">
                {{ model.requests_last_hour ?? 'N/A' }}
              </td>
              <td class="px-6 py-4 whitespace-nowrap text-sm text-slate-500 dark:text-slate-400">
                {{ formatTime(model.last_check) }}
              </td>
              <td class="px-6 py-4 whitespace-nowrap">
                <button
                  @click="healthStore.checkModelHealth(model.model_id)"
                  class="text-primary-600 hover:text-primary-700 dark:text-primary-400 dark:hover:text-primary-300 text-sm font-medium"
                >
                  Check Now
                </button>
              </td>
            </tr>
          </tbody>
        </table>
        <div v-else class="text-center py-8 text-slate-500 dark:text-slate-400">
          No model health data available. Models need to have health checks enabled.
        </div>
      </div>
    </div>

    <!-- Average Latency Card -->
    <div
      v-if="healthStore.averageLatency !== null"
      class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6"
    >
      <h3 class="text-sm font-medium text-slate-600 dark:text-slate-400 mb-2">Average Model Latency</h3>
      <p class="text-3xl font-bold text-slate-900 dark:text-white">
        {{ formatLatency(healthStore.averageLatency) }}
      </p>
      <p class="text-sm text-slate-500 dark:text-slate-400 mt-1">
        Across {{ healthStore.modelHealth.length }} models
      </p>
    </div>

    <!-- Error Alert -->
    <div
      v-if="healthStore.error"
      class="rounded-lg bg-red-50 dark:bg-red-900/30 border border-red-200 dark:border-red-800 p-4"
    >
      <div class="flex items-center gap-2">
        <ExclamationCircleIcon class="h-5 w-5 text-red-500" />
        <p class="text-sm text-red-700 dark:text-red-300">{{ healthStore.error }}</p>
        <button
          @click="healthStore.clearError"
          class="ml-auto text-sm text-red-600 hover:text-red-800 dark:text-red-400"
        >
          Dismiss
        </button>
      </div>
    </div>
  </div>
</template>
