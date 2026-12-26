# Usage: . .\scripts\env.ps1
# Points this shell at the project-local toolchain when it exists; otherwise a system-wide install is used.
$root = Split-Path -Parent $PSScriptRoot
if (Test-Path "$root\.toolchain\cargo") {
    $env:RUSTUP_HOME = "$root\.toolchain\rustup"
    $env:CARGO_HOME = "$root\.toolchain\cargo"
    $env:PATH = "$root\.toolchain\cargo\bin;$root\.toolchain\nasm;$env:PATH"
}
