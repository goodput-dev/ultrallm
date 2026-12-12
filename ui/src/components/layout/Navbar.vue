<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { Menu, MenuButton, MenuItems, MenuItem } from '@headlessui/vue'
import {
  Bars3Icon,
  MoonIcon,
  SunIcon,
  ArrowRightOnRectangleIcon,
  UserCircleIcon,
  Cog6ToothIcon,
} from '@heroicons/vue/24/outline'

const emit = defineEmits<{
  toggleSidebar: []
}>()

const router = useRouter()
const authStore = useAuthStore()
const isDark = ref(document.documentElement.classList.contains('dark'))

function toggleDarkMode() {
  isDark.value = !isDark.value
  document.documentElement.classList.toggle('dark', isDark.value)
  localStorage.setItem('theme', isDark.value ? 'dark' : 'light')
}

async function logout() {
  authStore.logout()
  router.push('/login')
}
</script>

<template>
  <header class="sticky top-0 z-30 flex h-16 items-center gap-4 border-b border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800 px-6">
    <!-- Mobile menu button -->
    <button
      type="button"
      class="lg:hidden -ml-2 p-2 rounded-lg text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-700"
      @click="emit('toggleSidebar')"
    >
      <Bars3Icon class="h-6 w-6" />
    </button>

    <!-- Spacer -->
    <div class="flex-1" />

    <!-- Theme toggle -->
    <button
      type="button"
      class="p-2 rounded-lg text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-700 transition-colors"
      @click="toggleDarkMode"
    >
      <SunIcon v-if="isDark" class="h-5 w-5" />
      <MoonIcon v-else class="h-5 w-5" />
    </button>

    <!-- User menu -->
    <Menu as="div" class="relative">
      <MenuButton class="flex items-center gap-2 p-1.5 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-700 transition-colors">
        <div class="flex h-8 w-8 items-center justify-center rounded-full bg-primary-100 dark:bg-primary-900/30">
          <span class="text-sm font-medium text-primary-600 dark:text-primary-400">
            {{ authStore.user?.username?.charAt(0).toUpperCase() || 'U' }}
          </span>
        </div>
        <span class="hidden sm:block text-sm font-medium text-slate-700 dark:text-slate-300">
          {{ authStore.user?.username || 'User' }}
        </span>
      </MenuButton>

      <Transition
        enter-active-class="transition duration-100 ease-out"
        enter-from-class="transform scale-95 opacity-0"
        enter-to-class="transform scale-100 opacity-100"
        leave-active-class="transition duration-75 ease-in"
        leave-from-class="transform scale-100 opacity-100"
        leave-to-class="transform scale-95 opacity-0"
      >
        <MenuItems class="absolute right-0 mt-2 w-56 origin-top-right rounded-xl bg-white dark:bg-slate-800 shadow-lg ring-1 ring-black/5 dark:ring-white/10 focus:outline-none divide-y divide-slate-100 dark:divide-slate-700">
          <div class="p-1">
            <MenuItem v-slot="{ active }">
              <RouterLink
                to="/settings"
                :class="[
                  'flex items-center gap-3 px-3 py-2 rounded-lg text-sm',
                  active ? 'bg-slate-100 dark:bg-slate-700' : '',
                ]"
              >
                <UserCircleIcon class="h-5 w-5 text-slate-400" />
                <span class="text-slate-700 dark:text-slate-300">Profile</span>
              </RouterLink>
            </MenuItem>
            <MenuItem v-slot="{ active }">
              <RouterLink
                to="/settings"
                :class="[
                  'flex items-center gap-3 px-3 py-2 rounded-lg text-sm',
                  active ? 'bg-slate-100 dark:bg-slate-700' : '',
                ]"
              >
                <Cog6ToothIcon class="h-5 w-5 text-slate-400" />
                <span class="text-slate-700 dark:text-slate-300">Settings</span>
              </RouterLink>
            </MenuItem>
          </div>
          <div class="p-1">
            <MenuItem v-slot="{ active }">
              <button
                :class="[
                  'flex w-full items-center gap-3 px-3 py-2 rounded-lg text-sm',
                  active ? 'bg-slate-100 dark:bg-slate-700' : '',
                ]"
                @click="logout"
              >
                <ArrowRightOnRectangleIcon class="h-5 w-5 text-slate-400" />
                <span class="text-slate-700 dark:text-slate-300">Sign out</span>
              </button>
            </MenuItem>
          </div>
        </MenuItems>
      </Transition>
    </Menu>
  </header>
</template>
