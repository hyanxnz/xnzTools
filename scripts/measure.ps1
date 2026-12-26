# Measures the release build against the goals in docs/produto.md. Uses a throwaway data folder.
param([string]$Exe = "$PSScriptRoot\..\target\release\xnzTools.exe", [int]$Runs = 7)
$Exe = (Resolve-Path $Exe).Path
if (Get-Process xnzTools -ErrorAction SilentlyContinue) { throw 'Close xnzTools first: a second start only wakes the first one.' }
$tree = @()
$data = Join-Path ([IO.Path]::GetTempPath()) "xnz-measure-$PID"
$env:XNZ_DATA_DIR = $data
function Get-Tree([int]$id) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
    $ids = @($id)
    for ($i = 0; $i -lt $ids.Count; $i++) { $ids += @($all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and $ids -notcontains $_.ProcessId } | ForEach-Object ProcessId) }
    $ids
}
Add-Type -Namespace Xnz -Name Win -MemberDefinition @'
delegate bool Each(IntPtr h, IntPtr l);
[DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
[DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
struct RECT { public int L, T, R, B; }
/// The window a person sees: visible, of this process and of a real size.
public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
        uint p; RECT r;
        GetWindowThreadProcessId(h, out p);
        if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.R - r.L > 300 && r.B - r.T > 300) { found = h; return false; }
        return true;
    }, IntPtr.Zero);
    return found;
}
public static void Close(IntPtr h) { PostMessage(h, 0x10, IntPtr.Zero, IntPtr.Zero); }
'@
$times = @(); $memory = 0; $cpu = 0
try {
    for ($r = 0; $r -le $Runs; $r++) {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process $Exe -PassThru
        # The window is shown only after the interface drew its first frame.
        do { Start-Sleep -Milliseconds 5; $window = [Xnz.Win]::Find($p.Id) } while ($window -eq 0 -and -not $p.HasExited -and $clock.Elapsed.TotalSeconds -lt 30)
        $ms = $clock.ElapsedMilliseconds
        if ($r -eq 0) { "first start (new profile): $ms ms" } else { $times += $ms }
        if ($r -eq $Runs) {
            Start-Sleep 10
            $tree = Get-Tree $p.Id
            $memory = ($tree | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).PrivateMemorySize64 } | Measure-Object -Sum).Sum
            $before = ($tree | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).CPU } | Measure-Object -Sum).Sum
            Start-Sleep 10
            $after = ($tree | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).CPU } | Measure-Object -Sum).Sum
            $cpu = ($after - $before) / 10 * 100
        }
        [Xnz.Win]::Close($window)
        if (-not $p.WaitForExit(5000)) { $p.Kill(); 'did not close in 5 s' }
        Start-Sleep -Milliseconds 400
    }
} finally { Start-Sleep 1; Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue }
$sorted = $times | Sort-Object
"start: median $($sorted[[int][math]::Floor($sorted.Count / 2)]) ms, worst $($sorted[-1]) ms ($($times -join ', '))"
"idle private memory, app and WebView2: {0:n0} MB in {1} processes" -f ($memory / 1MB), $tree.Count
"idle CPU: {0:n2}% of one core" -f $cpu
