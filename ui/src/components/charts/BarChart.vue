<script setup lang="ts">
import { computed } from 'vue'
import { use } from 'echarts/core'
import { CanvasRenderer } from 'echarts/renderers'
import { BarChart } from 'echarts/charts'
import {
  TitleComponent,
  TooltipComponent,
  GridComponent,
} from 'echarts/components'
import VChart from 'vue-echarts'

use([
  CanvasRenderer,
  BarChart,
  TitleComponent,
  TooltipComponent,
  GridComponent,
])

interface Props {
  data: { name: string; value: number }[]
  title?: string
  color?: string
  height?: string
  horizontal?: boolean
}

const props = withDefaults(defineProps<Props>(), {
  color: '#3b82f6',
  height: '300px',
  horizontal: false,
})

const option = computed(() => {
  const categoryAxis = {
    type: 'category' as const,
    data: props.data.map((d) => d.name),
    axisLine: {
      lineStyle: {
        color: '#e2e8f0',
      },
    },
    axisLabel: {
      color: '#64748b',
      interval: 0,
      rotate: props.horizontal ? 0 : 30,
    },
  }

  const valueAxis = {
    type: 'value' as const,
    axisLine: {
      show: false,
    },
    axisTick: {
      show: false,
    },
    splitLine: {
      lineStyle: {
        color: '#e2e8f0',
        type: 'dashed' as const,
      },
    },
    axisLabel: {
      color: '#64748b',
    },
  }

  return {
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
      trigger: 'axis',
      backgroundColor: 'rgba(255, 255, 255, 0.95)',
      borderColor: '#e2e8f0',
      textStyle: {
        color: '#1e293b',
      },
      axisPointer: {
        type: 'shadow',
      },
    },
    grid: {
      left: '3%',
      right: '4%',
      bottom: '3%',
      containLabel: true,
    },
    xAxis: props.horizontal ? valueAxis : categoryAxis,
    yAxis: props.horizontal ? categoryAxis : valueAxis,
    series: [
      {
        data: props.data.map((d) => d.value),
        type: 'bar',
        barWidth: '60%',
        itemStyle: {
          color: {
            type: 'linear',
            x: 0,
            y: 0,
            x2: props.horizontal ? 1 : 0,
            y2: props.horizontal ? 0 : 1,
            colorStops: [
              { offset: 0, color: props.color },
              { offset: 1, color: `${props.color}80` },
            ],
          },
          borderRadius: [4, 4, 0, 0],
        },
      },
    ],
  }
})
</script>

<template>
  <VChart :option="option" :style="{ height }" autoresize />
</template>
