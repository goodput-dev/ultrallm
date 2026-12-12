<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import {
  HomeIcon,
  UsersIcon,
  KeyIcon,
  CurrencyDollarIcon,
  DocumentTextIcon,
  ChartBarIcon,
  BeakerIcon,
  BellIcon,
  Cog6ToothIcon,
  BuildingOffice2Icon,
  CubeIcon,
  HeartIcon,
  CircleStackIcon,
  QueueListIcon,
  SparklesIcon,
} from '@heroicons/vue/24/outline'

const route = useRoute()
const authStore = useAuthStore()

interface NavItem {
  name: string
  to: string
  icon: typeof HomeIcon
  adminOnly?: boolean
}

const navigation: NavItem[] = [
  { name: 'Dashboard', to: '/', icon: HomeIcon },
  { name: 'AI Hub', to: '/hub', icon: SparklesIcon },
  { name: 'Models', to: '/models', icon: CubeIcon, adminOnly: true },
  { name: 'Health', to: '/health', icon: HeartIcon, adminOnly: true },
  { name: 'Organizations', to: '/organizations', icon: BuildingOffice2Icon, adminOnly: true },
  { name: 'Users', to: '/users', icon: UsersIcon, adminOnly: true },
  { name: 'API Keys', to: '/api-keys', icon: KeyIcon },
  { name: 'Spend Analytics', to: '/spend', icon: CurrencyDollarIcon },
  { name: 'Request Logs', to: '/logs', icon: DocumentTextIcon },
  { name: 'Budgets', to: '/budgets', icon: ChartBarIcon },
  { name: 'Playground', to: '/playground', icon: BeakerIcon },
  { name: 'Cache', to: '/cache', icon: CircleStackIcon, adminOnly: true },
  { name: 'Batches', to: '/batches', icon: QueueListIcon, adminOnly: true },
  { name: 'Webhooks', to: '/webhooks', icon: BellIcon, adminOnly: true },
  { name: 'Settings', to: '/settings', icon: Cog6ToothIcon },
]

const filteredNavigation = computed(() =>
  navigation.filter((item) => !item.adminOnly || authStore.isAdmin)
)

function isActive(path: string) {
  if (path === '/') {
    return route.path === '/'
  }
  return route.path.startsWith(path)
}
</script>

<template>
  <aside class="fixed inset-y-0 left-0 z-40 w-64 bg-white dark:bg-slate-800 border-r border-slate-200 dark:border-slate-700">
    <!-- Logo -->
    <div class="flex h-16 items-center gap-3 px-6 border-b border-slate-200 dark:border-slate-700">
      <div class="flex h-9 w-9 items-center justify-center rounded-lg bg-primary-600">
        <svg class="h-5 w-5 text-white" viewBox="0 0 24 24" fill="currentColor">
          <path d="M4 6h4v12H4V6zm6 0h4v12h-4V6zm6 0h4v12h-4V6z" />
        </svg>
      </div>
      <div>
        <h1 class="text-lg font-bold text-slate-900 dark:text-white">UltraLLM</h1>
        <p class="text-xs text-slate-500 dark:text-slate-400">Admin Dashboard</p>
      </div>
    </div>

    <!-- Navigation -->
    <nav class="flex-1 overflow-y-auto p-4 space-y-1">
      <RouterLink
        v-for="item in filteredNavigation"
        :key="item.name"
        :to="item.to"
        :class="[
          'flex items-center gap-3 px-3 py-2.5 rounded-lg text-sm font-medium transition-colors',
          isActive(item.to)
            ? 'bg-primary-50 dark:bg-primary-900/20 text-primary-600 dark:text-primary-400'
            : 'text-slate-600 dark:text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-700/50 hover:text-slate-900 dark:hover:text-slate-200',
        ]"
      >
        <component
          :is="item.icon"
          :class="[
            'h-5 w-5 flex-shrink-0',
            isActive(item.to)
              ? 'text-primary-600 dark:text-primary-400'
              : 'text-slate-400 dark:text-slate-500',
          ]"
        />
        {{ item.name }}
      </RouterLink>
    </nav>

    <!-- User info -->
    <div class="border-t border-slate-200 dark:border-slate-700 p-4">
      <div class="flex items-center gap-3">
        <div class="flex h-9 w-9 items-center justify-center rounded-full bg-primary-100 dark:bg-primary-900/30">
          <span class="text-sm font-medium text-primary-600 dark:text-primary-400">
            {{ authStore.user?.username?.charAt(0).toUpperCase() || 'U' }}
          </span>
        </div>
        <div class="flex-1 min-w-0">
          <p class="text-sm font-medium text-slate-900 dark:text-white truncate">
            {{ authStore.user?.username || 'User' }}
          </p>
          <p class="text-xs text-slate-500 dark:text-slate-400 truncate">
            {{ authStore.user?.email || '' }}
          </p>
        </div>
      </div>
    </div>
  </aside>
</template>
