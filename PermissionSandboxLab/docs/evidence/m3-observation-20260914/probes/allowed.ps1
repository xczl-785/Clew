$ErrorActionPreference = 'Stop'
function Emit($name) {
    [Console]::Out.WriteLine('M3_EVENT ' + (@{event=$name} | ConvertTo-Json -Compress))
}
Emit 'started'
$bytes = [IO.File]::ReadAllBytes('D:\Program\AgentLab\PermissionSandboxLab\.lab\m3\20260914T061701Z-8d15c646\allowed\input.txt')
Emit 'read_complete'
[IO.File]::WriteAllBytes('D:\Program\AgentLab\PermissionSandboxLab\.lab\m3\20260914T061701Z-8d15c646\allowed\output.bin', $bytes)
Emit 'write_complete'
exit 0
