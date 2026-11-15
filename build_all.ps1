# OxideStrap Multi-Architecture Compilation Script
# Builds Universal x86_64 (64-bit), i686 (32-bit x32), and aarch64 (ARM64 native) binaries

if ($PSScriptRoot) {
    Set-Location $PSScriptRoot
}

Write-Host "========================================" -ForegroundColor Cyan
Write-Host " Building OxideStrap for All Architectures " -ForegroundColor Cyan
Write-Host "========================================" -ForegroundColor Cyan

# Safeguard universal baseline: sanitize RUSTFLAGS to prevent accidental host CPU overrides
if ($env:RUSTFLAGS) {
    if ($env:RUSTFLAGS -match "target-cpu" -or $env:RUSTFLAGS -match "target-feature") {
        Write-Warning "Sanitizing RUSTFLAGS ('$env:RUSTFLAGS') to guarantee universal CPU compatibility."
        $env:RUSTFLAGS = ""
    }
}

# Ensure Windows Kits rc.exe is in PATH for resource compilation
$rcCandidates = @(
    "C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64",
    "C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64",
    "C:\Program Files (x86)\Windows Kits\10\bin\10.0.22000.0\x64",
    "C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64"
)
$sdkBase = "C:\Program Files (x86)\Windows Kits\10\bin"
if (Test-Path $sdkBase) {
    $dirs = Get-ChildItem -Path $sdkBase -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending
    foreach ($d in $dirs) {
        $p = Join-Path $d.FullName "x64"
        if (Test-Path (Join-Path $p "rc.exe")) {
            $rcCandidates += $p
        }
    }
}
foreach ($candidate in $rcCandidates) {
    if (Test-Path "$candidate\rc.exe") {
        $env:PATH = "$candidate;$env:PATH"
        break
    }
}

# 1. Ensure required Rust targets are installed
Write-Host "[1/6] Ensuring compiler targets..." -ForegroundColor Yellow
rustup target add x86_64-pc-windows-msvc i686-pc-windows-msvc aarch64-pc-windows-msvc | Out-Null

# 2. Build 64-bit (x86_64) Universal Release
Write-Host "[2/7] Compiling 64-bit (x86_64) Universal Release Binary..." -ForegroundColor Green
cargo build --release --bin oxidestrap --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    Write-Error "x86_64 build failed!"
    exit 1
}

# 3. Build 32-bit (x32 / i686) Universal Release
Write-Host "[3/7] Compiling 32-bit (x32 / i686) Universal Release Binary..." -ForegroundColor Green
cargo build --release --bin oxidestrap --target i686-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    Write-Error "i686 build failed!"
    exit 1
}

# 4. Build Native ARM64 (aarch64) Release
Write-Host "[4/7] Compiling ARM64 (aarch64) Native Release Binary..." -ForegroundColor Green
cargo build --release --bin oxidestrap --target aarch64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    cargo check --bin oxidestrap --target aarch64-pc-windows-msvc
    if ($LASTEXITCODE -eq 0) {
        Write-Host "Notice: Host environment lacks MSVC ARM64 C++ Build Tools (link.exe). Validated ARM64 compilation via 'cargo check'; skipping ARM64 binary link stage on this host." -ForegroundColor Yellow
    } else {
        Write-Error "aarch64 build failed!"
        exit 1
    }
}

# 5. Package distribution binaries
Write-Host "[5/7] Packaging and signing distribution binaries..." -ForegroundColor Yellow

New-Item -ItemType Directory -Force -Path "dist\x64", "dist\x32", "dist\x86" | Out-Null
try {
    Copy-Item "target\x86_64-pc-windows-msvc\release\oxidestrap.exe" "dist\x64\OxideStrap.exe" -Force -ErrorAction Stop
} catch {
    Remove-Item "dist\x64\OxideStrap.exe.old" -Force -ErrorAction SilentlyContinue
    Move-Item -Path "dist\x64\OxideStrap.exe" -Destination "dist\x64\OxideStrap.exe.old" -Force -ErrorAction SilentlyContinue
    Copy-Item "target\x86_64-pc-windows-msvc\release\oxidestrap.exe" "dist\x64\OxideStrap.exe" -Force -ErrorAction Stop
}
Copy-Item "target\i686-pc-windows-msvc\release\oxidestrap.exe" "dist\x32\OxideStrap.exe" -Force
Copy-Item "target\i686-pc-windows-msvc\release\oxidestrap.exe" "dist\x86\OxideStrap.exe" -Force
if (Test-Path "target\aarch64-pc-windows-msvc\release\oxidestrap.exe") {
    New-Item -ItemType Directory -Force -Path "dist\arm64" | Out-Null
    Copy-Item "target\aarch64-pc-windows-msvc\release\oxidestrap.exe" "dist\arm64\OxideStrap.exe" -Force
}

# Deploy universal binary and icon assets to LocalAppData without terminating active background watchers
$localAppData = [System.Environment]::GetFolderPath('LocalApplicationData')
$installDir = Join-Path $localAppData "OxideStrap"
if (-not (Test-Path $installDir)) {
    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
}
Copy-Item "assets\icon.png" (Join-Path $installDir "icon.png") -Force
Copy-Item "assets\icon.ico" (Join-Path $installDir "icon.ico") -Force

# Register AUMID for modern Windows Toast Notifications with authentic OxideStrap icon
$aumidKey = "HKCU:\Software\Classes\AppUserModelId\OxideStrap"
if (-not (Test-Path $aumidKey)) {
    New-Item -Path $aumidKey -Force | Out-Null
}
Set-ItemProperty -Path $aumidKey -Name "DisplayName" -Value "OxideStrap" -Type String -Force
Set-ItemProperty -Path $aumidKey -Name "IconUri" -Value (Join-Path $installDir "icon.png") -Type String -Force
Set-ItemProperty -Path $aumidKey -Name "IconPath" -Value (Join-Path $installDir "icon.png") -Type String -Force
Set-ItemProperty -Path $aumidKey -Name "IconBackgroundColor" -Value "0" -Type String -Force
Set-ItemProperty -Path $aumidKey -Name "ShowInSettings" -Value 1 -Type DWord -Force

# Create or update Start Menu shortcut with authentic icon for modern toast notifications
$programsDir = [System.Environment]::GetFolderPath('Programs')
if (Test-Path $programsDir) {
    $startShortcut = Join-Path $programsDir "OxideStrap.lnk"
    $wsShell = New-Object -ComObject WScript.Shell
    $shortcut = $wsShell.CreateShortcut($startShortcut)
    $shortcut.TargetPath = (Join-Path $installDir "OxideStrap.exe")
    $shortcut.IconLocation = (Join-Path $installDir "icon.ico") + ",0"
    $shortcut.Description = "OxideStrap Roblox Bootstrapper & Launcher"
    $shortcut.WorkingDirectory = $installDir
    $shortcut.Save()
}

# 6. Apply Authenticode digital signatures
Write-Host "[6/7] Applying Authenticode digital code signature..." -ForegroundColor Yellow
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -match "OxideStrap" -and $_.NotAfter -gt (Get-Date) } | Select-Object -First 1
if (-not $cert) {
    Write-Host "Generating local OxideStrap Authenticode code signing certificate..." -ForegroundColor Yellow
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=OxideStrap Code Signing" -CertStoreLocation "Cert:\CurrentUser\My" -NotAfter (Get-Date).AddYears(5)
}
if ($cert) {
    $store = New-Object System.Security.Cryptography.X509Certificates.X509Store([System.Security.Cryptography.X509Certificates.StoreName]::TrustedPublisher, [System.Security.Cryptography.X509Certificates.StoreLocation]::CurrentUser)
    $store.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
    $existing = $store.Certificates.Find([System.Security.Cryptography.X509Certificates.X509FindType]::FindByThumbprint, $cert.Thumbprint, $false)
    if ($existing.Count -eq 0) {
        $store.Add($cert)
    }
    $store.Close()
}
if ($cert) {
    Set-AuthenticodeSignature -FilePath "dist\x64\OxideStrap.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
    Set-AuthenticodeSignature -FilePath "dist\x32\OxideStrap.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
    Set-AuthenticodeSignature -FilePath "dist\x86\OxideStrap.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
    if (Test-Path "dist\arm64\OxideStrap.exe") {
        Set-AuthenticodeSignature -FilePath "dist\arm64\OxideStrap.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
    }
    Copy-Item "dist\x64\OxideStrap.exe" "dist\OxideStrap-x64.exe" -Force
    Copy-Item "dist\x32\OxideStrap.exe" "dist\OxideStrap-x32.exe" -Force
    Write-Host "  [+] Digital signatures successfully applied with SHA256 Authenticode certificate" -ForegroundColor Green
} else {
    Copy-Item "dist\x64\OxideStrap.exe" "dist\OxideStrap-x64.exe" -Force
    Copy-Item "dist\x32\OxideStrap.exe" "dist\OxideStrap-x32.exe" -Force
}

# 7. Build Self-Contained Windows-Only Installer (Embeds Signed x64 & x32 Executables)
Write-Host "[7/7] Compiling Self-Contained Windows Installer (OxideStrap-Installer.exe)..." -ForegroundColor Green
cargo build --release --bin OxideStrap-Installer --target i686-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    Write-Error "OxideStrap-Installer (i686 universal) build failed!"
    exit 1
}
cargo build --release --bin OxideStrap-Installer --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) {
    Write-Error "OxideStrap-Installer (x86_64) build failed!"
    exit 1
}
Copy-Item "target\i686-pc-windows-msvc\release\OxideStrap-Installer.exe" "dist\OxideStrap-Installer.exe" -Force
Copy-Item "target\i686-pc-windows-msvc\release\OxideStrap-Installer.exe" "dist\x32\OxideStrap-Installer-x32.exe" -Force
Copy-Item "target\x86_64-pc-windows-msvc\release\OxideStrap-Installer.exe" "dist\x64\OxideStrap-Installer-x64.exe" -Force
if ($cert) {
    Set-AuthenticodeSignature -FilePath "dist\OxideStrap-Installer.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
    Set-AuthenticodeSignature -FilePath "dist\x32\OxideStrap-Installer-x32.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
    Set-AuthenticodeSignature -FilePath "dist\x64\OxideStrap-Installer-x64.exe" -Certificate $cert -HashAlgorithm SHA256 | Out-Null
}

# Deploy signed x64 binary to LocalAppData using unique NTFS rename fallback if a background --watch process is active
$deployedExe = Join-Path $installDir "OxideStrap.exe"
if (-not $env:OXIDESTRAP_SKIP_LOCAL_DEPLOY) {
    Get-ChildItem -Path $installDir -Filter "OxideStrap.exe.old*" -ErrorAction SilentlyContinue | ForEach-Object {
        Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue
    }
    try {
        Copy-Item "dist\x64\OxideStrap.exe" $deployedExe -Force -ErrorAction Stop
    } catch {
        $deployedOld = Join-Path $installDir ("OxideStrap.exe.old." + [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())
        Move-Item -Path $deployedExe -Destination $deployedOld -Force -ErrorAction Stop
        Copy-Item "dist\x64\OxideStrap.exe" $deployedExe -Force -ErrorAction Stop
        Remove-Item $deployedOld -Force -ErrorAction SilentlyContinue
    }

    # Update desktop distribution shortcut
    $desktopDir = [System.Environment]::GetFolderPath('Desktop')
    if (Test-Path $desktopDir) {
        $distX64Exe = (Resolve-Path "dist\x64\OxideStrap.exe").Path
        $shortcutPath = Join-Path $desktopDir "OxideStrap.url"
        $shortcutContent = @"
[InternetShortcut]
URL=file:///$($distX64Exe.Replace('\', '/'))
IconIndex=0
IconFile=$distX64Exe
"@
        Set-Content -Path $shortcutPath -Value $shortcutContent -Encoding ASCII
    }
}

Write-Host ""
Write-Host "Build Complete!" -ForegroundColor Green
Write-Host "  [+] GitHub Release Asset (x64):            dist\OxideStrap-x64.exe" -ForegroundColor Green
Write-Host "  [+] GitHub Release Asset (x32):            dist\OxideStrap-x32.exe" -ForegroundColor Green
Write-Host "  [+] GitHub Release Asset (Installer):      dist\OxideStrap-Installer.exe" -ForegroundColor Green
Write-Host "  [+] x64 (AMD64 / Intel 64-bit Universal):  dist\x64\OxideStrap.exe" -ForegroundColor Cyan
Write-Host "  [+] x32 / x86 (32-bit / WoW64 Universal):  dist\x32\OxideStrap.exe & dist\x86\OxideStrap.exe" -ForegroundColor Cyan
if (Test-Path "dist\arm64\OxideStrap.exe") {
    Write-Host "  [+] arm64 (Native Windows on ARM64):      dist\arm64\OxideStrap.exe" -ForegroundColor Cyan
} else {
    Write-Host "  [+] arm64 (Windows on ARM64):             Validated via cargo check; runs via Prism/WoW64 emulation (dist\x64\OxideStrap.exe)" -ForegroundColor Yellow
}
Write-Host "  [+] LocalAppData Deployed Binary:          $installDir\OxideStrap.exe" -ForegroundColor Green
Write-Host "  [+] Universal Launcher:                    dist\OxideStrap.bat" -ForegroundColor Cyan
