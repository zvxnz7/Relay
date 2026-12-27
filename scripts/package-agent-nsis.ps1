param(
    [Parameter(Mandatory = $true)][string]$AgentBinary,
    [Parameter(Mandatory = $true)][string]$OutputDirectory,
    [string]$MakeNsis = "makensis"
)

$ErrorActionPreference = "Stop"
$binary = (Resolve-Path -LiteralPath $AgentBinary).Path
$versionOutput = & $binary --version
if ($LASTEXITCODE -ne 0 -or $versionOutput -notmatch '^relay-agent (\d+\.\d+\.\d+)$') {
    throw "Could not read the agent's release version."
}
$version = $Matches[1]
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$output = Join-Path (Resolve-Path -LiteralPath $OutputDirectory).Path "Relay-Agent-$version-x64-Setup.exe"
$source = Join-Path $PSScriptRoot "..\packaging\windows\relay-agent.nsi"
& $MakeNsis "/DRELAY_AGENT_BIN=$binary" "/DRELAY_OUTPUT=$output" "/DRELAY_VERSION=$version" $source
if ($LASTEXITCODE -ne 0) { throw "NSIS packaging failed with exit code $LASTEXITCODE." }
Write-Output $output
