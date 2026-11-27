# release.ps1
# Публикует новую версию LUMORA на GitHub.
#
# Использование (из папки проекта):
#   powershell -ExecutionPolicy Bypass -File .\release.ps1 1.2.0
#
# Скрипт:
#   1) коммитит все изменения и отправляет их в main;
#   2) ставит тег v<версия> и отправляет его;
#   3) GitHub Actions собирает lumora.exe и прикладывает к релизу.

param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = "Stop"

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Версия должна быть в формате 1.2.0"
}

$tag = "v$Version"

if (-not (Test-Path ".\Cargo.toml")) {
    throw "Cargo.toml не найден. Запустите скрипт из папки проекта."
}

if (git tag -l $tag) {
    throw "Тег $tag уже существует."
}

git add -A
git diff --cached --quiet
if ($LASTEXITCODE -ne 0) {
    git commit -m "LUMORA $Version"
    if ($LASTEXITCODE -ne 0) { throw "Не удалось создать коммит." }
} else {
    Write-Host "Нет изменений для коммита — публикую текущую версию."
}

git push origin main
if ($LASTEXITCODE -ne 0) { throw "Не удалось отправить main." }

git tag $tag
if ($LASTEXITCODE -ne 0) { throw "Не удалось поставить тег." }

git push origin $tag
if ($LASTEXITCODE -ne 0) { throw "Не удалось отправить тег." }

Write-Host ""
Write-Host "Готово: тег $tag отправлен. GitHub Actions собирает lumora.exe."
if (Get-Command gh -ErrorAction SilentlyContinue) {
    Start-Process "https://github.com/Vizuzu/LUMORA/actions"
} else {
    Write-Host "Проверить сборку: https://github.com/Vizuzu/LUMORA/actions"
}
