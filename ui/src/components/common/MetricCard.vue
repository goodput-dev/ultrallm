<script setup lang="ts">
import { computed } from 'vue'
import { ArrowUpIcon, ArrowDownIcon } from '@heroicons/vue/24/solid'

interface Props {
  title: string
  value: string | number
  change?: number
  changeLabel?: string
  icon?: object
  loading?: boolean
}

const props = defineProps<Props>()

const isPositive = computed(() => (props.change ?? 0) >= 0)
const formattedChange = computed(() => {
  if (props.change === undefined) return null
  const sign = isPositive.value ? '+' : ''
  return `${sign}${props.change.toFixed(1)}%`
})
</script>

<template>
  <div class="card p-6">
    <div class="flex items-start justify-between">
      <div class="flex-1">
        <p class="text-sm font-medium text-slate-500 dark:text-slate-400">
          {{ title }}
        </p>
        <div v-if="loading" class="mt-2 h-8 w-24 skeleton" />
        <p v-else class="mt-2 text-3xl font-bold text-slate-900 dark:text-white">
          {{ value }}
        </p>
        <div v-if="formattedChange !== null && !loading" class="mt-2 flex items-center gap-1">
          <span
            :class="[
              'inline-flex items-center gap-0.5 text-sm font-medium',
              isPositive ? 'text-success-600 dark:text-success-400' : 'text-danger-600 dark:text-danger-400',
            ]"
          >
            <ArrowUpIcon v-if="isPositive" class="h-4 w-4" />
            <ArrowDownIcon v-else class="h-4 w-4" />
            {{ formattedChange }}
          </span>
          <span v-if="changeLabel" class="text-sm text-slate-500 dark:text-slate-400">
            {{ changeLabel }}
          </span>
        </div>
      </div>
      <div
        v-if="icon"
        class="flex h-12 w-12 items-center justify-center rounded-xl bg-primary-50 dark:bg-primary-900/20"
      >
        <component :is="icon" class="h-6 w-6 text-primary-600 dark:text-primary-400" />
      </div>
    </div>
  </div>
</template>
