<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useUsersStore } from '@/stores/users'
import { PageHeader } from '@/components/layout'
import { UButton, UCard, UBadge, USpinner } from '@/components/base'
import { ArrowLeftIcon } from '@heroicons/vue/24/outline'

const route = useRoute()
const router = useRouter()
const usersStore = useUsersStore()

const loading = ref(true)

onMounted(async () => {
  const userId = route.params.id as string
  await usersStore.fetchUser(userId)
  loading.value = false
})

function formatDate(date: string) {
  return new Date(date).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'long',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  })
}
</script>

<template>
  <div>
    <PageHeader
      :title="usersStore.currentUser?.username || 'User Details'"
      :description="usersStore.currentUser?.email"
    >
      <template #actions>
        <UButton variant="secondary" @click="router.back()">
          <ArrowLeftIcon class="h-5 w-5" />
          Back
        </UButton>
      </template>
    </PageHeader>

    <div v-if="loading" class="flex items-center justify-center py-12">
      <USpinner size="lg" />
    </div>

    <div v-else-if="usersStore.currentUser" class="grid grid-cols-1 lg:grid-cols-3 gap-6">
      <!-- User Info -->
      <UCard class="lg:col-span-2">
        <template #header>
          <h3 class="text-lg font-semibold">User Information</h3>
        </template>
        <dl class="grid grid-cols-1 sm:grid-cols-2 gap-4">
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Email</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ usersStore.currentUser.email }}
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Username</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ usersStore.currentUser.username }}
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Status</dt>
            <dd class="mt-1">
              <UBadge
                :variant="usersStore.currentUser.is_active ? 'success' : 'danger'"
                dot
              >
                {{ usersStore.currentUser.is_active ? 'Active' : 'Inactive' }}
              </UBadge>
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Role</dt>
            <dd class="mt-1">
              <UBadge :variant="usersStore.currentUser.is_admin ? 'primary' : 'neutral'">
                {{ usersStore.currentUser.is_admin ? 'Admin' : 'User' }}
              </UBadge>
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Created</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ formatDate(usersStore.currentUser.created_at) }}
            </dd>
          </div>
          <div>
            <dt class="text-sm font-medium text-slate-500 dark:text-slate-400">Last Login</dt>
            <dd class="mt-1 text-sm text-slate-900 dark:text-white">
              {{ usersStore.currentUser.last_login ? formatDate(usersStore.currentUser.last_login) : 'Never' }}
            </dd>
          </div>
        </dl>
      </UCard>

      <!-- Stats -->
      <UCard>
        <template #header>
          <h3 class="text-lg font-semibold">Usage Stats</h3>
        </template>
        <div class="space-y-4">
          <div class="p-4 rounded-lg bg-slate-50 dark:bg-slate-800/50">
            <p class="text-sm text-slate-500 dark:text-slate-400">Total Spend</p>
            <p class="text-2xl font-bold text-slate-900 dark:text-white">
              ${{ (usersStore.currentUser.total_spend || 0).toFixed(2) }}
            </p>
          </div>
          <div class="p-4 rounded-lg bg-slate-50 dark:bg-slate-800/50">
            <p class="text-sm text-slate-500 dark:text-slate-400">API Keys</p>
            <p class="text-2xl font-bold text-slate-900 dark:text-white">0</p>
          </div>
        </div>
      </UCard>
    </div>

    <div v-else class="text-center py-12">
      <p class="text-slate-500 dark:text-slate-400">User not found</p>
      <UButton variant="primary" class="mt-4" @click="router.push('/users')">
        Back to Users
      </UButton>
    </div>
  </div>
</template>
