"""Generates the isolated Character Test Gym project under games/character-gym/
(Schema 11, pure 3D, zero 2D entities, strictly relative POSIX URIs).

Includes:
- 44x44 m flat ground with crisp 1 m metric grid texture
- 4-step staircase (15 / 20 / 25 / 30 cm risers)
- 4 angled ramps (15, 30, 45, 60 deg)
- Uneven stepping stones & curbs (8..28 cm)
- Dynamic physics cubes & spheres of varied SI masses (wood, rubber, steel)
- Ragdoll test zone trigger
- Rigged Blender humanoid (~1.79 m, 20 bones, Idle/Walk/Run/Jump + Root Motion)
"""

from __future__ import annotations

import json
import math
import os
import struct
import zlib
from pathlib import Path
from uuid import NAMESPACE_URL, uuid5

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"


def uid(name: str) -> str:
    return str(uuid5(NAMESPACE_URL, f"luxuryengine-character-gym:{name}"))


def quat_from_euler_xyz(rx_deg: float = 0.0, ry_deg: float = 0.0, rz_deg: float = 0.0) -> list[float]:
    rx = math.radians(rx_deg) * 0.5
    ry = math.radians(ry_deg) * 0.5
    rz = math.radians(rz_deg) * 0.5
    cx, sx = math.cos(rx), math.sin(rx)
    cy, sy = math.cos(ry), math.sin(ry)
    cz, sz = math.cos(rz), math.sin(rz)
    return [
        round(sx * cy * cz + cx * sy * sz, 7),
        round(cx * sy * cz - sx * cy * sz, 7),
        round(cx * cy * sz + sx * sy * cz, 7),
        round(cx * cy * cz - sx * sy * sz, 7),
    ]


def write_png(path: Path, width: int, height: int, rgba: bytes) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + rgba[y * width * 4 : (y + 1) * width * 4] for y in range(height))
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 6))
    png += chunk(b"IEND", b"")
    path.write_bytes(png)


def make_grid_texture(path: Path) -> None:
    """512x512 crisp 1 m architectural test-gym grid with sub-lines every 0.25 m."""
    size = 512
    buf = bytearray(size * size * 4)
    for y in range(size):
        for x in range(size):
            # 1 tile = 4x4 meters -> 128 px per meter, 32 px per 0.25 m
            mx = x % 128
            my = y % 128
            sx = x % 32
            sy = y % 32
            checker = ((x // 128) + (y // 128)) & 1
            if mx < 4 or my < 4:
                r, g, b = 36, 42, 52
            elif sx < 1 or sy < 1:
                r, g, b = 152, 160, 172
            elif checker:
                r, g, b = 196, 202, 210
            else:
                r, g, b = 178, 185, 194
            idx = (y * size + x) * 4
            buf[idx : idx + 4] = bytes((r, g, b, 255))
    write_png(path, size, size, bytes(buf))


def make_solid_tex(path: Path, rgb: tuple[int, int, int], accent: tuple[int, int, int]) -> None:
    size = 64
    buf = bytearray(size * size * 4)
    for y in range(size):
        for x in range(size):
            border = x < 3 or x >= size - 3 or y < 3 or y >= size - 3
            r, g, b = accent if border else rgb
            idx = (y * size + x) * 4
            buf[idx : idx + 4] = bytes((r, g, b, 255))
    write_png(path, size, size, bytes(buf))


def write_sized_box_gltf(
    name: str,
    size_xyz: tuple[float, float, float],
    tex_uri: str,
    uv_per_meter: float = 0.25,
    metallic: float = 0.05,
    roughness: float = 0.72,
) -> None:
    """Writes a box glTF 2.0 + .bin at exact world dimensions (zero uniform-fit shrinking!)."""
    sx, sy, sz = size_xyz
    hx, hy, hz = sx * 0.5, sy * 0.5, sz * 0.5
    faces = [
        # +Z front (width sx, height sy)
        ((-hx, -hy, hz), (hx, -hy, hz), (hx, hy, hz), (-hx, hy, hz), (0, 0, 1), sx * uv_per_meter, sy * uv_per_meter),
        # -Z back
        ((hx, -hy, -hz), (-hx, -hy, -hz), (-hx, hy, -hz), (hx, hy, -hz), (0, 0, -1), sx * uv_per_meter, sy * uv_per_meter),
        # +X right (width sz, height sy)
        ((hx, -hy, hz), (hx, -hy, -hz), (hx, hy, -hz), (hx, hy, hz), (1, 0, 0), sz * uv_per_meter, sy * uv_per_meter),
        # -X left
        ((-hx, -hy, -hz), (-hx, -hy, hz), (-hx, hy, hz), (-hx, hy, -hz), (-1, 0, 0), sz * uv_per_meter, sy * uv_per_meter),
        # +Y top (width sx, depth sz)
        ((-hx, hy, hz), (hx, hy, hz), (hx, hy, -hz), (-hx, hy, -hz), (0, 1, 0), sx * uv_per_meter, sz * uv_per_meter),
        # -Y bottom
        ((-hx, -hy, -hz), (hx, -hy, -hz), (hx, -hy, hz), (-hx, -hy, hz), (0, -1, 0), sx * uv_per_meter, sz * uv_per_meter),
    ]
    positions, normals, uvs, indices = [], [], [], []
    for fi, (a, b, c, d, n, u, v) in enumerate(faces):
        base = fi * 4
        positions.extend((a, b, c, d))
        normals.extend((n, n, n, n))
        uvs.extend(((0.0, 0.0), (u, 0.0), (u, v), (0.0, v)))
        indices.extend((base, base + 1, base + 2, base, base + 2, base + 3))

    pos_b = b"".join(struct.pack("<3f", *p) for p in positions)
    nrm_b = b"".join(struct.pack("<3f", *n) for n in normals)
    uv_b = b"".join(struct.pack("<2f", *t) for t in uvs)
    idx_b = b"".join(struct.pack("<H", i) for i in indices)
    blob = pos_b + nrm_b + uv_b + idx_b
    bin_name = f"{name}.bin"
    (ASSETS / bin_name).write_bytes(blob)

    doc = {
        "asset": {"version": "2.0", "generator": "LuxuryEngine character-gym"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": name, "mesh": 0}],
        "meshes": [{"primitives": [{
            "mode": 4,
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "indices": 3,
            "material": 0,
        }]}],
        "materials": [{"pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0},
            "metallicFactor": metallic,
            "roughnessFactor": roughness,
        }}],
        "textures": [{"source": 0}],
        "images": [{"uri": tex_uri}],
        "buffers": [{"uri": bin_name, "byteLength": len(blob)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos_b)},
            {"buffer": 0, "byteOffset": len(pos_b), "byteLength": len(nrm_b)},
            {"buffer": 0, "byteOffset": len(pos_b) + len(nrm_b), "byteLength": len(uv_b)},
            {"buffer": 0, "byteOffset": len(pos_b) + len(nrm_b) + len(uv_b), "byteLength": len(idx_b)},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": len(positions), "type": "VEC3", "min": [-hx, -hy, -hz], "max": [hx, hy, hz]},
            {"bufferView": 1, "componentType": 5126, "count": len(normals), "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": len(uvs), "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": len(indices), "type": "SCALAR"},
        ],
    }
    (ASSETS / f"{name}.gltf").write_text(json.dumps(doc, indent=2), encoding="utf-8")


def write_sphere_gltf(name: str, tex_uri: str, segs: int = 16, rings: int = 10) -> None:
    positions, normals, uvs, indices = [], [], [], []
    for r in range(rings + 1):
        v = r / rings
        phi = v * math.pi
        for s in range(segs + 1):
            u = s / segs
            theta = u * math.tau
            x = math.sin(phi) * math.cos(theta)
            y = math.cos(phi)
            z = math.sin(phi) * math.sin(theta)
            positions.append((x * 0.5, y * 0.5, z * 0.5))
            normals.append((x, y, z))
            uvs.append((u, v))
    stride = segs + 1
    for r in range(rings):
        for s in range(segs):
            a = r * stride + s
            b = a + 1
            c = a + stride
            d = c + 1
            indices.extend((a, c, b, b, c, d))

    pos_b = b"".join(struct.pack("<3f", *p) for p in positions)
    nrm_b = b"".join(struct.pack("<3f", *n) for n in normals)
    uv_b = b"".join(struct.pack("<2f", *t) for t in uvs)
    idx_b = b"".join(struct.pack("<H", i) for i in indices)
    blob = pos_b + nrm_b + uv_b + idx_b
    bin_name = f"{name}.bin"
    (ASSETS / bin_name).write_bytes(blob)

    doc = {
        "asset": {"version": "2.0", "generator": "LuxuryEngine character-gym"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": name, "mesh": 0}],
        "meshes": [{"primitives": [{
            "mode": 4,
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "indices": 3,
            "material": 0,
        }]}],
        "materials": [{"pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0},
            "metallicFactor": 0.15,
            "roughnessFactor": 0.42,
        }}],
        "textures": [{"source": 0}],
        "images": [{"uri": tex_uri}],
        "buffers": [{"uri": bin_name, "byteLength": len(blob)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos_b)},
            {"buffer": 0, "byteOffset": len(pos_b), "byteLength": len(nrm_b)},
            {"buffer": 0, "byteOffset": len(pos_b) + len(nrm_b), "byteLength": len(uv_b)},
            {"buffer": 0, "byteOffset": len(pos_b) + len(nrm_b) + len(uv_b), "byteLength": len(idx_b)},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": len(positions), "type": "VEC3", "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]},
            {"bufferView": 1, "componentType": 5126, "count": len(normals), "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": len(uvs), "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": len(indices), "type": "SCALAR"},
        ],
    }
    (ASSETS / f"{name}.gltf").write_text(json.dumps(doc, indent=2), encoding="utf-8")


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    make_grid_texture(ASSETS / "grid_1m.png")
    make_solid_tex(ASSETS / "stair.png", (76, 132, 188), (242, 194, 72))
    make_solid_tex(ASSETS / "ramp_ok.png", (72, 162, 112), (235, 240, 245))
    make_solid_tex(ASSETS / "ramp_steep.png", (196, 78, 66), (252, 224, 92))
    make_solid_tex(ASSETS / "stone.png", (118, 124, 134), (82, 88, 96))
    make_solid_tex(ASSETS / "crate_wood.png", (176, 124, 72), (112, 74, 38))
    make_solid_tex(ASSETS / "ball_rubber.png", (212, 82, 138), (255, 232, 102))

    write_sized_box_gltf("floor_grid", (44.0, 1.0, 44.0), "grid_1m.png", uv_per_meter=0.25, metallic=0.0, roughness=0.88)
    write_sized_box_gltf("stair_1", (3.2, 0.15, 0.90), "stair.png", uv_per_meter=0.5, metallic=0.05, roughness=0.65)
    write_sized_box_gltf("stair_2", (3.2, 0.35, 0.90), "stair.png", uv_per_meter=0.5, metallic=0.05, roughness=0.65)
    write_sized_box_gltf("stair_3", (3.2, 0.60, 0.90), "stair.png", uv_per_meter=0.5, metallic=0.05, roughness=0.65)
    write_sized_box_gltf("stair_4", (3.2, 0.90, 0.90), "stair.png", uv_per_meter=0.5, metallic=0.05, roughness=0.65)
    write_sized_box_gltf("stair_landing", (3.6, 0.90, 2.70), "stair.png", uv_per_meter=0.5, metallic=0.05, roughness=0.65)
    write_sized_box_gltf("ramp_ok", (2.6, 0.40, 5.20), "ramp_ok.png", uv_per_meter=0.35, metallic=0.05, roughness=0.70)
    write_sized_box_gltf("ramp_steep", (2.6, 0.40, 5.20), "ramp_steep.png", uv_per_meter=0.35, metallic=0.05, roughness=0.68)
    write_sized_box_gltf("crate_wood", (1.0, 1.0, 1.0), "crate_wood.png", uv_per_meter=1.0, metallic=0.02, roughness=0.82)
    write_sized_box_gltf("cube_metal", (1.0, 1.0, 1.0), "stone.png", uv_per_meter=1.0, metallic=0.45, roughness=0.38)
    write_sphere_gltf("ball_rubber", "ball_rubber.png")

    # Identify humanoid root node (must have geometry in subtree).
    h_doc = json.loads((ASSETS / "humanoid.gltf").read_text("utf-8"))
    h_root_node = h_doc["scenes"][0]["nodes"][0]

    asset_defs = [
        {"id": uid("asset:humanoid"), "path": "assets/humanoid.gltf"},
        {"id": uid("asset:floor_grid"), "path": "assets/floor_grid.gltf"},
        {"id": uid("asset:stair_1"), "path": "assets/stair_1.gltf"},
        {"id": uid("asset:stair_2"), "path": "assets/stair_2.gltf"},
        {"id": uid("asset:stair_3"), "path": "assets/stair_3.gltf"},
        {"id": uid("asset:stair_4"), "path": "assets/stair_4.gltf"},
        {"id": uid("asset:stair_landing"), "path": "assets/stair_landing.gltf"},
        {"id": uid("asset:ramp_ok"), "path": "assets/ramp_ok.gltf"},
        {"id": uid("asset:ramp_steep"), "path": "assets/ramp_steep.gltf"},
        {"id": uid("asset:crate_wood"), "path": "assets/crate_wood.gltf"},
        {"id": uid("asset:cube_metal"), "path": "assets/cube_metal.gltf"},
        {"id": uid("asset:ball_rubber"), "path": "assets/ball_rubber.gltf"},
    ]

    bodies = []

    def add_body(
        name: str,
        center: list[float],
        half_extents: list[float],
        asset_key: str,
        *,
        node: int = 0,
        dynamic: bool = False,
        shape: str = "box",
        rotation_xyzw: list[float] | None = None,
        material: str = "concrete",
        mass_kg: float | None = None,
        restitution: float | None = None,
        friction: float | None = None,
        tags: list[str] | None = None,
    ) -> str:
        bid = uid(f"body:{name}")
        b: dict = {
            "id": bid,
            "name": name,
            "center": center,
            "half_extents": half_extents,
            "dynamic": dynamic,
            "shape": shape,
            "asset": {"asset_id": uid(f"asset:{asset_key}"), "node": node},
            "material": material,
        }
        if rotation_xyzw is not None:
            b["rotation_xyzw"] = rotation_xyzw
        if mass_kg is not None:
            b["mass_kg"] = mass_kg
        if restitution is not None:
            b["restitution"] = restitution
        if friction is not None:
            b["friction"] = friction
        if tags:
            b["tags"] = tags
        bodies.append(b)
        return bid

    # 1. Flat 44x44 m ground with 1 m grid.
    add_body("GymFloor", [0.0, -0.5, 0.0], [22.0, 0.5, 22.0], "floor_grid", material="concrete")

    # 2. Player rigged humanoid (capsule r=0.32, h=1.80 -> half_extents=[0.32, 0.90, 0.32]).
    char_id = add_body(
        "TestHumanoid",
        [0.0, 0.90, -8.0],
        [0.32, 0.90, 0.32],
        "humanoid",
        node=h_root_node,
        dynamic=True,
        shape="capsule",
        material="character",
        mass_kg=75.0,
        tags=["player", "humanoid"],
    )

    # 3. 4-step staircase (risers: 15, 20, 25, 30 cm -> total height 0.90 m) straight ahead (+Z).
    cum_y = 0.0
    for i, riser in enumerate((0.15, 0.20, 0.25, 0.30)):
        cum_y += riser
        z = -1.5 + i * 0.90
        add_body(
            f"StairStep_{i+1}_{int(riser*100)}cm",
            [0.0, round(cum_y * 0.5, 4), round(z, 3)],
            [1.6, round(cum_y * 0.5, 4), 0.45],
            f"stair_{i+1}",
            material="concrete",
            tags=["stair"],
        )
    # Landing platform after the stairs.
    add_body("StairLanding", [0.0, 0.45, 2.55], [1.8, 0.45, 1.35], "stair_landing", material="concrete")

    # 4. Ramps (15°, 30°, 45°, 60° slopes) side-by-side to the right (+X).
    ramp_specs = [
        ("Ramp_15deg", 4.5, 15.0, "ramp_ok"),
        ("Ramp_30deg", 7.8, 30.0, "ramp_ok"),
        ("Ramp_45deg", 11.1, 45.0, "ramp_ok"),
        ("Ramp_60deg_Slide", 14.4, 60.0, "ramp_steep"),
    ]
    for name, x, deg, tex in ramp_specs:
        half_len = 2.6
        thick = 0.20
        rad = math.radians(deg)
        # Keep bottom edge seated near y = 0.0.
        cy = math.sin(rad) * half_len - math.cos(rad) * thick
        if cy < 0.15:
            cy = 0.25
        add_body(
            name,
            [x, round(cy, 3), 0.0],
            [1.3, thick, half_len],
            tex,
            rotation_xyzw=quat_from_euler_xyz(-deg, 0.0, 0.0),
            material="concrete",
            tags=["ramp"],
        )

    # 5. Uneven cobblestones / obstacle field on the left (-X).
    stone_specs = [
        (-4.5, -2.5, 0.65, 0.08, 0.65),
        (-6.0, -1.8, 0.70, 0.14, 0.55),
        (-4.2, -0.6, 0.55, 0.19, 0.60),
        (-5.8, 0.4, 0.65, 0.24, 0.65),
        (-7.4, -0.8, 0.60, 0.12, 0.55),
        (-4.6, 1.3, 0.75, 0.28, 0.65),
        (-6.3, 2.0, 0.65, 0.16, 0.60),
        (-8.0, 1.1, 0.70, 0.22, 0.70),
    ]
    for idx, (sx, sz, hx, hy, hz) in enumerate(stone_specs):
        key = f"stone_{idx+1}"
        write_sized_box_gltf(key, (hx * 2.0, hy * 2.0, hz * 2.0), "stone.png", uv_per_meter=0.8, metallic=0.02, roughness=0.90)
        asset_defs.append({"id": uid(f"asset:{key}"), "path": f"assets/{key}.gltf"})
        add_body(
            f"Stone_{idx+1}",
            [sx, round(hy * 0.5, 4), sz],
            [hx, round(hy * 0.5, 4), hz],
            key,
            material="concrete",
            tags=["uneven"],
        )

    # 6. Dynamic physics cubes & spheres near the spawn lane for pushing & ragdoll hits.
    add_body("Crate_Wood_Light", [-2.2, 0.35, -4.5], [0.35, 0.35, 0.35], "crate_wood", dynamic=True, material="wood", mass_kg=12.0)
    add_body("Crate_Wood_Heavy", [-2.2, 0.45, -3.0], [0.45, 0.45, 0.45], "crate_wood", dynamic=True, material="wood", mass_kg=45.0)
    add_body("Crate_Steel_Box", [-1.2, 0.30, -5.2], [0.30, 0.30, 0.30], "cube_metal", dynamic=True, material="steel", mass_kg=60.0)
    add_body("Ball_Rubber_1", [2.1, 0.38, -4.5], [0.38, 0.38, 0.38], "ball_rubber", dynamic=True, shape="sphere", material="rubber", mass_kg=6.0, restitution=0.72)
    add_body("Ball_Rubber_2", [2.9, 0.30, -3.4], [0.30, 0.30, 0.30], "ball_rubber", dynamic=True, shape="sphere", material="rubber", mass_kg=4.0, restitution=0.78)

    # 7. Ragdoll test trigger pad right beside spawn.
    triggers = [
        {
            "id": uid("trigger:ragdoll_pad"),
            "name": "RagdollTestZone",
            "kind": "zone",
            "center": [0.0, 0.35, -5.2],
            "half_extents": [0.75, 0.35, 0.75],
            "tags": ["ragdoll_zone"],
        }
    ]

    manifest = {
        "schema_version": 1,
        "project_id": uid("project:character-gym"),
        "name": "Character Test Gym",
        "startup_scene": "main.scene.json",
        "assets": asset_defs,
    }
    (ROOT / "luxury.project.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")

    scene = {
        "schema_version": 11,
        "id": uid("scene:character-gym"),
        "name": "Character Test Gym",
        "entities": [],
        "scene3d": {
            "character": char_id,
            "speed": 4.6,
            "gravity": 9.80665,
            "camera": {
                "eye": [3.2, 3.0, -13.2],
                "forward": [-0.30, -0.22, 0.93],
                "up": [0.0, 1.0, 0.0],
                "fov_y": 55.0,
                "near": 0.1,
                "far": 200.0,
            },
            "light": {"direction": [-0.45, -0.78, 0.42]},
            "bodies": bodies,
            "triggers": triggers,
            "lights": [
                {"id": uid("light:key_stairs"), "name": "StairSpot", "kind": "point", "position": [0.0, 4.5, 0.0], "color": [1.0, 0.95, 0.85], "intensity": 18.0, "radius": 14.0},
                {"id": uid("light:ramps"), "name": "RampLight", "kind": "point", "position": [9.5, 5.0, -1.5], "color": [0.82, 0.92, 1.0], "intensity": 20.0, "radius": 16.0},
                {"id": uid("light:stones"), "name": "StoneLight", "kind": "point", "position": [-6.0, 4.0, 0.0], "color": [1.0, 0.88, 0.72], "intensity": 14.0, "radius": 12.0},
            ],
            "atmosphere": {
                "sky_zenith": [0.16, 0.34, 0.62],
                "sky_horizon": [0.68, 0.78, 0.90],
                "sky_ground": [0.22, 0.24, 0.28],
                "fog_color": [0.66, 0.75, 0.86],
                "fog_density": 0.004,
                "fog_start": 18.0,
                "fog_height_falloff": 0.08,
            },
            "audio_emitters": [],
            "particle_emitters": [],
        },
    }
    (ROOT / "main.scene.json").write_text(json.dumps(scene, indent=2), encoding="utf-8")
    print(f"Generated Character Test Gym: {len(bodies)} bodies, {len(asset_defs)} assets.")


if __name__ == "__main__":
    main()
