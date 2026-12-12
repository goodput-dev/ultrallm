<script setup lang="ts">
import { computed } from 'vue'

interface Props {
  variant?: 'primary' | 'success' | 'warning' | 'danger' | 'neutral'
  size?: 'sm' | 'md'
  dot?: boolean
}

const props = withDefaults(defineProps<Props>(), {
  variant: 'neutral',
  size: 'md',
  dot: false,
})

const badgeClasses = computed(() => {
  const variants = {
    primary: 'badge-primary',
    success: 'badge-success',
    warning: 'badge-warning',
    danger: 'badge-danger',
    neutral: 'badge-neutral',
  }

  const sizes = {
    sm: 'px-2 py-0.5 text-xs',
    md: 'px-2.5 py-0.5 text-xs',
  }

  return [variants[props.variant], sizes[props.size]]
})

const dotClasses = computed(() => {
  const colors = {
    primary: 'bg-primary-500',
    success: 'bg-success-500',
    warning: 'bg-warning-500',
    danger: 'bg-danger-500',
    neutral: 'bg-slate-500',
  }
  return colors[props.variant]
})
</script>

<template>
  <span :class="['badge inline-flex items-center gap-1.5', badgeClasses]">
    <span v-if="dot" :class="['w-1.5 h-1.5 rounded-full', dotClasses]" />
    <slot />
  </span>
</template>
