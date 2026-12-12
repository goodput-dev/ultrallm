<script setup lang="ts">
import { ref, onMounted, computed, watch } from 'vue'
import { useMetricsStore } from '@/stores/metrics'
import { PageHeader } from '@/components/layout'
import { UCard, UButton, USpinner } from '@/components/base'
import { MetricCard } from '@/components/common'
import { LineChart, PieChart, BarChart } from '@/components/charts'
import {
  CurrencyDollarIcon,
  ArrowTrendingUpIcon,
  ArrowDownTrayIcon,
  CalendarIcon,
} from '@heroicons/vue/24/outline'

const metricsStore = useMetricsStore()
const loading = ref(true)
const dateRange = ref('7d')

const dateRanges = [
  { value: '7d', label: '7 Days' },
  { value: '30d', label: '30 Days' },
  { value: '90d', label: '90 Days' },
]

const analytics = computed(() => metricsStore.spendAnalytics)
const apiTopSpenders = computed(() => metricsStore.topSpenders)

// Transform API data to chart format
const spendTrend = computed(() => {
  if (!analytics.value?.trend?.length) {
    return []
  }
  return analytics.value.trend.map((point) => ({
    name: new Date(point.date).toLocaleDateString('en-US', { month: 'short', day: 'numeric' }),
    value: point.spend,
  }))
})

const providerSpend = computed(() => {
  if (!analytics.value?.by_provider) {
    return []
  }
  return Object.entries(analytics.value.by_provider)
    .map(([name, value]) => ({ name, value }))
    .sort((a, b) => b.value - a.value)
    .slice(0, 5)
})

const modelSpend = computed(() => {
  if (!analytics.value?.by_model) {
    return []
  }
  return Object.entries(analytics.value.by_model)
    .map(([name, value]) => ({ name, value }))
    .sort((a, b) => b.value - a.value)
    .slice(0, 5)
})

const topSpenders = computed(() => {
  if (!apiTopSpenders.value?.length) {
    return []
  }
  return apiTopSpenders.value.map((spender) => ({
    username: spender.username,
    email: spender.email,
    spend: spender.total_spend,
    requests: spender.request_count,
  }))
})

const totalSpend = computed(() => analytics.value?.total_spend ?? 0)

const avgDailySpend = computed(() => {
  const days = dateRange.value === '7d' ? 7 : dateRange.value === '30d' ? 30 : 90
  return totalSpend.value / days
})

const projectedMonthly = computed(() => avgDailySpend.value * 30)

async function fetchData() {
  loading.value = true
  const days = dateRange.value === '7d' ? 7 : dateRange.value === '30d' ? 30 : 90
  const endDate = new Date().toISOString()
  const startDate = new Date(Date.now() - days * 24 * 60 * 60 * 1000).toISOString()
  await Promise.all([
    metricsStore.fetchSpendAnalytics(startDate, endDate),
    metricsStore.fetchTopSpenders()
  ])
  loading.value = false
}

watch(dateRange, () => fetchData())

onMounted(() => fetchData())

function exportData() {
  // Export logic here
  console.log('Exporting data...')
}
</script>

<template>
  <div>
    <PageHeader
      title="Spend Analytics"
      description="Track and analyze your LLM spending"
    >
      <template #actions>
        <div class="flex items-center gap-3">
          <div class="flex rounded-lg border border-slate-200 dark:border-slate-700 p-1">
            <button
              v-for="range in dateRanges"
              :key="range.value"
              :class="[
                'px-3 py-1.5 text-sm font-medium rounded-md transition-colors',
                dateRange === range.value
                  ? 'bg-primary-100 dark:bg-primary-900/30 text-primary-700 dark:text-primary-400'
                  : 'text-slate-600 dark:text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-800',
              ]"
              @click="dateRange = range.value"
            >
              {{ range.label }}
            </button>
          </div>
          <UButton variant="secondary" @click="exportData">
            <ArrowDownTrayIcon class="h-5 w-5" />
            Export
          </UButton>
        </div>
      </template>
    </PageHeader>

    <div v-if="loading" class="flex items-center justify-center py-12">
      <USpinner size="lg" />
    </div>

    <div v-else>
      <!-- Metrics -->
      <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4 mb-8">
        <MetricCard
          title="Total Spend"
          :value="`$${totalSpend.toFixed(2)}`"
          :change="12.5"
          change-label="vs previous period"
          :icon="CurrencyDollarIcon"
        />
        <MetricCard
          title="Daily Average"
          :value="`$${avgDailySpend.toFixed(2)}`"
          :change="8.3"
          change-label="vs previous period"
          :icon="CalendarIcon"
        />
        <MetricCard
          title="Projected Monthly"
          :value="`$${projectedMonthly.toFixed(2)}`"
          :change="-2.1"
          change-label="trend"
          :icon="ArrowTrendingUpIcon"
        />
        <MetricCard
          title="Cost per Request"
          :value="`$0.0${Math.floor(Math.random() * 9) + 1}`"
          :change="5.2"
          change-label="vs previous period"
          :icon="CurrencyDollarIcon"
        />
      </div>

      <!-- Charts -->
      <div class="grid grid-cols-1 lg:grid-cols-3 gap-6 mb-6">
        <UCard class="lg:col-span-2" padding="md">
          <template #header>
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
              Spend Over Time
            </h3>
          </template>
          <LineChart
            :data="spendTrend"
            color="#3b82f6"
            height="320px"
          />
        </UCard>

        <UCard padding="md">
          <template #header>
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
              By Provider
            </h3>
          </template>
          <PieChart
            :data="providerSpend"
            :colors="['#10a37f', '#d97706', '#8b5cf6', '#f97316']"
            height="320px"
          />
        </UCard>
      </div>

      <div class="grid grid-cols-1 lg:grid-cols-2 gap-6">
        <UCard padding="md">
          <template #header>
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
              Spend by Model
            </h3>
          </template>
          <BarChart
            :data="modelSpend"
            color="#8b5cf6"
            height="300px"
          />
        </UCard>

        <UCard padding="md">
          <template #header>
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
              Top Spenders
            </h3>
          </template>
          <div class="space-y-3">
            <div
              v-for="(user, index) in topSpenders"
              :key="user.username"
              class="flex items-center gap-4 p-3 rounded-lg bg-slate-50 dark:bg-slate-800/50"
            >
              <span class="flex h-8 w-8 items-center justify-center rounded-full bg-primary-100 dark:bg-primary-900/30 text-sm font-bold text-primary-600 dark:text-primary-400">
                {{ index + 1 }}
              </span>
              <div class="flex-1 min-w-0">
                <p class="font-medium text-slate-900 dark:text-white truncate">
                  {{ user.username }}
                </p>
                <p class="text-xs text-slate-500 dark:text-slate-400">
                  {{ user.requests.toLocaleString() }} requests
                </p>
              </div>
              <span class="font-semibold text-slate-900 dark:text-white">
                ${{ user.spend.toFixed(2) }}
              </span>
            </div>
          </div>
        </UCard>
      </div>
    </div>
  </div>
</template>
