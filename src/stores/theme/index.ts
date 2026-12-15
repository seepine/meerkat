import { defineStore } from 'pinia'
import useTheme from './use-theme'
import { useAppStore } from '@/stores/app'
import type { ThemeMode } from '@/utils/platform'

type SystemTheme = 'light' | 'dark'

export const useThemeStore = defineStore('theme', () => {
  const systemTheme = ref<SystemTheme>('light')
  const themeMode = ref<ThemeMode>('system')

  const isDark = computed(() => {
    if (themeMode.value === 'system') {
      return systemTheme.value === 'dark'
    }
    return themeMode.value === 'dark'
  })

  /** 仅同步本地主题模式（启动时由后端设置初始化，或响应后端状态广播）。 */
  const setMode = (mode: ThemeMode) => {
    themeMode.value = mode
  }

  /** 切换主题：立即生效并持久化到 state.json。 */
  const setTheme = async (mode: ThemeMode) => {
    themeMode.value = mode
    try {
      await useAppStore().setTheme(mode)
    } catch (error) {
      console.error('[theme] persist failed:', error)
      window.$message?.error('保存主题设置失败')
    }
  }

  let isInit = false
  const init = () => {
    if (isInit) {
      return
    }
    isInit = true
    const { isDarkMode } = useTheme((isDarkValue: boolean) => {
      systemTheme.value = isDarkValue ? 'dark' : 'light'
    })
    systemTheme.value = isDarkMode() ? 'dark' : 'light'
  }

  return { themeMode, systemTheme, isDark, setMode, setTheme, init }
})
