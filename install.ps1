# Установщик Ratato для Windows: программа из GitHub Releases и сайт руководства из GitHub Pages.
#
#   powershell -ExecutionPolicy Bypass -File install.ps1
#   irm https://raw.githubusercontent.com/ratato-rust/ratato-lang/main/install.ps1 | iex
#
# Настройки через переменные окружения:
#   RATATO_VERSION    тег релиза, например 0.4 или v0.4.0. По умолчанию последний
#                     стабильный релиз, а если его нет — последний, включая альфы.
#   RATATO_PREFIX     каталог программы, по умолчанию %LOCALAPPDATA%\Programs\Ratato
#   RATATO_REPO       репозиторий GitHub, по умолчанию ratato-rust/ratato-lang
#
# Коды возврата: 0 — успех, 1 — скачивание, 2 — нет сборки для системы,
# 3 — повреждённый архив или контрольная сумма, 4 — не удалось записать файлы.
$ErrorActionPreference = 'Stop'
$repo = if ($env:RATATO_REPO) { $env:RATATO_REPO } else { 'ratato-rust/ratato-lang' }
$version = if ($env:RATATO_VERSION) { $env:RATATO_VERSION } else { 'latest' }
$prefix = if ($env:RATATO_PREFIX) { $env:RATATO_PREFIX } else { Join-Path $env:LOCALAPPDATA 'Programs\Ratato' }
$releases = if ($env:RATATO_RELEASES_URL) { $env:RATATO_RELEASES_URL } else { "https://github.com/$repo/releases" }
$owner, $name = $repo.Split('/')[0..1]
$docs = if ($env:RATATO_DOCS_URL) { $env:RATATO_DOCS_URL } else { "https://$owner.github.io/$name/index.html" }
$source = "https://github.com/$repo#быстрая-сборка-ratato"

function Stop-Install([int]$code, [string]$message) {
    [Console]::Error.WriteLine("ratato: $message")
    exit $code
}

function Get-Url([string]$url, [string]$file) {
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        & curl.exe -fsSL $url -o $file
        if ($LASTEXITCODE) { throw "curl $LASTEXITCODE" }
    } else {
        # Windows PowerShell 5.1 умеет TLS 1.2 только после явного включения.
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        (New-Object Net.WebClient).DownloadFile($url, $file)
    }
}

# 1. Система, инструменты и имя сборки.
$osArch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture
if ("$osArch" -ne 'X64') {
    Stop-Install 2 "Готовой сборки для Windows $osArch нет. Соберите Ratato из исходников: $source"
}
if (-not (Get-Command tar.exe -ErrorAction SilentlyContinue)) {
    Stop-Install 4 'Нужна программа tar.exe. Она есть в Windows 10 и новее.'
}
$asset = 'rat-windows-x86_64.tar.gz'

# 2. Адрес релиза. По умолчанию берётся последний стабильный релиз. Если его нет,
#    последний из списка, включая альфы. Явный тег ищется как написан и с v в начале.
function Get-Text([string]$url) {
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        $lines = & curl.exe -fsSL $url
        if ($LASTEXITCODE) { throw "curl $LASTEXITCODE" }
        return ($lines -join "`n")
    }
    (New-Object Net.WebClient).DownloadString($url)
}

$work = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("ratato-install." + [Guid]::NewGuid().ToString('N')))
$list = if ($env:RATATO_LIST_URL) { $env:RATATO_LIST_URL } else { "https://api.github.com/repos/$repo/releases?per_page=1" }
$base = $null
$tag = $version
if ($version -eq 'latest') {
    try {
        Get-Url "$releases/latest/download/SHA256SUMS" "$work\SHA256SUMS"
        $base = "$releases/latest/download"
    } catch {
        try {
            $tag = [regex]::Match((Get-Text $list), '"tag_name"\s*:\s*"([^"]+)"').Groups[1].Value
        } catch { $tag = '' }
    }
}
if (-not $base) {
    foreach ($candidate in (@($tag, "v$tag") | Select-Object -Unique)) {
        try {
            Get-Url "$releases/download/$candidate/SHA256SUMS" "$work\SHA256SUMS"
            $base = "$releases/download/$candidate"
            $version = $candidate
            break
        } catch { }
    }
}
if (-not $base) {
    Stop-Install 1 "Не удалось найти релиз для версии «${version}». Проверьте тег и доступ к сети или укажите тег через RATATO_VERSION."
}
Write-Host "Скачиваю Ratato $version для windows-x86_64"
try {
    Get-Url "$base/$asset" "$work\$asset"
} catch {
    Stop-Install 1 "Готовой сборки $asset в релизе $version нет. Соберите Ratato из исходников: $source"
}

# 3. Контрольная сумма защищает от повреждённой загрузки.
$line = Get-Content "$work\SHA256SUMS" | Where-Object { $_ -match " $([regex]::Escape($asset))$" } | Select-Object -First 1
if (-not $line) { Stop-Install 3 "В SHA256SUMS нет строки для $asset. Релиз собран неправильно." }
$expected = ($line -split '\s+')[0]
$actual = (Get-FileHash "$work\$asset" -Algorithm SHA256).Hash.ToLower()
if ($expected -ne $actual) {
    Stop-Install 3 "Контрольная сумма $asset не совпала: ожидалась $expected, получена $actual. Файл не установлен."
}

# 4. Распаковка и проверка, что внутри действительно программа.
New-Item -ItemType Directory -Path "$work\unpack" | Out-Null
& tar.exe -xzf "$work\$asset" -C "$work\unpack"
if ($LASTEXITCODE -or -not (Test-Path "$work\unpack\rat.exe")) {
    Stop-Install 3 "В архиве $asset нет файла rat.exe."
}

# 5. Установка в каталог пользователя, без прав администратора.
try {
    New-Item -ItemType Directory -Path $prefix -Force | Out-Null
    if ((Test-Path "$prefix\rat.exe") -or (Test-Path "$prefix\librat.a")) {
        # Две установки в одну секунду не должны спорить об одном каталоге.
        $stamp = Get-Date -Format yyyyMMdd-HHmmss
        $backup = "$prefix\rat-backup-$stamp"
        $number = 1
        while (Test-Path $backup) { $backup = "$prefix\rat-backup-$stamp-$number"; $number++ }
        New-Item -ItemType Directory -Path $backup | Out-Null
        foreach ($file in 'rat.exe', 'librat.a') {
            if (Test-Path "$prefix\$file") { Move-Item "$prefix\$file" "$backup\$file" }
        }
        Write-Host "Прежняя версия сохранена в $backup"
    }
    foreach ($file in 'rat.exe', 'librat.a') {
        if (Test-Path "$work\unpack\$file") { Copy-Item "$work\unpack\$file" "$prefix\$file" }
    }
} catch {
    Stop-Install 4 "Не удалось записать файлы в $prefix. Укажите другой каталог через RATATO_PREFIX."
}
try {
    $installed = & "$prefix\rat.exe" --version
} catch {
    Stop-Install 4 "Программа $prefix\rat.exe не запускается. Прежняя версия лежит рядом в rat-backup-*."
}

# 6. Сайт руководства: сначала из встроенного текста, затем свежая копия из GitHub Pages.
#    Скачанный файл заменяет собранный, только если это действительно сайт Ratato.
$page = $null
try {
    $page = & "$prefix\rat.exe" docs --site 2>$null | Select-Object -First 1
} catch {
    Write-Host 'ratato: сайт руководства не записан. Команда rat docs соберёт его при первом запуске.'
}
if ($page) {
    $downloaded = $false
    try {
        Get-Url $docs "$work\index.html"
        if ((Get-Content "$work\index.html" -Raw) -match 'name="generator" content="rat ') {
            Move-Item "$work\index.html" $page -Force
            $downloaded = $true
        }
    } catch {
        $downloaded = $false
    }
    if ($downloaded) { Write-Host "Сайт руководства скачан из $docs" }
    else { Write-Host "Сайт руководства собран из встроенного текста: $docs недоступен" }
}

# 7. Что делать дальше.
Remove-Item $work -Recurse -Force
Write-Host ""
Write-Host "Установлено: $installed"
Write-Host "Каталог: $prefix"
if ($page) { Write-Host "Сайт руководства: $page" }
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($userPath -split ';') -notcontains $prefix) {
    Write-Host ""
    Write-Host "Каталог $prefix нет в PATH. Добавьте его для текущего пользователя в PowerShell:"
    Write-Host "  [Environment]::SetEnvironmentVariable('Path', `"$prefix;`$([Environment]::GetEnvironmentVariable('Path', 'User'))`", 'User')"
}
Write-Host ""
Write-Host "Первая программа:"
Write-Host "  rat new Привет"
Write-Host "  rat run Привет"
Write-Host "Документация:"
Write-Host "  rat docs"
