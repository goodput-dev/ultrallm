<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { api } from '@/services/api'
import { PageHeader } from '@/components/layout'
import { UCard, UButton, UInput, USelect } from '@/components/base'
import {
  SunIcon,
  MoonIcon,
  ComputerDesktopIcon,
} from '@heroicons/vue/24/outline'

const router = useRouter()
const authStore = useAuthStore()

const theme = ref<'light' | 'dark' | 'system'>('system')
const profile = ref({
  email: '',
  username: '',
})
const password = ref({
  current: '',
  new: '',
  confirm: '',
})

// Loading and status states
const profileSaving = ref(false)
const profileSuccess = ref(false)
const profileError = ref('')
const passwordSaving = ref(false)
const passwordSuccess = ref(false)
const passwordError = ref('')
const deleteConfirm = ref(false)
const deleting = ref(false)

const themeOptions = [
  { value: 'light', label: 'Light', icon: SunIcon },
  { value: 'dark', label: 'Dark', icon: MoonIcon },
  { value: 'system', label: 'System', icon: ComputerDesktopIcon },
]

const timezoneOptions = [
  { value: 'America/New_York', label: 'Eastern Time (ET)' },
  { value: 'America/Chicago', label: 'Central Time (CT)' },
  { value: 'America/Denver', label: 'Mountain Time (MT)' },
  { value: 'America/Los_Angeles', label: 'Pacific Time (PT)' },
  { value: 'Europe/London', label: 'London (GMT)' },
  { value: 'Europe/Paris', label: 'Paris (CET)' },
  { value: 'Asia/Tokyo', label: 'Tokyo (JST)' },
]

const timezone = ref('America/New_York')

onMounted(() => {
  if (authStore.user) {
    profile.value.email = authStore.user.email
    profile.value.username = authStore.user.username
  }

  // Load theme from localStorage
  const savedTheme = localStorage.getItem('theme')
  if (savedTheme === 'dark' || savedTheme === 'light') {
    theme.value = savedTheme
  }
})

function setTheme(newTheme: 'light' | 'dark' | 'system') {
  theme.value = newTheme

  if (newTheme === 'system') {
    const prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches
    document.documentElement.classList.toggle('dark', prefersDark)
    localStorage.removeItem('theme')
  } else {
    document.documentElement.classList.toggle('dark', newTheme === 'dark')
    localStorage.setItem('theme', newTheme)
  }
}

async function saveProfile() {
  profileSaving.value = true
  profileError.value = ''
  profileSuccess.value = false

  try {
    const updatedUser = await api.updateProfile({
      email: profile.value.email,
      username: profile.value.username,
    })
    authStore.setUser(updatedUser)
    profileSuccess.value = true
    setTimeout(() => { profileSuccess.value = false }, 3000)
  } catch (err: any) {
    profileError.value = err.response?.data?.message || 'Failed to update profile'
  } finally {
    profileSaving.value = false
  }
}

async function changePassword() {
  passwordSaving.value = true
  passwordError.value = ''
  passwordSuccess.value = false

  try {
    await api.changePassword({
      current_password: password.value.current,
      new_password: password.value.new,
    })
    passwordSuccess.value = true
    password.value = { current: '', new: '', confirm: '' }
    setTimeout(() => { passwordSuccess.value = false }, 3000)
  } catch (err: any) {
    passwordError.value = err.response?.data?.message || 'Failed to change password'
  } finally {
    passwordSaving.value = false
  }
}

async function deleteAccount() {
  if (!deleteConfirm.value) {
    deleteConfirm.value = true
    return
  }

  deleting.value = true
  try {
    await api.deleteAccount()
    await authStore.logout()
    router.push('/login')
  } catch (err: any) {
    console.error('Failed to delete account:', err)
  } finally {
    deleting.value = false
    deleteConfirm.value = false
  }
}

function cancelDelete() {
  deleteConfirm.value = false
}
</script>

<template>
  <div>
    <PageHeader
      title="Settings"
      description="Manage your account and preferences"
    />

    <div class="max-w-2xl space-y-6">
      <!-- Profile -->
      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Profile
          </h3>
        </template>
        <form class="space-y-4" @submit.prevent="saveProfile">
          <div v-if="profileSuccess" class="p-3 rounded-lg bg-success-50 dark:bg-success-900/20 text-success-700 dark:text-success-300 text-sm">
            Profile updated successfully!
          </div>
          <div v-if="profileError" class="p-3 rounded-lg bg-danger-50 dark:bg-danger-900/20 text-danger-700 dark:text-danger-300 text-sm">
            {{ profileError }}
          </div>
          <UInput
            v-model="profile.email"
            type="email"
            label="Email"
            required
            :disabled="profileSaving"
          />
          <UInput
            v-model="profile.username"
            label="Username"
            required
            :disabled="profileSaving"
          />
          <div class="flex justify-end">
            <UButton type="submit" variant="primary" :loading="profileSaving">
              Save Changes
            </UButton>
          </div>
        </form>
      </UCard>

      <!-- Password -->
      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Change Password
          </h3>
        </template>
        <form class="space-y-4" @submit.prevent="changePassword">
          <div v-if="passwordSuccess" class="p-3 rounded-lg bg-success-50 dark:bg-success-900/20 text-success-700 dark:text-success-300 text-sm">
            Password changed successfully!
          </div>
          <div v-if="passwordError" class="p-3 rounded-lg bg-danger-50 dark:bg-danger-900/20 text-danger-700 dark:text-danger-300 text-sm">
            {{ passwordError }}
          </div>
          <UInput
            v-model="password.current"
            type="password"
            label="Current Password"
            required
            :disabled="passwordSaving"
          />
          <UInput
            v-model="password.new"
            type="password"
            label="New Password"
            required
            :disabled="passwordSaving"
          />
          <UInput
            v-model="password.confirm"
            type="password"
            label="Confirm New Password"
            required
            :disabled="passwordSaving"
            :error="password.new !== password.confirm ? 'Passwords do not match' : ''"
          />
          <div class="flex justify-end">
            <UButton
              type="submit"
              variant="primary"
              :loading="passwordSaving"
              :disabled="!password.current || !password.new || password.new !== password.confirm"
            >
              Update Password
            </UButton>
          </div>
        </form>
      </UCard>

      <!-- Theme -->
      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Appearance
          </h3>
        </template>
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-3">
            Theme
          </label>
          <div class="grid grid-cols-3 gap-3">
            <button
              v-for="option in themeOptions"
              :key="option.value"
              :class="[
                'flex flex-col items-center gap-2 p-4 rounded-xl border-2 transition-colors',
                theme === option.value
                  ? 'border-primary-500 bg-primary-50 dark:bg-primary-900/20'
                  : 'border-slate-200 dark:border-slate-700 hover:border-slate-300 dark:hover:border-slate-600',
              ]"
              @click="setTheme(option.value as 'light' | 'dark' | 'system')"
            >
              <component
                :is="option.icon"
                :class="[
                  'h-6 w-6',
                  theme === option.value
                    ? 'text-primary-600 dark:text-primary-400'
                    : 'text-slate-400',
                ]"
              />
              <span
                :class="[
                  'text-sm font-medium',
                  theme === option.value
                    ? 'text-primary-600 dark:text-primary-400'
                    : 'text-slate-600 dark:text-slate-400',
                ]"
              >
                {{ option.label }}
              </span>
            </button>
          </div>
        </div>
      </UCard>

      <!-- Preferences -->
      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
            Preferences
          </h3>
        </template>
        <div class="space-y-4">
          <USelect
            v-model="timezone"
            :options="timezoneOptions"
            label="Timezone"
          />

          <label class="flex items-center justify-between p-4 rounded-lg bg-slate-50 dark:bg-slate-800/50">
            <div>
              <p class="font-medium text-slate-900 dark:text-white">
                Email Notifications
              </p>
              <p class="text-sm text-slate-500 dark:text-slate-400">
                Receive email alerts for budget warnings
              </p>
            </div>
            <input
              type="checkbox"
              checked
              class="rounded border-slate-300 text-primary-600 focus:ring-primary-500 h-5 w-5"
            />
          </label>

          <label class="flex items-center justify-between p-4 rounded-lg bg-slate-50 dark:bg-slate-800/50">
            <div>
              <p class="font-medium text-slate-900 dark:text-white">
                Weekly Reports
              </p>
              <p class="text-sm text-slate-500 dark:text-slate-400">
                Get weekly usage and cost reports
              </p>
            </div>
            <input
              type="checkbox"
              class="rounded border-slate-300 text-primary-600 focus:ring-primary-500 h-5 w-5"
            />
          </label>
        </div>
      </UCard>

      <!-- Danger Zone -->
      <UCard padding="md">
        <template #header>
          <h3 class="text-lg font-semibold text-danger-600 dark:text-danger-400">
            Danger Zone
          </h3>
        </template>
        <div class="space-y-4">
          <div class="flex items-center justify-between p-4 rounded-lg border border-danger-200 dark:border-danger-800">
            <div>
              <p class="font-medium text-slate-900 dark:text-white">
                Delete Account
              </p>
              <p class="text-sm text-slate-500 dark:text-slate-400">
                {{ deleteConfirm ? 'Are you sure? This action cannot be undone.' : 'Permanently delete your account and all data' }}
              </p>
            </div>
            <div class="flex gap-2">
              <UButton
                v-if="deleteConfirm"
                variant="ghost"
                size="sm"
                :disabled="deleting"
                @click="cancelDelete"
              >
                Cancel
              </UButton>
              <UButton
                variant="danger"
                size="sm"
                :loading="deleting"
                @click="deleteAccount"
              >
                {{ deleteConfirm ? 'Confirm Delete' : 'Delete Account' }}
              </UButton>
            </div>
          </div>
        </div>
      </UCard>
    </div>
  </div>
</template>
