import { createRouter, createWebHistory } from 'vue-router'
import { useAuthStore } from '@/stores/auth'

const router = createRouter({
  history: createWebHistory(import.meta.env.BASE_URL),
  routes: [
    {
      path: '/login',
      name: 'login',
      component: () => import('@/views/Auth/LoginView.vue'),
      meta: { guest: true },
    },
    {
      path: '/register',
      name: 'register',
      component: () => import('@/views/Auth/RegisterView.vue'),
      meta: { guest: true },
    },
    {
      path: '/',
      component: () => import('@/components/layout/AppLayout.vue'),
      meta: { requiresAuth: true },
      children: [
        {
          path: '',
          name: 'dashboard',
          component: () => import('@/views/Dashboard/DashboardView.vue'),
        },
        {
          path: 'models',
          name: 'models',
          component: () => import('@/views/Models/ModelsListView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'health',
          name: 'health',
          component: () => import('@/views/Health/HealthDashboardView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'users',
          name: 'users',
          component: () => import('@/views/Users/UsersListView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'users/:id',
          name: 'user-detail',
          component: () => import('@/views/Users/UserDetailView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'api-keys',
          name: 'api-keys',
          component: () => import('@/views/ApiKeys/ApiKeysView.vue'),
        },
        {
          path: 'spend',
          name: 'spend',
          component: () => import('@/views/Spend/SpendAnalyticsView.vue'),
        },
        {
          path: 'logs',
          name: 'logs',
          component: () => import('@/views/Logs/LogsView.vue'),
        },
        {
          path: 'budgets',
          name: 'budgets',
          component: () => import('@/views/Budget/BudgetView.vue'),
        },
        {
          path: 'playground',
          name: 'playground',
          component: () => import('@/views/Playground/PlaygroundView.vue'),
        },
        {
          path: 'playground/compare',
          name: 'model-compare',
          component: () => import('@/views/Playground/ModelCompareView.vue'),
        },
        {
          path: 'hub',
          name: 'ai-hub',
          component: () => import('@/views/Hub/AIHubView.vue'),
        },
        {
          path: 'cache',
          name: 'cache',
          component: () => import('@/views/Cache/CacheView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'batches',
          name: 'batches',
          component: () => import('@/views/Batches/BatchesListView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'webhooks',
          name: 'webhooks',
          component: () => import('@/views/Webhooks/WebhooksView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'organizations',
          name: 'organizations',
          component: () => import('@/views/Organizations/OrganizationsListView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'organizations/:id',
          name: 'organization-detail',
          component: () => import('@/views/Organizations/OrganizationDetailView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'teams/:id',
          name: 'team-detail',
          component: () => import('@/views/Teams/TeamDetailView.vue'),
          meta: { requiresAdmin: true },
        },
        {
          path: 'settings',
          name: 'settings',
          component: () => import('@/views/Settings/SettingsView.vue'),
        },
        {
          path: 'settings/sso',
          name: 'sso-settings',
          component: () => import('@/views/Settings/SSOSettingsView.vue'),
          meta: { requiresAdmin: true },
        },
      ],
    },
    {
      path: '/:pathMatch(.*)*',
      name: 'not-found',
      component: () => import('@/views/NotFoundView.vue'),
    },
  ],
})

router.beforeEach(async (to, _from, next) => {
  const authStore = useAuthStore()

  // Initialize auth state if needed
  if (!authStore.isAuthenticated && localStorage.getItem('token')) {
    await authStore.initialize()
  }

  // Handle guest routes (login, register)
  if (to.meta.guest && authStore.isAuthenticated) {
    return next({ name: 'dashboard' })
  }

  // Handle protected routes
  if (to.meta.requiresAuth && !authStore.isAuthenticated) {
    return next({ name: 'login', query: { redirect: to.fullPath } })
  }

  // Handle admin routes
  if (to.meta.requiresAdmin && !authStore.isAdmin) {
    return next({ name: 'dashboard' })
  }

  next()
})

export default router
