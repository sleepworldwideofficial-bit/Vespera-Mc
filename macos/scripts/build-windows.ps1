# Vespera v1.0.0 — Windows x86_64 一键编译、打包与清理缓存脚本
# 用法：在 Windows PowerShell 中进入项目根目录后运行：
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "未检测到 Rust/Cargo，请先从 https://rustup.rs 安装 rustup (msvc 工具链)。" -ForegroundColor Red
    exit 1
}

Write-Host "[1/4] 正在运行单元测试..." -ForegroundColor Cyan
cargo test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/4] 正在编译 Windows Release 无黑框版本..." -ForegroundColor Cyan
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$exePath = ".\target\release\rust-mc-launcher.exe"
if (-not (Test-Path $exePath)) {
    Write-Host "未找到编译产物: $exePath" -ForegroundColor Red
    exit 1
}

Write-Host "[3/4] 正在打包 Vespera-Windows-x86_64-v1.0.0.zip ..." -ForegroundColor Cyan
$stageDir = ".\dist\Vespera-Windows-x86_64-v1.0.0"
$zipPath = ".\dist\Vespera-Windows-x86_64-v1.0.0.zip"
if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

Copy-Item $exePath "$stageDir\Vespera.exe"
Copy-Item ".\README.md" "$stageDir\README.md"
Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -Force

Write-Host "[4/4] 正在清理 target 中间编译缓存（保留 exe 与 dist）..." -ForegroundColor Cyan
foreach ($p in @(
    ".\target\debug",
    ".\target\release\build",
    ".\target\release\deps",
    ".\target\release\incremental",
    ".\target\release\examples",
    ".\target\release\.fingerprint",
    ".\target\release\rust-mc-launcher.d"
)) {
    if (Test-Path $p) { Remove-Item -Recurse -Force $p }
}

Write-Host ""
Write-Host "打包完成！" -ForegroundColor Green
Write-Host "  可执行文件: $stageDir\Vespera.exe"
Write-Host "  发布压缩包: $zipPath"
