# setup-github.ps1
# Устанавливает Git и GitHub CLI, помогает войти в GitHub и публикует проект.
# После публикации GitHub Actions сам собирает lumora.exe.
#
# Запуск (из папки проекта, где лежит Cargo.toml):
#   powershell -ExecutionPolicy Bypass -File .\setup-github.ps1

$ErrorActionPreference = "Continue"

function Check($what) {
    if ($LASTEXITCODE -ne 0) { throw "Ошибка на шаге: $what" }
}

function Refresh-Path {
    $machine = [Environment]::GetEnvironmentVariable("Path", "Machine")
    $user = [Environment]::GetEnvironmentVariable("Path", "User")
    $env:Path = "$machine;$user"
}

function Ensure-Tool($cmd, $wingetId, $title) {
    if (Get-Command $cmd -ErrorAction SilentlyContinue) {
        Write-Host "[ok] $title уже установлен"
        return
    }
    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
        throw "Не найден winget. Установите «Установщик приложений» из Microsoft Store или скачайте $title вручную."
    }
    Write-Host "Устанавливаю $title..."
    winget install --id $wingetId -e --source winget --accept-package-agreements --accept-source-agreements
    Refresh-Path
    if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) {
        throw "$title установлен, но пока не виден в PATH. Закройте PowerShell, откройте заново и запустите скрипт ещё раз."
    }
}

if (-not (Test-Path ".\Cargo.toml")) {
    throw "Не найден Cargo.toml. Запустите скрипт из папки проекта."
}

# 1. Установка программ
Ensure-Tool "git" "Git.Git" "Git"
Ensure-Tool "gh" "GitHub.cli" "GitHub CLI"

# 2. Вход в GitHub (откроется браузер)
gh auth status *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host "Сейчас откроется вход в GitHub. Следуйте подсказкам: скопируйте код и подтвердите вход в браузере."
    gh auth login --web --git-protocol https
    Check "gh auth login"
}

# 3. Имя и почта для коммитов
$name = git config --global user.name
if (-not $name) {
    $name = Read-Host "Ваше имя для коммитов (например, Ivan)"
    git config --global user.name $name
}
$email = git config --global user.email
if (-not $email) {
    $email = Read-Host "Ваш email (лучше тот, что указан в GitHub)"
    git config --global user.email $email
}

# 4. Параметры репозитория
$repo = Read-Host "Название репозитория на GitHub [LUMORA]"
if (-not $repo) { $repo = "LUMORA" }
$answer = Read-Host "Сделать репозиторий приватным? (Y/n)"
$visibility = "--private"
if ($answer -match '^(n|no|н|нет)$') { $visibility = "--public" }

# 5. Git: первый коммит
if (-not (Test-Path ".git")) {
    git init -b main
    Check "git init"
}
git add .
git diff --cached --quiet
if ($LASTEXITCODE -ne 0) {
    git commit -m "LUMORA 1.4.0: категории данных и добавление записей по категориям"
    Check "git commit"
}
git branch -M main

# 6. Создание репозитория на GitHub и отправка кода
$hasOrigin = (git remote) -contains "origin"
if ($hasOrigin) {
    git push -u origin main
    Check "git push"
} else {
    gh repo create $repo $visibility --source . --remote origin --push
    Check "gh repo create"
}

Write-Host ""
Write-Host "Готово. Код отправлен, GitHub Actions собирает lumora.exe (обычно 5-10 минут)."

# 7. Релиз с постоянной ссылкой на exe (необязательно)
$rel = Read-Host "Опубликовать релиз v1.4.0 со ссылкой для скачивания exe? (y/N)"
if ($rel -match '^(y|yes|д|да)$') {
    git tag v1.4.0
    git push origin v1.4.0
    Check "git push tag"
    Write-Host "Когда сборка закончится, exe появится в разделе Releases репозитория."
}

Write-Host "Открываю страницу сборки (вкладка Actions)..."
gh browse --actions
