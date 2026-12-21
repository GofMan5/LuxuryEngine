# Runs the 3D engine test, video-capture (.avi), and frame-time statistics suite
# (avg, 1% low, 0.1% low, min, max, p50, p95, p99, stddev) across Vulkan / DX12.
[CmdletBinding()]
param(
    [ValidateSet('vulkan', 'dx12', 'both')][string]$Backend = 'both',
    [string]$OutputDirectory,
    [double]$FramesScale = 1.0,
    [switch]$NoVideo,
    [switch]$PolygonOnly,
    [switch]$IncludeExtraGpuSuites
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $toolchainBin = if ($env:USERPROFILE) { Join-Path $env:USERPROFILE '.rustup\toolchains\1.99.0-x86_64-pc-windows-msvc\bin' } else { '' }
    if ($toolchainBin -and (Test-Path -LiteralPath $toolchainBin) -and ($env:Path -notlike "*$toolchainBin*")) {
        $env:Path = "$toolchainBin;$env:Path"
    }

    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    if (-not $OutputDirectory) {
        $OutputDirectory = Join-Path $root "captures\suite3d-$stamp"
    }
    $outFull = [IO.Path]::GetFullPath($OutputDirectory)
    $null = New-Item -ItemType Directory -Path $outFull -Force

    if ($FramesScale -le 0.0) { throw "FramesScale must be positive, got $FramesScale" }
    $env:LUXURY_SUITE_FRAMES_SCALE = "$FramesScale"

    if ($NoVideo) {
        Remove-Item Env:LUXURY_CAPTURE_DIR -ErrorAction SilentlyContinue
    } else {
        $env:LUXURY_CAPTURE_DIR = $outFull
    }

    Write-Host '=== Running CPU 3D regression & stats tests ==='
    & cargo test --offline --locked -p luxury-core -p luxury-render
    if ($LASTEXITCODE -ne 0) { throw "Core/render CPU tests failed with exit code $LASTEXITCODE" }
    & cargo test --offline --locked -p luxury-player --test polygon3d_gpu --test suite3d_gpu
    if ($LASTEXITCODE -ne 0) { throw "Player 3D CPU tests failed with exit code $LASTEXITCODE" }

    $backends = if ($Backend -eq 'both') { @('vulkan', 'dx12') } else { @($Backend) }
    foreach ($b in $backends) {
        $env:LUXURY_TEST_BACKEND = $b
        Write-Host "=== Running Polygon3D GPU + Video + Benchmark Suite ($b) ==="
        & cargo test --offline --locked -p luxury-player --test polygon3d_gpu -- --ignored --test-threads=1 --nocapture
        if ($LASTEXITCODE -ne 0) { throw "polygon3d_gpu failed on backend $b (exit $LASTEXITCODE)" }

        if (-not $PolygonOnly) {
            Write-Host "=== Running Core 3D Engine GPU Suite ($b) ==="
            & cargo test --offline --locked -p luxury-player --test suite3d_gpu -- --ignored --test-threads=1 --nocapture
            if ($LASTEXITCODE -ne 0) { throw "suite3d_gpu failed on backend $b (exit $LASTEXITCODE)" }
        }

        if ($IncludeExtraGpuSuites) {
            Write-Host "=== Running extra 3D GPU suites ($b) ==="
            & cargo test --offline --locked -p luxury-player --test scene3d_mesh_playable_gpu -- --ignored --test-threads=1
            if ($LASTEXITCODE -ne 0) { throw "scene3d_mesh_playable_gpu failed on $b" }
            & cargo test --offline --locked -p luxury-editor egui_wgpu_renders -- --ignored --test-threads=1
            if ($LASTEXITCODE -ne 0) { throw "luxury-editor GPU tests failed on $b" }
            if ($b -eq "vulkan") {
                & cargo test --offline --locked -p luxury-editor --test mcp_write_stdio -- --ignored --test-threads=1
                if ($LASTEXITCODE -ne 0) { throw "luxury-editor mcp_write_stdio test failed" }
            }
        }
    }

    Remove-Item Env:LUXURY_TEST_BACKEND -ErrorAction SilentlyContinue
    Remove-Item Env:LUXURY_CAPTURE_DIR -ErrorAction SilentlyContinue
    Remove-Item Env:LUXURY_SUITE_FRAMES_SCALE -ErrorAction SilentlyContinue

    if (-not $NoVideo) {
        $jsonFiles = @(Get-ChildItem -LiteralPath $outFull -Recurse -Filter '*.json' | Sort-Object FullName)
        $records = @($jsonFiles | ForEach-Object { Get-Content -LiteralPath $_.FullName -Raw | ConvertFrom-Json })

        $utf8 = [Text.UTF8Encoding]::new($false)
        $mdLines = New-Object 'System.Collections.Generic.List[string]'
        $mdLines.Add("# LuxuryEngine 3D Engine Test, Video & Performance Report")
        $mdLines.Add("")
        $mdLines.Add("- Generated: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')")
        $mdLines.Add("- Backends: $($backends -join ', ')")
        $mdLines.Add("- Scenarios recorded: $($records.Count)")
        $mdLines.Add("- Output directory: ``$outFull``")
        $mdLines.Add("")
        $mdLines.Add("## Steady-State Frame Statistics (warmup frames 0..2 excluded from steady aggregates)")
        $mdLines.Add("")
        $mdLines.Add("| Backend | Scenario | Res | Frames | Avg ms | Avg FPS | 1% Low FPS | Worst 1% ms | 0.1% Low FPS | Min ms | Max ms (All) | P95 ms | P99 ms | StdDev ms | CPU avg | GPU avg | Video (.avi) |")
        $mdLines.Add("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")

        foreach ($r in $records) {
            $s = $r.stats_steady
            $sa = $r.stats_all
            $vidRel = if ($r.video_file) { "$($r.backend)/$($r.video_file)" } else { "" }
            $vidMb = if ($r.video_bytes -gt 0) { [math]::Round($r.video_bytes / 1MB, 2) } else { 0 }
            $vidCell = if ($vidRel) { "[$($r.video_file)]($vidRel) ($vidMb MiB)" } else { "none" }
            $mdLines.Add(
                "| $($r.backend) | $($r.scenario) | $($r.width)x$($r.height) | $($r.frames) | " +
                "$('{0:F2}' -f $s.avg_ms) | $('{0:F1}' -f $s.fps_avg) | **$('{0:F1}' -f $s.fps_1pct_low)** | " +
                "$('{0:F2}' -f $s.worst_1pct_ms) | $('{0:F1}' -f $s.fps_0_1pct_low) | $('{0:F2}' -f $s.min_ms) | " +
                "$('{0:F2}' -f $sa.max_ms) | $('{0:F2}' -f $s.p95_ms) | $('{0:F2}' -f $s.p99_ms) | " +
                "$('{0:F2}' -f $s.stddev_ms) | $('{0:F2}' -f $r.cpu_stats.avg_ms) | $('{0:F2}' -f $r.gpu_stats.avg_ms) | $vidCell |"
            )
        }

        $mdPath = Join-Path $outFull 'report.md'
        [IO.File]::WriteAllText($mdPath, ($mdLines -join "`r`n") + "`r`n", $utf8)

        $recordsJson = ConvertTo-Json -InputObject @($records) -Depth 6 -Compress
        $html = @"
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>LuxuryEngine 3D Suite Report</title>
<style>
  :root { --bg:#0d1117; --card:#161b22; --border:#30363d; --fg:#e6edf3; --muted:#8b949e; --accent:#58a6ff; --good:#3fb950; --warn:#d29922; }
  body { margin:0; padding:24px; font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif; background:var(--bg); color:var(--fg); }
  h1,h2 { margin-top:0; }
  .meta { color:var(--muted); margin-bottom:20px; font-size:14px; }
  table { width:100%; border-collapse:collapse; margin-bottom:28px; font-size:13px; background:var(--card); border:1px solid var(--border); }
  th,td { padding:8px 10px; border-bottom:1px solid var(--border); text-align:right; }
  th:first-child,td:first-child,th:nth-child(2),td:nth-child(2),th:last-child,td:last-child { text-align:left; }
  th { background:#1f242c; color:var(--muted); font-weight:600; }
  a { color:var(--accent); text-decoration:none; }
  a:hover { text-decoration:underline; }
  .grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(460px,1fr)); gap:16px; }
  .card { background:var(--card); border:1px solid var(--border); border-radius:8px; padding:14px; }
  .card-title { font-weight:600; margin-bottom:6px; display:flex; justify-content:space-between; }
  .pill { font-size:11px; padding:2px 8px; border-radius:999px; background:#21262d; color:var(--accent); text-transform:uppercase; }
  .kpis { display:flex; gap:14px; flex-wrap:wrap; font-size:12px; color:var(--muted); margin-bottom:10px; }
  .kpis b { color:var(--fg); }
  canvas { width:100%; height:130px; background:#090d13; border-radius:4px; display:block; }
</style>
</head>
<body>
<h1>LuxuryEngine 3D Test, Video &amp; Performance Dashboard</h1>
<div class="meta">Generated: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz') | Runs: $($records.Count) | Capture Dir: $outFull</div>
<table id="summary"><thead><tr>
  <th>Backend</th><th>Scenario</th><th>Res</th><th>Frames</th><th>Avg ms</th><th>Avg FPS</th>
  <th>1% Low FPS</th><th>Worst 1% ms</th><th>0.1% Low FPS</th><th>Min ms</th><th>Max ms (All)</th>
  <th>P95 ms</th><th>P99 ms</th><th>StdDev</th><th>Video</th>
</tr></thead><tbody></tbody></table>
<h2>Frame-Time Timelines (ms)</h2>
<div class="grid" id="charts"></div>
<script>
const data = $recordsJson;
const tbody = document.querySelector('#summary tbody');
const charts = document.querySelector('#charts');
for (const r of data) {
  const s = r.stats_steady, sa = r.stats_all;
  const vid = r.video_file ? '<a href="' + r.backend + '/' + r.video_file + '">' + r.video_file + '</a> (' + (r.video_bytes / 1048576).toFixed(2) + ' MiB)' : 'none';
  const tr = document.createElement('tr');
  tr.innerHTML = '<td>' + r.backend + '</td><td>' + r.scenario + '</td><td>' + r.width + 'x' + r.height + '</td><td>' + r.frames + '</td>' +
    '<td>' + s.avg_ms.toFixed(2) + '</td><td>' + s.fps_avg.toFixed(1) + '</td><td><b>' + s.fps_1pct_low.toFixed(1) + '</b></td>' +
    '<td>' + s.worst_1pct_ms.toFixed(2) + '</td><td>' + s.fps_0_1pct_low.toFixed(1) + '</td><td>' + s.min_ms.toFixed(2) + '</td>' +
    '<td>' + sa.max_ms.toFixed(2) + '</td><td>' + s.p95_ms.toFixed(2) + '</td><td>' + s.p99_ms.toFixed(2) + '</td>' +
    '<td>' + s.stddev_ms.toFixed(2) + '</td><td>' + vid + '</td>';
  tbody.appendChild(tr);

  const card = document.createElement('div');
  card.className = 'card';
  card.innerHTML = '<div class="card-title"><span>' + r.scenario + '</span><span class="pill">' + r.backend + '</span></div>' +
    '<div class="kpis"><span>AVG: <b>' + s.fps_avg.toFixed(1) + ' FPS</b> (' + s.avg_ms.toFixed(2) + ' ms)</span>' +
    '<span>1% Low: <b>' + s.fps_1pct_low.toFixed(1) + ' FPS</b></span>' +
    '<span>Max(all): <b>' + sa.max_ms.toFixed(2) + ' ms</b></span>' +
    '<span>Meshes: <b>' + r.mesh_draws + '</b></span></div><canvas width="520" height="130"></canvas>';
  charts.appendChild(card);
  const cv = card.querySelector('canvas'), ctx = cv.getContext('2d');
  const arr = r.frame_times_ms || [];
  if (arr.length > 1) {
    const maxV = Math.max(...arr, 16.7);
    ctx.strokeStyle = '#30363d'; ctx.beginPath();
    const y16 = 120 - (16.7 / maxV) * 110; ctx.moveTo(0, y16); ctx.lineTo(520, y16); ctx.stroke();
    ctx.strokeStyle = '#58a6ff'; ctx.lineWidth = 1.5; ctx.beginPath();
    arr.forEach((v, idx) => {
      const x = (idx / (arr.length - 1)) * 520;
      const y = 120 - (v / maxV) * 110;
      idx === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y);
    });
    ctx.stroke();
  }
}
</script>
</body></html>
"@
        $htmlPath = Join-Path $outFull 'report.html'
        [IO.File]::WriteAllText($htmlPath, $html, $utf8)

        $capBytes = (Get-ChildItem -LiteralPath $outFull -Recurse -File | Measure-Object -Property Length -Sum).Sum
        Write-Host ""
        Write-Host "=== 3D Suite Report Written ==="
        Write-Host "Markdown: $mdPath"
        Write-Host "HTML Dashboard: $htmlPath"
        Write-Host ("Capture size: {0:N3} GiB ({1} bytes) - {2}" -f ($capBytes / 1GB), $capBytes, $outFull)
    }

    & (Join-Path $PSScriptRoot 'build.ps1') -Action report
} finally {
    Pop-Location
}
