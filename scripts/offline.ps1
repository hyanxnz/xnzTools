# Proves the app is silent: opens it with an empty profile and lists every connection that it or its
# browser processes make to another computer. Exits with 1 if there is any.
param([string]$Exe = "$PSScriptRoot\..\target\release\xnzTools.exe", [int]$Seconds = 30)
$old = $env:XNZ_DATA_DIR
$data = Join-Path ([IO.Path]::GetTempPath()) "xnz-offline-$PID"
$env:XNZ_DATA_DIR = $data
$seen = [ordered]@{}
$most = 0
$local = '0.0.0.0', '::', '127.0.0.1', '::1'
$app = Start-Process (Resolve-Path $Exe) -PassThru
try {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
        $ids = @($app.Id)
        for ($i = 0; $i -lt $ids.Count; $i++) { $ids += @($all | Where-Object ParentProcessId -EQ $ids[$i] | ForEach-Object ProcessId) }
        $most = [math]::Max($most, $ids.Count)
        Get-NetTCPConnection -ErrorAction SilentlyContinue |
            Where-Object { $ids -contains $_.OwningProcess -and $_.RemoteAddress -notin $local } |
            ForEach-Object { $seen["$($_.RemoteAddress):$($_.RemotePort)"] = [int]$clock.Elapsed.TotalSeconds }
        Start-Sleep -Milliseconds 200
    }
} finally {
    if (-not $app.HasExited) { Stop-Process -Id $app.Id }
    $env:XNZ_DATA_DIR = $old
    Start-Sleep 2
    Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
}
if ($most -lt 3) { Write-Host "only $most processes: the window never opened"; exit 1 }
foreach ($k in $seen.Keys) { Write-Host "connected to $k after $($seen[$k]) s" }
if ($seen.Count) { exit 1 }
Write-Host "no outside connection in $Seconds s ($most processes watched)"
exit 0
