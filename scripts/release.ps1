# Builds the installer, the portable zip, the command line and their hashes into artifacts\.
# Publishes nothing.
. "$PSScriptRoot\env.ps1"
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content "$root\apps\desktop\package.json" -Raw | ConvertFrom-Json).version
$out = "$root\artifacts"
$stage = "$root\target\stage"
function Invoke-Native([scriptblock]$run) {
    & $run
    if ($LASTEXITCODE -ne 0) { throw "failed: $run" }
}
if ((Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value -ne $version) {
    throw 'Cargo.toml and package.json disagree on the version'
}
Push-Location $root
try {
    Invoke-Native { node scripts/licenses.mjs }
    Push-Location apps\desktop
    try { Invoke-Native { npx tauri build } } finally { Pop-Location }
    Invoke-Native { cargo build --release -p xnz-cli }
    foreach ($exe in 'xnzTools.exe', 'xnz.exe') {
        $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$root\target\release\$exe"))
        if ($text -match '(?i)(vcruntime|msvcp)140[_0-9]*\.dll') { throw "$exe needs $($Matches[0]), which a new Windows doesn't have" }
    }

    foreach ($d in $out, $stage) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
    New-Item -ItemType Directory "$stage\portable", "$stage\cli", $out | Out-Null
    foreach ($d in 'portable', 'cli') { Copy-Item LICENSE, THIRD_PARTY_LICENSES.txt "$stage\$d" }
    Copy-Item target\release\xnzTools.exe "$stage\portable"
    'Keep this file next to xnzTools.exe: it makes the app store its data in the "data" folder here.' |
        Out-File "$stage\portable\portable.txt" -Encoding ascii
    Copy-Item target\release\xnz.exe "$stage\cli"

    Copy-Item "target\release\bundle\nsis\xnzTools_${version}_x64-setup.exe" $out
    Compress-Archive "$stage\portable\*" "$out\xnzTools_${version}_x64-portable.zip"
    Compress-Archive "$stage\cli\*" "$out\xnz_${version}_x64.zip"
    $lines = Get-ChildItem $out -File | Sort-Object Name | ForEach-Object {
        '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
    }
    [IO.File]::WriteAllText("$out\SHA256SUMS.txt", ($lines -join "`n") + "`n")
    Get-ChildItem $out -File | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } }
} finally { Pop-Location }
