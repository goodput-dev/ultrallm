<script setup lang="ts">
import { computed } from 'vue'
import { use } from 'echarts/core'
import { CanvasRenderer } from 'echarts/renderers'
import { PieChart } from 'echarts/charts'
import {
  TitleComponent,
  TooltipComponent,
  LegendComponent,
} from 'echarts/components'
import VChart from 'vue-echarts'

use([
  CanvasRenderer,
  PieChart,
  TitleComponent,
  TooltipComponent,
  LegendComponent,
])

interface Props {
  data: { name: string; value: number }[]
  title?: string
  colors?: string[]
  height?: string
  donut?: boolean
}

const props = withDefaults(defineProps<Props>(), {
  colors: () => ['#3b82f6', '#10b981', '#f59e0b', '#ef4444', '#8b5cf6', '#06b6d4', '#f97316'],
  height: '300px',
  donut: true,
})

const option = computed(() => ({
  title: props.title
    ? {
        text: props.title,
        left: 'left',
        textStyle: {
          fontSize: 14,
          fontWeight: 600,
        },
      }
    : undefined,
  tooltip: {
    trigger: 'item',
    backgroundColor: 'rgba(255, 255, 255, 0.95)',
    borderColor: '#e2e8f0',
    textStyle: {
      color: '#1e293b',
    },
    formatter: '{b}: {c} ({d}%)',
  },
  legend: {
    orient: 'vertical',
    right: '5%',
    top: 'center',
    textStyle: {
      color: '#64748b',
    },
  },
  color: props.colors,
  series: [
    {
      type: 'pie',
      radius: props.donut ? ['45%', '70%'] : '70%',
      center: ['40%', '50%'],
      avoidLabelOverlap: false,
      itemStyle: {
        borderRadius: props.donut ? 6 : 0,
        borderColor: '#fff',
        borderWidth: 2,
      },
      label: {
        show: false,
      },
      emphasis: {
        label: {
          show: true,
          fontSize: 14,
          fontWeight: 'bold',
        },
        itemStyle: {
          shadowBlur: 10,
          shadowOffsetX: 0,
          shadowColor: 'rgba(0, 0, 0, 0.2)',
        },
      },
      data: props.data,
    },
  ],
}))
</script>

<template>
  <VChart :option="option" :style="{ height }" autoresize />
</template>
