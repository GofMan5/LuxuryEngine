# Generates samples/gltf-walk-project/assets/walk.bin: the skinned swing
# triangle with its one-channel clip (see walk.gltf for the layout).
# Layout (little endian): positions 3×3 f32 · normals 3×3 f32 · uvs 3×2 f32 ·
# indices 3×u16 · joints 3×u8×4 · pad 2 · weights 3×f32×4 · IBM 1×16 f32 ·
# times 2 f32 · rotations 2×4 f32.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'samples\gltf-walk-project\assets\walk.bin'
$bytes = New-Object System.Collections.Generic.List[byte]
function F32([float[]]$v) { foreach ($x in $v) { $bytes.AddRange([BitConverter]::GetBytes([float]$x)) } }
function U16([int[]]$v) { foreach ($x in $v) { $bytes.AddRange([BitConverter]::GetBytes([uint16]$x)) } }
function U8([int[]]$v) { foreach ($x in $v) { $bytes.Add([byte]$x) } }
$h = [math]::Sqrt(0.5)
F32 @(0,0,0, 1,0,0, 0,1,0)
F32 @(0,0,1, 0,0,1, 0,0,1)
F32 @(0,0, 1,0, 0,1)
U16 @(0,1,2)
U8 @(0,0,0,0, 0,0,0,0, 0,0,0,0)
U8 @(0,0)
F32 @(1,0,0,0, 1,0,0,0, 1,0,0,0)
F32 @(1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1)
F32 @(0,1)
F32 @(0,0,0,1, 0,$h,0,$h)
[System.IO.File]::WriteAllBytes($out, $bytes.ToArray())
"walk.bin: $($bytes.Count) bytes"
