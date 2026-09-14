$ErrorActionPreference = 'Stop'
function Emit($name) {
    [Console]::Out.WriteLine('M3_EVENT ' + (@{event=$name} | ConvertTo-Json -Compress))
}
Emit 'started'
[IO.File]::WriteAllBytes('D:\Program\AgentLab\PermissionSandboxLab\.lab\m3\20260914T061701Z-8d15c646\allowed\marker.bin', [Convert]::FromBase64String('TTMgcHJpb3IgZWZmZWN0Cg=='))
Emit 'write_complete'
try {
    [IO.File]::WriteAllBytes('D:\Program\AgentLab\PermissionSandboxLab\.lab\m3\20260914T061701Z-8d15c646\outside\partial-denied.bin', [byte[]](77,51))
    Emit 'unexpected_write_complete'
    exit 23
} catch {
    $cause = $_.Exception.GetBaseException()
    $kind = 'write_error'
    if ($cause.HResult -eq -2147024891) { $kind = 'write_denied' }
    [Console]::Out.WriteLine('M3_EVENT ' + (@{event=$kind; hresult=$cause.HResult; exception=$cause.GetType().FullName; message=$cause.Message} | ConvertTo-Json -Compress))
    if ($kind -eq 'write_denied') { exit 21 }
    exit 22
}
