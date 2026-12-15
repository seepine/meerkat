import { defineStore } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type {
  AddPlatformInput,
  AppView,
  GeneralSettings,
  PlatformView,
  ThemeMode,
  UpdatePlatformInput,
} from '@/utils/platform'

export const useAppStore = defineStore('app', () => {
  const platforms = ref<PlatformView[]>([])
  const settings = ref<GeneralSettings>({ autostart: true, theme: 'system' })
  const version = ref('')

  let unlisten: UnlistenFn | null = null

  function apply(view: AppView) {
    platforms.value = view.platforms
    settings.value = view.settings
    version.value = view.version
  }

  async function load() {
    try {
      apply(await invoke<AppView>('get_app_state'))
    } catch (error) {
      console.error('[app] load state failed:', error)
    }
  }

  /** 首次加载状态并订阅后端广播的状态更新。 */
  async function init() {
    await load()
    if (unlisten) {
      return
    }
    try {
      unlisten = await listen<AppView>('state-updated', (event) => {
        apply(event.payload)
      })
    } catch (error) {
      console.warn('[app] listen state-updated failed:', error)
    }
  }

  async function addPlatform(input: AddPlatformInput) {
    apply(await invoke<AppView>('add_platform', { input }))
  }

  async function updatePlatform(input: UpdatePlatformInput) {
    apply(await invoke<AppView>('update_platform', { input }))
  }

  async function deletePlatform(id: string) {
    apply(await invoke<AppView>('delete_platform', { id }))
  }

  async function refreshPlatform(id: string) {
    apply(await invoke<AppView>('refresh_platform', { id }))
  }

  async function setAutostart(enabled: boolean) {
    apply(await invoke<AppView>('set_autostart', { enabled }))
  }

  async function setTheme(theme: ThemeMode) {
    apply(await invoke<AppView>('set_theme', { theme }))
  }

  async function openSettings() {
    await invoke('open_settings')
  }

  async function hidePanel() {
    await invoke('hide_panel')
  }

  async function setPanelHeight(height: number) {
    await invoke('set_panel_height', { height })
  }

  return {
    platforms,
    settings,
    version,
    init,
    load,
    addPlatform,
    updatePlatform,
    deletePlatform,
    refreshPlatform,
    setAutostart,
    setTheme,
    openSettings,
    hidePanel,
    setPanelHeight,
  }
})
