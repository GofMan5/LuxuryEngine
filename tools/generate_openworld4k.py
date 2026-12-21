#!/usr/bin/env python3
"""Procedural openworld4k (4x4 km, Schema 11) AAA stress-benchmark project generator."""

import argparse
import json
import math
import os


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate a 4x4 km Schema 11 openworld4k project")
    parser.add_argument("--out", required=True, help="Target directory for openworld4k project")
    args = parser.parse_args()

    out_dir = os.path.abspath(args.out)
    scenes_dir = os.path.join(out_dir, "scenes")
    os.makedirs(scenes_dir, exist_ok=True)

    size = 129
    cell_m = 4096.0 / (size - 1)
    height_scale_m = 64.0
    heights_u16 = []
    splats = []
    holes = []
    for gz in range(size):
        for gx in range(size):
            wx = -2048.0 + gx * cell_m
            wz = -2048.0 + gz * cell_m
            ridge = 14.0 * math.sin(wx * 0.0025) * math.cos(wz * 0.0025) + 4.5 * math.sin((wx + wz) * 0.006)
            local_m = max(0.0, min(height_scale_m, ridge + 10.0))
            heights_u16.append(int(round((local_m / height_scale_m) * 65535.0)))

            rock = min(1.0, max(0.0, (ridge - 8.0) / 8.0))
            sand = min(1.0, max(0.0, (1.5 - ridge) / 3.0))
            grass = max(0.0, 1.0 - rock - sand)
            g8 = int(round(grass * 255.0))
            r8 = int(round(rock * 255.0))
            s8 = max(0, 255 - g8 - r8)
            splats.append([g8, r8, s8, 0, 0, 0, 0, 0])

            # Place a deterministic cave entrance cutout near (256, 256).
            is_cave = (abs(wx - 256.0) < 40.0) and (abs(wz - 256.0) < 40.0)
            holes.append(255 if is_cave else 0)

    hero_id = "00000000-0000-4000-8000-000000000001"
    bodies = [
        {
            "id": hero_id,
            "name": "PlayerSpawnCapsule",
            "half_extents": [0.4, 0.9, 0.4],
            "center": [0.0, 12.0, 0.0],
            "dynamic": True,
            "shape": "capsule",
        }
    ]
    for idx in range(32):
        angle = (idx / 32.0) * math.tau
        rad = 140.0 + (idx % 4) * 320.0
        bx = round(math.cos(angle) * rad, 2)
        bz = round(math.sin(angle) * rad, 2)
        uid_hex = f"00000000-0000-4000-8000-{idx + 2:012x}"
        bodies.append(
            {
                "id": uid_hex,
                "name": f"OutpostStructure_{idx}",
                "half_extents": [4.0, 2.5, 4.0],
                "center": [bx, 6.0, bz],
                "dynamic": False,
                "material": "concrete",
            }
        )

    lights = []
    for idx in range(16):
        angle = (idx / 16.0) * math.tau
        lx = round(math.cos(angle) * 200.0, 2)
        lz = round(math.sin(angle) * 200.0, 2)
        uid_hex = f"00000000-0000-4000-9000-{idx + 1:012x}"
        lights.append(
            {
                "id": uid_hex,
                "name": f"Campfire_{idx}",
                "kind": "point",
                "position": [lx, 4.0, lz],
                "color": [1.0, 0.58, 0.22],
                "intensity": 6.5,
                "radius": 28.0,
            }
        )

    scene_doc = {
        "schema_version": 11,
        "id": "00000000-0000-4000-b000-000000000001",
        "name": "OpenWorld4K",
        "entities": [],
        "scene3d": {
            "character": hero_id,
            "speed": 6.0,
            "gravity": 9.80665,
            "light": {"direction": [0.42, 0.82, 0.38]},
            "bodies": bodies,
            "triggers": [],
            "lights": lights,
            "atmosphere": {
                "sky_zenith": [0.10, 0.28, 0.64],
                "sky_horizon": [0.56, 0.72, 0.90],
                "sky_ground": [0.11, 0.12, 0.14],
                "fog_color": [0.54, 0.68, 0.85],
                "fog_density": 0.0025,
                "fog_start": 45.0,
                "fog_height_falloff": 0.015,
            },
            "world_origin": {"world_offset_m": [0.0, 0.0, 0.0], "shift_threshold_m": 512.0},
            "terrain": {
                "id": "00000000-0000-4000-a000-000000000002",
                "name": "OpenWorldHeightfield",
                "origin": [-2048.0, -10.0, -2048.0],
                "grid_width": size,
                "grid_depth": size,
                "cell_size_m": cell_m,
                "height_scale_m": height_scale_m,
                "heights_u16": heights_u16,
                "splat_weights": splats,
                "hole_mask": holes,
                "layers": [
                    {"name": "Grass", "albedo": [0.18, 0.36, 0.12], "roughness": 0.88},
                    {"name": "Rock", "albedo": [0.36, 0.35, 0.33], "roughness": 0.78},
                    {"name": "Sand", "albedo": [0.76, 0.68, 0.48], "roughness": 0.92},
                ],
            },
            "waters": [
                {
                    "id": "00000000-0000-4000-a000-000000000001",
                    "name": "CoastalOcean",
                    "is_ocean": True,
                    "level_y": -1.0,
                    "center_xz": [0.0, 0.0],
                    "half_extents_xz": [2048.0, 2048.0],
                    "absorption": [0.45, 0.12, 0.08],
                    "deep_color": [0.02, 0.08, 0.16],
                    "shallow_color": [0.08, 0.32, 0.38],
                    "wave_amplitude": 0.35,
                    "wave_wavelength": 18.0,
                    "wave_speed": 2.4,
                    "foam_depth_m": 0.65,
                }
            ],
        },
    }

    proj_doc = {
        "schema_version": 1,
        "project_id": "00000000-0000-4000-b000-000000000002",
        "name": "OpenWorld4K",
        "startup_scene": "scenes/openworld4k.scene.json",
        "assets": [],
    }

    with open(os.path.join(scenes_dir, "openworld4k.scene.json"), "w", encoding="utf-8") as f:
        json.dump(scene_doc, f)
    with open(os.path.join(out_dir, "luxury.project.json"), "w", encoding="utf-8") as f:
        json.dump(proj_doc, f, indent=2)

    print(f"Generated openworld4k (4096x4096m, {size}x{size} terrain, {len(bodies)} bodies) at {out_dir}")


if __name__ == "__main__":
    main()
