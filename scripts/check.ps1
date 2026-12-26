# Everything that must pass before a release. Same steps as CI.
#   .\scripts\check.ps1            all
#   .\scripts\check.ps1 -Fast      skips the Rust tests
param([switch]$Fast)
. "$PSScriptRoot\env.ps1"
$root = Split-Path -Parent $PSScriptRoot
$failed = @()
function Step($name, $dir, [scriptblock]$run) {
    Write-Host "== $name" -ForegroundColor Cyan
    Push-Location (Join-Path $root $dir)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    & $run
    $ok = $LASTEXITCODE -eq 0
    Pop-Location
    if (-not $ok) { $script:failed += $name }
    Write-Host ("   {0} in {1:n0} s" -f $(if ($ok) { 'ok' } else { 'FAILED' }), $clock.Elapsed.TotalSeconds)
}
Step 'format' '.' { cargo fmt --all --check }
Step 'interface: types' 'apps/desktop' { npx tsc --noEmit }
Step 'interface: lint' 'apps/desktop' { npx biome check . }
Step 'interface: tests' 'apps/desktop' { npx vitest run }
Step 'interface: build' 'apps/desktop' { npm run build --silent }
Step 'licences' '.' { node scripts/licenses.mjs --check }
Step 'clippy' '.' { cargo clippy --workspace --all-targets -- -D warnings }
if (-not $Fast) { Step 'tests' '.' { cargo test --workspace } }
Step 'catalogue is current' '.' {
    $new = (cargo run -q -p xnz-cli -- --lang pt catalog --markdown | Out-String).Replace("`r`n", "`n").TrimEnd()
    $old = [IO.File]::ReadAllText("$root\docs\catalogo.md").Replace("`r`n", "`n").TrimEnd()
    $global:LASTEXITCODE = [int]($new -cne $old)
}
if ($failed) { Write-Host "Failed: $($failed -join ', ')" -ForegroundColor Red; exit 1 }
Write-Host 'All good.' -ForegroundColor Green
