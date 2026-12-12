# UltraLLM Admin Dashboard

A modern Vue.js admin dashboard for managing and monitoring UltraLLM proxy server.

## Overview

The UltraLLM UI provides a comprehensive interface for:

- **Dashboard**: Real-time metrics, request volumes, and system overview
- **AI Hub**: Model discovery and exploration with filtering by provider/capability
- **Playground**: Interactive chat testing with model comparison support
- **Analytics**: Spend tracking, cost breakdown, and usage analytics
- **Management**: Users, organizations, teams, API keys, and budgets
- **Operations**: Request logs, cache management, batch jobs, and webhooks
- **Health Monitoring**: Provider status and endpoint health checks

## Technology Stack

| Technology | Version | Purpose |
|------------|---------|---------|
| Vue | 3.5 | Frontend framework |
| TypeScript | 5.6 | Type-safe JavaScript |
| Vite | 7.x | Build tool and dev server |
| Pinia | 2.2 | State management |
| Vue Router | 4.4 | Client-side routing |
| TailwindCSS | 3.4 | Utility-first styling |
| ECharts | 5.5 | Data visualization |
| Headless UI | 1.7 | Accessible UI components |
| Heroicons | 2.1 | Icon library |
| TanStack Table | 8.x | Headless table utilities |
| VeeValidate + Zod | 4.x / 3.x | Form validation |
| Axios | 1.7 | HTTP client |

## Quick Start

### Prerequisites

- Node.js 18+
- npm or yarn
- UltraLLM backend running (default: `http://localhost:8080`)

### Development

```bash
# Install dependencies
npm install

# Start development server (default: http://localhost:5173)
npm run dev

# Type checking
npm run type-check

# Linting
npm run lint
```

### Production Build

```bash
# Build for production
npm run build

# Preview production build
npm run preview
```

## Project Structure

```
ui/
├── src/
│   ├── components/       # Reusable UI components
│   │   ├── common/       # Buttons, modals, tables, etc.
│   │   ├── layout/       # AppLayout, Sidebar, TopBar
│   │   └── charts/       # ECharts wrapper components
│   ├── views/            # Page components (see below)
│   ├── stores/           # Pinia state stores
│   ├── services/         # API service layer
│   ├── types/            # TypeScript type definitions
│   ├── router/           # Vue Router configuration
│   └── assets/           # Static assets
├── public/               # Public static files
└── index.html            # Entry HTML
```

## Available Views

### Public Routes

| Route | View | Description |
|-------|------|-------------|
| `/login` | LoginView | User authentication |
| `/register` | RegisterView | New user registration |

### Protected Routes (Requires Authentication)

| Route | View | Access | Description |
|-------|------|--------|-------------|
| `/` | DashboardView | All | Metrics overview and system stats |
| `/hub` | AIHubView | All | AI model discovery and catalog |
| `/api-keys` | ApiKeysView | All | Manage personal API keys |
| `/spend` | SpendAnalyticsView | All | Cost tracking and analytics |
| `/logs` | LogsView | All | Request logs with filtering |
| `/budgets` | BudgetView | All | Budget configuration and alerts |
| `/playground` | PlaygroundView | All | Interactive model testing |
| `/playground/compare` | ModelCompareView | All | Side-by-side model comparison |
| `/settings` | SettingsView | All | User preferences |

### Admin Routes (Requires Admin Role)

| Route | View | Description |
|-------|------|-------------|
| `/models` | ModelsListView | Configure available models |
| `/health` | HealthDashboardView | Provider health monitoring |
| `/organizations` | OrganizationsListView | Manage organizations |
| `/organizations/:id` | OrganizationDetailView | Organization details and teams |
| `/teams/:id` | TeamDetailView | Team members and settings |
| `/users` | UsersListView | User management |
| `/users/:id` | UserDetailView | User details and permissions |
| `/cache` | CacheView | Semantic cache management |
| `/batches` | BatchesListView | Batch job monitoring |
| `/webhooks` | WebhooksView | Webhook configuration |
| `/settings/sso` | SSOSettingsView | SSO/SAML configuration |

## State Management

Pinia stores manage application state:

| Store | Purpose |
|-------|---------|
| `auth` | Authentication state, user info, JWT tokens |
| `models` | Available models and configurations |
| `apiKeys` | API key CRUD operations |
| `users` | User management (admin) |
| `organizations` | Organization management |
| `teams` | Team management |
| `budgets` | Budget configurations |
| `batches` | Batch job state |
| `logs` | Request log queries |
| `spend` | Spend analytics data |

## Environment Configuration

Create a `.env.local` file for local development:

```env
# API base URL (defaults to /api in production)
VITE_API_BASE_URL=http://localhost:8080

# Optional: Enable mock data for development
VITE_ENABLE_MOCKS=false
```

## API Integration

The UI communicates with the UltraLLM backend via REST API:

- **Authentication**: JWT tokens stored in localStorage
- **API Keys**: Bearer token authentication for API key-based access
- **Interceptors**: Automatic token refresh and error handling

See `src/services/api.ts` for the full API client implementation.

## Features

### Dashboard
- Real-time request volume charts
- Token usage and cost metrics
- Model usage distribution
- Quick stats (total requests, active users, API keys)

### AI Hub
- Browse 800+ supported models
- Filter by provider, capability, and pricing
- Model comparison tools
- Detailed model specifications

### Playground
- Interactive chat interface
- Model selection with parameter tuning
- Streaming response support
- Side-by-side model comparison mode

### Spend Analytics
- Cost breakdown by model, user, and time
- Usage trends visualization
- Export capabilities
- Budget vs. actual comparisons

### Request Logs
- Filterable log viewer
- Request/response inspection
- Token usage details
- Export to CSV/JSON

### Health Monitoring
- Provider status indicators
- Endpoint latency tracking
- Error rate monitoring
- Historical uptime data

## Development Notes

### Adding a New View

1. Create the view component in `src/views/<Category>/<Name>View.vue`
2. Add the route in `src/router/index.ts`
3. Add navigation item in `src/components/layout/Sidebar.vue` (if needed)
4. Create a Pinia store in `src/stores/` if state management is required

### Component Conventions

- Use `<script setup lang="ts">` syntax
- Prefer composition API with composables
- Use TailwindCSS for styling
- Follow Vue 3.5 best practices

### Type Safety

All API responses and store state are fully typed. See `src/types/` for:
- `index.ts` - Core domain types
- `api.ts` - API request/response types
- `forms.ts` - Form validation schemas

## Building for Production

The production build outputs to `dist/`:

```bash
npm run build
```

Static files can be served by:
- UltraLLM backend (embedded static file server)
- Nginx/Apache reverse proxy
- Any static hosting service (Vercel, Netlify, etc.)

## License

Part of the UltraLLM project. See root LICENSE file.
