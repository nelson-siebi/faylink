# Optional user-level Windows host. Requires PowerShell 7.2+ (.NET 6+).
# No service installation, elevation, TCP listener or external account.
# Trust the executable, manifest, working directory and same Windows user.
# No URL or file path is accepted from a pipe client.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Manifest,
    [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9_-]{1,100}$')][string]$PipeName,
    [string]$QueueState,
    [ValidateRange(1, 1024)][int]$MaxTasks = 4,
    [ValidateRange(1, 300)][int]$OperationSeconds = 30,
    [ValidateRange(1, 86400)][int]$IdleSeconds = 1800
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $PSVersionTable.PSVersion -lt [version]'7.2') {
    throw 'Windows with PowerShell 7.2+ is required.'
}
$limit = [TimeSpan]::FromSeconds($OperationSeconds)
$idle = [TimeSpan]::FromSeconds($IdleSeconds)

function Read-Exact([System.IO.Stream]$Stream, [int]$Count, [bool]$AllowEof = $false) {
    $buffer = [byte[]]::new($Count)
    $offset = 0
    $cts = [System.Threading.CancellationTokenSource]::new($limit)
    try {
        while ($offset -lt $Count) {
            $task = $Stream.ReadAsync($buffer, $offset, $Count - $offset, $cts.Token)
            $n = $task.WaitAsync($limit).GetAwaiter().GetResult()
            if ($n -eq 0) {
                if ($offset -eq 0 -and $AllowEof) { return $null }
                throw 'Truncated private frame.'
            }
            $offset += $n
        }
        return ,$buffer
    } finally { $cts.Dispose() }
}

function Read-Frame([System.IO.Stream]$Stream, [int]$Maximum) {
    $header = Read-Exact $Stream 4 $true
    if ($null -eq $header) { return $null }
    if ([BitConverter]::IsLittleEndian) { [Array]::Reverse($header) }
    $size = [BitConverter]::ToUInt32($header, 0)
    if ($size -eq 0 -or $size -gt $Maximum) { throw 'Invalid private frame size.' }
    return ,(Read-Exact $Stream ([int]$size))
}

function Write-Bytes([System.IO.Stream]$Stream, [byte[]]$Bytes) {
    $cts = [System.Threading.CancellationTokenSource]::new($limit)
    try {
        $Stream.WriteAsync($Bytes, 0, $Bytes.Length, $cts.Token).WaitAsync($limit).GetAwaiter().GetResult()
        $Stream.FlushAsync($cts.Token).WaitAsync($limit).GetAwaiter().GetResult()
    } finally { $cts.Dispose() }
}

function Write-Frame([System.IO.Stream]$Stream, [byte[]]$Bytes) {
    $header = [BitConverter]::GetBytes([uint32]$Bytes.Length)
    if ([BitConverter]::IsLittleEndian) { [Array]::Reverse($header) }
    Write-Bytes $Stream $header
    Write-Bytes $Stream $Bytes
}

# Deny remote/SMB logons explicitly, even if they authenticate as the owner.
# Use an explicit protected DACL: CurrentUserOnly would override this DACL.
$owner = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
$network = [System.Security.Principal.SecurityIdentifier]::new(
    [System.Security.Principal.WellKnownSidType]::NetworkSid, $null)
$security = [System.IO.Pipes.PipeSecurity]::new()
$security.SetAccessRuleProtection($true, $false)
$security.SetOwner($owner)
$security.AddAccessRule([System.IO.Pipes.PipeAccessRule]::new(
    $network, [System.IO.Pipes.PipeAccessRights]::FullControl,
    [System.Security.AccessControl.AccessControlType]::Deny))
$security.AddAccessRule([System.IO.Pipes.PipeAccessRule]::new(
    $owner, [System.IO.Pipes.PipeAccessRights]::FullControl,
    [System.Security.AccessControl.AccessControlType]::Allow))
$pipe = [System.IO.Pipes.NamedPipeServerStreamAcl]::Create(
    $PipeName, [System.IO.Pipes.PipeDirection]::InOut, 1,
    [System.IO.Pipes.PipeTransmissionMode]::Byte,
    [System.IO.Pipes.PipeOptions]::Asynchronous, 16384, 16384, $security,
    [System.IO.HandleInheritability]::None, [System.IO.Pipes.PipeAccessRights]0)

$child = $null
$fatal = $false
$token = [byte[]]::new(32)
try {
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($token)
    $info = [System.Diagnostics.ProcessStartInfo]::new()
    $info.FileName = (Resolve-Path -LiteralPath $Executable).ProviderPath
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.CreateNoWindow = $true
    $info.ArgumentList.Add('--max-tasks')
    $info.ArgumentList.Add([string]$MaxTasks)
    if ($QueueState) {
        $info.ArgumentList.Add('--queue-state')
        $info.ArgumentList.Add([IO.Path]::GetFullPath($QueueState))
    }
    $info.ArgumentList.Add('--control-stdio')
    $info.ArgumentList.Add((Resolve-Path -LiteralPath $Manifest).ProviderPath)
    $child = [System.Diagnostics.Process]::Start($info)
    if ($null -eq $child) { throw 'Could not start control child.' }
    $inputStream = $child.StandardInput.BaseStream
    $outputStream = $child.StandardOutput.BaseStream
    Write-Bytes $inputStream $token
    while (-not $child.HasExited) {
        $waitCts = [System.Threading.CancellationTokenSource]::new($idle)
        try {
            $pipe.WaitForConnectionAsync($waitCts.Token).GetAwaiter().GetResult()
        } catch {
            if ($waitCts.IsCancellationRequested) { break }
            throw
        } finally { $waitCts.Dispose() }
        try {
            # Same-user local clients receive the fresh in-memory capability.
            try { Write-Bytes $pipe $token } catch { continue }
            while ($pipe.IsConnected) {
                try { $frame = Read-Frame $pipe 16384 } catch { break }
                if ($null -eq $frame) { break }
                # Child errors are fatal; never reuse an ambiguous child stream.
                Write-Frame $inputStream $frame
                $response = Read-Frame $outputStream 262144
                if ($null -eq $response) { throw 'Control child closed.' }
                # A client may disappear after a committed mutation. The child
                # response has been drained, so the next client can reconcile.
                try { Write-Frame $pipe $response } catch { break }
            }
        } finally {
            $pipe.Disconnect()
        }
    }
} catch {
    $fatal = $true
    throw
} finally {
    $pipe.Dispose()
    [Array]::Clear($token, 0, $token.Length)
    if ($null -ne $child) {
        try {
            if (-not $child.HasExited) {
                if ($fatal) { $child.Kill() } else { $child.StandardInput.Close() }
                if (-not $child.WaitForExit($OperationSeconds * 1000)) {
                    $child.Kill()
                    $child.WaitForExit(5000) | Out-Null
                }
            }
        } finally { $child.Dispose() }
    }
}
