#!/usr/bin/env python3
"""Builds Quiet Bay Beacon's luxury.project.json, main.scene.json (Schema 11),
and story.json from a single deterministic island heightfield & layout."""
from __future__ import annotations

import json
import math
import uuid
from pathlib import Path
from typing import Dict, List, Tuple

GAME_DIR = Path(__file__).resolve().parent.parent
ASSETS_DIR = GAME_DIR / "assets"

NS = uuid.UUID("7a4f2d10-8c3b-4e92-b015-99d1c2e3f4a5")


def uid(tag: str) -> str:
    return str(uuid.uuid5(NS, tag))


def quat_y(deg: float) -> List[float]:
    r = math.radians(deg) * 0.5
    return [0.0, round(math.sin(r), 6), 0.0, round(math.cos(r), 6)]


def quat_euler_xyz(rx: float, ry: float, rz: float) -> List[float]:
    cx, sx = math.cos(math.radians(rx) * 0.5), math.sin(math.radians(rx) * 0.5)
    cy, sy = math.cos(math.radians(ry) * 0.5), math.sin(math.radians(ry) * 0.5)
    cz, sz = math.cos(math.radians(rz) * 0.5), math.sin(math.radians(rz) * 0.5)
    return [
        round(sx * cy * cz + cx * sy * sz, 6),
        round(cx * sy * cz - sx * cy * sz, 6),
        round(cx * cy * sz + sx * sy * cz, 6),
        round(cx * cy * cz - sx * sy * sz, 6),
    ]


# ---------------------------------------------------------------------------
# Deterministic Island Heightfield (Schema 11 TerrainDocument)
# ---------------------------------------------------------------------------
GRID_W = 65
GRID_D = 65
CELL_M = 2.0
ORIGIN_X = -64.0
ORIGIN_Y = -3.5
ORIGIN_Z = -64.0
HEIGHT_SCALE = 14.0

# Landmark XZ centers (meters)
POS_CABIN = (9.5, 13.0)
POS_BOATHOUSE = (-15.0, 8.0)
POS_ARCH = (16.5, -4.5)
POS_TOWER = (-13.0, -14.5)
POS_LIGHTHOUSE = (0.0, -17.0)


def _gauss(x: float, z: float, cx: float, cz: float, rx: float, rz: float) -> float:
    dx = (x - cx) / rx
    dz = (z - cz) / rz
    return math.exp(-(dx * dx + dz * dz))


def _dist_seg(px: float, pz: float, ax: float, az: float, bx: float, bz: float) -> float:
    vx, vz = bx - ax, bz - az
    wx, wz = px - ax, pz - az
    l2 = vx * vx + vz * vz
    t = 0.0 if l2 <= 1e-8 else max(0.0, min(1.0, (wx * vx + wz * vz) / l2))
    qx, qz = ax + t * vx, az + t * vz
    return math.hypot(px - qx, pz - qz)


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    t = max(0.0, min(1.0, (x - edge0) / (edge1 - edge0)))
    return t * t * (3.0 - 2.0 * t)


def raw_height(x: float, z: float) -> float:
    """World Y in meters (ocean level = 0.0)."""
    # Main oval island body stretched slightly north for lighthouse headland
    r_main = math.hypot(x / 28.0, (z + 2.0) / 31.0)
    island = (1.0 - smoothstep(0.68, 1.18, r_main)) * 5.2

    # Raised gentle northern summit under lighthouse (walkable slope!)
    summit = 4.6 * _gauss(x, z, POS_LIGHTHOUSE[0], POS_LIGHTHOUSE[1], 16.0, 15.0)
    # Western watchtower knoll
    west_knoll = 3.0 * _gauss(x, z, POS_TOWER[0], POS_TOWER[1], 12.0, 12.0)
    # Eastern arch bluff
    east_bluff = 2.0 * _gauss(x, z, POS_ARCH[0], POS_ARCH[1], 12.0, 11.0)
    # Soft organic coastal noise
    ripple = 0.28 * math.sin(x * 0.17 + 0.4) * math.cos(z * 0.15 - 0.3)

    h = -3.1 + island + summit + west_knoll + east_bluff + ripple

    # Carve sheltered southern harbor bay under pier (z > 20)
    if z > 17.5:
        bay = smoothstep(17.5, 24.5, z) * _gauss(x, z, 0.0, 27.0, 18.0, 14.0)
        h = h * (1.0 - bay * 0.72) - 1.2 * bay

    # Gently flatten landmark pads for crisp grounded buildings
    pads = [
        (POS_CABIN[0], POS_CABIN[1], 5.8, 2.2),
        (POS_BOATHOUSE[0], POS_BOATHOUSE[1], 6.4, 1.55),
        (POS_ARCH[0], POS_ARCH[1], 6.2, 3.05),
        (POS_TOWER[0], POS_TOWER[1], 5.5, 4.75),
        (POS_LIGHTHOUSE[0], POS_LIGHTHOUSE[1], 6.8, 6.15),
    ]
    for cx, cz, rad, target_y in pads:
        d = math.hypot(x - cx, z - cz)
        w = 1.0 - smoothstep(rad * 0.55, rad * 1.35, d)
        h = h * (1.0 - w) + target_y * w

    # Slight beach landing ramp where pier meets shore (0, 18.5)
    d_ramp = math.hypot(x / 4.2, (z - 18.5) / 4.0)
    w_ramp = 1.0 - smoothstep(0.35, 1.15, d_ramp)
    h = h * (1.0 - w_ramp) + 0.92 * w_ramp

    return max(ORIGIN_Y + 0.05, min(ORIGIN_Y + HEIGHT_SCALE - 0.05, h))


# Precompute discrete grid so our CPU height lookup matches HeightfieldCollider exactly!
HEIGHTS_U16: List[int] = []
SPLAT_WEIGHTS: List[List[int]] = []

PATH_SEGMENTS = [
    (0.0, 19.0, 4.0, 13.5),
    (4.0, 13.5, POS_CABIN[0] - 2.0, POS_CABIN[1] - 3.5),
    (4.0, 13.5, -6.0, 8.5),
    (-6.0, 8.5, POS_BOATHOUSE[0] + 2.5, POS_BOATHOUSE[1] - 2.0),
    (4.0, 13.5, 7.5, 2.0),
    (7.5, 2.0, POS_ARCH[0], POS_ARCH[1] + 2.0),
    (7.5, 2.0, 0.0, -7.5),
    (-6.0, 8.5, -9.0, -4.0),
    (-9.0, -4.0, POS_TOWER[0] + 1.5, POS_TOWER[1] + 3.0),
    (-9.0, -4.0, 0.0, -7.5),
    (0.0, -7.5, 0.0, POS_LIGHTHOUSE[1] + 4.8),
]


def _min_path_dist(x: float, z: float) -> float:
    return min(_dist_seg(x, z, *seg) for seg in PATH_SEGMENTS)


for iz in range(GRID_D):
    wz = ORIGIN_Z + iz * CELL_M
    for ix in range(GRID_W):
        wx = ORIGIN_X + ix * CELL_M
        wy = raw_height(wx, wz)
        u = int(round(((wy - ORIGIN_Y) / HEIGHT_SCALE) * 65535.0))
        u = max(0, min(65535, u))
        HEIGHTS_U16.append(u)

        # Splat layers: [0]=wet_sand, [1]=dry_sand, [2]=moss_grass, [3]=path_gravel, [4]=basalt_rock
        w0 = 1.0 - smoothstep(-0.3, 0.55, wy)
        w1 = smoothstep(-0.1, 0.45, wy) * (1.0 - smoothstep(1.0, 2.1, wy))
        w2 = smoothstep(0.95, 2.05, wy)
        pd = _min_path_dist(wx, wz)
        w3 = (1.0 - smoothstep(1.1, 2.5, pd)) * smoothstep(0.55, 1.05, wy)
        # Estimate slope
        hx = raw_height(wx + 1.0, wz) - raw_height(wx - 1.0, wz)
        hz = raw_height(wx, wz + 1.0) - raw_height(wx, wz - 1.0)
        slope = math.hypot(hx * 0.5, hz * 0.5)
        w4 = smoothstep(0.32, 0.72, slope)

        vec = [w0, w1, w2 * (1.0 - w3 * 0.85), w3 * 1.15, w4 * 1.35, 0.0, 0.0, 0.0]
        s = sum(vec)
        if s <= 1e-6:
            vec = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]
            s = 1.0
        bytes8 = [int(round((v / s) * 255.0)) for v in vec]
        diff = 255 - sum(bytes8)
        mx = max(range(5), key=lambda k: bytes8[k])
        bytes8[mx] = max(0, min(255, bytes8[mx] + diff))
        SPLAT_WEIGHTS.append(bytes8)


def terrain_y(x: float, z: float) -> float:
    """Exact bilinear sample of quantized HEIGHTS_U16 so props sit flush on GPU terrain."""
    fx = max(0.0, min(GRID_W - 1.001, (x - ORIGIN_X) / CELL_M))
    fz = max(0.0, min(GRID_D - 1.001, (z - ORIGIN_Z) / CELL_M))
    ix, iz = int(fx), int(fz)
    tx, tz = fx - ix, fz - iz

    def v(gx: int, gz: int) -> float:
        return ORIGIN_Y + (HEIGHTS_U16[gz * GRID_W + gx] / 65535.0) * HEIGHT_SCALE

    h00 = v(ix, iz)
    h10 = v(ix + 1, iz)
    h01 = v(ix, iz + 1)
    h11 = v(ix + 1, iz + 1)
    return (h00 * (1 - tx) + h10 * tx) * (1 - tz) + (h01 * (1 - tx) + h11 * tx) * tz


# ---------------------------------------------------------------------------
# Manifest asset table (UUIDs + strictly relative POSIX paths)
# ---------------------------------------------------------------------------
ASSET_NAMES = [
    "lighthouse",
    "beacon_beam",
    "keepers_cabin",
    "boathouse",
    "stone_arch",
    "watchtower",
    "dock_pier",
    "dock_pilings",
    "rowboat",
    "pine_tree",
    "coastal_rock",
    "lantern_post",
    "radio_desk",
    "energy_cell_off",
    "energy_cell_on",
    "beacon_console",
    "player_explorer",
]

ASSET_IDS: Dict[str, str] = {name: uid(f"asset:{name}") for name in ASSET_NAMES}
AUDIO_OCEAN_ID = uid("audio:ocean_wind")
AUDIO_HUM_ID = uid("audio:beacon_hum")

manifest = {
    "schema_version": 1,
    "project_id": uid("project:quiet_bay_beacon"),
    "name": "Quiet Bay Beacon",
    "startup_scene": "main.scene.json",
    "assets": [
        {"id": ASSET_IDS[name], "path": f"assets/{name}.gltf"}
        for name in ASSET_NAMES
    ] + [
        {"id": AUDIO_OCEAN_ID, "path": "assets/ocean_wind.wav"},
        {"id": AUDIO_HUM_ID, "path": "assets/beacon_hum.wav"},
    ],
}

# ---------------------------------------------------------------------------
# Bodies & Props
# ---------------------------------------------------------------------------
bodies: List[dict] = []


def add_body(
    tag: str,
    name: str,
    asset: str | None,
    center: Tuple[float, float, float],
    half_extents: Tuple[float, float, float],
    *,
    dynamic: bool = False,
    rot_deg: float = 0.0,
    rot_quat: List[float] | None = None,
    scale: Tuple[float, float, float] = (1.0, 1.0, 1.0),
    shape: str = "box",
    active: bool = True,
    tags: List[str] | None = None,
    mover: dict | None = None,
    material: str | None = None,
) -> str:
    bid = uid(f"body:{tag}")
    doc: dict = {
        "id": bid,
        "name": name,
        "half_extents": [round(v, 4) for v in half_extents],
        "center": [round(v, 4) for v in center],
        "dynamic": dynamic,
    }
    if asset is not None:
        doc["asset"] = {"asset_id": ASSET_IDS[asset], "node": 0}
    q = rot_quat if rot_quat is not None else quat_y(rot_deg)
    if q != [0.0, 0.0, 0.0, 1.0]:
        doc["rotation_xyzw"] = q
    if scale != (1.0, 1.0, 1.0):
        doc["scale"] = [round(v, 4) for v in scale]
    if shape != "box":
        doc["shape"] = shape
    if not active:
        doc["active"] = False
    if tags:
        doc["tags"] = tags
    if mover is not None:
        doc["mover"] = mover
    if material is not None:
        doc["material"] = material
    bodies.append(doc)
    return bid


# --- Pier (exact deck height + separate visual pilings/bollards so nothing gets squashed!) ---
PIER_DECK_Y = 1.16
add_body(
    "dock_pier",
    "DockPier",
    "dock_pier",
    (0.0, PIER_DECK_Y - 0.16, 24.5),
    (2.3, 0.16, 6.0),
    material="wood",
    tags=["pier", "landmark"],
)
# Visual pilings cleanly below pier deck (zero overlap with player!)
add_body(
    "dock_pilings",
    "DockPilings",
    "dock_pilings",
    (0.0, PIER_DECK_Y - 0.34 - 1.30, 24.5),
    (2.24, 1.30, 5.44),
    material="wood",
    tags=["pier"],
)
# Slightly raise harbor boat so it floats cleanly above gentle swells
add_body(
    "pier_boat",
    "HarborRowboat",
    "rowboat",
    (-4.6, 0.34, 25.5),
    (0.85, 0.34, 1.7),
    rot_deg=18.0,
    material="wood",
)

# --- Player Explorer on the pier, facing North (-Z) straight toward Lighthouse! ---
PLAYER_SPAWN = (0.0, PIER_DECK_Y + 0.92, 27.6)
player_id = add_body(
    "player",
    "Explorer",
    "player_explorer",
    PLAYER_SPAWN,
    (0.42, 0.90, 0.42),
    dynamic=True,
    shape="capsule",
    tags=["player"],
)

# --- Landmark 1: Keeper's Cabin (right of pier path) ---
cab_y = terrain_y(*POS_CABIN) - 0.18
add_body(
    "keepers_cabin",
    "KeepersCabin",
    "keepers_cabin",
    (POS_CABIN[0], cab_y + 2.2, POS_CABIN[1]),
    (2.65, 2.2, 2.15),
    rot_deg=145.0,
    material="wood",
    tags=["landmark", "cabin"],
)
# Interactive Radio & Log Desk right beside cabin porch (facing path)
RADIO_XZ = (POS_CABIN[0] - 3.6, POS_CABIN[1] + 0.6)
radio_y = terrain_y(*RADIO_XZ)
add_body(
    "radio_desk",
    "RadioLogDesk",
    "radio_desk",
    (RADIO_XZ[0], radio_y + 0.56, RADIO_XZ[1]),
    (0.75, 0.56, 0.44),
    rot_deg=135.0,
    material="wood",
    tags=["quest", "log"],
)

# --- Landmark 2: Boathouse Cove (west shore) ---
bh_y = terrain_y(*POS_BOATHOUSE) - 0.15
add_body(
    "boathouse",
    "Boathouse",
    "boathouse",
    (POS_BOATHOUSE[0], bh_y + 2.1, POS_BOATHOUSE[1]),
    (2.85, 2.1, 3.45),
    rot_deg=-25.0,
    material="wood",
    tags=["landmark", "boathouse"],
)
add_body(
    "cove_boat",
    "CoveSkiff",
    "rowboat",
    (POS_BOATHOUSE[0] + 4.8, terrain_y(POS_BOATHOUSE[0] + 4.8, POS_BOATHOUSE[1] + 4.2) + 0.3, POS_BOATHOUSE[1] + 4.2),
    (0.85, 0.34, 1.7),
    rot_deg=-52.0,
    material="wood",
)

# --- Landmark 3: Stone Sea-Arch (east ridge) ---
arch_y = terrain_y(*POS_ARCH) - 0.25
add_body(
    "stone_arch",
    "StoneArch",
    "stone_arch",
    (POS_ARCH[0], arch_y + 3.1, POS_ARCH[1]),
    (4.6, 3.1, 1.4),
    rot_deg=-35.0,
    material="concrete",
    tags=["landmark", "arch"],
)

# --- Landmark 4: Old Watchtower (northwest crag) ---
tw_y = terrain_y(*POS_TOWER) - 0.12
add_body(
    "watchtower",
    "OldWatchtower",
    "watchtower",
    (POS_TOWER[0], tw_y + 4.2, POS_TOWER[1]),
    (1.9, 4.2, 1.9),
    rot_deg=20.0,
    material="wood",
    tags=["landmark", "watchtower"],
)

# --- Landmark 5: Hero Quiet Bay Lighthouse (northern summit) ---
lh_y = terrain_y(*POS_LIGHTHOUSE) - 0.25
add_body(
    "lighthouse",
    "QuietBayLighthouse",
    "lighthouse",
    (POS_LIGHTHOUSE[0], lh_y + 8.8, POS_LIGHTHOUSE[1]),
    (3.0, 8.8, 3.0),
    shape="capsule",
    material="concrete",
    tags=["landmark", "lighthouse"],
)
# Rotating golden Fresnel beam rig inside lantern room (inactive until finale!)
beacon_beam_id = add_body(
    "beacon_beam",
    "LighthouseBeam",
    "beacon_beam",
    (POS_LIGHTHOUSE[0], lh_y + 14.62, POS_LIGHTHOUSE[1]),
    (0.5, 0.5, 0.5),
    active=False,
    mover={"kind": "rotate", "axis": [0.0, 1.0, 0.0], "angular_speed_deg": 40.0},
    tags=["beacon_beam"],
)
# Beacon activation console at the foot of the lighthouse door (facing South/+Z)
CONSOLE_XZ = (POS_LIGHTHOUSE[0], POS_LIGHTHOUSE[1] + 4.6)
console_y = terrain_y(*CONSOLE_XZ)
add_body(
    "beacon_console",
    "BeaconConsole",
    "beacon_console",
    (CONSOLE_XZ[0], console_y + 0.62, CONSOLE_XZ[1]),
    (0.46, 0.62, 0.36),
    rot_deg=180.0,
    material="steel",
    tags=["quest", "finale"],
)

# --- 3 Energy Cells (off active initially, on swapped in upon activation!) ---
CELL_SPECS = [
    ("cell_boathouse", "BoathouseCell", (POS_BOATHOUSE[0] + 2.8, POS_BOATHOUSE[1] + 3.8)),
    ("cell_arch", "StoneArchCell", (POS_ARCH[0], POS_ARCH[1] + 3.1)),
    ("cell_tower", "WatchtowerCell", (POS_TOWER[0] + 2.9, POS_TOWER[1] + 2.6)),
]
cell_body_off: Dict[str, str] = {}
cell_body_on: Dict[str, str] = {}
for cid, cname, (cx, cz) in CELL_SPECS:
    cy = terrain_y(cx, cz)
    cell_body_off[cid] = add_body(
        f"{cid}_off",
        f"{cname}Off",
        "energy_cell_off",
        (cx, cy + 0.82, cz),
        (0.52, 0.82, 0.52),
        active=True,
        material="steel",
        tags=["quest", "cell", cid],
    )
    cell_body_on[cid] = add_body(
        f"{cid}_on",
        f"{cname}On",
        "energy_cell_on",
        (cx, cy + 0.82, cz),
        (0.52, 0.82, 0.52),
        active=False,
        material="steel",
        tags=["quest", "cell_on", cid],
    )

# --- Harbor & Path Lantern Posts (warm amber contrast vs cold twilight fog!) ---
LANTERN_SPOTS = [
    ("l_pier_l", (-2.05, 29.0), 90.0, PIER_DECK_Y),
    ("l_pier_r", (2.05, 21.0), -90.0, PIER_DECK_Y),
    ("l_cabin", (POS_CABIN[0] - 4.9, POS_CABIN[1] + 2.0), 120.0, None),
    ("l_path_mid", (2.8, 3.5), -110.0, None),
    ("l_lh_l", (-3.8, POS_LIGHTHOUSE[1] + 5.2), 70.0, None),
    ("l_lh_r", (3.8, POS_LIGHTHOUSE[1] + 5.2), -70.0, None),
]
lantern_light_positions: List[Tuple[str, Tuple[float, float, float]]] = []
for ltag, (lx, lz), lrot, override_y in LANTERN_SPOTS:
    ly = override_y if override_y is not None else terrain_y(lx, lz)
    add_body(
        ltag,
        f"Lantern_{ltag}",
        "lantern_post",
        (lx, ly + 1.55, lz),
        (0.22, 1.55, 0.22),
        rot_deg=lrot,
        material="wood",
    )
    lantern_light_positions.append((ltag, (lx, ly + 2.7, lz)))

# --- Low-Poly Nordic Pine Forest Framing the Island (clear of paths & landmarks!) ---
PINE_SPOTS = [
    (-9.5, 16.0, 1.15), (-19.5, 13.5, 0.95), (-22.0, 2.5, 1.25),
    (-19.5, -6.5, 1.1), (-20.0, -18.0, 1.3), (-7.5, -23.0, 1.05),
    (7.5, -22.5, 1.2), (14.5, -18.5, 1.05), (21.5, -12.5, 1.15),
    (22.5, 3.5, 0.95), (17.5, 11.5, 1.1), (15.0, 17.0, 0.9),
    (-5.5, 2.5, 0.9), (6.0, -5.0, 1.0), (-6.5, -9.5, 0.92),
    (9.5, 4.2, 0.85), (-12.5, -1.5, 1.05), (11.5, -11.5, 1.1),
    (-3.2, -25.0, 1.35), (4.2, -24.5, 1.0),
]
for i, (px, pz, ps) in enumerate(PINE_SPOTS):
    py = terrain_y(px, pz)
    if py < 0.7:
        continue
    add_body(
        f"pine_{i}",
        f"Pine_{i}",
        "pine_tree",
        (px, py + 3.0 * ps, pz),
        (0.55 * ps, 3.0 * ps, 0.55 * ps),
        rot_deg=(i * 53.0) % 360.0,
        scale=(ps, ps, ps),
        shape="capsule",
        material="wood",
    )

# --- Basalt Sea Rocks Along Shoreline & Bay ---
ROCK_SPOTS = [
    (-26.0, 14.0, 1.8), (-27.0, -2.0, 2.1), (-23.0, -20.0, 2.0),
    (-11.0, -28.0, 2.2), (10.0, -28.5, 1.9), (24.0, -16.0, 2.1),
    (26.5, 1.0, 1.8), (22.0, 16.5, 1.6), (-11.0, 21.5, 1.5),
    (11.5, 21.5, 1.5), (-18.0, 24.5, 2.2), (17.5, 26.0, 2.4),
    (6.2, 18.0, 0.9), (-6.8, 17.5, 0.9),
]
for i, (rx, rz, rs) in enumerate(ROCK_SPOTS):
    ry = max(-0.6, terrain_y(rx, rz) - 0.35)
    add_body(
        f"rock_{i}",
        f"CoastalRock_{i}",
        "coastal_rock",
        (rx, ry + 0.65 * rs, rz),
        (1.15 * rs, 0.65 * rs, 0.95 * rs),
        rot_deg=(i * 71.0) % 360.0,
        scale=(rs, rs, rs),
        material="concrete",
    )

# ---------------------------------------------------------------------------
# Interactive Quest Triggers
# ---------------------------------------------------------------------------
triggers: List[dict] = []


def add_trigger(tag: str, name: str, kind: str, center: Tuple[float, float, float], half_extents: Tuple[float, float, float], tags: List[str]) -> str:
    tid = uid(f"trig:{tag}")
    triggers.append({
        "id": tid,
        "name": name,
        "kind": kind,
        "center": [round(v, 4) for v in center],
        "half_extents": [round(v, 4) for v in half_extents],
        "tags": tags,
    })
    return tid


trig_log = add_trigger(
    "log_radio", "RadioLogTrigger", "interactive",
    (RADIO_XZ[0], radio_y + 1.15, RADIO_XZ[1]), (2.3, 1.6, 2.3),
    ["quest", "log"],
)
trig_cells: Dict[str, str] = {}
for cid, cname, (cx, cz) in CELL_SPECS:
    cy = terrain_y(cx, cz)
    trig_cells[cid] = add_trigger(
        f"trig_{cid}", f"{cname}Trigger", "interactive",
        (cx, cy + 1.15, cz), (2.2, 1.6, 2.2),
        ["quest", "cell", cid],
    )
trig_finale = add_trigger(
    "beacon_console", "BeaconConsoleTrigger", "interactive",
    (CONSOLE_XZ[0], console_y + 1.15, CONSOLE_XZ[1]), (2.4, 1.6, 2.4),
    ["quest", "finale"],
)

# ---------------------------------------------------------------------------
# Lights (Warm Amber Lanterns vs Cool Twilight Fog + Sweeping Lighthouse Spot!)
# ---------------------------------------------------------------------------
lights: List[dict] = []
for ltag, lpos in lantern_light_positions:
    lights.append({
        "id": uid(f"light:{ltag}"),
        "name": f"WarmLantern_{ltag}",
        "kind": "point",
        "position": [round(c, 3) for c in lpos],
        "color": [1.0, 0.72, 0.34],
        "intensity": 14.0,
        "radius": 13.0,
    })

# Cell lights (dim cool slate before activation -> radiant cyan-amber when powered!)
cell_light_ids: Dict[str, str] = {}
for cid, cname, (cx, cz) in CELL_SPECS:
    cy = terrain_y(cx, cz)
    lid = uid(f"light:{cid}")
    cell_light_ids[cid] = lid
    lights.append({
        "id": lid,
        "name": f"CellLight_{cid}",
        "kind": "point",
        "position": [round(cx, 3), round(cy + 1.6, 3), round(cz, 3)],
        "color": [0.25, 0.55, 0.85],
        "intensity": 4.0,
        "radius": 9.0,
    })

# Cabin warm porch spill
lights.append({
    "id": uid("light:cabin_window"),
    "name": "CabinWindowWarm",
    "kind": "point",
    "position": [round(POS_CABIN[0] - 2.4, 3), round(cab_y + 2.1, 3), round(POS_CABIN[1] + 2.8, 3)],
    "color": [1.0, 0.68, 0.30],
    "intensity": 18.0,
    "radius": 15.0,
})

# Hero Lighthouse Top Glow (dim dusk pilot -> roaring golden beacon on win!)
lh_top_light_id = uid("light:lighthouse_top")
lights.append({
    "id": lh_top_light_id,
    "name": "LighthouseCupolaGlow",
    "kind": "point",
    "position": [POS_LIGHTHOUSE[0], round(lh_y + 14.8, 3), POS_LIGHTHOUSE[1]],
    "color": [1.0, 0.74, 0.36],
    "intensity": 10.0,
    "radius": 24.0,
})

# Hero Sweeping Lighthouse Spotlight (off intensity=0 -> blasts golden beam on win!)
lh_spot_light_id = uid("light:lighthouse_spot")
lights.append({
    "id": lh_spot_light_id,
    "name": "LighthouseBeaconSpot",
    "kind": "spot",
    "position": [POS_LIGHTHOUSE[0], round(lh_y + 14.8, 3), POS_LIGHTHOUSE[1]],
    "direction": [0.0, -0.28, 0.96],
    "color": [1.0, 0.88, 0.52],
    "intensity": 0.0,
    "radius": 90.0,
    "inner_cone_deg": 12.0,
    "outer_cone_deg": 24.0,
})

# ---------------------------------------------------------------------------
# Atmosphere (Nordic Dusk Twilight -> Radiant Dawn-Lit Harbor on Finale!)
# ---------------------------------------------------------------------------
ATMO_DUSK = {
    "sky_zenith": [0.04, 0.09, 0.22],
    "sky_horizon": [0.34, 0.28, 0.42],
    "sky_ground": [0.03, 0.05, 0.09],
    "fog_color": [0.16, 0.22, 0.34],
    "fog_density": 0.011,
    "fog_start": 10.0,
    "fog_height_falloff": 0.09,
}

ATMO_LIT = {
    "sky_zenith": [0.08, 0.17, 0.36],
    "sky_horizon": [0.82, 0.54, 0.36],
    "sky_ground": [0.05, 0.08, 0.12],
    "fog_color": [0.36, 0.32, 0.40],
    "fog_density": 0.0055,
    "fog_start": 18.0,
    "fog_height_falloff": 0.08,
}

# ---------------------------------------------------------------------------
# Scene 3D Document (Schema 11)
# ---------------------------------------------------------------------------
scene = {
    "schema_version": 11,
    "id": uid("scene:quiet_bay_island"),
    "name": "Quiet Bay Island",
    "entities": [],
    "scene3d": {
        "character": player_id,
        "speed": 6.2,
        "gravity": 9.80665,
        "camera": {
            "fov_y": 58.0,
            "near": 0.15,
            "far": 650.0,
            "eye": [0.0, round(PLAYER_SPAWN[1] + 2.85, 3), round(PLAYER_SPAWN[2] + 10.5, 3)],
            "forward": [0.0, 0.10, -1.0],
            "up": [0.0, 1.0, 0.0],
        },
        "light": {
            "direction": [-0.62, -0.34, -0.71],
        },
        "atmosphere": ATMO_DUSK,
        "lights": lights,
        "bodies": bodies,
        "triggers": triggers,
        "audio_emitters": [
            {
                "id": uid("emitter:ocean_wind"),
                "name": "OceanSurf",
                "audio_asset": AUDIO_OCEAN_ID,
                "center": [0.0, 1.5, 22.0],
                "radius": 95.0,
                "volume": 0.55,
                "bus": "ambient_music",
                "looped": True,
                "autoplay": True,
            },
            {
                "id": uid("emitter:lighthouse_hum"),
                "name": "LighthouseHum",
                "audio_asset": AUDIO_HUM_ID,
                "center": [POS_LIGHTHOUSE[0], round(lh_y + 2.0, 3), POS_LIGHTHOUSE[1]],
                "radius": 28.0,
                "volume": 0.35,
                "bus": "sfx",
                "looped": True,
                "autoplay": True,
            },
        ],
        "particle_emitters": [
            # Soft warm chimney smoke above keeper's cabin
            {
                "id": uid("particles:chimney_smoke"),
                "name": "CabinSmoke",
                "center": [round(POS_CABIN[0] + 1.0, 3), round(cab_y + 5.9, 3), round(POS_CABIN[1] - 1.2, 3)],
                "rate": 8.0,
                "lifetime": 4.2,
                "speed": 1.15,
                "spread": 0.45,
                "size": 0.55,
                "color_start": [0.76, 0.72, 0.74, 0.45],
                "color_end": [0.40, 0.44, 0.56, 0.0],
                "gravity": -0.35,
            },
            # Subtle mist drift near lighthouse cupola
            {
                "id": uid("particles:lh_sparks"),
                "name": "BeaconMotes",
                "center": [POS_LIGHTHOUSE[0], round(lh_y + 14.5, 3), POS_LIGHTHOUSE[1]],
                "rate": 10.0,
                "lifetime": 2.8,
                "speed": 1.8,
                "spread": 1.4,
                "size": 0.24,
                "color_start": [1.0, 0.85, 0.46, 0.85],
                "color_end": [1.0, 0.65, 0.20, 0.0],
                "gravity": -0.1,
            },
        ],
        "terrain": {
            "id": uid("terrain:quiet_bay_island"),
            "name": "QuietBayTerrain",
            "origin": [ORIGIN_X, ORIGIN_Y, ORIGIN_Z],
            "grid_width": GRID_W,
            "grid_depth": GRID_D,
            "cell_size_m": CELL_M,
            "height_scale_m": HEIGHT_SCALE,
            "heights_u16": HEIGHTS_U16,
            "splat_weights": SPLAT_WEIGHTS,
            "layers": [
                {"name": "wet_sand", "albedo": [0.16, 0.15, 0.13], "roughness": 0.55, "uv_scale": 0.3, "slope_rock_weight": 0.0},
                {"name": "dry_sand", "albedo": [0.42, 0.36, 0.26], "roughness": 0.88, "uv_scale": 0.25, "slope_rock_weight": 0.1},
                {"name": "nordic_moss", "albedo": [0.18, 0.27, 0.19], "roughness": 0.90, "uv_scale": 0.22, "slope_rock_weight": 0.45},
                {"name": "gravel_path", "albedo": [0.38, 0.34, 0.29], "roughness": 0.86, "uv_scale": 0.35, "slope_rock_weight": 0.2},
                {"name": "basalt_cliff", "albedo": [0.22, 0.25, 0.30], "roughness": 0.92, "uv_scale": 0.20, "slope_rock_weight": 0.8},
            ],
        },
        "waters": [
            {
                "id": uid("water:quiet_bay_ocean"),
                "name": "QuietBayOcean",
                "is_ocean": True,
                "level_y": 0.0,
                "center_xz": [0.0, 0.0],
                "half_extents_xz": [160.0, 160.0],
                "absorption": [0.28, 0.12, 0.06],
                "deep_color": [0.015, 0.055, 0.11],
                "shallow_color": [0.06, 0.22, 0.28],
                "wave_amplitude": 0.14,
                "wave_wavelength": 28.0,
                "wave_speed": 1.0,
                "foam_depth_m": 1.15,
            }
        ],
    },
}

# ---------------------------------------------------------------------------
# Story & Quests Sidecar (story.json — uppercase ASCII matching font_atlas!)
# ---------------------------------------------------------------------------
story = {
    "title": "QUIET BAY BEACON",
    "opening_line": "STORM ROLLING IN. THE BEACON IS DARK. CHECK THE RADIO AT THE CABIN PORCH [E].",
    "opening_duration_secs": 10.0,
    "finale_spot_light_id": lh_spot_light_id,
    "finale_spot_speed_deg": 42.0,
    "quests": [
        {
            "id": "last_log",
            "header": "QUEST 1/3: LAST LOG",
            "objective": "INSPECT RADIO DESK BY THE CABIN [E]",
        },
        {
            "id": "three_fires",
            "header": "QUEST 2/3: THREE FIRES",
            "objective": "ACTIVATE 3 CELLS: COVE, ARCH, TOWER [E]",
        },
        {
            "id": "storm_signal",
            "header": "QUEST 3/3: STORM SIGNAL",
            "objective": "FIRE THE BEACON CONSOLE AT LIGHTHOUSE [E]",
        },
    ],
    "interactions": [
        {
            "id": "log_radio",
            "trigger_id": trig_log,
            "role": "log",
            "prompt": "[E] READ KEEPER RADIO LOG",
            "line": "LOG 19:40. KEEPER TOOK THE SKIFF TO WARN THE FLEET. POWER 3 CELLS TO RELIGHT THE BEACON.",
            "line_duration_secs": 9.5,
        },
        {
            "id": "cell_boathouse",
            "trigger_id": trig_cells["cell_boathouse"],
            "role": "cell",
            "prompt": "[E] ACTIVATE COVE ENERGY CELL",
            "line": "COVE CELL POWERED. THE SLIPWAY IS EMPTY AND THE TIDE IS RISING.",
            "line_duration_secs": 7.5,
            "deactivate_bodies": [cell_body_off["cell_boathouse"]],
            "activate_bodies": [cell_body_on["cell_boathouse"]],
            "light_updates": [
                {
                    "light_id": cell_light_ids["cell_boathouse"],
                    "color": [0.28, 0.94, 1.0],
                    "intensity": 28.0,
                    "radius": 18.0,
                }
            ],
        },
        {
            "id": "cell_arch",
            "trigger_id": trig_cells["cell_arch"],
            "role": "cell",
            "prompt": "[E] ACTIVATE ARCH ENERGY CELL",
            "line": "ARCH CELL POWERED. SEA SPRAY CUTS ACROSS THE BASALT RIDGE.",
            "line_duration_secs": 7.5,
            "deactivate_bodies": [cell_body_off["cell_arch"]],
            "activate_bodies": [cell_body_on["cell_arch"]],
            "light_updates": [
                {
                    "light_id": cell_light_ids["cell_arch"],
                    "color": [0.28, 0.94, 1.0],
                    "intensity": 28.0,
                    "radius": 18.0,
                }
            ],
        },
        {
            "id": "cell_tower",
            "trigger_id": trig_cells["cell_tower"],
            "role": "cell",
            "prompt": "[E] ACTIVATE TOWER ENERGY CELL",
            "line": "TOWER CELL POWERED. A FAINT SIGNAL LAMP BLINKS OUT BEYOND THE REEF.",
            "line_duration_secs": 7.5,
            "deactivate_bodies": [cell_body_off["cell_tower"]],
            "activate_bodies": [cell_body_on["cell_tower"]],
            "light_updates": [
                {
                    "light_id": cell_light_ids["cell_tower"],
                    "color": [0.28, 0.94, 1.0],
                    "intensity": 28.0,
                    "radius": 18.0,
                }
            ],
        },
        {
            "id": "beacon_console",
            "trigger_id": trig_finale,
            "role": "finale",
            "prompt": "[E] IGNITE LIGHTHOUSE BEACON",
            "locked_prompt": "CONSOLE DARK - NEED 3 CELLS",
            "locked_line": "CONSOLE LOCKED. ACTIVATE ALL 3 ISLAND ENERGY CELLS FIRST.",
            "line": "BEACON LIT. A FLARE ANSWERS FROM THE OUTER BAY. THE KEEPER AND FLEET ARE SAFE.",
            "line_duration_secs": 120.0,
            "activate_bodies": [beacon_beam_id],
            "light_updates": [
                {
                    "light_id": lh_top_light_id,
                    "color": [1.0, 0.88, 0.48],
                    "intensity": 120.0,
                    "radius": 85.0,
                },
                {
                    "light_id": lh_spot_light_id,
                    "color": [1.0, 0.90, 0.56],
                    "intensity": 220.0,
                    "radius": 110.0,
                },
            ],
            "set_atmosphere": ATMO_LIT,
            "set_light_direction": [-0.52, -0.44, -0.73],
        },
    ],
}

(GAME_DIR / "luxury.project.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
(GAME_DIR / "main.scene.json").write_text(json.dumps(scene, indent=2) + "\n", encoding="utf-8")
(GAME_DIR / "story.json").write_text(json.dumps(story, indent=2) + "\n", encoding="utf-8")

print(f"Generated Quiet Bay Beacon:")
print(f"  assets:   {len(manifest['assets'])} (16 glTF + 2 WAV)")
print(f"  bodies:   {len(bodies)}")
print(f"  triggers: {len(triggers)}")
print(f"  lights:   {len(lights)}")
print(f"  terrain:  {GRID_W}x{GRID_D} @ {CELL_M}m")
print(f"  heights:  cabin={cab_y:.2f}m boathouse={bh_y:.2f}m arch={arch_y:.2f}m tower={tw_y:.2f}m lighthouse={lh_y:.2f}m pier={PIER_DECK_Y:.2f}m")
print(f"  cells:    {[(c[0], round(terrain_y(*c[2]), 2)) for c in CELL_SPECS]}")
print(f"  spawn:    {PLAYER_SPAWN}")
