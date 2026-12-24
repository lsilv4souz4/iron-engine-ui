# Writes a small dump (the stack of every thread) of each running program that
# was built in this project's target folder, for a step that stopped answering.
#
#   powershell -File tools/dump-hung.ps1 -Folder <where> [-Target <target folder>]
#
# A dump opens in WinDbg or Visual Studio, or reads as text with
# `minidump-stackwalk` and the .pdb next to the program.
param(
    [Parameter(Mandatory)] [string] $Folder,
    [string] $Target
)
$ErrorActionPreference = 'Stop'
if (-not $Target) { $Target = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) '..\target' }
$Target = (Resolve-Path $Target).Path
New-Item -ItemType Directory -Force $Folder | Out-Null
Add-Type -Namespace Iron -Name Dump -MemberDefinition @'
[DllImport("dbghelp.dll", SetLastError = true)]
public static extern bool MiniDumpWriteDump(System.IntPtr process, int id, System.IntPtr file,
    int kind, System.IntPtr a, System.IntPtr b, System.IntPtr c);
'@
# 0x1000 adds the times and start of each thread; 0x20 the loaded modules' ends.
$kind = 0x1000 -bor 0x20
foreach ($p in Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($Target + '\', 'OrdinalIgnoreCase') }) {
    # The program that runs the checks is not what stopped.
    if ($p.Path -match '\\iron-checks\\') { continue }
    $path = Join-Path $Folder ('{0}-{1}.dmp' -f $p.ProcessName, $p.Id)
    $file = [IO.File]::Create($path)
    try {
        $ok = [Iron.Dump]::MiniDumpWriteDump($p.Handle, $p.Id, $file.SafeFileHandle.DangerousGetHandle(),
            $kind, [IntPtr]::Zero, [IntPtr]::Zero, [IntPtr]::Zero)
    } finally { $file.Close() }
    if ($ok) { "$path ($($p.Threads.Count) threads, $([int]$p.TotalProcessorTime.TotalSeconds) s of processor)" }
    else { Remove-Item $path; "no dump of $($p.ProcessName) $($p.Id)" }
}
