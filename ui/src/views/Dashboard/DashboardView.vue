<script setup lang="ts">
import { ref, onMounted, computed } from 'vue'
import { useMetricsStore } from '@/stores/metrics'
import { PageHeader } from '@/components/layout'
import { UCard } from '@/components/base'
import { MetricCard } from '@/components/common'
import { LineChart, PieChart, BarChart } from '@/components/charts'
import {
  CurrencyDollarIcon,
  ChartBarIcon,
  ClockIcon,
  CheckCircleIcon,
  UsersIcon,
  KeyIcon,
} from '@heroicons/vue/24/outline'

const metricsStore = useMetricsStore()

const loading = ref(true)

const metrics = computed(() => metricsStore.summary)
const analytics = computed(() => metricsStore.spendAnalytics)

// Transform API data to chart format
const spendTrend = computed(() => {
  if (!analytics.value?.trend?.length) {
    return []
  }
  return analytics.value.trend.map((point) => ({
    name: new Date(point.date).toLocaleDateString('en-US', { weekday: 'short' }),
    value: point.spend,
  }))
})

const providerBreakdown = computed(() => {
  if (!analytics.value?.by_provider) {
    return []
  }
  return Object.entries(analytics.value.by_provider)
    .map(([name, value]) => ({ name, value }))
    .sort((a, b) => b.value - a.value)
    .slice(0, 5)
})

const modelUsage = computed(() => {
  if (!analytics.value?.by_model) {
    return []
  }
  return Object.entries(analytics.value.by_model)
    .map(([name, value]) => ({ name, value }))
    .sort((a, b) => b.value - a.value)
    .slice(0, 5)
})

onMounted(async () => {
  await Promise.all([
    metricsStore.fetchSummary(),
    metricsStore.fetchSpendAnalytics()
  ])
  loading.value = false
})

function formatCurrency(value: number) {
  return new Intl.NumberFormat('en-US', {
    style: 'currency',
    currency: 'USD',
    minimumFractionDigits: 2,
  }).format(value)
}

function formatNumber(value: number) {
  return new Intl.NumberFormat('en-US', {
    notation: 'compact',
    maximumFractionDigits: 1,
  }).format(value)
}
</script>

<template>
  <div>
    <PageHeader
      title="Dashboard"
      description="Overview of your LLM proxy usage and costs"
    />

    <!-- Metrics Grid -->
    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-6 gap-4 mb-8">
      <MetricCard
        title="Total Spend"
        :value="formatCurrency(metrics?.total_cost ?? 0)"
        :change="12.5"
        change-label="vs last week"
        :icon="CurrencyDollarIcon"
        :loading="loading"
      />
      <MetricCard
        title="Total Requests"
        :value="formatNumber(metrics?.total_requests ?? 0)"
        :change="8.3"
        change-label="vs last week"
        :icon="ChartBarIcon"
        :loading="loading"
      />
      <MetricCard
        title="Total Tokens"
        :value="formatNumber(metrics?.total_tokens ?? 0)"
        :change="15.2"
        change-label="vs last week"
        :icon="ClockIcon"
        :loading="loading"
      />
      <MetricCard
        title="Success Rate"
        :value="`${(metrics?.success_rate ?? 99.5).toFixed(1)}%`"
        :change="0.2"
        change-label="vs last week"
        :icon="CheckCircleIcon"
        :loading="loading"
      />
      <MetricCard
        title="Active Users"
        :value="formatNumber(metrics?.active_users ?? 0)"
        :change="5.1"
        change-label="vs last week"
        :icon="UsersIcon"
        :loading="loading"
      />
      <MetricCard
        title="Active API Keys"
        :value="formatNumber(metrics?.active_keys ?? 0)"
        :change="2.0"
        change-label="vs last week"
        :icon="KeyIcon"
        :loading="loading"
      />
    </div>

    <!-- Charts Row 1 -->
    <div class="grid grid-cols-1 lg:grid-cols-3 gap-6 mb-6">
      <UCard class="lg:col-span-2" padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Spend Trend
          </h3>
          <p class="text-sm text-slate-500 dark:text-slate-400">
            Daily spending over the last 7 days
          </p>
        </template>
        <LineChart
          :data="spendTrend"
          color="#3b82f6"
          height="280px"
        />
      </UCard>

      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Provider Breakdown
          </h3>
          <p class="text-sm text-slate-500 dark:text-slate-400">
            Spend by provider
          </p>
        </template>
        <PieChart
          :data="providerBreakdown"
          :colors="['#10a37f', '#d97706', '#8b5cf6', '#f97316']"
          height="280px"
        />
      </UCard>
    </div>

    <!-- Charts Row 2 -->
    <div class="grid grid-cols-1 lg:grid-cols-2 gap-6 mb-6">
      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Top Models
          </h3>
          <p class="text-sm text-slate-500 dark:text-slate-400">
            Most used models by request count
          </p>
        </template>
        <BarChart
          :data="modelUsage"
          color="#8b5cf6"
          height="280px"
        />
      </UCard>

      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Recent Activity
          </h3>
          <p class="text-sm text-slate-500 dark:text-slate-400">
            Latest requests and events
          </p>
        </template>
        <div class="space-y-4 max-h-[280px] overflow-y-auto">
          <div
            v-for="i in 5"
            :key="i"
            class="flex items-center gap-4 p-3 rounded-lg bg-slate-50 dark:bg-slate-800/50"
          >
            <div class="flex h-10 w-10 items-center justify-center rounded-lg bg-primary-100 dark:bg-primary-900/30">
              <ChartBarIcon class="h-5 w-5 text-primary-600 dark:text-primary-400" />
            </div>
            <div class="flex-1 min-w-0">
              <p class="text-sm font-medium text-slate-900 dark:text-white truncate">
                Chat Completion Request
              </p>
              <p class="text-xs text-slate-500 dark:text-slate-400">
                gpt-4o • {{ (1000 + i * 234).toLocaleString() }} tokens • $0.{{ 50 + i * 10 }}
              </p>
            </div>
            <span class="text-xs text-slate-400 dark:text-slate-500">
              {{ i }}m ago
            </span>
          </div>
        </div>
      </UCard>
    </div>

    <!-- Quick Actions -->
    <UCard padding="md">
      <template #header>
        <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
          Quick Actions
        </h3>
      </template>
      <div class="grid grid-cols-2 md:grid-cols-4 gap-4">
        <RouterLink
          to="/api-keys"
          class="flex flex-col items-center p-4 rounded-xl bg-slate-50 dark:bg-slate-800/50 hover:bg-slate-100 dark:hover:bg-slate-700/50 transition-colors"
        >
          <KeyIcon class="h-8 w-8 text-primary-600 dark:text-primary-400 mb-2" />
          <span class="text-sm font-medium text-slate-700 dark:text-slate-300">Create API Key</span>
        </RouterLink>
        <RouterLink
          to="/playground"
          class="flex flex-col items-center p-4 rounded-xl bg-slate-50 dark:bg-slate-800/50 hover:bg-slate-100 dark:hover:bg-slate-700/50 transition-colors"
        >
          <svg class="h-8 w-8 text-primary-600 dark:text-primary-400 mb-2" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M14.752 11.168l-3.197-2.132A1 1 0 0010 9.87v4.263a1 1 0 001.555.832l3.197-2.132a1 1 0 000-1.664z" />
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
          </svg>
          <span class="text-sm font-medium text-slate-700 dark:text-slate-300">Try Playground</span>
        </RouterLink>
        <RouterLink
          to="/spend"
          class="flex flex-col items-center p-4 rounded-xl bg-slate-50 dark:bg-slate-800/50 hover:bg-slate-100 dark:hover:bg-slate-700/50 transition-colors"
        >
          <CurrencyDollarIcon class="h-8 w-8 text-primary-600 dark:text-primary-400 mb-2" />
          <span class="text-sm font-medium text-slate-700 dark:text-slate-300">View Spending</span>
        </RouterLink>
        <RouterLink
          to="/logs"
          class="flex flex-col items-center p-4 rounded-xl bg-slate-50 dark:bg-slate-800/50 hover:bg-slate-100 dark:hover:bg-slate-700/50 transition-colors"
        >
          <svg class="h-8 w-8 text-primary-600 dark:text-primary-400 mb-2" fill="none" viewBox="0 0 24 24" stroke="currentColor">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 12h6m-6 4h6m2 5H7a2 2 0 01-2-2V5a2 2 0 012-2h5.586a1 1 0 01.707.293l5.414 5.414a1 1 0 01.293.707V19a2 2 0 01-2 2z" />
          </svg>
          <span class="text-sm font-medium text-slate-700 dark:text-slate-300">Request Logs</span>
        </RouterLink>
      </div>
    </UCard>
  </div>
</template>
