<script setup lang="ts">
import { computed } from 'vue'
import { use } from 'echarts/core'
import { CanvasRenderer } from 'echarts/renderers'
import { LineChart } from 'echarts/charts'
import {
  TitleComponent,
  TooltipComponent,
  GridComponent,
  LegendComponent,
} from 'echarts/components'
import VChart from 'vue-echarts'

use([
  CanvasRenderer,
  LineChart,
  TitleComponent,
  TooltipComponent,
  GridComponent,
  LegendComponent,
])

interface Props {
  data: { name: string; value: number }[]
  title?: string
  color?: string
  areaStyle?: boolean
  height?: string
}

const props = withDefaults(defineProps<Props>(), {
  color: '#3b82f6',
  areaStyle: true,
  height: '300px',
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
    trigger: 'axis',
    backgroundColor: 'rgba(255, 255, 255, 0.95)',
    borderColor: '#e2e8f0',
    textStyle: {
      color: '#1e293b',
    },
    axisPointer: {
      type: 'cross',
      label: {
        backgroundColor: '#6a7985',
      },
    },
  },
  grid: {
    left: '3%',
    right: '4%',
    bottom: '3%',
    containLabel: true,
  },
  xAxis: {
    type: 'category',
    boundaryGap: false,
    data: props.data.map((d) => d.name),
    axisLine: {
      lineStyle: {
        color: '#e2e8f0',
      },
    },
    axisLabel: {
      color: '#64748b',
    },
  },
  yAxis: {
    type: 'value',
    axisLine: {
      show: false,
    },
    axisTick: {
      show: false,
    },
    splitLine: {
      lineStyle: {
        color: '#e2e8f0',
        type: 'dashed',
      },
    },
    axisLabel: {
      color: '#64748b',
    },
  },
  series: [
    {
      data: props.data.map((d) => d.value),
      type: 'line',
      smooth: true,
      symbol: 'circle',
      symbolSize: 6,
      lineStyle: {
        color: props.color,
        width: 2,
      },
      itemStyle: {
        color: props.color,
      },
      areaStyle: props.areaStyle
        ? {
            color: {
              type: 'linear',
              x: 0,
              y: 0,
              x2: 0,
              y2: 1,
              colorStops: [
                { offset: 0, color: `${props.color}40` },
                { offset: 1, color: `${props.color}05` },
              ],
            },
          }
        : undefined,
    },
  ],
}))
</script>

<template>
  <VChart :option="option" :style="{ height }" autoresize />
</template>
