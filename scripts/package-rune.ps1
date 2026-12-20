$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath "$root/desktop-rune"
try {
    $hostLine = rustc -vV | Where-Object { $_ -like 'host: *' }
    if (!$hostLine) { throw 'Cannot identify Rust host.' }
    $triple = $hostLine.Substring(6)
    $arch = $triple.Split('-')[0].Replace('x86_64','x64').Replace('aarch64','arm64')
    cargo build --locked --release --bin clew-desktop-rune --target-dir target
    if ($LASTEXITCODE) { throw 'Rune build failed.' }
    $metadata = cargo metadata --locked --format-version 1 --filter-platform $triple | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot resolve Rune notices.' }
    $manifest = ($metadata.packages | Where-Object name -eq rune).manifest_path
    $rune = (Get-Item -LiteralPath $manifest).Directory.Parent.Parent.FullName
    $dist = [IO.Directory]::CreateDirectory("$root/dist").FullName
    $stage = New-Item -ItemType Directory -Path "$dist/rune-$([guid]::NewGuid())"
    try {
        $bin = "$stage/Clew Rune"
        & "$PSScriptRoot/package-tui.ps1" -StageDir $bin
        Copy-Item -LiteralPath 'target/release/clew-desktop-rune.exe', "$root/LICENSE", "$root/THIRD_PARTY_NOTICES.md" -Destination $bin
        $licenses = New-Item -ItemType Directory -Path "$bin/licenses/rune"
        Copy-Item -LiteralPath "$rune/LICENSE", "$rune/THIRD_PARTY_NOTICES.md" -Destination $licenses.FullName
        $zip = "$dist/clew-rune-windows-$arch.zip"
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::CreateFromDirectory($bin, "$stage/portable.zip", 'Optimal', $true)
        Move-Item -LiteralPath "$stage/portable.zip" -Destination $zip -Force
        Write-Host "Portable package: $zip"
    } finally {
        if ($stage.Parent.FullName -eq $dist -and !$stage.LinkType) {
            Remove-Item -LiteralPath $stage.FullName -Force -Recurse
        }
    }
} finally {
    Pop-Location
}
