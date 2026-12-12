<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useModelsStore } from '@/stores/models'
import api from '@/services/api'
import {
  PlusIcon,
  TrashIcon,
  PaperAirplaneIcon,
  ArrowPathIcon,
  ClockIcon,
  CurrencyDollarIcon,
  DocumentDuplicateIcon,
  ChevronDownIcon,
} from '@heroicons/vue/24/outline'

interface ModelComparison {
  id: string
  model: string
  response: string
  loading: boolean
  error: string | null
  latency: number | null
  tokens: { input: number; output: number } | null
  cost: number | null
}

const modelsStore = useModelsStore()

const prompt = ref('')
const systemPrompt = ref('')
const temperature = ref(0.7)
const maxTokens = ref(1024)
const isComparing = ref(false)
const showSettings = ref(false)

const comparisons = ref<ModelComparison[]>([
  { id: '1', model: '', response: '', loading: false, error: null, latency: null, tokens: null, cost: null },
  { id: '2', model: '', response: '', loading: false, error: null, latency: null, tokens: null, cost: null },
])

const availableModels = computed(() =>
  modelsStore.activeModels.map((m) => ({
    value: m.model_name,
    label: m.model_name,
    provider: m.provider,
  }))
)

const canCompare = computed(() =>
  prompt.value.trim().length > 0 &&
  comparisons.value.filter((c) => c.model).length >= 2
)

function addComparison() {
  if (comparisons.value.length >= 4) return
  comparisons.value.push({
    id: Date.now().toString(),
    model: '',
    response: '',
    loading: false,
    error: null,
    latency: null,
    tokens: null,
    cost: null,
  })
}

function removeComparison(id: string) {
  if (comparisons.value.length <= 2) return
  comparisons.value = comparisons.value.filter((c) => c.id !== id)
}

async function runComparison() {
  if (!canCompare.value) return

  isComparing.value = true
  const activeComparisons = comparisons.value.filter((c) => c.model)

  // Reset all results
  activeComparisons.forEach((c) => {
    c.response = ''
    c.error = null
    c.latency = null
    c.tokens = null
    c.cost = null
    c.loading = true
  })

  // Run all comparisons in parallel
  const promises = activeComparisons.map(async (comparison) => {
    const startTime = Date.now()
    try {
      const messages = []
      if (systemPrompt.value.trim()) {
        messages.push({ role: 'system', content: systemPrompt.value })
      }
      messages.push({ role: 'user', content: prompt.value })

      const response = await api.chatCompletion(
        comparison.model,
        messages,
        {
          temperature: temperature.value,
          max_tokens: maxTokens.value,
          stream: false,
        }
      )

      const data = await response.json()
      comparison.latency = Date.now() - startTime
      comparison.response = data.choices?.[0]?.message?.content || ''
      comparison.tokens = {
        input: data.usage?.prompt_tokens || 0,
        output: data.usage?.completion_tokens || 0,
      }
      // Estimate cost (simplified)
      const model = modelsStore.models.find((m) => m.model_name === comparison.model)
      if (model && comparison.tokens) {
        comparison.cost =
          (comparison.tokens.input * model.input_cost_per_million / 1_000_000) +
          (comparison.tokens.output * model.output_cost_per_million / 1_000_000)
      }
    } catch (e) {
      comparison.error = e instanceof Error ? e.message : 'Failed to get response'
      comparison.latency = Date.now() - startTime
    } finally {
      comparison.loading = false
    }
  })

  await Promise.all(promises)
  isComparing.value = false
}

function copyResponse(text: string) {
  navigator.clipboard.writeText(text)
}

function getProviderColor(provider: string) {
  const colors: Record<string, string> = {
    openai: 'text-green-600 bg-green-100 dark:bg-green-900/30',
    anthropic: 'text-amber-600 bg-amber-100 dark:bg-amber-900/30',
    groq: 'text-purple-600 bg-purple-100 dark:bg-purple-900/30',
    mistral: 'text-orange-600 bg-orange-100 dark:bg-orange-900/30',
    google: 'text-blue-600 bg-blue-100 dark:bg-blue-900/30',
    cohere: 'text-pink-600 bg-pink-100 dark:bg-pink-900/30',
  }
  return colors[provider] || 'text-slate-600 bg-slate-100 dark:bg-slate-700'
}

function formatLatency(ms: number | null) {
  if (ms === null) return '-'
  if (ms < 1000) return `${ms}ms`
  return `${(ms / 1000).toFixed(2)}s`
}

function formatCost(cost: number | null) {
  if (cost === null) return '-'
  if (cost < 0.0001) return '<$0.0001'
  return `$${cost.toFixed(4)}`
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
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">Model Compare</h1>
        <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
          Compare responses from multiple models side by side
        </p>
      </div>
      <div class="flex items-center gap-3">
        <button
          @click="showSettings = !showSettings"
          class="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-700"
        >
          Settings
          <ChevronDownIcon class="h-4 w-4" :class="{ 'rotate-180': showSettings }" />
        </button>
        <button
          @click="addComparison"
          :disabled="comparisons.length >= 4"
          class="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-700 disabled:opacity-50"
        >
          <PlusIcon class="h-4 w-4" />
          Add Model
        </button>
        <button
          @click="runComparison"
          :disabled="!canCompare || isComparing"
          class="inline-flex items-center gap-2 rounded-lg bg-primary-600 px-4 py-2 text-sm font-medium text-white hover:bg-primary-700 disabled:opacity-50"
        >
          <ArrowPathIcon v-if="isComparing" class="h-4 w-4 animate-spin" />
          <PaperAirplaneIcon v-else class="h-4 w-4" />
          {{ isComparing ? 'Comparing...' : 'Compare' }}
        </button>
      </div>
    </div>

    <!-- Settings Panel -->
    <div
      v-if="showSettings"
      class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4"
    >
      <div class="grid grid-cols-1 md:grid-cols-3 gap-4">
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Temperature
          </label>
          <input
            v-model.number="temperature"
            type="range"
            min="0"
            max="2"
            step="0.1"
            class="w-full"
          />
          <div class="flex justify-between text-xs text-slate-500">
            <span>0 (Deterministic)</span>
            <span>{{ temperature }}</span>
            <span>2 (Creative)</span>
          </div>
        </div>
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Max Tokens
          </label>
          <input
            v-model.number="maxTokens"
            type="number"
            min="1"
            max="4096"
            class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-3 py-2"
          />
        </div>
        <div>
          <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            System Prompt
          </label>
          <input
            v-model="systemPrompt"
            type="text"
            placeholder="Optional system prompt..."
            class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-3 py-2"
          />
        </div>
      </div>
    </div>

    <!-- Prompt Input -->
    <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4">
      <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
        Prompt
      </label>
      <textarea
        v-model="prompt"
        rows="3"
        placeholder="Enter your prompt to compare across models..."
        class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-3 text-slate-900 dark:text-white resize-none"
      ></textarea>
    </div>

    <!-- Model Selectors & Results -->
    <div
      class="grid gap-4"
      :class="{
        'grid-cols-2': comparisons.length === 2,
        'grid-cols-3': comparisons.length === 3,
        'grid-cols-4': comparisons.length === 4,
      }"
    >
      <div
        v-for="comparison in comparisons"
        :key="comparison.id"
        class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden flex flex-col"
      >
        <!-- Model Selector Header -->
        <div class="p-4 border-b border-slate-200 dark:border-slate-700">
          <div class="flex items-center gap-2">
            <select
              v-model="comparison.model"
              class="flex-1 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-3 py-2 text-sm"
            >
              <option value="">Select a model...</option>
              <optgroup
                v-for="(models, provider) in availableModels.reduce((acc: Record<string, any[]>, m) => {
                  if (!acc[m.provider]) acc[m.provider] = []
                  acc[m.provider].push(m)
                  return acc
                }, {})"
                :key="provider"
                :label="provider"
              >
                <option v-for="model in models" :key="model.value" :value="model.value">
                  {{ model.label }}
                </option>
              </optgroup>
            </select>
            <button
              v-if="comparisons.length > 2"
              @click="removeComparison(comparison.id)"
              class="p-2 text-slate-400 hover:text-red-500 hover:bg-red-50 dark:hover:bg-red-900/20 rounded-lg"
            >
              <TrashIcon class="h-4 w-4" />
            </button>
          </div>

          <!-- Model Info -->
          <div v-if="comparison.model" class="mt-2 flex flex-wrap gap-2">
            <span
              v-if="modelsStore.models.find((m) => m.model_name === comparison.model)"
              :class="[
                getProviderColor(modelsStore.models.find((m) => m.model_name === comparison.model)?.provider || ''),
                'text-xs px-2 py-0.5 rounded-full capitalize',
              ]"
            >
              {{ modelsStore.models.find((m) => m.model_name === comparison.model)?.provider }}
            </span>
          </div>
        </div>

        <!-- Response Area -->
        <div class="flex-1 p-4 min-h-[200px] max-h-[400px] overflow-y-auto">
          <!-- Loading -->
          <div v-if="comparison.loading" class="flex items-center justify-center h-full">
            <div class="text-center">
              <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary-600 mx-auto mb-2"></div>
              <p class="text-sm text-slate-500 dark:text-slate-400">Generating response...</p>
            </div>
          </div>

          <!-- Error -->
          <div
            v-else-if="comparison.error"
            class="rounded-lg bg-red-50 dark:bg-red-900/20 border border-red-200 dark:border-red-800 p-3"
          >
            <p class="text-sm text-red-700 dark:text-red-300">{{ comparison.error }}</p>
          </div>

          <!-- Response -->
          <div v-else-if="comparison.response" class="space-y-2">
            <div class="flex justify-end">
              <button
                @click="copyResponse(comparison.response)"
                class="p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-300"
                title="Copy to clipboard"
              >
                <DocumentDuplicateIcon class="h-4 w-4" />
              </button>
            </div>
            <p class="text-sm text-slate-700 dark:text-slate-300 whitespace-pre-wrap">
              {{ comparison.response }}
            </p>
          </div>

          <!-- Empty State -->
          <div v-else class="flex items-center justify-center h-full text-slate-400 dark:text-slate-500 text-sm">
            Select a model and run comparison
          </div>
        </div>

        <!-- Stats Footer -->
        <div
          v-if="comparison.latency !== null || comparison.tokens !== null"
          class="px-4 py-3 bg-slate-50 dark:bg-slate-900/50 border-t border-slate-200 dark:border-slate-700"
        >
          <div class="flex items-center justify-between text-xs text-slate-500 dark:text-slate-400">
            <div class="flex items-center gap-1">
              <ClockIcon class="h-3.5 w-3.5" />
              {{ formatLatency(comparison.latency) }}
            </div>
            <div v-if="comparison.tokens">
              {{ comparison.tokens.input }} / {{ comparison.tokens.output }} tokens
            </div>
            <div class="flex items-center gap-1">
              <CurrencyDollarIcon class="h-3.5 w-3.5" />
              {{ formatCost(comparison.cost) }}
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Comparison Summary -->
    <div
      v-if="comparisons.some((c) => c.latency !== null)"
      class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-4"
    >
      <h3 class="text-sm font-medium text-slate-700 dark:text-slate-300 mb-3">Comparison Summary</h3>
      <div class="overflow-x-auto">
        <table class="w-full text-sm">
          <thead class="text-left text-slate-500 dark:text-slate-400">
            <tr>
              <th class="pb-2 font-medium">Model</th>
              <th class="pb-2 font-medium">Latency</th>
              <th class="pb-2 font-medium">Input Tokens</th>
              <th class="pb-2 font-medium">Output Tokens</th>
              <th class="pb-2 font-medium">Cost</th>
            </tr>
          </thead>
          <tbody class="text-slate-900 dark:text-white">
            <tr
              v-for="c in comparisons.filter((c) => c.model && c.latency !== null)"
              :key="c.id"
              class="border-t border-slate-200 dark:border-slate-700"
            >
              <td class="py-2 font-medium">{{ c.model }}</td>
              <td class="py-2">
                <span
                  :class="{
                    'text-green-600 dark:text-green-400': c.latency === Math.min(...comparisons.filter((x) => x.latency).map((x) => x.latency!)),
                    'text-red-600 dark:text-red-400': c.latency === Math.max(...comparisons.filter((x) => x.latency).map((x) => x.latency!)) && comparisons.filter((x) => x.latency).length > 1,
                  }"
                >
                  {{ formatLatency(c.latency) }}
                </span>
              </td>
              <td class="py-2">{{ c.tokens?.input || '-' }}</td>
              <td class="py-2">{{ c.tokens?.output || '-' }}</td>
              <td class="py-2">
                <span
                  :class="{
                    'text-green-600 dark:text-green-400': c.cost === Math.min(...comparisons.filter((x) => x.cost).map((x) => x.cost!)),
                    'text-red-600 dark:text-red-400': c.cost === Math.max(...comparisons.filter((x) => x.cost).map((x) => x.cost!)) && comparisons.filter((x) => x.cost).length > 1,
                  }"
                >
                  {{ formatCost(c.cost) }}
                </span>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
