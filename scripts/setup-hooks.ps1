# 启用仓库提交门禁（每台机器/每次重新克隆执行一次；core.hooksPath 是本地 git 配置，不随仓库同步）
# 用法（在任意目录）：pwsh -NoProfile -File scripts/setup-hooks.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
& git -C $root config core.hooksPath .githooks
if ($LASTEXITCODE -ne 0) { throw '设置 core.hooksPath 失败' }
Write-Host '已启用 .githooks/pre-commit（core.hooksPath = .githooks）'
