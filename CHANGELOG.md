# Changelog

All notable changes to this project will be documented in this file. See [commit-and-tag-version](https://github.com/absolute-version/commit-and-tag-version) for commit guidelines.

## [0.1.1](https://github.com/seepine/meerkat/compare/v0.1.0...v0.1.1) (2026-12-18)

### 🐛 Bug Fixes

* **windows:** anchor panel to the clicked tray icon display ([1890458](https://github.com/seepine/meerkat/commit/189045813fb421b4cb0aa6ce23b027ec1d8ed015))

## 0.1.0 (2026-12-15)

### 🎉 Features

* implement Meerkat v1 status bar app ed30926
  * aggregate multiple Uptime Kuma status pages into a single status bar icon and panel with heartbeat history
  * poll each platform independently with manual refresh, status deduplication, and desktop notifications on down and recovery
  * support autostart, theme persistence, and manual update checks
* add Meerkat v1 PRD and implementation specs 0a7d336
