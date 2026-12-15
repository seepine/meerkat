<p align="center">
  <img src="./src/assets/meerkat.svg" width="120" alt="Meerkat" />
</p>

<h1 align="center">Meerkat</h1>

<p align="center">
  Meerkat 是一个常驻状态栏的多源监控聚合器：聚合多个监控平台的状态，收敛为单一状态栏图标，仅在状态异常与恢复时发送通知。
  <br />
  <br />
  名称由来：狐獴群体中总有个体直立警戒，其余成员觅食；对应本产品——多个监控目标在后台轮询，由单一图标在状态栏持续守望。
</p>

<p align="center">
  <a target="_blank" href="https://tauri.app">
    <img src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white" alt="Tauri 2" />
  </a>
  <a target="_blank" href="https://cn.vuejs.org">
    <img src="https://img.shields.io/badge/Vue-3.5%2B-42B883?logo=vuedotjs&logoColor=white" alt="Vue 3.5+" />
  </a>
  <a target="_blank" href="https://www.typescriptlang.org">
    <img src="https://img.shields.io/badge/TypeScript-6-3178C6?logo=typescript&logoColor=white" alt="TypeScript 6" />
  </a>
  <a target="_blank" href="https://bun.com">
    <img src="https://img.shields.io/badge/Bun-1.4%2B-black?logo=bun&logoColor=white" alt="Bun 1.4+" />
  </a>
  <a href="./LICENSE">
    <img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" />
  </a>
  <a target="_blank" href="https://github.com/vitaleap/meerkat/stargazers">
    <img src="https://img.shields.io/github/stars/vitaleap/meerkat.svg?logo=github" alt="GitHub stars" />
  </a>
</p>

## 特性

- **一眼掌握全局**：常驻状态栏，图标随整体状态变色，无需打开页面即可判断服务是否正常
- **多平台统一聚合**：分散在各平台的状态集中呈现，不必在多个状态页之间来回切换
- **只在异常与恢复时提醒**：同一故障只提醒一次，恢复时再提醒一次；计划内维护不打扰
- **按平台独立检查**：每个平台可单独设置检查频率，互不影响
- **点击查看详情**：点击状态栏图标展开面板，所有监控项状态一目了然
- **本地优先**：配置与状态保存在本机，不依赖任何服务端

## 支持平台

| 平台        | 状态   |
| ----------- | ------ |
| Uptime Kuma | 已支持 |
| Gatus       | 规划中 |
| UptimeRobot | 规划中 |

更多平台陆续接入中，欢迎在 Issue 中提出需求。

## 技术栈

### Desktop

- **框架**: Tauri 2
- **语言**: Rust

### Web

- **框架**: Vue 3
- **构建工具**: Vite 8
- **UI 组件库**: Naive UI
- **CSS 方案**: UnoCSS + Sass
- **状态管理**: Pinia 4
- **路由**: Vue Router 5

## 项目结构

```ini
src/                # 前端项目（Vite + Vue3 + Naive UI + UnoCSS），见 ./src/AGENTS.md
src-tauri/          # 桌面端项目（Tauri 2 + Rust），见 ./src-tauri/AGENTS.md
```

## 快速开始

环境要求：[Bun](https://bun.com) 1.4+、Rust 工具链与系统依赖（见 [Tauri Prerequisites](https://tauri.app/start/prerequisites/)）

```bash
# 安装依赖
bun install

# 启动桌面端开发（Tauri + 前端）
bun tauri dev
```

## 常用命令

```bash
bun run dev      # 仅前端（浏览器，不含 Tauri 能力）
bun tauri dev    # 桌面端开发
bun lint         # 代码格式化
bun check        # 格式化 + 类型 + Rust 检查
bun run build    # 构建前端产物
bun tauri build  # 构建桌面端安装包
```

## 贡献

欢迎提交 Issue 与 Pull Request。提交前请阅读 [CONTRIBUTING.md](./CONTRIBUTING.md)，了解分支、提交信息与检查流程。

发现安全问题时请勿公开提交 Issue，请按 [SECURITY.md](./SECURITY.md) 的方式私下报告。

## 许可证

[MIT](./LICENSE) © vitaleap

## Star 趋势

<p align="center">
  <a target="_blank" href="https://star-history.com/#vitaleap/meerkat&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=vitaleap/meerkat&type=Date&theme=dark" />
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=vitaleap/meerkat&type=Date" />
      <img src="https://api.star-history.com/svg?repos=vitaleap/meerkat&type=Date" alt="Star 趋势图" />
    </picture>
  </a>
</p>
