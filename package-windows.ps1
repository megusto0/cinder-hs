param(
    [switch]$UseExistingBuild,
    [ValidatePattern('\A[0-9][0-9A-Za-z.+-]*\z')]
    [string]$Version = '0.1.0-beta.3',
    [string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
$source = $PSScriptRoot
$output = if ($OutputDirectory) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
} else {
    Join-Path (Split-Path -Parent $source) 'artifacts'
}
$folderName = "cinder-v$Version-win64"
$stage = Join-Path $output $folderName
$zip = Join-Path $output "$folderName.zip"
$shaFile = "$zip.sha256"

if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
if (Test-Path -LiteralPath $zip) {
    Remove-Item -LiteralPath $zip -Force
}

[IO.Directory]::CreateDirectory((Join-Path $stage 'assets\tokens')) | Out-Null
[IO.Directory]::CreateDirectory((Join-Path $stage 'assets\cards')) | Out-Null
[IO.Directory]::CreateDirectory((Join-Path $stage 'assets\overlay')) | Out-Null

Push-Location -LiteralPath $source
try {
    if (!$UseExistingBuild) {
        $exePath = Join-Path $source 'target\release\cinder.exe'
        if (Test-Path -LiteralPath $exePath) {
            $ts = Get-Date -Format 'yyyyMMddHHmmss'
            Move-Item -Force -LiteralPath $exePath -Destination "$exePath.bak.$ts"
        }
        cargo build --release --locked -p bg-overlay-ui --bin cinder
        if ($LASTEXITCODE -ne 0) { throw 'Windows release build of cinder failed.' }
        Remove-Item (Join-Path $source 'target\release\cinder.exe.bak.*') -ErrorAction SilentlyContinue
    }

    $builtExe = Join-Path $source 'target\release\cinder.exe'
    if (!(Test-Path -LiteralPath $builtExe)) {
        throw "Missing release binary at $builtExe"
    }
    Copy-Item -LiteralPath $builtExe -Destination (Join-Path $stage 'cinder.exe') -Force

    Copy-Item -LiteralPath (Join-Path $source 'assets\cards_snapshot.json') -Destination (Join-Path $stage 'assets\cards_snapshot.json') -Force
    Copy-Item -LiteralPath (Join-Path $source 'assets\cards_snapshot_ruRU.json') -Destination (Join-Path $stage 'assets\cards_snapshot_ruRU.json') -Force

    Copy-Item -LiteralPath (Join-Path $source 'bg-overlay-ui\assets\tokens\portraits.bin') -Destination (Join-Path $stage 'assets\tokens\portraits.bin') -Force
    Copy-Item -LiteralPath (Join-Path $source 'bg-overlay-ui\assets\tokens\portraits.json') -Destination (Join-Path $stage 'assets\tokens\portraits.json') -Force
    Copy-Item -Path (Join-Path $source 'bg-overlay-ui\assets\tokens\*.png') -Destination (Join-Path $stage 'assets\tokens') -Force

    foreach ($name in @('card_portraits', 'bgs_renders', 'modifier_cards', 'modifier_tiles')) {
        foreach ($ext in @('bin', 'json')) {
            $src = Join-Path $source "bg-overlay-ui\assets\cards\$name.$ext"
            $dst = Join-Path $stage "assets\cards\$name.$ext"
            Copy-Item -LiteralPath $src -Destination $dst -Force
        }
    }
    Copy-Item -Path (Join-Path $source 'bg-overlay-ui\assets\cards\*.png') -Destination (Join-Path $stage 'assets\cards') -Force

    foreach ($name in @('bgs_cards', 'portraits')) {
        foreach ($ext in @('bin', 'json')) {
            $src = Join-Path $source "bg-overlay-ui\assets\overlay\$name.$ext"
            $dst = Join-Path $stage "assets\overlay\$name.$ext"
            Copy-Item -LiteralPath $src -Destination $dst -Force
        }
    }

    $betaReadme = @"
cinder v$Version (Windows Closed Beta)
========================================

Quick Start
-----------
1. Extract this entire ZIP into any folder (keep cinder.exe and the assets\ folder together).
2. Double-click cinder.exe to launch.
   - Because this beta binary is not EV code-signed yet, Windows SmartScreen may ask:
     click "More info" -> "Run anyway".
3. Open Settings -> click "Enable logging" (or configure Hearthstone log.config),
   then restart Hearthstone once if it is already running so Power.log starts writing.

Default Hotkeys
---------------
- Tab        : Toggle lobby info popover
- Alt+Shift  : Pin / unpin opponent hover panel
- F9         : Toggle / focus companion window

Data & Bug Reports
------------------
- Your match history, settings, and crash logs live in:
  %LOCALAPPDATA%\TavernTrace
- Open Settings -> "Open data folder" to jump straight there.
- If something breaks, please share cinder_crash.log along with your cinder version from Settings.

Notes
-----
- 100% passive Power.log reader (no memory reading or process injection).
- Offline demo mode is available via: cinder.exe --demo
"@
    [IO.File]::WriteAllText((Join-Path $stage 'BETA_README.txt'), $betaReadme, [Text.UTF8Encoding]::new($false))

    $expected = @(
        'BETA_README.txt',
        'cinder.exe',
        'assets\cards_snapshot.json',
        'assets\cards_snapshot_ruRU.json',
        'assets\tokens\portraits.bin',
        'assets\tokens\portraits.json',
        'assets\tokens\bg-coin.png',
        'assets\tokens\hero-armor.png',
        'assets\tokens\hero-health.png',
        'assets\tokens\hero-power-frame.png',
        'assets\tokens\minion-border-golden.png',
        'assets\tokens\minion-border.png',
        'assets\tokens\minion-deathrattle.png',
        'assets\tokens\minion-divine-shield.png',
        'assets\tokens\minion-poisonous.png',
        'assets\tokens\minion-rally.png',
        'assets\tokens\minion-reborn-golden.png',
        'assets\tokens\minion-reborn.png',
        'assets\tokens\minion-taunt-golden.png',
        'assets\tokens\minion-taunt.png',
        'assets\tokens\minion-venomous.png',
        'assets\tokens\tier-1.png',
        'assets\tokens\tier-2.png',
        'assets\tokens\tier-3.png',
        'assets\tokens\tier-4.png',
        'assets\tokens\tier-5.png',
        'assets\tokens\tier-6.png',
        'assets\tokens\tier-7.png',
        'assets\tokens\trinket-frame.png',
        'assets\cards\bgs_renders.bin',
        'assets\cards\bgs_renders.json',
        'assets\cards\card_portraits.bin',
        'assets\cards\card_portraits.json',
        'assets\cards\card-attack-minion-premium.png',
        'assets\cards\card-attack-minion.png',
        'assets\cards\card-base-minion-premium.png',
        'assets\cards\card-elite-minion-premium.png',
        'assets\cards\card-frame-minion-neutral.png',
        'assets\cards\card-frame-minion-premium-neutral.png',
        'assets\cards\card-health-premium.png',
        'assets\cards\card-health.png',
        'assets\cards\card-name-banner-minion-premium.png',
        'assets\cards\card-name-banner-minion.png',
        'assets\cards\card-race-banner-premium.png',
        'assets\cards\card-race-banner.png',
        'assets\cards\modifier_cards.bin',
        'assets\cards\modifier_cards.json',
        'assets\cards\modifier_tiles.bin',
        'assets\cards\modifier_tiles.json',
        'assets\overlay\bgs_cards.bin',
        'assets\overlay\bgs_cards.json',
        'assets\overlay\portraits.bin',
        'assets\overlay\portraits.json'
    )
    $staged = @(Get-ChildItem -LiteralPath $stage -Recurse -File -Force | ForEach-Object {
        $_.FullName.Substring($stage.Length + 1)
    })
    $diff = Compare-Object -ReferenceObject $expected -DifferenceObject $staged
    if ($null -ne $diff) {
        $details = ($diff | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" }) -join '; '
        throw "Unexpected staged file set in $stage ($details)."
    }

    Compress-Archive -LiteralPath $stage -DestinationPath $zip -Force
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        if ($archive.Entries.Count -ne $expected.Count) {
            throw "Unexpected ZIP entry count: $($archive.Entries.Count) vs $($expected.Count)."
        }
        $prefixLen = $folderName.Length + 1
        foreach ($entry in $archive.Entries) {
            $relative = $entry.FullName.Substring($prefixLen).Replace('/', '\')
            if ($relative -notin $expected) { throw "Unexpected ZIP entry $($entry.FullName)." }
            $stream = $entry.Open()
            try { $hash = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
            finally { $stream.Dispose() }
            $file = Join-Path $stage $relative
            if ($hash -ne (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash) {
                throw "ZIP SHA-256 verification failed for $relative."
            }
        }
    } finally {
        $sha.Dispose()
        $archive.Dispose()
    }

    $zipInfo = Get-Item -LiteralPath $zip
    $zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    [IO.File]::WriteAllText($shaFile, "$zipHash  $($zipInfo.Name)`n", [Text.UTF8Encoding]::new($false))
    "PACKAGED_ZIP=$($zipInfo.FullName)"
    "PACKAGED_BYTES=$($zipInfo.Length)"
    "PACKAGED_SHA256=$zipHash"
} finally {
    Pop-Location
}
