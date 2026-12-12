<script setup lang="ts">
import { ref, onMounted, computed } from 'vue'
import api from '@/services/api'
import type { SSOProvider, SSOConfig } from '@/types'
import {
  ShieldCheckIcon,
  PlusIcon,
  PencilIcon,
  TrashIcon,
  CheckCircleIcon,
  XCircleIcon,
  ArrowPathIcon,
  ExclamationTriangleIcon,
  KeyIcon,
  GlobeAltIcon,
  UserGroupIcon,
} from '@heroicons/vue/24/outline'

const loading = ref(true)
const saving = ref(false)
const error = ref<string | null>(null)
const success = ref<string | null>(null)

const ssoConfig = ref<SSOConfig>({
  enabled: false,
  default_provider_id: undefined,
  auto_create_users: true,
  allowed_domains: [],
  role_mapping: {},
})

const providers = ref<SSOProvider[]>([])
const showProviderModal = ref(false)
const editingProvider = ref<SSOProvider | null>(null)
const newDomain = ref('')

const providerForm = ref({
  name: '',
  type: 'oidc' as 'saml' | 'oidc',
  issuer_url: '',
  client_id: '',
  client_secret: '',
  metadata_url: '',
  is_active: true,
})

const providerTypeOptions = [
  { value: 'oidc', label: 'OpenID Connect (OIDC)', description: 'Modern OAuth 2.0-based authentication' },
  { value: 'saml', label: 'SAML 2.0', description: 'Enterprise SSO standard' },
]

async function fetchConfig() {
  loading.value = true
  error.value = null
  try {
    // These would be real API calls
    // ssoConfig.value = await api.getSSOConfig()
    // providers.value = await api.getSSOProviders()

    // Mock data for now
    providers.value = []
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Failed to fetch SSO configuration'
  } finally {
    loading.value = false
  }
}

async function saveConfig() {
  saving.value = true
  error.value = null
  success.value = null
  try {
    // await api.updateSSOConfig(ssoConfig.value)
    success.value = 'SSO configuration saved successfully'
    setTimeout(() => (success.value = null), 3000)
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Failed to save SSO configuration'
  } finally {
    saving.value = false
  }
}

function openAddProvider() {
  editingProvider.value = null
  providerForm.value = {
    name: '',
    type: 'oidc',
    issuer_url: '',
    client_id: '',
    client_secret: '',
    metadata_url: '',
    is_active: true,
  }
  showProviderModal.value = true
}

function openEditProvider(provider: SSOProvider) {
  editingProvider.value = provider
  providerForm.value = {
    name: provider.name,
    type: provider.type,
    issuer_url: provider.issuer_url || '',
    client_id: provider.client_id || '',
    client_secret: '',
    metadata_url: provider.metadata_url || '',
    is_active: provider.is_active,
  }
  showProviderModal.value = true
}

async function saveProvider() {
  saving.value = true
  error.value = null
  try {
    if (editingProvider.value) {
      // await api.updateSSOProvider(editingProvider.value.id, providerForm.value)
      const idx = providers.value.findIndex((p) => p.id === editingProvider.value?.id)
      if (idx !== -1) {
        providers.value[idx] = {
          ...providers.value[idx],
          ...providerForm.value,
        }
      }
    } else {
      // const newProvider = await api.createSSOProvider(providerForm.value)
      const newProvider: SSOProvider = {
        id: Date.now().toString(),
        ...providerForm.value,
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
      }
      providers.value.push(newProvider)
    }
    showProviderModal.value = false
    success.value = editingProvider.value ? 'Provider updated successfully' : 'Provider added successfully'
    setTimeout(() => (success.value = null), 3000)
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Failed to save provider'
  } finally {
    saving.value = false
  }
}

async function deleteProvider(id: string) {
  if (!confirm('Are you sure you want to delete this SSO provider?')) return
  try {
    // await api.deleteSSOProvider(id)
    providers.value = providers.value.filter((p) => p.id !== id)
    success.value = 'Provider deleted successfully'
    setTimeout(() => (success.value = null), 3000)
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Failed to delete provider'
  }
}

function addDomain() {
  const domain = newDomain.value.trim().toLowerCase()
  if (domain && !ssoConfig.value.allowed_domains.includes(domain)) {
    ssoConfig.value.allowed_domains.push(domain)
    newDomain.value = ''
  }
}

function removeDomain(domain: string) {
  ssoConfig.value.allowed_domains = ssoConfig.value.allowed_domains.filter((d) => d !== domain)
}

onMounted(() => {
  fetchConfig()
})
</script>

<template>
  <div class="space-y-6">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <div>
        <h1 class="text-2xl font-bold text-slate-900 dark:text-white">SSO Configuration</h1>
        <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
          Configure Single Sign-On for enterprise authentication
        </p>
      </div>
      <div class="flex items-center gap-3">
        <button
          @click="fetchConfig"
          class="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-700"
        >
          <ArrowPathIcon class="h-4 w-4" />
          Refresh
        </button>
        <button
          @click="saveConfig"
          :disabled="saving"
          class="inline-flex items-center gap-2 rounded-lg bg-primary-600 px-4 py-2 text-sm font-medium text-white hover:bg-primary-700 disabled:opacity-50"
        >
          <ArrowPathIcon v-if="saving" class="h-4 w-4 animate-spin" />
          {{ saving ? 'Saving...' : 'Save Changes' }}
        </button>
      </div>
    </div>

    <!-- Success/Error Messages -->
    <div
      v-if="success"
      class="rounded-lg bg-green-50 dark:bg-green-900/30 border border-green-200 dark:border-green-800 p-4"
    >
      <div class="flex items-center gap-2">
        <CheckCircleIcon class="h-5 w-5 text-green-500" />
        <p class="text-sm text-green-700 dark:text-green-300">{{ success }}</p>
      </div>
    </div>

    <div
      v-if="error"
      class="rounded-lg bg-red-50 dark:bg-red-900/30 border border-red-200 dark:border-red-800 p-4"
    >
      <div class="flex items-center gap-2">
        <ExclamationTriangleIcon class="h-5 w-5 text-red-500" />
        <p class="text-sm text-red-700 dark:text-red-300">{{ error }}</p>
      </div>
    </div>

    <!-- Loading -->
    <div v-if="loading" class="flex items-center justify-center py-12">
      <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary-600"></div>
    </div>

    <template v-else>
      <!-- SSO Enable Toggle -->
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-4">
            <div class="bg-primary-100 dark:bg-primary-900/30 rounded-full p-3">
              <ShieldCheckIcon class="h-6 w-6 text-primary-600 dark:text-primary-400" />
            </div>
            <div>
              <h2 class="text-lg font-semibold text-slate-900 dark:text-white">Enable SSO</h2>
              <p class="text-sm text-slate-500 dark:text-slate-400">
                Allow users to sign in using enterprise identity providers
              </p>
            </div>
          </div>
          <button
            @click="ssoConfig.enabled = !ssoConfig.enabled"
            :class="[
              'relative inline-flex h-6 w-11 items-center rounded-full transition-colors',
              ssoConfig.enabled ? 'bg-primary-600' : 'bg-slate-300 dark:bg-slate-600',
            ]"
          >
            <span
              :class="[
                'inline-block h-4 w-4 transform rounded-full bg-white transition-transform',
                ssoConfig.enabled ? 'translate-x-6' : 'translate-x-1',
              ]"
            />
          </button>
        </div>
      </div>

      <!-- SSO Providers -->
      <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 overflow-hidden">
        <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700 flex items-center justify-between">
          <div>
            <h2 class="text-lg font-semibold text-slate-900 dark:text-white">Identity Providers</h2>
            <p class="text-sm text-slate-500 dark:text-slate-400">
              Configure SAML or OIDC providers for SSO
            </p>
          </div>
          <button
            @click="openAddProvider"
            class="inline-flex items-center gap-2 rounded-lg bg-primary-600 px-4 py-2 text-sm font-medium text-white hover:bg-primary-700"
          >
            <PlusIcon class="h-4 w-4" />
            Add Provider
          </button>
        </div>

        <div v-if="providers.length === 0" class="p-8 text-center">
          <KeyIcon class="h-12 w-12 mx-auto text-slate-300 dark:text-slate-600 mb-4" />
          <p class="text-slate-500 dark:text-slate-400">No SSO providers configured</p>
          <p class="text-sm text-slate-400 dark:text-slate-500 mt-1">
            Add an OIDC or SAML provider to enable single sign-on
          </p>
        </div>

        <div v-else class="divide-y divide-slate-200 dark:divide-slate-700">
          <div
            v-for="provider in providers"
            :key="provider.id"
            class="p-4 hover:bg-slate-50 dark:hover:bg-slate-700/50"
          >
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-4">
                <div
                  :class="[
                    'rounded-full p-2',
                    provider.is_active
                      ? 'bg-green-100 dark:bg-green-900/30'
                      : 'bg-slate-100 dark:bg-slate-700',
                  ]"
                >
                  <CheckCircleIcon
                    v-if="provider.is_active"
                    class="h-5 w-5 text-green-500"
                  />
                  <XCircleIcon v-else class="h-5 w-5 text-slate-400" />
                </div>
                <div>
                  <h3 class="font-medium text-slate-900 dark:text-white">{{ provider.name }}</h3>
                  <div class="flex items-center gap-2 mt-1">
                    <span
                      :class="[
                        'text-xs px-2 py-0.5 rounded-full uppercase',
                        provider.type === 'oidc'
                          ? 'bg-blue-100 text-blue-800 dark:bg-blue-900/30 dark:text-blue-400'
                          : 'bg-purple-100 text-purple-800 dark:bg-purple-900/30 dark:text-purple-400',
                      ]"
                    >
                      {{ provider.type }}
                    </span>
                    <span class="text-xs text-slate-500 dark:text-slate-400">
                      {{ provider.issuer_url || provider.metadata_url }}
                    </span>
                  </div>
                </div>
              </div>
              <div class="flex items-center gap-2">
                <button
                  @click="openEditProvider(provider)"
                  class="p-2 text-slate-400 hover:text-slate-600 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
                >
                  <PencilIcon class="h-4 w-4" />
                </button>
                <button
                  @click="deleteProvider(provider.id)"
                  class="p-2 text-slate-400 hover:text-red-600 hover:bg-red-50 dark:hover:bg-red-900/20 rounded-lg"
                >
                  <TrashIcon class="h-4 w-4" />
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Additional Settings -->
      <div class="grid grid-cols-1 lg:grid-cols-2 gap-6">
        <!-- Auto Create Users -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
          <div class="flex items-center gap-3 mb-4">
            <UserGroupIcon class="h-5 w-5 text-slate-400" />
            <h3 class="font-semibold text-slate-900 dark:text-white">User Provisioning</h3>
          </div>
          <div class="flex items-center justify-between">
            <div>
              <p class="text-sm text-slate-700 dark:text-slate-300">Auto-create users on first login</p>
              <p class="text-xs text-slate-500 dark:text-slate-400 mt-1">
                Automatically create accounts for new SSO users
              </p>
            </div>
            <button
              @click="ssoConfig.auto_create_users = !ssoConfig.auto_create_users"
              :class="[
                'relative inline-flex h-6 w-11 items-center rounded-full transition-colors',
                ssoConfig.auto_create_users ? 'bg-primary-600' : 'bg-slate-300 dark:bg-slate-600',
              ]"
            >
              <span
                :class="[
                  'inline-block h-4 w-4 transform rounded-full bg-white transition-transform',
                  ssoConfig.auto_create_users ? 'translate-x-6' : 'translate-x-1',
                ]"
              />
            </button>
          </div>
        </div>

        <!-- Allowed Domains -->
        <div class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6">
          <div class="flex items-center gap-3 mb-4">
            <GlobeAltIcon class="h-5 w-5 text-slate-400" />
            <h3 class="font-semibold text-slate-900 dark:text-white">Allowed Domains</h3>
          </div>
          <p class="text-xs text-slate-500 dark:text-slate-400 mb-3">
            Restrict SSO to specific email domains (leave empty to allow all)
          </p>
          <div class="flex gap-2 mb-3">
            <input
              v-model="newDomain"
              type="text"
              placeholder="example.com"
              @keyup.enter="addDomain"
              class="flex-1 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-3 py-2 text-sm"
            />
            <button
              @click="addDomain"
              class="px-4 py-2 text-sm font-medium text-primary-600 hover:bg-primary-50 dark:hover:bg-primary-900/20 rounded-lg"
            >
              Add
            </button>
          </div>
          <div class="flex flex-wrap gap-2">
            <span
              v-for="domain in ssoConfig.allowed_domains"
              :key="domain"
              class="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-slate-100 dark:bg-slate-700 text-sm"
            >
              {{ domain }}
              <button
                @click="removeDomain(domain)"
                class="text-slate-400 hover:text-red-500"
              >
                <XCircleIcon class="h-4 w-4" />
              </button>
            </span>
            <span
              v-if="ssoConfig.allowed_domains.length === 0"
              class="text-sm text-slate-400 dark:text-slate-500"
            >
              All domains allowed
            </span>
          </div>
        </div>
      </div>

      <!-- Default Provider -->
      <div
        v-if="providers.length > 0"
        class="rounded-xl bg-white dark:bg-slate-800 border border-slate-200 dark:border-slate-700 p-6"
      >
        <h3 class="font-semibold text-slate-900 dark:text-white mb-4">Default Provider</h3>
        <select
          v-model="ssoConfig.default_provider_id"
          class="w-full max-w-md rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
        >
          <option :value="undefined">None (show provider selection)</option>
          <option v-for="provider in providers" :key="provider.id" :value="provider.id">
            {{ provider.name }}
          </option>
        </select>
        <p class="text-xs text-slate-500 dark:text-slate-400 mt-2">
          If set, users will be redirected directly to this provider for SSO login
        </p>
      </div>
    </template>

    <!-- Provider Modal -->
    <Teleport to="body">
      <div
        v-if="showProviderModal"
        class="fixed inset-0 z-50 flex items-center justify-center p-4"
      >
        <div class="fixed inset-0 bg-black/50" @click="showProviderModal = false"></div>
        <div class="relative bg-white dark:bg-slate-800 rounded-xl shadow-xl max-w-lg w-full max-h-[90vh] overflow-y-auto">
          <div class="px-6 py-4 border-b border-slate-200 dark:border-slate-700">
            <h3 class="text-lg font-semibold text-slate-900 dark:text-white">
              {{ editingProvider ? 'Edit Provider' : 'Add SSO Provider' }}
            </h3>
          </div>
          <div class="p-6 space-y-4">
            <!-- Name -->
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Provider Name
              </label>
              <input
                v-model="providerForm.name"
                type="text"
                placeholder="e.g., Okta, Azure AD"
                class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
              />
            </div>

            <!-- Type -->
            <div>
              <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                Provider Type
              </label>
              <div class="space-y-2">
                <label
                  v-for="option in providerTypeOptions"
                  :key="option.value"
                  class="flex items-center gap-3 p-3 rounded-lg border cursor-pointer"
                  :class="[
                    providerForm.type === option.value
                      ? 'border-primary-500 bg-primary-50 dark:bg-primary-900/20'
                      : 'border-slate-200 dark:border-slate-700',
                  ]"
                >
                  <input
                    type="radio"
                    v-model="providerForm.type"
                    :value="option.value"
                    class="text-primary-600"
                  />
                  <div>
                    <p class="font-medium text-slate-900 dark:text-white">{{ option.label }}</p>
                    <p class="text-xs text-slate-500 dark:text-slate-400">{{ option.description }}</p>
                  </div>
                </label>
              </div>
            </div>

            <!-- OIDC Fields -->
            <template v-if="providerForm.type === 'oidc'">
              <div>
                <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                  Issuer URL
                </label>
                <input
                  v-model="providerForm.issuer_url"
                  type="url"
                  placeholder="https://login.example.com"
                  class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
                />
              </div>
              <div>
                <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                  Client ID
                </label>
                <input
                  v-model="providerForm.client_id"
                  type="text"
                  placeholder="Your OIDC client ID"
                  class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
                />
              </div>
              <div>
                <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                  Client Secret
                </label>
                <input
                  v-model="providerForm.client_secret"
                  type="password"
                  :placeholder="editingProvider ? '(unchanged)' : 'Your OIDC client secret'"
                  class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
                />
              </div>
            </template>

            <!-- SAML Fields -->
            <template v-else>
              <div>
                <label class="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-2">
                  Metadata URL
                </label>
                <input
                  v-model="providerForm.metadata_url"
                  type="url"
                  placeholder="https://idp.example.com/metadata.xml"
                  class="w-full rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-700 px-4 py-2"
                />
              </div>
            </template>

            <!-- Active -->
            <div class="flex items-center justify-between pt-4 border-t border-slate-200 dark:border-slate-700">
              <div>
                <p class="text-sm font-medium text-slate-700 dark:text-slate-300">Active</p>
                <p class="text-xs text-slate-500 dark:text-slate-400">Enable this provider for SSO</p>
              </div>
              <button
                @click="providerForm.is_active = !providerForm.is_active"
                :class="[
                  'relative inline-flex h-6 w-11 items-center rounded-full transition-colors',
                  providerForm.is_active ? 'bg-primary-600' : 'bg-slate-300 dark:bg-slate-600',
                ]"
              >
                <span
                  :class="[
                    'inline-block h-4 w-4 transform rounded-full bg-white transition-transform',
                    providerForm.is_active ? 'translate-x-6' : 'translate-x-1',
                  ]"
                />
              </button>
            </div>
          </div>
          <div class="px-6 py-4 border-t border-slate-200 dark:border-slate-700 flex justify-end gap-3">
            <button
              @click="showProviderModal = false"
              class="px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700 rounded-lg"
            >
              Cancel
            </button>
            <button
              @click="saveProvider"
              :disabled="saving || !providerForm.name"
              class="px-4 py-2 text-sm font-medium text-white bg-primary-600 hover:bg-primary-700 rounded-lg disabled:opacity-50"
            >
              {{ saving ? 'Saving...' : editingProvider ? 'Update Provider' : 'Add Provider' }}
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
