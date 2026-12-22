# Character Test Gym (`games/character-gym/`)

Interactive playground for the LuxuryEngine baseline AAA character stack:

- **Rigged Humanoid (`assets/humanoid.gltf`):** Generated headlessly in **Blender 5.3.1** (`1.79 m`, `20` bones, `4` animations: `Idle`, `Walk`, `Run`, `Jump`, real forward Root Motion on `Walk`/`Run`, strict relative POSIX URI `humanoid.bin`, `0` bad skin weights, `BoneMat3x4` SSBO skinning).
- **Obstacle Course (`Schema 11`, pure 3D, `24` bodies, `20` assets):**
  - `44 × 44 m` floor with crisp `1 m` metric grid (`0.25 m` subdivisions)
  - 4-step staircase (`15 / 20 / 25 / 30 cm` risers + landing)
  - 4 angled ramps (`15°`, `30°`, `45°`, `60°`)
  - Uneven stepping stones (`8..28 cm`)
  - Dynamic SI physics crates & spheres (`wood`, `steel`, `rubber`)

## Controls

| Key | Action |
|---|---|
| `WASD` | Camera-relative movement |
| `Mouse Drag` / `Wheel` | TPS Orbit camera / zoom |
| `Shift` | Sprint |
| `Space` | Jump |
| `I` | Toggle **2-Bone Analytic Foot IK** `OFF / ON` |
| `T` | Toggle **Kinematic ↔ Dynamic Ragdoll** |
| `G` | Toggle **Debug Gizmos** (foot rays, hits, normals, knees, root motion, capsule bounds) |
| `R` | Full clean reset |
| `F1` / `F3` / `F6` / `F9` | Profiler / bounds / Day-Night / Perfetto trace |
| `Esc` | Pause menu |

## Launch

```powershell
.\target\release\luxury-player.exe --project games\character-gym
```

Or double-click `Play_Character_Gym.bat`.

## Regenerate Assets & Scene

```powershell
& "C:\Program Files (x86)\Steam\steamapps\common\Blender\blender.exe" --background --python games\character-gym\tools\build_humanoid_blender.py -- --out games\character-gym\assets
python games\character-gym\tools\build_gym_scene.py
```
