<script setup lang="ts">
import { UButton } from '@/components/base'
</script>

<template>
  <div class="min-h-screen flex items-center justify-center bg-slate-50 dark:bg-slate-900 px-4">
    <div class="text-center">
      <p class="text-9xl font-bold text-primary-600">404</p>
      <h1 class="mt-4 text-3xl font-bold text-slate-900 dark:text-white">
        Page not found
      </h1>
      <p class="mt-2 text-slate-600 dark:text-slate-400">
        Sorry, we couldn't find the page you're looking for.
      </p>
      <div class="mt-8">
        <RouterLink to="/">
          <UButton variant="primary">
            Go back home
          </UButton>
        </RouterLink>
      </div>
    </div>
  </div>
</template>
