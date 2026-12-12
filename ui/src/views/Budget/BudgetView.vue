<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useBudgetsStore } from '@/stores/budgets'
import { PageHeader } from '@/components/layout'
import { UCard, UButton, UModal, UInput, USelect, UBadge, USpinner } from '@/components/base'
import { PlusIcon, PencilIcon, TrashIcon } from '@heroicons/vue/24/outline'

const budgetsStore = useBudgetsStore()

const showCreateModal = ref(false)
const showEditModal = ref(false)
const showDeleteModal = ref(false)
const selectedBudget = ref<any>(null)
const submitting = ref(false)

const budgets = computed(() => budgetsStore.budgets)
const loading = computed(() => budgetsStore.loading)

const formData = ref({
  name: '',
  limit_type: 'global' as 'user' | 'team' | 'global' | 'api_key',
  limit_amount: 100,
  period: 'monthly' as 'daily' | 'weekly' | 'monthly' | 'yearly',
  alert_threshold: 80,
})

onMounted(() => {
  budgetsStore.fetchBudgets()
})

function resetForm() {
  formData.value = {
    name: '',
    limit_type: 'global' as 'user' | 'team' | 'global' | 'api_key',
    limit_amount: 100,
    period: 'monthly' as 'daily' | 'weekly' | 'monthly' | 'yearly',
    alert_threshold: 80,
  }
}

async function createBudget() {
  submitting.value = true
  const result = await budgetsStore.createBudget({
    name: formData.value.name,
    limit_type: formData.value.limit_type,
    limit_amount: formData.value.limit_amount,
    period: formData.value.period,
    alert_threshold: formData.value.alert_threshold / 100, // Convert to decimal
  })
  submitting.value = false
  if (result) {
    showCreateModal.value = false
    resetForm()
  }
}

async function deleteBudget() {
  if (!selectedBudget.value) return
  submitting.value = true
  const success = await budgetsStore.deleteBudget(selectedBudget.value.id)
  submitting.value = false
  if (success) {
    showDeleteModal.value = false
    selectedBudget.value = null
  }
}

const limitTypeOptions = [
  { value: 'global', label: 'Global' },
  { value: 'team', label: 'Team' },
  { value: 'user', label: 'User' },
  { value: 'api_key', label: 'API Key' },
]

const periodOptions = [
  { value: 'daily', label: 'Daily' },
  { value: 'weekly', label: 'Weekly' },
  { value: 'monthly', label: 'Monthly' },
  { value: 'yearly', label: 'Yearly' },
]

function getPercentage(current: number, limit: number) {
  return Math.min((current / limit) * 100, 100)
}

function getProgressColor(percentage: number) {
  if (percentage >= 90) return 'bg-danger-500'
  if (percentage >= 70) return 'bg-warning-500'
  return 'bg-success-500'
}

function openDeleteModal(budget: any) {
  selectedBudget.value = budget
  showDeleteModal.value = true
}

function openEditModal(budget: any) {
  selectedBudget.value = budget
  formData.value = {
    name: budget.name,
    limit_type: budget.limit_type,
    limit_amount: budget.limit_amount,
    period: budget.period,
    alert_threshold: (budget.alert_threshold || 0.8) * 100, // Convert from decimal
  }
  showEditModal.value = true
}

async function updateBudget() {
  if (!selectedBudget.value) return
  submitting.value = true
  const result = await budgetsStore.updateBudget(selectedBudget.value.id, {
    name: formData.value.name,
    limit_type: formData.value.limit_type,
    limit_amount: formData.value.limit_amount,
    period: formData.value.period,
    alert_threshold: formData.value.alert_threshold / 100, // Convert to decimal
  })
  submitting.value = false
  if (result) {
    showEditModal.value = false
    selectedBudget.value = null
    resetForm()
  }
}
</script>

<template>
  <div>
    <PageHeader
      title="Budget Management"
      description="Set and monitor spending limits"
    >
      <template #actions>
        <UButton variant="primary" @click="showCreateModal = true">
          <PlusIcon class="h-5 w-5" />
          Create Budget
        </UButton>
      </template>
    </PageHeader>

    <div v-if="loading" class="flex items-center justify-center py-12">
      <USpinner size="lg" />
    </div>

    <div v-else-if="!budgets.length" class="text-center py-12">
      <p class="text-slate-500 dark:text-slate-400">No budgets configured yet</p>
      <UButton variant="primary" class="mt-4" @click="showCreateModal = true">
        <PlusIcon class="h-5 w-5" />
        Create your first budget
      </UButton>
    </div>

    <div v-else class="grid grid-cols-1 lg:grid-cols-2 gap-6">
      <UCard
        v-for="budget in budgets"
        :key="budget.id"
        padding="md"
      >
        <div class="flex items-start justify-between mb-4">
          <div>
            <h3 class="font-semibold text-slate-900 dark:text-white">
              {{ budget.name }}
            </h3>
            <div class="flex items-center gap-2 mt-1">
              <UBadge variant="neutral" size="sm">
                {{ budget.limit_type }}
              </UBadge>
              <UBadge variant="primary" size="sm">
                {{ budget.period }}
              </UBadge>
            </div>
          </div>
          <div class="flex gap-1">
            <button
              class="p-2 rounded-lg text-slate-400 hover:text-slate-600 dark:hover:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-700"
              @click="openEditModal(budget)"
            >
              <PencilIcon class="h-4 w-4" />
            </button>
            <button
              class="p-2 rounded-lg text-slate-400 hover:text-danger-600 hover:bg-danger-50 dark:hover:bg-danger-900/20"
              @click="openDeleteModal(budget)"
            >
              <TrashIcon class="h-4 w-4" />
            </button>
          </div>
        </div>

        <div class="mb-4">
          <div class="flex justify-between text-sm mb-2">
            <span class="text-slate-500 dark:text-slate-400">
              ${{ budget.current_spend.toFixed(2) }} spent
            </span>
            <span class="font-medium text-slate-900 dark:text-white">
              ${{ budget.limit_amount.toFixed(2) }} limit
            </span>
          </div>
          <div class="h-3 bg-slate-200 dark:bg-slate-700 rounded-full overflow-hidden">
            <div
              :class="['h-full rounded-full transition-all', getProgressColor(getPercentage(budget.current_spend, budget.limit_amount))]"
              :style="{ width: `${getPercentage(budget.current_spend, budget.limit_amount)}%` }"
            />
          </div>
        </div>

        <div class="flex items-center justify-between text-sm">
          <span class="text-slate-500 dark:text-slate-400">
            {{ getPercentage(budget.current_spend, budget.limit_amount).toFixed(1) }}% used
          </span>
          <span class="text-slate-900 dark:text-white">
            ${{ (budget.limit_amount - budget.current_spend).toFixed(2) }} remaining
          </span>
        </div>
      </UCard>
    </div>

    <!-- Create Modal -->
    <UModal
      :open="showCreateModal"
      title="Create Budget"
      size="md"
      @close="showCreateModal = false"
    >
      <form class="space-y-4">
        <UInput
          v-model="formData.name"
          label="Budget Name"
          placeholder="e.g., Monthly Team Budget"
          required
        />
        <div class="grid grid-cols-2 gap-4">
          <USelect
            v-model="formData.limit_type"
            :options="limitTypeOptions"
            label="Limit Type"
          />
          <USelect
            v-model="formData.period"
            :options="periodOptions"
            label="Period"
          />
        </div>
        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model.number="formData.limit_amount"
            type="number"
            label="Limit Amount ($)"
            placeholder="100"
          />
          <UInput
            v-model.number="formData.alert_threshold"
            type="number"
            label="Alert at (%)"
            placeholder="80"
            hint="Alert when this % is reached"
          />
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showCreateModal = false" :disabled="submitting">
          Cancel
        </UButton>
        <UButton variant="primary" :loading="submitting" @click="createBudget">
          Create Budget
        </UButton>
      </template>
    </UModal>

    <!-- Edit Modal -->
    <UModal
      :open="showEditModal"
      title="Edit Budget"
      size="md"
      @close="showEditModal = false; resetForm()"
    >
      <form class="space-y-4">
        <UInput
          v-model="formData.name"
          label="Budget Name"
          placeholder="e.g., Monthly Team Budget"
          required
        />
        <div class="grid grid-cols-2 gap-4">
          <USelect
            v-model="formData.limit_type"
            :options="limitTypeOptions"
            label="Limit Type"
          />
          <USelect
            v-model="formData.period"
            :options="periodOptions"
            label="Period"
          />
        </div>
        <div class="grid grid-cols-2 gap-4">
          <UInput
            v-model.number="formData.limit_amount"
            type="number"
            label="Limit Amount ($)"
            placeholder="100"
          />
          <UInput
            v-model.number="formData.alert_threshold"
            type="number"
            label="Alert at (%)"
            placeholder="80"
            hint="Alert when this % is reached"
          />
        </div>
      </form>
      <template #footer>
        <UButton variant="secondary" @click="showEditModal = false; resetForm()" :disabled="submitting">
          Cancel
        </UButton>
        <UButton variant="primary" :loading="submitting" @click="updateBudget">
          Save Changes
        </UButton>
      </template>
    </UModal>

    <!-- Delete Modal -->
    <UModal
      :open="showDeleteModal"
      title="Delete Budget"
      size="sm"
      @close="showDeleteModal = false"
    >
      <p class="text-slate-600 dark:text-slate-400">
        Are you sure you want to delete <strong>{{ selectedBudget?.name }}</strong>?
      </p>
      <template #footer>
        <UButton variant="secondary" @click="showDeleteModal = false" :disabled="submitting">
          Cancel
        </UButton>
        <UButton variant="danger" :loading="submitting" @click="deleteBudget">
          Delete
        </UButton>
      </template>
    </UModal>
  </div>
</template>
