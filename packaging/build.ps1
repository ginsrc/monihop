# Package only the public files listed below. Never recurse into the working tree.
[CmdletBinding()]
param(
    [switch]$Offline,
    [string]$OutputDirectory,
    [switch]$WithInstaller,
    [string]$InnoCompiler
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Assert-MoniHopBinary([string]$Path) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        $reader.BaseStream.Position = 60
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw "Expected a Windows x64 executable: $Path"
        }
    } finally { $reader.Dispose() }
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($Path)
    # Inno Setup pads its fixed-width version resource strings with spaces.
    $name = ([string]$info.ProductName).TrimEnd([char]32)
    $version = ([string]$info.ProductVersion).TrimEnd([char]32)
    if ($name -cne 'MoniHop' -or $version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') {
        throw "Expected MoniHop product metadata and a stable version: $Path"
    }
    return $version
}

function Publish-MoniHopFile([string]$Path, [string]$Destination) {
    $hash = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
    if (Test-Path -LiteralPath $Destination) {
        if ((Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash -ne $hash) {
            throw "Output already exists. Choose a new -OutputDirectory to preserve $Destination."
        }
    } else {
        [IO.File]::Move($Path, $Destination)
    }
    $name = [IO.Path]::GetFileName($Destination)
    [IO.File]::WriteAllText("$Destination.sha256", "$hash  $name" + [Environment]::NewLine, [Text.Encoding]::ASCII)
    Write-Output $Destination
    Write-Output "SHA256 $hash"
}

$root = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$output = if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    Join-Path $root 'target\packages'
} else {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
}
if ($WithInstaller) {
    if ([string]::IsNullOrWhiteSpace($InnoCompiler)) {
        $InnoCompiler = (Get-Command ISCC.exe -CommandType Application | Select-Object -First 1).Source
    }
    $iscc = Get-Item -LiteralPath $InnoCompiler
    if ($iscc.PSIsContainer -or $iscc.Name -ne 'ISCC.exe') {
        throw 'Pass the full Inno Setup 7 ISCC.exe path with -InnoCompiler.'
    }
} elseif ($InnoCompiler) {
    throw 'Use -WithInstaller to build an installer.'
}
$cargo = (Get-Command cargo.exe -CommandType Application | Select-Object -First 1).Source
$arguments = @('build', '--release', '--locked', '--bin', 'monihop-rust', '--message-format=json-render-diagnostics')
if ($Offline) { $arguments += '--offline' }

Push-Location -LiteralPath $root
try {
    # Cargo emits UTF-8 JSON, independent of the PowerShell host's code page.
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $cargo
    $start.Arguments = $arguments -join ' '
    $start.WorkingDirectory = $root
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    $process = [Diagnostics.Process]::Start($start)
    try {
        $messages = $process.StandardOutput.ReadToEnd() -split '\r?\n' | Where-Object { $_ }
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw "Cargo build failed ($($process.ExitCode))." }
    } finally { $process.Dispose() }
    $events = @($messages | ForEach-Object { ConvertFrom-Json -InputObject $_ })
    $products = @($events | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'monihop-rust' -and $_.executable
    })
    if ($products.Count -ne 1) { throw 'Cargo did not return exactly one MoniHop binary.' }
    $binary = Get-Item -LiteralPath $products[0].executable
    $version = Assert-MoniHopBinary $binary.FullName
    $files = [ordered]@{ 'MoniHop.exe' = $binary.FullName }
    foreach ($name in @('LICENSE', 'THIRD-PARTY-NOTICES.txt', 'README.md', 'assets/brand/monihop-mark.png',
        'docs/public/README.md', 'docs/public/user-guide.md')) {
        $files[$name] = (Get-Item -LiteralPath (Join-Path $root $name)).FullName
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [void][IO.Directory]::CreateDirectory($output)
    $portableName = "MoniHop-$version-Windows-x64-Portable.zip"
    $installerName = "MoniHop-$version-Windows-x64-Installer.exe"
    $stage = Join-Path $output ('.monihop-' + [Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $stage
    $temp = Join-Path $stage $portableName
    try {
        $archive = [IO.Compression.ZipFile]::Open($temp, 'Create')
        try {
            foreach ($entry in $files.GetEnumerator()) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive, $entry.Value, "MoniHop/$($entry.Key)")
            }
        } finally { $archive.Dispose() }
        if ($WithInstaller) {
            $scripts = @($events | Where-Object {
                $_.reason -eq 'build-script-executed' -and $_.package_id -ceq $products[0].package_id
            })
            if ($scripts.Count -ne 1) { throw 'Cannot identify the MoniHop icon from Cargo output.' }
            [IO.File]::Copy($binary.FullName, (Join-Path $stage 'MoniHop.exe'))
            [IO.File]::Copy((Join-Path $scripts[0].out_dir 'MoniHop.ico'), (Join-Path $stage 'MoniHop.ico'))
            # Marker belongs only to the installed channel. No BOM, newline or NUL.
            [IO.File]::WriteAllBytes((Join-Path $stage 'MoniHop.install'), [Text.Encoding]::ASCII.GetBytes('MoniHop Windows x64'))
            $compilerArgs = @(
                '--no-ide-signtools',
                "--define=AppVersion=$version",
                "--define=PublishDirectory=$stage",
                "--output-dir=$stage",
                (Join-Path $PSScriptRoot 'MoniHop.iss')
            )
            & $iscc.FullName @compilerArgs
            if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed ($LASTEXITCODE)." }
            $setup = Join-Path $stage $installerName
            if ((Assert-MoniHopBinary $setup) -cne $version) {
                throw 'Installer and program versions do not match.'
            }
        }
        Publish-MoniHopFile $temp (Join-Path $output $portableName)
        if ($WithInstaller) { Publish-MoniHopFile $setup (Join-Path $output $installerName) }
    } finally {
        # Only remove named files created by this run, never a user-supplied directory tree.
        foreach ($leaf in @($portableName, $installerName, 'MoniHop.exe', 'MoniHop.ico', 'MoniHop.install')) {
            [IO.File]::Delete((Join-Path $stage $leaf))
        }
        if ([IO.Directory]::GetFileSystemEntries($stage).Length -eq 0) {
            [IO.Directory]::Delete($stage, $false)
        }
    }
} finally { Pop-Location }
