<script setup lang="ts">
import { useDialog } from 'naive-ui'
import type { PlatformView, ThemeMode } from '@/utils/platform'
import {
  AGGREGATE_STATUS_COLOR,
  DEFAULT_INTERVAL_SEC,
  INTERVAL_OPTIONS,
  PLATFORM_KIND_LABELS,
  THEME_OPTIONS,
  formatCheckedAt,
  formatError,
  intervalLabel,
} from '@/utils/platform'

definePage({
  meta: {
    title: '设置',
  },
})

const appStore = useAppStore()
const themeStore = useThemeStore()
const updateStore = useUpdateStore()
const updateFlow = useUpdateFlow()
const dialog = useDialog()

const modalVisible = ref(false)
const editingPlatform = ref<PlatformView | null>(null)
const submitting = ref(false)
const refreshingId = ref<string | null>(null)
const checkingUpdate = ref(false)

const form = reactive({
  kind: 'uptime-kuma',
  title: '',
  statusPageUrl: '',
  intervalSec: DEFAULT_INTERVAL_SEC,
})

const kindOptions = [{ label: 'Uptime Kuma', value: 'uptime-kuma' }]

function openAddModal() {
  editingPlatform.value = null
  form.kind = 'uptime-kuma'
  form.title = ''
  form.statusPageUrl = ''
  form.intervalSec = DEFAULT_INTERVAL_SEC
  modalVisible.value = true
}

function openEditModal(platform: PlatformView) {
  editingPlatform.value = platform
  form.kind = platform.kind
  form.title = platform.title
  form.statusPageUrl = platform.statusPageUrl
  form.intervalSec = platform.intervalSec
  modalVisible.value = true
}

async function submitForm() {
  if (!form.title.trim()) {
    window.$message?.warning('请填写标题')
    return
  }
  if (!form.statusPageUrl.trim()) {
    window.$message?.warning('请填写状态页 URL')
    return
  }
  submitting.value = true
  try {
    const input = {
      title: form.title.trim(),
      statusPageUrl: form.statusPageUrl.trim(),
      intervalSec: form.intervalSec,
    }
    if (editingPlatform.value) {
      await appStore.updatePlatform({ id: editingPlatform.value.id, ...input })
      window.$message?.success('平台已更新')
    } else {
      await appStore.addPlatform(input)
      window.$message?.success('平台已添加')
    }
    modalVisible.value = false
  } catch (error) {
    window.$message?.error(formatError(error))
  } finally {
    submitting.value = false
  }
}

function confirmDelete(platform: PlatformView) {
  dialog.warning({
    title: '删除平台',
    content: `确定删除「${platform.title}」吗？该平台的快照与未恢复事件记录会一并删除。`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      try {
        await appStore.deletePlatform(platform.id)
        window.$message?.success('平台已删除')
      } catch (error) {
        window.$message?.error(formatError(error))
      }
    },
  })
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

async function toggleAutostart(enabled: boolean) {
  try {
    await appStore.setAutostart(enabled)
  } catch (error) {
    window.$message?.error(formatError(error))
  }
}

function changeTheme(value: string | number | boolean) {
  themeStore.setTheme(String(value) as ThemeMode).catch((error) => {
    window.$message?.error(formatError(error))
  })
}

async function checkUpdate() {
  if (checkingUpdate.value) {
    return
  }
  checkingUpdate.value = true
  try {
    const hasUpdate = await updateStore.checkUpdate(true)
    if (!hasUpdate) {
      window.$message?.success('当前已是最新版本')
      return
    }
    window.$message?.info('发现新版本，正在准备更新')
    await updateFlow.runFlow()
  } catch (error) {
    window.$message?.error(`检查更新失败：${formatError(error)}`)
  } finally {
    checkingUpdate.value = false
  }
}

// 主窗口挂载后异步执行更新检测流程；ready 则弹窗，不 ready 则本次不打扰，
// 由 Rust 后台挂起下载，下次启动自然进入 ready 状态。
onMounted(() => {
  setTimeout(() => {
    if (window.location.hash === '#/' || window.location.hash === '') {
      updateFlow.runFlow().catch((e) => {
        console.error('[update] runFlow failed:', e)
      })
    }
  }, 250)
})
</script>

<template>
  <div class="h-full overflow-y-auto">
    <div class="mx-auto flex max-w-3xl flex-col gap-4 p-6">
      <header class="flex items-center gap-3">
        <img src="@/assets/meerkat.svg" class="h-10 w-10 rounded-lg" alt="Meerkat" />
        <div>
          <h1 class="text-lg font-semibold">Meerkat 设置</h1>
          <p class="text-xs text-gray-500">聚合 Uptime Kuma 公开状态页，常驻状态栏提醒异常与恢复</p>
        </div>
      </header>

      <n-card title="平台" size="small">
        <template #header-extra>
          <n-button type="primary" size="small" @click="openAddModal">添加平台</n-button>
        </template>

        <div v-if="appStore.platforms.length === 0" class="py-6 text-center text-sm text-gray-500">
          尚未添加平台，点击「添加平台」接入第一个 Uptime Kuma 状态页。
        </div>

        <div v-else class="flex flex-col gap-3">
          <div
            v-for="platform in appStore.platforms"
            :key="platform.id"
            class="rounded-lg border border-gray-200 p-3 dark:border-gray-700"
          >
            <div class="flex items-start gap-3">
              <span
                class="mt-1.5 h-2.5 w-2.5 shrink-0 rounded-full"
                :style="{ backgroundColor: AGGREGATE_STATUS_COLOR[platform.status] }"
              />
              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-2">
                  <span class="truncate text-sm font-medium">{{ platform.title }}</span>
                  <n-tag size="tiny" :bordered="false">
                    {{ PLATFORM_KIND_LABELS[platform.kind] ?? platform.kind }}
                  </n-tag>
                </div>
                <div class="truncate text-xs text-gray-500" :title="platform.statusPageUrl">
                  {{ platform.statusPageUrl }}
                </div>
                <div class="mt-1 flex flex-wrap gap-x-3 gap-y-1 text-xs text-gray-500">
                  <span>轮询间隔：{{ intervalLabel(platform.intervalSec) }}</span>
                  <span>上次检查：{{ formatCheckedAt(platform.lastCheckedAt) }}</span>
                  <span>监控项：{{ platform.monitors.length }}</span>
                  <span v-if="platform.pollFailed" class="text-orange-500">轮询失败，状态未知</span>
                </div>
              </div>
              <div class="flex shrink-0 items-center gap-1">
                <n-button
                  size="tiny"
                  secondary
                  :loading="refreshingId === platform.id"
                  @click="refreshPlatform(platform)"
                >
                  刷新
                </n-button>
                <n-button size="tiny" secondary @click="openEditModal(platform)">编辑</n-button>
                <n-button size="tiny" secondary type="error" @click="confirmDelete(platform)">
                  删除
                </n-button>
              </div>
            </div>
          </div>
        </div>
      </n-card>

      <n-card title="常规" size="small">
        <div class="flex flex-col gap-4">
          <div class="flex items-center justify-between">
            <div>
              <div class="text-sm font-medium">开机自启</div>
              <div class="text-xs text-gray-500">登录系统后自动启动 Meerkat</div>
            </div>
            <n-switch :value="appStore.settings.autostart" @update:value="toggleAutostart" />
          </div>
          <div class="flex items-center justify-between">
            <div>
              <div class="text-sm font-medium">主题</div>
              <div class="text-xs text-gray-500">选择界面外观，切换后立即生效并持久化</div>
            </div>
            <n-radio-group :value="themeStore.themeMode" size="small" @update:value="changeTheme">
              <n-radio-button
                v-for="option in THEME_OPTIONS"
                :key="option.value"
                :value="option.value"
                :label="option.label"
              />
            </n-radio-group>
          </div>
        </div>
      </n-card>

      <n-card title="关于" size="small">
        <div class="flex items-center justify-between gap-4">
          <div class="flex items-center gap-3">
            <img src="@/assets/meerkat.svg" class="h-10 w-10 rounded-lg" alt="Meerkat" />
            <div>
              <div class="text-sm font-medium">Meerkat</div>
              <div class="text-xs text-gray-500">
                版本 v{{ appStore.version || '-' }} · 常驻状态栏的 Uptime Kuma 状态页聚合器
              </div>
            </div>
          </div>
          <n-button size="small" secondary :loading="checkingUpdate" @click="checkUpdate">
            检查更新
          </n-button>
        </div>
      </n-card>
    </div>

    <n-modal
      v-model:show="modalVisible"
      preset="card"
      :title="editingPlatform ? '编辑平台' : '添加平台'"
      style="width: 480px; max-width: calc(100vw - 32px)"
    >
      <n-form label-placement="top" size="small" @submit.prevent="submitForm">
        <n-form-item label="平台类型">
          <n-select :value="form.kind" disabled :options="kindOptions" />
        </n-form-item>
        <n-form-item label="状态页 URL" required>
          <n-input
            v-model:value="form.statusPageUrl"
            placeholder="https://example.com/status/your-slug"
            clearable
          />
        </n-form-item>
        <n-form-item label="轮询间隔" required>
          <n-select v-model:value="form.intervalSec" :options="INTERVAL_OPTIONS" />
        </n-form-item>
        <n-form-item label="标题" required>
          <n-input
            v-model:value="form.title"
            placeholder="例如：我的服务 / 第三方 API"
            maxlength="60"
            show-count
            clearable
          />
        </n-form-item>
        <div class="flex justify-end gap-2">
          <n-button :disabled="submitting" @click="modalVisible = false">取消</n-button>
          <n-button type="primary" :loading="submitting" attr-type="submit">保存</n-button>
        </div>
      </n-form>
    </n-modal>
  </div>
</template>
