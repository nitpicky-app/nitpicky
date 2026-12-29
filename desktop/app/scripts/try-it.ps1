# Try the desktop app: builds it, sets up a trial grammar folder and settings file, and starts it.
# Run:  powershell -ExecutionPolicy Bypass -File desktop\app\scripts\try-it.ps1
# It never touches your real settings (%APPDATA%\nitpicky\settings.json); the trial files live in %LOCALAPPDATA%\nitpicky\try.
# Env NITPICKY_TRY_ONLY_SETUP=1: set everything up and build, but don't start the app.
$ErrorActionPreference = 'Stop'

$app = Split-Path -Parent $PSScriptRoot             # desktop\app
$desktop = Split-Path -Parent $app                   # desktop
$repo = Split-Path -Parent $desktop
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

foreach ($tool in 'npm', 'cargo') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "$tool isn't installed (or isn't on PATH). Node comes from nodejs.org; Rust from rustup.rs."
    }
}

# The model files the trial uses.
$standardSrc = Join-Path $repo 'data\onnx\se2-heads'      # Standard, with the masked-LM check's files
$lightSrc = Join-Path $repo 'data\onnx\light-lre1-ship'    # Light: 8-bit taggers and Standard's spelling file
$large = Join-Path $repo 'data\onnx\large-g22'
$models = Join-Path $repo 'data\models'

# 1. The grammar folder: hard links, else copies; a folder per model (src-tauri\src\models.rs). The optional files turn their
#    layers on (see Grammar::load). Standard takes the full-size fp32 model (about twice as fast
#    natively as fp16, and the one the parity tests pin), else fp16, else int8; Light takes int8, as the extension does. Thorough is
#    Standard with the large model in its large folder (fp32, else fp16). Standard's folder also gets the masked-LM check's files
#    (mlm.json, mlm-tokenizer.json, mlm.f16.onnx, detector.f16.onnx) and the missing-word detector (gap.f16.onnx, desktop only);
#    Light gets none of them (it has no masked-LM check).
$try = Join-Path $env:LOCALAPPDATA 'nitpicky\try'
$grammar = Join-Path $try 'grammar'
if (Test-Path $grammar) { Remove-Item -Recurse -Force $grammar }
New-Item -ItemType Directory -Force $grammar | Out-Null
# The first of $names in $from, as $to; false when none is there.
function Link-First($from, $names, $to) {
    $name = $names | Where-Object { Test-Path (Join-Path $from $_) } | Select-Object -First 1
    if (-not $name) { return $false }
    New-Item -ItemType Directory -Force (Split-Path -Parent $to) | Out-Null
    try { New-Item -ItemType HardLink -Path $to -Target (Join-Path $from $name) | Out-Null }
    catch { Copy-Item (Join-Path $from $name) $to }
    $true
}
$variants = [ordered]@{
    'light' = $lightSrc, @('model.int8-heads.onnx', 'model.fp16.onnx', 'model.onnx'), @('easy.int8.onnx', 'easy.fp16.onnx', 'easy.onnx')
    'standard' = $standardSrc, @('model.onnx', 'model.fp16.onnx', 'model.int8-heads.onnx'), @('easy.onnx', 'easy.fp16.onnx', 'easy.int8.onnx')
}
$shared = 'config.json', 'tokenizer.json', 'verb-form-vocab.txt', 'spelling.json', 'head-soundalike.json', 'head-possessive.json', 'head-punct.json'
# Standard only: the masked-LM check (fp16 graphs, else fp32) with its two JSON files, and the missing-word detector (fp16)
$standardOnly = @{ 'mlm.f16.onnx' = @('mlm.f16.onnx', 'mlm.onnx'); 'detector.f16.onnx' = @('detector.f16.onnx', 'detector.onnx'); 'gap.f16.onnx' = @('gap.f16.onnx', 'gap.onnx');
                   'mlm.json' = @('mlm.json'); 'mlm-tokenizer.json' = @('mlm-tokenizer.json') }
foreach ($variant in $variants.Keys) {
    $folder = Join-Path $grammar $variant
    $from = $variants[$variant][0]
    if (-not (Link-First $from $variants[$variant][1] (Join-Path $folder 'model.onnx'))) { throw "Missing $from\model.*.onnx (the grammar model)." }
    if (-not (Link-First $from $variants[$variant][2] (Join-Path $folder 'easy.onnx'))) { Write-Host '(no easy.onnx: that layer stays off)' }
    foreach ($name in $shared) {
        if (-not (Link-First $from @($name) (Join-Path $folder $name))) { Write-Host "(no ${name}: that layer stays off)" }
    }
    if ($variant -eq 'standard') {
        foreach ($name in $standardOnly.Keys) {
            $own = $standardOnly[$name] | Where-Object { Test-Path (Join-Path $from $_) } | Select-Object -First 1   # its own name: fp16 or fp32, the engine takes either
            if (-not $own -or -not (Link-First $from @($own) (Join-Path $folder $own))) { Write-Host "(no ${name}: the masked-LM check or the missing-word detector stays off)" }
        }
    }
}
if (-not (Link-First $large @('model.onnx', 'model.fp16.onnx') (Join-Path $grammar 'standard\large\model.onnx'))) {
    Write-Host "(no large model in ${large}: Thorough isn't set up)"
}

# 2. The trial settings file, made once (on Standard). Later runs keep what you changed in it (or in the settings window, the model
#    included) and only point grammar_dir and model_dir at this checkout. One that can't be read is kept as .bad.
$settingsFile = Join-Path $try 'settings.json'
$settings = $null
if (Test-Path $settingsFile) {
    try { $settings = Get-Content -Raw -Encoding UTF8 $settingsFile | ConvertFrom-Json }
    catch { Write-Host "(the trial settings file couldn't be read: kept as settings.json.bad, starting again)" }
    if ($settings -isnot [System.Management.Automation.PSCustomObject]) { $settings = $null; Move-Item -Force $settingsFile "$settingsFile.bad" }   # not an object ([] or 5 parse fine): kept as .bad too
}
if ($null -eq $settings) { $settings = [pscustomobject]@{ grammar_model = 'standard' } }
$settings | Add-Member -Force -NotePropertyName grammar_dir -NotePropertyValue $grammar
$settings | Add-Member -Force -NotePropertyName model_dir -NotePropertyValue $models
[System.IO.File]::WriteAllText($settingsFile, ($settings | ConvertTo-Json -Depth 10), (New-Object System.Text.UTF8Encoding($false)))

# 3. Build (the first time takes a few minutes).
if (-not (Test-Path (Join-Path $app 'node_modules'))) {
    Write-Host 'Installing the page tools (npm install)...'
    Push-Location $app; npm install; Pop-Location
    if ($LASTEXITCODE -ne 0) { throw 'npm install failed.' }
}
Write-Host 'Building the app (the first time takes a few minutes)...'
Push-Location $desktop
cargo build --release -p nitpicky-app
$built = $LASTEXITCODE
Pop-Location
if ($built -ne 0) { throw 'cargo build failed.' }
$exe = Join-Path $desktop 'target\release\nitpicky-app.exe'

if (Get-Process -Name 'nitpicky-app' -ErrorAction SilentlyContinue) {
    throw 'Nitpicky is already running (look for its icon at the bottom right, maybe under the ^ arrow). Quit it from there, then run this again.'
}

Write-Host @"

What to try
  1. Open Notepad and type:  She go to school every day.   Then pause for a second or two.
  2. A red line draws in under "go", and a small dot beside the text box shows 1. Click the dot: the panel opens.
  3. Press Accept: the sentence is fixed and flashes green for a moment. Ctrl+Z in Notepad undoes it.
  4. Or press Dismiss to leave the sentence as you wrote it.
  5. The tray icon (bottom right, maybe under the ^ arrow): click it to open Nitpicky's popup. Home has Pause / Resume and Quit,
     Tools the rewriter and the extras, and Settings the apps list, the shortcuts, the grammar models
     (Light, Standard, Thorough and the 12B) and the rest.
     Quit ends the app.

To build the setup, see "The installer" in desktop\README.md.
It starts on Standard. To try another model, choose it in Settings (the 12B needs llama-server, about 9 GB of memory and a minute
or so to load). Your choice is kept in
  $settingsFile

Starting Nitpicky. Quit it from the tray icon (or press Ctrl+C here).
"@

if ($env:NITPICKY_TRY_ONLY_SETUP -eq '1') { Write-Host 'NITPICKY_TRY_ONLY_SETUP=1: not starting.'; return }
$p = Start-Process -FilePath $exe -ArgumentList '--settings', "`"$settingsFile`"" -PassThru
try { $p.WaitForExit() } finally { if (-not $p.HasExited) { Write-Host 'Leaving Nitpicky running: quit it from the tray icon.' } }
