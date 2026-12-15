<script setup lang="ts">
import type { MonitorSnapshot, PlatformView } from '@/utils/platform'
import {
  AGGREGATE_STATUS_COLOR,
  STATUS_META,
  formatCheckedAt,
  formatHistorySpan,
} from '@/utils/platform'

defineProps<{
  platform: PlatformView
  refreshing?: boolean
}>()

const emit = defineEmits<{
  refresh: []
  'open-status-page': []
}>()

interface MonitorGroup {
  name: string | null
  monitors: MonitorSnapshot[]
}

/** 按快照顺序聚合连续同组监控项；无分组项直接平铺。 */
function groupMonitors(monitors: MonitorSnapshot[]): MonitorGroup[] {
  const groups: MonitorGroup[] = []
  for (const monitor of monitors) {
    const last = groups[groups.length - 1]
    if (last && last.name === monitor.group) {
      last.monitors.push(monitor)
    } else {
      groups.push({ name: monitor.group, monitors: [monitor] })
    }
  }
  return groups
}
</script>

<template>
  <section class="rounded-xl border border-gray-200/80 bg-gray-500/5 p-2.5 dark:border-gray-700/80">
    <div class="flex items-start gap-2.5">
      <span
        class="mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full"
        :style="{ backgroundColor: `${AGGREGATE_STATUS_COLOR[platform.status]}1f` }"
      >
        <span
          class="h-2 w-2 rounded-full"
          :style="{ backgroundColor: AGGREGATE_STATUS_COLOR[platform.status] }"
        />
      </span>
      <div class="min-w-0 flex-1">
        <div class="truncate text-[13px] font-semibold leading-5">{{ platform.title }}</div>
        <div class="text-[11px] leading-4 text-gray-500">
          上次检查：{{ formatCheckedAt(platform.lastCheckedAt) }}
        </div>
      </div>
      <div class="flex shrink-0 items-center gap-0.5">
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md text-gray-500 transition-colors hover:bg-gray-500/10 hover:text-[var(--n-text-color)] disabled:opacity-50"
          title="刷新"
          aria-label="刷新"
          :disabled="refreshing"
          @click="emit('refresh')"
        >
          <span class="i-mdi-refresh text-base" :class="{ 'animate-spin': refreshing }" />
        </button>
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md text-gray-500 transition-colors hover:bg-gray-500/10 hover:text-[var(--n-text-color)]"
          title="打开状态页"
          aria-label="打开状态页"
          @click="emit('open-status-page')"
        >
          <span class="i-mdi-open-in-new text-base" />
        </button>
      </div>
    </div>

    <div
      v-if="platform.pollFailed"
      class="mt-2 rounded-md bg-orange-500/10 px-2 py-1 text-[11px] text-orange-500"
    >
      轮询失败，状态未知，稍后按原间隔重试
    </div>

    <div v-if="platform.monitors.length === 0" class="mt-2 text-xs text-gray-500">
      {{ platform.pollFailed ? '暂无监控项数据' : '暂无监控项' }}
    </div>
    <div v-else class="mt-2 flex flex-col gap-2">
      <template
        v-for="(group, groupIndex) in groupMonitors(platform.monitors)"
        :key="`${group.name ?? 'direct'}-${groupIndex}`"
      >
        <div v-if="group.name" class="flex items-center gap-2 text-[11px] text-gray-500">
          <span class="shrink-0 font-medium">{{ group.name }}</span>
          <span class="h-px flex-1 bg-gray-200 dark:bg-gray-700" />
        </div>
        <div class="flex flex-col gap-2">
          <div
            v-for="(monitor, monitorIndex) in group.monitors"
            :key="`${monitor.key}-${monitorIndex}`"
          >
            <div class="flex items-center gap-2">
              <span
                class="h-1.5 w-1.5 shrink-0 rounded-full"
                :style="{ backgroundColor: STATUS_META[monitor.status].color }"
              />
              <span class="min-w-0 flex-1 truncate text-xs font-medium">
                {{ monitor.name }}
              </span>
              <span
                class="shrink-0 text-[11px]"
                :style="{ color: STATUS_META[monitor.status].color }"
              >
                {{ STATUS_META[monitor.status].label }}
              </span>
            </div>
            <template v-if="monitor.history.statuses.length > 0">
              <div class="mt-1 flex h-2 items-stretch gap-[2px] overflow-hidden">
                <span
                  v-for="(beat, beatIndex) in monitor.history.statuses"
                  :key="beatIndex"
                  class="max-w-[4px] min-w-[1px] flex-1 rounded-full"
                  :style="{ backgroundColor: STATUS_META[beat].color }"
                  :title="STATUS_META[beat].label"
                />
              </div>
              <div
                class="mt-1 flex items-center justify-between text-[10px] leading-none text-gray-400"
              >
                <span>
                  {{ formatHistorySpan(monitor.history.startedAt, monitor.history.endedAt) }}
                </span>
                <span>现在</span>
              </div>
            </template>
            <div v-else class="mt-1 text-[10px] text-gray-400">暂无历史心跳</div>
          </div>
        </div>
      </template>
    </div>
  </section>
</template>
