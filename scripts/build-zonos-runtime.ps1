<#
.SYNOPSIS
  Builds the ZONOS3-Mini runtime (zonos3-server.exe, spk-encoder-cli.exe, the
  ggml DLLs) for Windows x64 from the pinned upstream commit, and collects it
  with its licences and a manifest.json into one folder the app bundles.

.DESCRIPTION
  Re-runnable, no administrator rights needed. Needs git, CMake (3.21 or
  later), Visual Studio 2022 or later with the C++ workload, and Rust/cargo
  (upstream's text normaliser is a Rust static library).

  Steps: clone (partial) or reuse the checkout in -WorkDir, check out the
  pinned commit with LF line endings (core.autocrlf=false: upstream embeds
  JSON files byte for byte and applies its ggml patches with `git apply`),
  init the two submodules the server needs, apply our patches from
  scripts/zonos-runtime-patches/*.patch (each explained in its header),
  configure, build the two targets, then collect into -OutDir:

    zonos3-server.exe, spk-encoder-cli.exe, ggml*.dll
    msvcp140.dll, vcruntime140.dll, vcruntime140_1.dll (app-local copies of
      the Visual C++ runtime from Visual Studio's Redist folder, so the
      runtime does not depend on the redistributable being installed; the
      Universal CRT is part of Windows 10 and later)
    LICENSE-ZONOS3-Mini.txt, THIRD-PARTY-NOTICES.txt
    manifest.json (file names, sizes, SHA-256, upstream commit, backend,
      build flags, toolchain), read by cs-engine's zonos::runtime

  CPU: GGML_NATIVE=OFF (never tuned for the build machine) with
  GGML_BACKEND_DL and GGML_CPU_ALL_VARIANTS: one ggml-cpu-<level>.dll per
  x86-64 level, from plain x86-64 (SSE2) to AVX-512, and ggml loads the best
  one the processor supports when the server starts. Patch 0001 makes the
  two binaries load their backends at run time (upstream links them).

  -Backend vulkan (the default, the runtime the app ships) adds
  ggml-vulkan.dll, needing the Vulkan SDK at build time only: -VulkanSdk,
  else $env:VULKAN_SDK, else the newest C:\VulkanSDK\*. At run time it
  imports vulkan-1.dll, the loader installed with the GPU driver (not
  shipped): when that DLL is missing ggml-vulkan.dll does not load and is
  skipped, and when no device is found ggml has no GPU device; in both cases
  the server runs on the CPU. -Backend cpu builds the CPU DLLs alone.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\build-zonos-runtime.ps1
  powershell -ExecutionPolicy Bypass -File scripts\build-zonos-runtime.ps1 -Backend cpu -OutDir D:\tmp\zonos-cpu
#>
[CmdletBinding()]
param(
    [ValidateSet('cpu', 'vulkan')]
    [string]$Backend = 'vulkan',
    # Where the upstream checkout and the CMake build trees go (outside the repo).
    [string]$WorkDir = '',
    # Where the runtime is collected; emptied first. Default: the ignored
    # src-tauri/resources/zonos3-mini/<target-triple> of this repo (-Backend
    # cpu: <target-triple>-cpu).
    [string]$OutDir = '',
    [string]$VulkanSdk = '',
    [int]$Jobs = 0
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

# The upstream commit the engine speaks to (/v2/health, /v2/capabilities,
# condition_values, speaker_mode embedding, --batch): main of 2026-11-17, the
# day the macOS runtime in use was built.
$UpstreamRepo = 'https://github.com/Zyphra/ZONOS3-Mini'
$UpstreamCommit = 'a50e14117d99181ba7f28047b451ba03ba1a09a9'
$Submodules = @('servers/ggml/ggml', 'third_party/zyphra-textnorm')
$Targets = @('zonos3-server', 'spk-encoder-cli')
$Triple = 'x86_64-pc-windows-msvc'

$RepoRoot = Split-Path -Parent $PSScriptRoot
if (-not $WorkDir) { $WorkDir = Join-Path (Split-Path -Parent $RepoRoot) 'clone-studio-zonos-build' }
if (-not $OutDir) {
    $suffix = ''
    if ($Backend -ne 'vulkan') { $suffix = "-$Backend" }
    $OutDir = Join-Path $RepoRoot "src-tauri\resources\zonos3-mini\$Triple$suffix"
}
$Src = Join-Path $WorkDir 'src'
$Build = Join-Path $WorkDir "build-$Backend"
$PatchDir = Join-Path $PSScriptRoot 'zonos-runtime-patches'

function Invoke-Native {
    param([string]$Exe, [string[]]$Arguments)
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($Arguments -join ' ') failed with exit code $LASTEXITCODE" }
}

function Get-Tool([string]$Name) {
    $c = Get-Command $Name -ErrorAction SilentlyContinue
    if (-not $c) { throw "$Name is not on PATH" }
    return $c.Source
}

$git = Get-Tool 'git'
$cmake = Get-Tool 'cmake'
$null = Get-Tool 'cargo'

# --- Visual Studio: the generator and the C++ runtime to ship ---------------
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path $vswhere)) { throw 'vswhere.exe not found: install Visual Studio 2022 or later with the C++ workload' }
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -format json | ConvertFrom-Json
if (-not $vs) { throw 'no Visual Studio with the C++ x64 tools found' }
$vs = @($vs)[0]
$vsMajor = [int]($vs.installationVersion.Split('.')[0])
$generator = switch ($vsMajor) {
    17 { 'Visual Studio 17 2022' }
    18 { 'Visual Studio 18 2026' }
    default { throw "unsupported Visual Studio major version $vsMajor" }
}
$redistRoot = Join-Path $vs.installationPath 'VC\Redist\MSVC'
$crtDir = Get-ChildItem $redistRoot -Directory |
    Where-Object { $_.Name -match '^\d+\.' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Get-ChildItem (Join-Path $_.FullName 'x64') -Directory -Filter 'Microsoft.VC*.CRT' -ErrorAction SilentlyContinue } |
    Select-Object -First 1
if (-not $crtDir) { throw "no x64 Microsoft.VC*.CRT folder under $redistRoot" }
$crtDlls = @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')

# --- Vulkan SDK --------------------------------------------------------------
$vulkanArgs = @()
if ($Backend -eq 'vulkan') {
    if (-not $VulkanSdk) { $VulkanSdk = $env:VULKAN_SDK }
    if (-not $VulkanSdk) {
        $newest = Get-ChildItem 'C:\VulkanSDK' -Directory -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match '^\d+(\.\d+)+$' } |
            Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
        if ($newest) { $VulkanSdk = $newest.FullName }
    }
    if (-not $VulkanSdk -or -not (Test-Path (Join-Path $VulkanSdk 'Bin\glslc.exe'))) {
        throw 'Vulkan SDK not found: pass -VulkanSdk, set VULKAN_SDK, or install it under C:\VulkanSDK'
    }
    # For this process only (CMake's FindVulkan reads it); never system-wide.
    $env:VULKAN_SDK = $VulkanSdk
    $vulkanArgs = @('-DGGML_VULKAN=ON', "-DCMAKE_PREFIX_PATH=$VulkanSdk")
}

# --- Sources -----------------------------------------------------------------
New-Item -ItemType Directory -Force $WorkDir | Out-Null
if (-not (Test-Path (Join-Path $Src '.git'))) {
    Invoke-Native $git @('-c', 'core.autocrlf=false', 'clone', '--filter=blob:none', '--no-checkout', $UpstreamRepo, $Src)
}
Invoke-Native $git @('-C', $Src, 'config', 'core.autocrlf', 'false')
$have = & $git -C $Src rev-parse --verify --quiet "$UpstreamCommit^{commit}"
if (-not $have) { Invoke-Native $git @('-C', $Src, 'fetch', 'origin', $UpstreamCommit) }
# Discard any local change (a previous run's patches) and check out the pin.
Invoke-Native $git @('-C', $Src, '-c', 'advice.detachedHead=false', 'checkout', '--force', $UpstreamCommit)
foreach ($m in $Submodules) {
    Invoke-Native $git @('-C', $Src, '-c', 'core.autocrlf=false', 'submodule', 'update', '--init', '--force', '--depth', '1', $m)
}
$ggmlCommit = (& $git -C (Join-Path $Src 'servers/ggml/ggml') rev-parse HEAD).Trim()
$textnormCommit = (& $git -C (Join-Path $Src 'third_party/zyphra-textnorm') rev-parse HEAD).Trim()

# Our patches: line endings normalised to LF first, since a checkout with
# core.autocrlf=true may have turned them into CRLF (their .gitattributes
# asks for -text, belt and braces).
$applied = @()
if (Test-Path $PatchDir) {
    foreach ($p in (Get-ChildItem $PatchDir -Filter '*.patch' | Sort-Object Name)) {
        $tmp = Join-Path $WorkDir "lf-$($p.Name)"
        $text = [IO.File]::ReadAllText($p.FullName) -replace "`r`n", "`n"
        [IO.File]::WriteAllText($tmp, $text, (New-Object Text.UTF8Encoding($false)))
        Invoke-Native $git @('-C', $Src, 'apply', '--whitespace=nowarn', $tmp)
        $applied += $p.Name
    }
}

# --- Configure and build -----------------------------------------------------
$flags = @(
    '-DCMAKE_BUILD_TYPE=Release',
    '-DBUILD_TESTING=OFF',
    # Backends are DLLs loaded at run time (patch 0001 makes the binaries
    # load them): one ggml-cpu-<isa>.dll per x86-64 level, the best one for
    # the processor chosen when the server starts, and ggml-vulkan.dll used
    # only if it loads (vulkan-1.dll present) and finds a device.
    '-DGGML_BACKEND_DL=ON', '-DGGML_CPU_ALL_VARIANTS=ON',
    # Never tuned for the build machine (GGML_NATIVE defaults to ON).
    '-DGGML_NATIVE=OFF',
    # ggml's own thread pool rather than OpenMP: no vcomp140.dll to ship,
    # and the macOS build has no OpenMP either.
    '-DGGML_OPENMP=OFF',
    '-DGGML_CCACHE=OFF'
) + $vulkanArgs
Invoke-Native $cmake (@('-S', (Join-Path $Src 'servers/ggml'), '-B', $Build, '-G', $generator, '-A', 'x64') + $flags)
$buildArgs = @('--build', $Build, '--config', 'Release', '--target') + $Targets
if ($Jobs -gt 0) { $buildArgs += @('--parallel', "$Jobs") } else { $buildArgs += '--parallel' }
Invoke-Native $cmake $buildArgs

# --- Collect -----------------------------------------------------------------
# Emptied, except dotfiles (the repo's .gitkeep keeps the folder Tauri
# bundles present in a fresh checkout).
New-Item -ItemType Directory -Force $OutDir | Out-Null
Get-ChildItem $OutDir -Force | Where-Object { -not $_.Name.StartsWith('.') } | Remove-Item -Recurse -Force
foreach ($t in $Targets) {
    $exe = Get-ChildItem $Build -Recurse -Filter "$t.exe" | Where-Object { $_.DirectoryName -match '\\Release$' } | Select-Object -First 1
    if (-not $exe) { throw "$t.exe not found under $Build" }
    Copy-Item $exe.FullName $OutDir
}
$dlls = Get-ChildItem (Join-Path $Build 'bin\Release') -Filter 'ggml*.dll'
if (-not $dlls) { throw "no ggml DLL under $Build\bin\Release" }
$dlls | Copy-Item -Destination $OutDir
foreach ($d in $crtDlls) { Copy-Item (Join-Path $crtDir.FullName $d) $OutDir }

# Licences: upstream's MIT licence, then one notices file with every
# third-party text the two binaries carry (ggml, the vendored C/C++ code, the
# text normaliser and what it ports).
Copy-Item (Join-Path $Src 'LICENSE') (Join-Path $OutDir 'LICENSE-ZONOS3-Mini.txt')
function Get-HeaderComment([string]$Path) {
    $lines = Get-Content $Path -TotalCount 80
    $out = @()
    $inBlock = $false
    foreach ($l in $lines) {
        if ($inBlock) { $out += $l; if ($l -match '\*/') { break }; continue }
        if ($l -match '^\s*/\*') { $inBlock = $true; $out += $l; if ($l -match '\*/') { break }; continue }
        if ($l -match '^\s*//') { $out += $l; continue }
        if ($out.Count -gt 0) { break }
    }
    return ($out -join "`n")
}
$sections = New-Object System.Collections.Generic.List[string]
$sections.Add("Third-party notices for the ZONOS3-Mini runtime shipped with Clone Studio`n" +
    "Built from $UpstreamRepo at $UpstreamCommit (ggml $ggmlCommit, zyphra-textnorm $textnormCommit).")
$add = {
    param([string]$Title, [string]$Path)
    if (-not (Test-Path $Path)) { throw "licence file missing: $Path" }
    $sections.Add("==== $Title ($((Resolve-Path $Path).Path.Substring($Src.Length + 1).Replace('\', '/')))`n`n" + ([IO.File]::ReadAllText($Path) -replace "`r`n", "`n").TrimEnd())
}
& $add 'ZONOS3 NOTICE' (Join-Path $Src 'NOTICE')
foreach ($f in (Get-ChildItem (Join-Path $Src 'third_party\licenses') -File | Sort-Object Name)) { & $add $f.BaseName $f.FullName }
& $add 'ggml (MIT)' (Join-Path $Src 'servers\ggml\ggml\LICENSE')
& $add 'zyphra-textnorm' (Join-Path $Src 'third_party\zyphra-textnorm\LICENSE')
& $add 'zyphra-textnorm NOTICE' (Join-Path $Src 'third_party\zyphra-textnorm\NOTICE')
foreach ($f in (Get-ChildItem (Join-Path $Src 'third_party\zyphra-textnorm\licenses') -File | Sort-Object Name)) { & $add "zyphra-textnorm: $($f.BaseName)" $f.FullName }
foreach ($d in (Get-ChildItem (Join-Path $Src 'servers\ggml\vendor') -Directory | Sort-Object Name)) {
    $lic = Get-ChildItem $d.FullName -File | Where-Object { $_.Name -match '^(LICENSE|COPYING)' } | Select-Object -First 1
    if ($lic) { & $add "vendored $($d.Name)" $lic.FullName }
}
foreach ($h in (Get-ChildItem (Join-Path $Src 'servers\ggml\vendor') -File -Filter '*.h*' | Sort-Object Name)) {
    $sections.Add("==== vendored $($h.Name) (its header comment)`n`n" + (Get-HeaderComment $h.FullName))
}
if ($Backend -eq 'vulkan') {
    $sections.Add("==== Vulkan`n`nggml-vulkan.dll was compiled against the Vulkan headers of the LunarG Vulkan SDK " +
        "$(Split-Path -Leaf $VulkanSdk) (Apache-2.0 / MIT); it loads vulkan-1.dll, the Vulkan loader installed with the GPU driver.")
}
$utf8 = New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $OutDir 'THIRD-PARTY-NOTICES.txt'), (($sections -join "`n`n") + "`n"), $utf8)

# --- Manifest ----------------------------------------------------------------
$files = @()
foreach ($f in (Get-ChildItem $OutDir -File | Where-Object { -not $_.Name.StartsWith('.') } | Sort-Object Name)) {
    $files += [ordered]@{
        name   = $f.Name
        size   = $f.Length
        sha256 = (Get-FileHash -Algorithm SHA256 $f.FullName).Hash.ToLowerInvariant()
    }
}
$cmakeVersion = ((& $cmake --version) | Select-Object -First 1).Trim()
$rustc = ((& rustc --version) | Select-Object -First 1).Trim()
$msvc = (Get-ChildItem (Join-Path $vs.installationPath 'VC\Tools\MSVC') -Directory | Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1).Name
$manifest = [ordered]@{
    name        = 'zonos3-mini-runtime'
    upstream    = [ordered]@{ repo = $UpstreamRepo; commit = $UpstreamCommit; ggml = $ggmlCommit; textnorm = $textnormCommit }
    target      = $Triple
    backend     = $Backend
    cpu         = 'GGML_CPU_ALL_VARIANTS: ggml-cpu-<level>.dll for every x86-64 level, the best loaded at run time'
    build_flags = $flags
    patches     = $applied
    toolchain   = [ordered]@{ generator = $generator; msvc = $msvc; cmake = $cmakeVersion; rustc = $rustc; vc_runtime = $crtDir.Name }
    built_at    = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    files       = $files
}
[IO.File]::WriteAllText((Join-Path $OutDir 'manifest.json'), ($manifest | ConvertTo-Json -Depth 5), $utf8)

$total = ($files | ForEach-Object { $_.size } | Measure-Object -Sum).Sum
Write-Host "ZONOS3-Mini runtime ($Backend) collected in $OutDir"
$files | ForEach-Object { Write-Host ("  {0,-24} {1,12:N0}  {2}" -f $_.name, $_.size, $_.sha256) }
Write-Host ("  total {0:N0} bytes" -f $total)
