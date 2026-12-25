param(
    [switch]$BuildOnly,
    [switch]$Release,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$PassThroughArgs
)

$ErrorActionPreference = "Stop"
$RootDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $RootDir

$profileArgs = @()
$bundlerArgs = @("--output", "$RootDir\target\bundle", "--web-dir", "$RootDir\web")
if ($Release) {
    $profileArgs += "--release"
    $bundlerArgs += "--release"
}

Write-Host "[1/3] Building Vue 3 + Element Plus frontend (web-src -> web)..."
$WebSrcDir = Join-Path $RootDir "web-src"
if ((Test-Path $WebSrcDir) -and (Get-Command pnpm -ErrorAction SilentlyContinue)) {
    Push-Location $WebSrcDir
    try {
        $env:CI = "1"
        pnpm build
    } finally {
        Pop-Location
    }
}

Write-Host "[2/3] Building and bundling webmcp-browser for Windows..."
cargo run -p webmcp-bundler -- @bundlerArgs

$ExePath = Join-Path $RootDir "target\bundle\webmcp-browser\webmcp-browser.exe"
if (-not (Test-Path $ExePath)) {
    $ExePath = Join-Path $RootDir "target\bundle\webmcp-browser.exe"
}

Write-Host "[3/3] Bundle ready: $ExePath"
if ($BuildOnly) {
    exit 0
}

Write-Host "Launching WebMCP Browser..."
& $ExePath @PassThroughArgs
