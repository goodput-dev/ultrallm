<script setup lang="ts">
import { ref, computed } from 'vue'
import { PageHeader } from '@/components/layout'
import { UCard, UButton, UInput, USelect } from '@/components/base'
import { PaperAirplaneIcon, TrashIcon, Cog6ToothIcon } from '@heroicons/vue/24/outline'
import api from '@/services/api'

interface Message {
  role: 'user' | 'assistant' | 'system'
  content: string
}

const modelOptions = [
  { value: 'gpt-4o', label: 'GPT-4o (OpenAI)' },
  { value: 'gpt-4o-mini', label: 'GPT-4o Mini (OpenAI)' },
  { value: 'claude-3-5-sonnet-20241022', label: 'Claude 3.5 Sonnet (Anthropic)' },
  { value: 'claude-3-haiku-20240307', label: 'Claude 3 Haiku (Anthropic)' },
  { value: 'llama-3.1-70b-versatile', label: 'Llama 3.1 70B (Groq)' },
  { value: 'llama-3.1-8b-instant', label: 'Llama 3.1 8B (Groq)' },
]

const selectedModel = ref('gpt-4o')
const systemPrompt = ref('You are a helpful assistant.')
const userInput = ref('')
const messages = ref<Message[]>([])
const loading = ref(false)
const showSettings = ref(false)

const settings = ref({
  temperature: 0.7,
  maxTokens: 1024,
  stream: true,
})

const canSend = computed(() => userInput.value.trim() && !loading.value)

async function sendMessage() {
  if (!canSend.value) return

  const userMessage: Message = {
    role: 'user',
    content: userInput.value.trim(),
  }

  messages.value.push(userMessage)
  userInput.value = ''
  loading.value = true

  try {
    const allMessages = [
      { role: 'system', content: systemPrompt.value },
      ...messages.value,
    ]

    if (settings.value.stream) {
      // Streaming response
      const response = await api.chatCompletion(
        selectedModel.value,
        allMessages,
        {
          temperature: settings.value.temperature,
          max_tokens: settings.value.maxTokens,
          stream: true,
        }
      )

      const reader = response.body?.getReader()
      const decoder = new TextDecoder()

      const assistantMessage: Message = { role: 'assistant', content: '' }
      messages.value.push(assistantMessage)

      while (reader) {
        const { done, value } = await reader.read()
        if (done) break

        const chunk = decoder.decode(value)
        const lines = chunk.split('\n')

        for (const line of lines) {
          if (line.startsWith('data: ') && line !== 'data: [DONE]') {
            try {
              const data = JSON.parse(line.slice(6))
              const content = data.choices?.[0]?.delta?.content || ''
              assistantMessage.content += content
            } catch {
              // Skip invalid JSON
            }
          }
        }
      }
    } else {
      // Non-streaming response
      const response = await api.chatCompletion(
        selectedModel.value,
        allMessages,
        {
          temperature: settings.value.temperature,
          max_tokens: settings.value.maxTokens,
          stream: false,
        }
      )

      const data = await response.json()
      const content = data.choices?.[0]?.message?.content || 'No response'

      messages.value.push({
        role: 'assistant',
        content,
      })
    }
  } catch (error) {
    messages.value.push({
      role: 'assistant',
      content: `Error: ${error instanceof Error ? error.message : 'Failed to get response'}`,
    })
  } finally {
    loading.value = false
  }
}

function clearChat() {
  messages.value = []
}
</script>

<template>
  <div class="h-[calc(100vh-10rem)] flex flex-col">
    <PageHeader
      title="Model Playground"
      description="Test and compare different LLM models"
    >
      <template #actions>
        <UButton variant="ghost" @click="showSettings = !showSettings">
          <Cog6ToothIcon class="h-5 w-5" />
        </UButton>
        <UButton variant="secondary" @click="clearChat">
          <TrashIcon class="h-5 w-5" />
          Clear
        </UButton>
      </template>
    </PageHeader>

    <div class="flex-1 flex gap-6 min-h-0">
      <!-- Chat Area -->
      <UCard class="flex-1 flex flex-col" padding="none">
        <!-- Model Selector -->
        <div class="p-4 border-b border-slate-200 dark:border-slate-700">
          <USelect
            v-model="selectedModel"
            :options="modelOptions"
            label="Model"
          />
        </div>

        <!-- Messages -->
        <div class="flex-1 overflow-y-auto p-4 space-y-4">
          <div
            v-if="!messages.length"
            class="flex items-center justify-center h-full text-slate-400 dark:text-slate-500"
          >
            Start a conversation by typing a message below
          </div>

          <div
            v-for="(message, index) in messages"
            :key="index"
            :class="[
              'flex',
              message.role === 'user' ? 'justify-end' : 'justify-start',
            ]"
          >
            <div
              :class="[
                'max-w-[80%] rounded-2xl px-4 py-2',
                message.role === 'user'
                  ? 'bg-primary-600 text-white'
                  : 'bg-slate-100 dark:bg-slate-800 text-slate-900 dark:text-white',
              ]"
            >
              <p class="whitespace-pre-wrap">{{ message.content }}</p>
            </div>
          </div>

          <div v-if="loading" class="flex justify-start">
            <div class="bg-slate-100 dark:bg-slate-800 rounded-2xl px-4 py-3">
              <div class="flex gap-1">
                <span class="w-2 h-2 bg-slate-400 rounded-full animate-bounce" style="animation-delay: 0ms"></span>
                <span class="w-2 h-2 bg-slate-400 rounded-full animate-bounce" style="animation-delay: 150ms"></span>
                <span class="w-2 h-2 bg-slate-400 rounded-full animate-bounce" style="animation-delay: 300ms"></span>
              </div>
            </div>
          </div>
        </div>

        <!-- Input -->
        <div class="p-4 border-t border-slate-200 dark:border-slate-700">
          <form class="flex gap-3" @submit.prevent="sendMessage">
            <input
              v-model="userInput"
              type="text"
              placeholder="Type your message..."
              class="input-base flex-1"
              :disabled="loading"
            />
            <UButton
              type="submit"
              variant="primary"
              :disabled="!canSend"
              :loading="loading"
            >
              <PaperAirplaneIcon class="h-5 w-5" />
            </UButton>
          </form>
        </div>
      </UCard>

      <!-- Settings Panel -->
      <Transition
        enter-active-class="transition-all duration-200"
        enter-from-class="opacity-0 translate-x-4"
        enter-to-class="opacity-100 translate-x-0"
        leave-active-class="transition-all duration-200"
        leave-from-class="opacity-100 translate-x-0"
        leave-to-class="opacity-0 translate-x-4"
      >
        <UCard v-if="showSettings" class="w-80" padding="md">
          <h3 class="font-semibold text-slate-900 dark:text-white mb-4">Settings</h3>

          <div class="space-y-4">
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                System Prompt
              </label>
              <textarea
                v-model="systemPrompt"
                rows="3"
                class="input-base resize-none"
                placeholder="You are a helpful assistant."
              />
            </div>

            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Temperature: {{ settings.temperature }}
              </label>
              <input
                v-model.number="settings.temperature"
                type="range"
                min="0"
                max="2"
                step="0.1"
                class="w-full"
              />
            </div>

            <UInput
              v-model.number="settings.maxTokens"
              type="number"
              label="Max Tokens"
              placeholder="1024"
            />

            <label class="flex items-center gap-2">
              <input
                v-model="settings.stream"
                type="checkbox"
                class="rounded border-slate-300 text-primary-600 focus:ring-primary-500"
              />
              <span class="text-sm text-slate-700 dark:text-slate-300">
                Enable streaming
              </span>
            </label>
          </div>
        </UCard>
      </Transition>
    </div>
  </div>
</template>
