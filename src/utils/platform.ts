import dayjs from 'dayjs'

export type MonitorStatus = 'up' | 'pending' | 'maintenance' | 'down' | 'unknown'
export type ThemeMode = 'light' | 'dark' | 'system'

export interface MonitorHistory {
  statuses: MonitorStatus[]
  startedAt: string | null
  endedAt: string | null
}

export interface MonitorSnapshot {
  key: string
  group: string | null
  name: string
  status: MonitorStatus
  history: MonitorHistory
}

export interface PlatformView {
  id: string
  kind: string
  title: string
  statusPageUrl: string
  intervalSec: number
  status: MonitorStatus
  monitors: MonitorSnapshot[]
  lastCheckedAt: number | null
  pollFailed: boolean
}

export interface GeneralSettings {
  autostart: boolean
  theme: ThemeMode
}

export interface AppView {
  platforms: PlatformView[]
  settings: GeneralSettings
  version: string
}

export interface AddPlatformInput {
  title: string
  statusPageUrl: string
  intervalSec: number
}

export interface UpdatePlatformInput extends AddPlatformInput {
  id: string
}

export const PLATFORM_KIND_LABELS: Record<string, string> = {
  'uptime-kuma': 'Uptime Kuma',
}

export const DEFAULT_INTERVAL_SEC = 30

export const INTERVAL_OPTIONS = [
  { value: 5, label: '5 秒' },
  { value: 10, label: '10 秒' },
  { value: 15, label: '15 秒' },
  { value: 30, label: '30 秒' },
  { value: 60, label: '1 分钟' },
  { value: 120, label: '2 分钟' },
  { value: 180, label: '3 分钟' },
  { value: 300, label: '5 分钟' },
  { value: 600, label: '10 分钟' },
  { value: 900, label: '15 分钟' },
  { value: 1800, label: '30 分钟' },
]

export const THEME_OPTIONS: { value: ThemeMode; label: string }[] = [
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' },
  { value: 'system', label: '跟随系统' },
]

/** 监控项状态展示：颜色参考 Uptime Kuma。 */
export const STATUS_META: Record<MonitorStatus, { label: string; color: string }> = {
  up: { label: '正常', color: '#66c20a' },
  pending: { label: '等待中', color: '#f8a306' },
  maintenance: { label: '维护中', color: '#1747f5' },
  down: { label: '宕机', color: '#c2290a' },
  unknown: { label: '未知', color: '#999999' },
}

/** 平台与全局聚合状态颜色：pending/maintenance 统一黄色。 */
export const AGGREGATE_STATUS_COLOR: Record<MonitorStatus, string> = {
  up: '#66c20a',
  pending: '#f8a306',
  maintenance: '#f8a306',
  down: '#c2290a',
  unknown: '#999999',
}

export function intervalLabel(intervalSec: number): string {
  const option = INTERVAL_OPTIONS.find((item) => item.value === intervalSec)
  return option ? option.label : `${intervalSec} 秒`
}

export function formatCheckedAt(timestamp: number | null): string {
  if (!timestamp) {
    return '尚未检查'
  }
  const time = dayjs(timestamp)
  return time.isSame(dayjs(), 'day') ? time.format('HH:mm:ss') : time.format('MM-DD HH:mm')
}

export function formatHistorySpan(startedAt: string | null, endedAt: string | null): string {
  if (!startedAt || !endedAt) {
    return ''
  }
  const start = dayjs(startedAt)
  const end = dayjs(endedAt)
  if (!start.isValid() || !end.isValid()) {
    return ''
  }
  const minutes = Math.max(1, end.diff(start, 'minute'))
  if (minutes < 60) {
    return `${minutes}m`
  }
  const hours = Math.floor(minutes / 60)
  if (hours < 24) {
    const rest = minutes % 60
    return rest > 0 ? `${hours}h${rest}m` : `${hours}h`
  }
  const days = Math.floor(hours / 24)
  const restHours = hours % 24
  return restHours > 0 ? `${days}d${restHours}h` : `${days}d`
}

export function formatError(error: unknown): string {
  if (error && typeof error === 'object' && 'message' in error) {
    const message = (error as { message?: unknown }).message
    if (typeof message === 'string' && message) {
      return message
    }
  }
  return typeof error === 'string' ? error : '操作失败，请稍后重试'
}
