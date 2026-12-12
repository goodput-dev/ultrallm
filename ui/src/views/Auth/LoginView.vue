<script setup lang="ts">
import { ref, computed } from 'vue'
import { useRouter, useRoute } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { UButton, UInput, UCard } from '@/components/base'

const router = useRouter()
const route = useRoute()
const authStore = useAuthStore()

const email = ref('')
const password = ref('')
const showPassword = ref(false)

const isValid = computed(() => email.value.trim() && password.value.trim())

async function handleLogin() {
  if (!isValid.value) return

  const success = await authStore.login({
    email: email.value,
    password: password.value,
  })

  if (success) {
    const redirect = route.query.redirect as string
    router.push(redirect || '/')
  }
}
</script>

<template>
  <div class="min-h-screen flex items-center justify-center bg-slate-50 dark:bg-slate-900 px-4">
    <div class="w-full max-w-md">
      <!-- Logo -->
      <div class="text-center mb-8">
        <div class="inline-flex h-14 w-14 items-center justify-center rounded-xl bg-primary-600 mb-4">
          <svg class="h-8 w-8 text-white" viewBox="0 0 24 24" fill="currentColor">
            <path d="M4 6h4v12H4V6zm6 0h4v12h-4V6zm6 0h4v12h-4V6z" />
          </svg>
        </div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">
          Welcome back
        </h1>
        <p class="mt-2 text-slate-600 dark:text-slate-400">
          Sign in to your UltraLLM account
        </p>
      </div>

      <UCard>
        <form class="space-y-5" @submit.prevent="handleLogin">
          <UInput
            v-model="email"
            type="email"
            label="Email"
            placeholder="you@example.com"
            required
            :error="authStore.error && !email ? 'Email is required' : ''"
          />

          <div>
            <UInput
              v-model="password"
              :type="showPassword ? 'text' : 'password'"
              label="Password"
              placeholder="Enter your password"
              required
              :error="authStore.error && !password ? 'Password is required' : ''"
            />
            <div class="mt-2 flex items-center justify-between">
              <label class="flex items-center gap-2 text-sm">
                <input
                  v-model="showPassword"
                  type="checkbox"
                  class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
                />
                <span class="text-slate-600 dark:text-slate-400">Show password</span>
              </label>
            </div>
          </div>

          <div v-if="authStore.error" class="p-3 rounded-lg bg-danger-50 dark:bg-danger-900/20 border border-danger-200 dark:border-danger-800">
            <p class="text-sm text-danger-600 dark:text-danger-400">
              {{ authStore.error }}
            </p>
          </div>

          <UButton
            type="submit"
            variant="primary"
            :loading="authStore.loading"
            :disabled="!isValid"
            class="w-full"
          >
            Sign in
          </UButton>
        </form>

        <div class="mt-6 text-center">
          <p class="text-sm text-slate-600 dark:text-slate-400">
            Don't have an account?
            <RouterLink to="/register" class="font-medium text-primary-600 hover:text-primary-500">
              Create one
            </RouterLink>
          </p>
        </div>
      </UCard>
    </div>
  </div>
</template>
