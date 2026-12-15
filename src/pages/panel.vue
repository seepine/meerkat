<script setup lang="ts">
import { openUrl } from '@tauri-apps/plugin-opener'
import type { MonitorStatus, PlatformView } from '@/utils/platform'
import { AGGREGATE_STATUS_COLOR, formatError } from '@/utils/platform'

definePage({
  meta: {
    title: '状态',
  },
})

const appStore = useAppStore()
const contentRef = ref<HTMLElement | null>(null)
const refreshingId = ref<string | null>(null)

const STATUS_SEVERITY: Record<MonitorStatus, number> = {
  up: 1,
  pending: 2,
  maintenance: 2,
  unknown: 3,
  down: 4,
}

const GLOBAL_STATUS_LABELS: Record<MonitorStatus, string> = {
  up: '全部正常',
  pending: '等待中',
  maintenance: '维护中',
  unknown: '状态未知',
  down: '存在异常',
}

const globalStatus = computed<MonitorStatus>(() => {
  let result: MonitorStatus = 'up'
  for (const platform of appStore.platforms) {
    if (STATUS_SEVERITY[platform.status] > STATUS_SEVERITY[result]) {
      result = platform.status
    }
  }
  return result
})

const globalStatusLabel = computed(() => {
  if (appStore.platforms.length === 0) {
    return '暂无平台'
  }
  return GLOBAL_STATUS_LABELS[globalStatus.value]
})

const globalStatusColor = computed(() => {
  if (appStore.platforms.length === 0) {
    return '#999999'
  }
  return AGGREGATE_STATUS_COLOR[globalStatus.value]
})

async function updatePanelHeight() {
  await nextTick()
  const height = contentRef.value?.offsetHeight ?? 0
  if (height > 0) {
    appStore.setPanelHeight(height).catch((error) => {
      console.error('[panel] set height failed:', error)
    })
  }
}

async function refreshPlatform(platform: PlatformView) {
  refreshingId.value = platform.id
  try {
    await appStore.refreshPlatform(platform.id)
  } catch (error) {
    window.$message?.error(formatError(error))
  } finally {
    refreshingId.value = null
  }
}

function openStatusPage(url: string) {
  openUrl(url).catch((error) => console.error('[openUrl]', error))
}

function openSettings() {
  appStore.openSettings().catch((error) => console.error('[panel] open settings failed:', error))
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') {
    appStore.hidePanel().catch(() => {})
  }
}

watch(
  () => appStore.platforms,
  () => {
    updatePanelHeight().catch(() => {})
  },
  { deep: true },
)

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  updatePanelHeight().catch(() => {})
})

onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown)
})
</script>

<template>
  <div class="h-screen overflow-y-auto bg-[var(--n-bg-color)]">
    <div ref="contentRef" class="flex flex-col text-[var(--n-text-color)]">
      <header
        class="flex items-center justify-between border-b border-gray-200/70 px-4 py-2.5 dark:border-gray-700/70"
      >
        <div class="flex min-w-0 items-center gap-2">
          <img src="@/assets/meerkat.svg" class="h-5 w-5 shrink-0 rounded" alt="Meerkat" />
          <span class="text-sm font-semibold">Meerkat</span>
          <span
            class="flex min-w-0 items-center gap-1.5 rounded-full bg-gray-500/10 px-2 py-0.5 text-[11px] text-gray-500"
          >
            <span
              class="h-1.5 w-1.5 shrink-0 rounded-full"
              :style="{ backgroundColor: globalStatusColor }"
            />
            <span class="truncate">{{ globalStatusLabel }}</span>
          </span>
        </div>
        <button
          class="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-gray-500 transition-colors hover:bg-gray-500/10 hover:text-[var(--n-text-color)]"
          title="打开设置"
          aria-label="打开设置"
          @click="openSettings"
        >
          <span class="i-mdi-cog text-base" />
        </button>
      </header>

      <div
        v-if="appStore.platforms.length === 0"
        class="flex flex-col items-center gap-3 px-4 py-12 text-center"
      >
        <span
          class="flex h-12 w-12 items-center justify-center rounded-full bg-gray-500/10 text-gray-400"
        >
          <span class="i-mdi-monitor-dashboard text-2xl" />
        </span>
        <div class="flex flex-col gap-1">
          <div class="text-sm font-medium">尚未添加平台</div>
          <div class="text-xs text-gray-500">点击右上角齿轮前往设置添加 Uptime Kuma 状态页</div>
        </div>
        <n-button size="small" type="primary" secondary @click="openSettings">打开设置</n-button>
      </div>

      <div v-else class="flex flex-col gap-2 p-2.5">
        <PlatformCard
          v-for="platform in appStore.platforms"
          :key="platform.id"
          :platform="platform"
          :refreshing="refreshingId === platform.id"
          @refresh="refreshPlatform(platform)"
          @open-status-page="openStatusPage(platform.statusPageUrl)"
        />
      </div>
    </div>
  </div>
</template>
