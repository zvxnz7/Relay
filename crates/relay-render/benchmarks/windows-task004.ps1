param(
    [string]$Executable = (Join-Path $PSScriptRoot '../../../target/release/relay-render-demo.exe'),
    [int]$Source = 1,
    [int]$Destination = 0,
    [ValidateRange(1, 10)][int]$Duration = 3,
    [string]$OutputDirectory = './relay-benchmark-results',
    [switch]$SkipGpuStats
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Executable -PathType Leaf)) {
    throw "Build relay-render in release mode or supply -Executable."
}
if ($Source -eq $Destination) {
    throw 'Select different physical source and destination monitors.'
}

$run = Join-Path $OutputDirectory ([DateTime]::UtcNow.ToString('yyyyMMddTHHmmssfffZ'))
New-Item -ItemType Directory -Path $OutputDirectory -Force -ErrorAction Stop | Out-Null
New-Item -ItemType Directory -Path $run -ErrorAction Stop | Out-Null
$cases = @(
    @(1920, 1080, 60, 'h264_amf', 'gpu', 12000000),
    @(1920, 1080, 120, 'h264_amf', 'gpu', 16000000),
    @(2560, 1440, 60, 'h264_amf', 'gpu', 20000000),
    @(2560, 1440, 120, 'h264_amf', 'gpu', 26000000),
    @(3840, 2160, 60, 'h264_amf', 'gpu', 35000000),
    @(1920, 1080, 60, 'h264_nvenc', 'cpu', 12000000),
    @(2560, 1440, 60, 'h264_nvenc', 'cpu', 20000000)
)
foreach ($case in $cases) {
    $width, $height, $fps, $encoder, $path, $bitrate = $case
    $name = "$encoder-$width-$fps"
    $report = Join-Path $run "$name.txt"
    $arguments = @(
        '--source', "$Source", '--destination', "$Destination",
        '--animate-source', '--mode', 'fullscreen', '--width', "$width",
        '--height', "$height", '--fps', "$fps", '--bitrate', "$bitrate",
        '--encoder', $encoder, '--path', $path, '--decoder', 'd3d11va',
        '--duration', "$Duration", '--overlay', '--report', $report
    )
    if (-not $SkipGpuStats) { $arguments += '--gpu-stats' }
    Write-Output "Running $name"
    & $Executable @arguments
    if ($LASTEXITCODE -ne 0) { throw "$name exited with code $LASTEXITCODE" }
}
Write-Output "Reports written to $run"
