<script setup lang="ts">
import { ref, computed } from 'vue'
import { useRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { UButton, UInput, UCard } from '@/components/base'

const router = useRouter()
const authStore = useAuthStore()

const email = ref('')
const username = ref('')
const password = ref('')
const confirmPassword = ref('')
const showPassword = ref(false)

const passwordError = computed(() => {
  if (password.value && password.value.length < 8) {
    return 'Password must be at least 8 characters'
  }
  if (confirmPassword.value && password.value !== confirmPassword.value) {
    return 'Passwords do not match'
  }
  return ''
})

const isValid = computed(() =>
  email.value.trim() &&
  username.value.trim() &&
  password.value.trim() &&
  password.value === confirmPassword.value &&
  password.value.length >= 8
)

async function handleRegister() {
  if (!isValid.value) return

  const success = await authStore.register({
    email: email.value,
    username: username.value,
    password: password.value,
  })

  if (success) {
    router.push('/login?registered=true')
  }
}
</script>

<template>
  <div class="min-h-screen flex items-center justify-center bg-slate-50 dark:bg-slate-900 px-4 py-12">
    <div class="w-full max-w-md">
      <!-- Logo -->
      <div class="text-center mb-8">
        <div class="inline-flex h-14 w-14 items-center justify-center rounded-xl bg-primary-600 mb-4">
          <svg class="h-8 w-8 text-white" viewBox="0 0 24 24" fill="currentColor">
            <path d="M4 6h4v12H4V6zm6 0h4v12h-4V6zm6 0h4v12h-4V6z" />
          </svg>
        </div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">
          Create an account
        </h1>
        <p class="mt-2 text-slate-600 dark:text-slate-400">
          Get started with UltraLLM
        </p>
      </div>

      <UCard>
        <form class="space-y-5" @submit.prevent="handleRegister">
          <UInput
            v-model="email"
            type="email"
            label="Email"
            placeholder="you@example.com"
            required
          />

          <UInput
            v-model="username"
            type="text"
            label="Username"
            placeholder="johndoe"
            required
            hint="This will be your display name"
          />

          <UInput
            v-model="password"
            :type="showPassword ? 'text' : 'password'"
            label="Password"
            placeholder="Create a strong password"
            required
            :error="password && password.length < 8 ? 'Password must be at least 8 characters' : ''"
            hint="Minimum 8 characters"
          />

          <UInput
            v-model="confirmPassword"
            :type="showPassword ? 'text' : 'password'"
            label="Confirm Password"
            placeholder="Confirm your password"
            required
            :error="confirmPassword && password !== confirmPassword ? 'Passwords do not match' : ''"
          />

          <label class="flex items-center gap-2 text-sm">
            <input
              v-model="showPassword"
              type="checkbox"
              class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
            />
            <span class="text-slate-600 dark:text-slate-400">Show passwords</span>
          </label>

          <div v-if="authStore.error" class="p-3 rounded-lg bg-danger-50 dark:bg-danger-900/20 border border-danger-200 dark:border-danger-800">
            <p class="text-sm text-danger-600 dark:text-danger-400">
              {{ authStore.error }}
            </p>
          </div>

          <UButton
            type="submit"
            variant="primary"
            :loading="authStore.loading"
            :disabled="!isValid || !!passwordError"
            class="w-full"
          >
            Create account
          </UButton>
        </form>

        <div class="mt-6 text-center">
          <p class="text-sm text-slate-600 dark:text-slate-400">
            Already have an account?
            <RouterLink to="/login" class="font-medium text-primary-600 hover:text-primary-500">
              Sign in
            </RouterLink>
          </p>
        </div>
      </UCard>
    </div>
  </div>
</template>
