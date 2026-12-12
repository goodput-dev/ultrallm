<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useModelsStore } from '@/stores/models'
import type { Model } from '@/types'
import {
  MagnifyingGlassIcon,
  FunnelIcon,
  SparklesIcon,
  ChatBubbleLeftRightIcon,
  PhotoIcon,
  SpeakerWaveIcon,
  CodeBracketIcon,
  CheckIcon,
  XMarkIcon,
  CubeIcon,
  ArrowTopRightOnSquareIcon,
  StarIcon,
} from '@heroicons/vue/24/outline'

const modelsStore = useModelsStore()

const searchQuery = ref('')
const selectedProvider = ref('')
const selectedCapabilities = ref<string[]>([])
const sortBy = ref<'name' | 'provider' | 'cost'>('provider')
const viewMode = ref<'grid' | 'list'>('grid')

const capabilities = [
  { id: 'streaming', label: 'Streaming', icon: SparklesIcon },
  { id: 'function_calling', label: 'Function Calling', icon: CodeBracketIcon },
  { id: 'vision', label: 'Vision', icon: PhotoIcon },
  { id: 'audio', label: 'Audio', icon: SpeakerWaveIcon },
]

const filteredModels = computed(() => {
  let result = [...modelsStore.activeModels]

  // Search filter
  if (searchQuery.value) {
    const query = searchQuery.value.toLowerCase()
    result = result.filter(
      (m) =>
        m.model_name.toLowerCase().includes(query) ||
        m.provider.toLowerCase().includes(query)
    )
  }

  // Provider filter
  if (selectedProvider.value) {
    result = result.filter((m) => m.provider === selectedProvider.value)
  }

  // Capabilities filter
  if (selectedCapabilities.value.length > 0) {
    result = result.filter((m) => {
      return selectedCapabilities.value.every((cap) => {
        switch (cap) {
          case 'streaming':
            return m.supports_streaming
          case 'function_calling':
            return m.supports_function_calling
          case 'vision':
            return m.supports_vision
          case 'audio':
            return m.supports_audio
          default:
            return true
        }
      })
    })
  }

  // Sort
  result.sort((a, b) => {
    switch (sortBy.value) {
      case 'name':
        return a.model_name.localeCompare(b.model_name)
      case 'provider':
        return a.provider.localeCompare(b.provider) || a.model_name.localeCompare(b.model_name)
      case 'cost':
        return a.input_cost_per_million - b.input_cost_per_million
      default:
        return 0
    }
  })

  return result
})

const groupedByProvider = computed(() => {
  const groups: Record<string, Model[]> = {}
  for (const model of filteredModels.value) {
    if (!groups[model.provider]) {
      groups[model.provider] = []
    }
    groups[model.provider].push(model)
  }
  return groups
})

function toggleCapability(cap: string) {
  const idx = selectedCapabilities.value.indexOf(cap)
  if (idx === -1) {
    selectedCapabilities.value.push(cap)
  } else {
    selectedCapabilities.value.splice(idx, 1)
  }
}

function getProviderColor(provider: string) {
  const colors: Record<string, { bg: string; text: string; border: string }> = {
    openai: {
      bg: 'bg-green-50 dark:bg-green-900/20',
      text: 'text-green-700 dark:text-green-400',
      border: 'border-green-200 dark:border-green-800',
    },
    anthropic: {
      bg: 'bg-amber-50 dark:bg-amber-900/20',
      text: 'text-amber-700 dark:text-amber-400',
      border: 'border-amber-200 dark:border-amber-800',
    },
    google: {
      bg: 'bg-blue-50 dark:bg-blue-900/20',
      text: 'text-blue-700 dark:text-blue-400',
      border: 'border-blue-200 dark:border-blue-800',
    },
    groq: {
      bg: 'bg-purple-50 dark:bg-purple-900/20',
      text: 'text-purple-700 dark:text-purple-400',
      border: 'border-purple-200 dark:border-purple-800',
    },
    mistral: {
      bg: 'bg-orange-50 dark:bg-orange-900/20',
      text: 'text-orange-700 dark:text-orange-400',
      border: 'border-orange-200 dark:border-orange-800',
    },
    cohere: {
      bg: 'bg-pink-50 dark:bg-pink-900/20',
      text: 'text-pink-700 dark:text-pink-400',
      border: 'border-pink-200 dark:border-pink-800',
    },
  }
  return colors[provider] || {
    bg: 'bg-slate-50 dark:bg-slate-800',
    text: 'text-slate-700 dark:text-slate-400',
    border: 'border-slate-200 dark:border-slate-700',
  }
}

function formatCost(cost: number) {
  if (cost === 0) return 'Free'
  if (cost < 0.01) return `$${(cost * 1000).toFixed(2)}/1K`
  return `$${cost.toFixed(2)}/1M`
}

function formatContextWindow(tokens: number) {
  if (tokens >= 1000000) return `${(tokens / 1000000).toFixed(1)}M`
  if (tokens >= 1000) return `${(tokens / 1000).toFixed(0)}K`
  return tokens.toString()
}

onMounted(() => {
  modelsStore.fetchModels()
})
</script>

<template>
  <div class="space-y-6">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">AI Model Hub</h1>
        <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
          Discover and explore available AI models
        </p>
      </div>
      <div class="flex items-center gap-2">
        <button
          @click="viewMode = 'grid'"
          :class="[
            'p-2 rounded-lg',
            viewMode === 'grid'
              ? 'bg-primary-100 dark:bg-primary-900/30 text-primary-600'
              : 'text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-700',
          ]"
        >
          <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2H6a2 2 0 01-2-2V6zm10 0a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2h-2a2 2 0 01-2-2V6zM4 16a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2H6a2 2 0 01-2-2v-2zm10 0a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2h-2a2 2 0 01-2-2v-2z" />
          </svg>
        </button>
        <button
          @click="viewMode = 'list'"
          :class="[
            'p-2 rounded-lg',
            viewMode === 'list'
              ? 'bg-primary-100 dark:bg-primary-900/30 text-primary-600'
              : 'text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-700',
          ]"
        >
          <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6h16M4 12h16M4 18h16" />
          </svg>
        </button>
      </div>
    </div>

    <!-- Search and Filters -->
    <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4 space-y-4">
      <div class="flex flex-col md:flex-row gap-4">
        <!-- Search -->
        <div class="flex-1 relative">
          <MagnifyingGlassIcon class="absolute left-3 top-1/2 -translate-y-1/2 h-5 w-5 text-slate-400" />
          <input
            v-model="searchQuery"
            type="text"
            placeholder="Search models..."
            class="w-full pl-10 pr-4 py-2 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700"
          />
        </div>

        <!-- Provider Filter -->
        <select
          v-model="selectedProvider"
          class="rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
        >
          <option value="">All Providers</option>
          <option v-for="provider in modelsStore.providers" :key="provider" :value="provider" class="capitalize">
            {{ provider }}
          </option>
        </select>

        <!-- Sort -->
        <select
          v-model="sortBy"
          class="rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
        >
          <option value="provider">Sort by Provider</option>
          <option value="name">Sort by Name</option>
          <option value="cost">Sort by Cost</option>
        </select>
      </div>

      <!-- Capability Filters -->
      <div class="flex flex-wrap gap-2">
        <span class="text-sm text-slate-500 dark:text-slate-400 mr-2">Capabilities:</span>
        <button
          v-for="cap in capabilities"
          :key="cap.id"
          @click="toggleCapability(cap.id)"
          :class="[
            'inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full text-sm font-medium transition-colors',
            selectedCapabilities.includes(cap.id)
              ? 'bg-primary-100 text-primary-700 dark:bg-primary-900/30 dark:text-primary-400'
              : 'bg-slate-100 text-slate-600 dark:bg-slate-700 dark:text-slate-400 hover:bg-slate-200 dark:hover:bg-slate-600',
          ]"
        >
          <component :is="cap.icon" class="h-4 w-4" />
          {{ cap.label }}
          <CheckIcon v-if="selectedCapabilities.includes(cap.id)" class="h-3 w-3" />
        </button>
      </div>
    </div>

    <!-- Results Count -->
    <div class="flex items-center justify-between">
      <p class="text-sm text-slate-500 dark:text-slate-400">
        {{ filteredModels.length }} models found
      </p>
    </div>

    <!-- Loading -->
    <div v-if="modelsStore.loading" class="flex items-center justify-center py-12">
      <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary-600"></div>
    </div>

    <!-- Grid View -->
    <div v-else-if="viewMode === 'grid'" class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
      <div
        v-for="model in filteredModels"
        :key="model.id"
        :class="[
          'rounded-xl border p-4 hover:shadow-lg transition-shadow cursor-pointer',
          getProviderColor(model.provider).bg,
          getProviderColor(model.provider).border,
        ]"
      >
        <div class="flex items-start justify-between mb-3">
          <div class="flex items-center gap-2">
            <CubeIcon :class="['h-5 w-5', getProviderColor(model.provider).text]" />
            <span
              :class="['text-xs font-medium px-2 py-0.5 rounded-full capitalize', getProviderColor(model.provider).text, getProviderColor(model.provider).bg]"
            >
              {{ model.provider }}
            </span>
          </div>
          <button class="p-1 text-slate-400 hover:text-yellow-500">
            <StarIcon class="h-4 w-4" />
          </button>
        </div>

        <h3 class="font-semibold text-slate-900 dark:text-white mb-2 truncate" :title="model.model_name">
          {{ model.model_name }}
        </h3>

        <!-- Capabilities -->
        <div class="flex flex-wrap gap-1 mb-3">
          <span
            v-if="model.supports_streaming"
            class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-xs bg-slate-100 dark:bg-slate-700 text-slate-600 dark:text-slate-400"
            title="Supports Streaming"
          >
            <SparklesIcon class="h-3 w-3" />
          </span>
          <span
            v-if="model.supports_function_calling"
            class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-xs bg-slate-100 dark:bg-slate-700 text-slate-600 dark:text-slate-400"
            title="Supports Function Calling"
          >
            <CodeBracketIcon class="h-3 w-3" />
          </span>
          <span
            v-if="model.supports_vision"
            class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-xs bg-slate-100 dark:bg-slate-700 text-slate-600 dark:text-slate-400"
            title="Supports Vision"
          >
            <PhotoIcon class="h-3 w-3" />
          </span>
          <span
            v-if="model.supports_audio"
            class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-xs bg-slate-100 dark:bg-slate-700 text-slate-600 dark:text-slate-400"
            title="Supports Audio"
          >
            <SpeakerWaveIcon class="h-3 w-3" />
          </span>
        </div>

        <!-- Stats -->
        <div class="grid grid-cols-2 gap-2 text-xs">
          <div>
            <p class="text-slate-500 dark:text-slate-400">Context</p>
            <p class="font-medium text-slate-900 dark:text-white">{{ formatContextWindow(model.context_window) }}</p>
          </div>
          <div>
            <p class="text-slate-500 dark:text-slate-400">Input Cost</p>
            <p class="font-medium text-slate-900 dark:text-white">{{ formatCost(model.input_cost_per_million) }}</p>
          </div>
        </div>

        <!-- Actions -->
        <div class="mt-4 pt-3 border-t border-slate-200/50 dark:border-slate-700/50 flex gap-2">
          <RouterLink
            :to="{ name: 'playground', query: { model: model.model_name } }"
            class="flex-1 text-center text-sm font-medium text-primary-600 hover:text-primary-700 dark:text-primary-400 py-1.5 rounded-lg hover:bg-white/50 dark:hover:bg-slate-800/50"
          >
            Try in Playground
          </RouterLink>
        </div>
      </div>
    </div>

    <!-- List View -->
    <div v-else class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
      <table class="w-full">
        <thead class="bg-slate-50 dark:bg-slate-900/50">
          <tr>
            <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase">Model</th>
            <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase">Provider</th>
            <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase">Context</th>
            <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase">Capabilities</th>
            <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase">Cost (Input)</th>
            <th class="px-6 py-3 text-left text-xs font-medium text-slate-500 dark:text-slate-400 uppercase">Actions</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-slate-200 dark:divide-slate-700">
          <tr
            v-for="model in filteredModels"
            :key="model.id"
            class="hover:bg-slate-50 dark:hover:bg-slate-700/50"
          >
            <td class="px-6 py-4">
              <div class="flex items-center gap-2">
                <CubeIcon class="h-5 w-5 text-slate-400" />
                <span class="font-medium text-slate-900 dark:text-white">{{ model.model_name }}</span>
              </div>
            </td>
            <td class="px-6 py-4">
              <span
                :class="[
                  'text-xs font-medium px-2.5 py-1 rounded-full capitalize',
                  getProviderColor(model.provider).text,
                  getProviderColor(model.provider).bg,
                ]"
              >
                {{ model.provider }}
              </span>
            </td>
            <td class="px-6 py-4 text-sm text-slate-500 dark:text-slate-400">
              {{ formatContextWindow(model.context_window) }}
            </td>
            <td class="px-6 py-4">
              <div class="flex gap-1">
                <SparklesIcon v-if="model.supports_streaming" class="h-4 w-4 text-slate-400" title="Streaming" />
                <CodeBracketIcon v-if="model.supports_function_calling" class="h-4 w-4 text-slate-400" title="Function Calling" />
                <PhotoIcon v-if="model.supports_vision" class="h-4 w-4 text-slate-400" title="Vision" />
                <SpeakerWaveIcon v-if="model.supports_audio" class="h-4 w-4 text-slate-400" title="Audio" />
              </div>
            </td>
            <td class="px-6 py-4 text-sm text-slate-900 dark:text-white">
              {{ formatCost(model.input_cost_per_million) }}
            </td>
            <td class="px-6 py-4">
              <RouterLink
                :to="{ name: 'playground', query: { model: model.model_name } }"
                class="text-primary-600 hover:text-primary-700 dark:text-primary-400 text-sm font-medium"
              >
                Try it
              </RouterLink>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- Empty State -->
    <div
      v-if="!modelsStore.loading && filteredModels.length === 0"
      class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-12 text-center"
    >
      <CubeIcon class="h-12 w-12 mx-auto text-slate-300 dark:text-slate-600 mb-4" />
      <p class="text-slate-500 dark:text-slate-400">No models found matching your criteria</p>
      <button
        @click="searchQuery = ''; selectedProvider = ''; selectedCapabilities = []"
        class="mt-4 text-primary-600 hover:text-primary-700 dark:text-primary-400 text-sm font-medium"
      >
        Clear filters
      </button>
    </div>
  </div>
</template>
