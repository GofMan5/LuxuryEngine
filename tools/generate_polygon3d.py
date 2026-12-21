#!/usr/bin/env python3
"""Deterministic generator for LuxuryEngine's 3D testing & benchmark polygon
(`samples/polygon3d-project`): pure-3D PBR glTF 2.0 assets, crisp procedural PNG
textures, multi-joint skinned character with Walk animation, and schema-6 scene.
Uses Python stdlib only (`json`, `math`, `os`, `struct`, `zlib`)."""
from __future__ import annotations

import json
import math
import os
import struct
import zlib
from pathlib import Path
from typing import Iterable, List, Sequence, Tuple

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "samples" / "polygon3d-project"
ASSETS = OUT / "assets"


# ---------------------------------------------------------------------------
# Minimal deterministic PNG encoder (8-bit RGBA sRGB)
# ---------------------------------------------------------------------------

def _png_chunk(tag: bytes, payload: bytes) -> bytes:
    crc = zlib.crc32(tag + payload) & 0xFFFFFFFF
    return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", crc)


def write_png(path: Path, width: int, height: int, pixels_fn, srgb: bool = True) -> None:
    raw = bytearray()
    for y in range(height):
        raw.append(0)  # filter type 0 (None)
        for x in range(width):
            r, g, b, a = pixels_fn(x, y, width, height)
            raw.extend((
                max(0, min(255, int(r))),
                max(0, min(255, int(g))),
                max(0, min(255, int(b))),
                max(0, min(255, int(a))),
            ))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=6)
    chunks = [_png_chunk(b"IHDR", ihdr)]
    if srgb:
        chunks.append(_png_chunk(b"sRGB", struct.pack("B", 0)))
    chunks.append(_png_chunk(b"IDAT", idat))
    chunks.append(_png_chunk(b"IEND", b""))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + b"".join(chunks))


def _normal_from_height(height_fn, x: int, y: int, w: int, h: int, strength: float = 2.5):
    xm = max(0, x - 1)
    xp = min(w - 1, x + 1)
    ym = max(0, y - 1)
    yp = min(h - 1, y + 1)
    dx = (height_fn(xp, y, w, h) - height_fn(xm, y, w, h)) * strength
    dy = (height_fn(x, yp, w, h) - height_fn(x, ym, w, h)) * strength
    nx, ny, nz = -dx, dy, 1.0
    inv = 1.0 / math.sqrt(nx * nx + ny * ny + nz * nz)
    return (
        int((nx * inv * 0.5 + 0.5) * 255.0),
        int((ny * inv * 0.5 + 0.5) * 255.0),
        int((nz * inv * 0.5 + 0.5) * 255.0),
        255,
    )


def _hash2(x: int, y: int) -> float:
    n = (x * 374761393 + y * 668265263) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((n ^ (n >> 16)) & 0xFF) / 255.0


# ---------------------------------------------------------------------------
# Procedural high-contrast PBR albedo textures
# ---------------------------------------------------------------------------

def tex_floor_concrete(x: int, y: int, w: int, h: int):
    # 3x3 m tile: subtle industrial concrete noise + 1m sub-grid + orange safety edge + crosshairs
    u = x / w
    v = y / h
    s = max(1, w // 512)
    grain = (_hash2(x // (2 * s), y // (2 * s)) - 0.5) * 14.0
    r, g, b = 48 + grain, 53 + grain, 62 + grain

    # Major border groove + calibration orange edge
    bx = min(x, w - 1 - x)
    by = min(y, h - 1 - y)
    border = min(bx, by)
    if border < 4 * s:
        return (24, 27, 32, 255)
    if border < 10 * s:
        return (225, 138, 36, 255)

    # 3x3 internal metric grid lines
    cell_u = (u * 3.0) % 1.0
    cell_v = (v * 3.0) % 1.0
    if cell_u < 0.025 or cell_u > 0.975 or cell_v < 0.025 or cell_v > 0.975:
        return (30, 34, 41, 255)

    # Checkerboard slight tone variation per 1m cell
    cx = int(u * 3.0)
    cy = int(v * 3.0)
    if (cx + cy) % 2 == 0:
        r += 7
        g += 8
        b += 10

    # Corner bolts / crosshairs
    if abs(cell_u - 0.5) < 0.015 and 0.42 < cell_v < 0.58:
        return (105, 118, 135, 255)
    if abs(cell_v - 0.5) < 0.015 and 0.42 < cell_u < 0.58:
        return (105, 118, 135, 255)
    return (r, g, b, 255)


def tex_barrier_hazard(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    grain = (_hash2(x // s, y // s) - 0.5) * 10.0
    # Bottom 32% yellow/black diagonal hazard chevron
    if v > 0.68:
        stripe = ((x + y) // (24 * s)) % 2 == 0
        return (235, 180, 28, 255) if stripe else (26, 28, 32, 255)
    if 0.64 < v <= 0.68:
        return (22, 24, 28, 255)
    # Upper reinforced steel/concrete panel with bevel highlight & rivets
    r, g, b = 112 + grain, 120 + grain, 132 + grain
    edge = min(x, w - 1 - x, y)
    if edge < 6 * s:
        r *= 0.55
        g *= 0.55
        b *= 0.55
    elif edge < 12 * s:
        r += 24
        g += 24
        b += 26
    # Horizontal stiffener rib
    if 0.30 < v < 0.36:
        r, g, b = 78, 86, 98
    # Corner rivets
    for rx in (0.12, 0.88):
        for ry in (0.14, 0.52):
            if (u - rx) ** 2 + (v - ry) ** 2 < 0.0007:
                return (190, 200, 212, 255)
    return (r, g, b, 255)


def tex_pillar_chrome(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    # Brushed vertical metal streaks + technical collar bands
    streak = (_hash2(x // s, y // (8 * s)) - 0.5) * 16.0
    r, g, b = 196 + streak, 208 + streak, 222 + streak
    if 0.12 < v < 0.17 or 0.83 < v < 0.88:
        return (44, 150, 215, 255)  # cyan anodized tech rings
    if 0.48 < v < 0.52:
        return (62, 68, 78, 255)
    # Vertical seam highlight
    if abs(u - 0.5) < 0.015:
        r *= 0.72
        g *= 0.72
        b *= 0.75
    return (r, g, b, 255)


def tex_platform_grid(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    edge = min(x, w - 1 - x, y, h - 1 - y)
    if edge < 10 * s:
        return (42, 185, 212, 255)  # high-visibility teal edge
    if edge < 14 * s:
        return (24, 30, 38, 255)
    # Industrial diamond-plate / grating pattern
    dx = abs(((u * 8.0) % 1.0) - 0.5)
    dy = abs(((v * 8.0) % 1.0) - 0.5)
    if dx + dy < 0.28:
        return (132, 146, 162, 255)
    grain = (_hash2(x // s, y // s) - 0.5) * 8.0
    return (64 + grain, 72 + grain, 84 + grain, 255)


def tex_beacon_gold(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    if v > 0.65:
        # Dark metallic pedestal
        return (46, 52, 62, 255) if ((x // (16 * s) + y // (16 * s)) % 2 == 0) else (60, 68, 80, 255)
    # Radiant faceted gold crystal
    pulse = 0.85 + 0.15 * math.sin(u * math.pi * 6.0) * math.cos(v * math.pi * 4.0)
    return (255 * pulse, 206 * pulse, 58 * pulse, 255)


def tex_hazard_core(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    if v > 0.72:
        stripe = ((x - y) // (20 * s)) % 2 == 0
        return (210, 48, 36, 255) if stripe else (28, 22, 24, 255)
    glow = 0.75 + 0.25 * math.sin((u + v) * math.pi * 6.5)
    return (250 * glow, 68 * glow, 38 * glow, 255)


def tex_bot_armor(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    # 2x2 UV atlas:
    # (0..0.5, 0..0.5): Blue-titanium torso armor + white chest chevron
    # (0.5..1, 0..0.5): Helmet & glowing cyan visor
    # (0..0.5, 0.5..1): Dark carbon joints / pelvis
    # (0.5..1, 0.5..1): Orange-amber shoulder/boot accents
    if u < 0.5 and v < 0.5:
        r, g, b = 58, 108, 178
        cu = u * 2.0
        cv = v * 2.0
        if 0.22 < cu < 0.78 and 0.28 < cv < 0.46 and abs(cu - 0.5) < (0.5 - cv) * 1.4:
            return (235, 244, 255, 255)
        if min(cu, 1 - cu, cv, 1 - cv) < 0.08:
            return (34, 52, 78, 255)
        return (r, g, b, 255)
    if u >= 0.5 and v < 0.5:
        cu = (u - 0.5) * 2.0
        cv = v * 2.0
        # Glowing cyan front visor band
        if 0.14 < cu < 0.86 and 0.30 < cv < 0.66:
            return (65, 238, 255, 255)
        return (215, 224, 236, 255)
    if u < 0.5 and v >= 0.5:
        grain = (_hash2(x // s, y // s) - 0.5) * 10.0
        return (44 + grain, 48 + grain, 56 + grain, 255)
    cu = (u - 0.5) * 2.0
    cv = (v - 0.5) * 2.0
    if cv > 0.72:
        return (36, 40, 48, 255)
    if min(cu, 1 - cu) < 0.1:
        return (180, 92, 22, 255)
    return (236, 132, 34, 255)


def tex_physics_crate(x: int, y: int, w: int, h: int):
    u = x / w
    v = y / h
    s = max(1, w // 256)
    edge = min(u, 1.0 - u, v, 1.0 - v)
    grain = (_hash2(x // s, y // s) - 0.5) * 14.0
    # Heavy orange steel frame corners + riveted dark-slate panel + diagonal brace
    if edge < 0.11:
        return (232 + grain * 0.5, 128 + grain * 0.4, 28, 255)
    if edge < 0.15:
        return (36, 40, 48, 255)
    diag = abs((u - 0.5) - (v - 0.5)) < 0.055 or abs((u - 0.5) + (v - 0.5)) < 0.055
    if diag:
        return (195 + grain * 0.4, 108 + grain * 0.3, 26, 255)
    if ((x // (24 * s) + y // (24 * s)) % 2) == 0:
        return (78 + grain, 88 + grain, 102 + grain, 255)
    return (64 + grain, 74 + grain, 86 + grain, 255)


# ---------------------------------------------------------------------------
# Procedural Normal, Metallic-Roughness & Emissive PBR maps
# ---------------------------------------------------------------------------

def _h_floor_concrete(x: int, y: int, w: int, h: int) -> float:
    u, v = x / w, y / h
    s = max(1, w // 512)
    bx, by = min(x, w - 1 - x), min(y, h - 1 - y)
    if min(bx, by) < 4 * s:
        return 0.0
    cell_u, cell_v = (u * 3.0) % 1.0, (v * 3.0) % 1.0
    if cell_u < 0.025 or cell_u > 0.975 or cell_v < 0.025 or cell_v > 0.975:
        return 0.25
    return 0.72 + (_hash2(x // (2 * s), y // (2 * s)) - 0.5) * 0.14


def tex_floor_concrete_normal(x: int, y: int, w: int, h: int):
    return _normal_from_height(_h_floor_concrete, x, y, w, h, strength=2.6)


def tex_floor_concrete_mr(x: int, y: int, w: int, h: int):
    u, v = x / w, y / h
    s = max(1, w // 512)
    cell_u, cell_v = (u * 3.0) % 1.0, (v * 3.0) % 1.0
    cross = (abs(cell_u - 0.5) < 0.015 and 0.42 < cell_v < 0.58) or (
        abs(cell_v - 0.5) < 0.015 and 0.42 < cell_u < 0.58
    )
    if cross:
        return (255, 65, 210, 255)  # brushed metal crosshair
    border = min(min(x, w - 1 - x), min(y, h - 1 - y))
    if border < 10 * s and border >= 4 * s:
        return (255, 115, 25, 255)  # painted calibration curb
    grain = (_hash2(x // (2 * s), y // (2 * s)) - 0.5) * 28.0
    return (255, max(160, min(245, int(218 + grain))), 12, 255)


def _h_barrier_hazard(x: int, y: int, w: int, h: int) -> float:
    u, v = x / w, y / h
    s = max(1, w // 256)
    if 0.64 < v <= 0.68:
        return 0.2
    if 0.30 < v < 0.36:
        return 0.95
    for rx in (0.12, 0.88):
        for ry in (0.14, 0.52):
            if (u - rx) ** 2 + (v - ry) ** 2 < 0.0007:
                return 1.0
    edge = min(x, w - 1 - x, y)
    if edge < 6 * s:
        return 0.3
    return 0.65 + (_hash2(x // s, y // s) - 0.5) * 0.08


def tex_barrier_hazard_normal(x: int, y: int, w: int, h: int):
    return _normal_from_height(_h_barrier_hazard, x, y, w, h, strength=2.8)


def tex_barrier_hazard_mr(x: int, y: int, w: int, h: int):
    v = y / h
    if v > 0.68:
        return (255, 128, 30, 255)  # semi-gloss hazard stripe paint
    if 0.30 < v < 0.36:
        return (255, 78, 220, 255)  # steel stiffener rib
    return (255, 165, 95, 255)


def _h_pillar_chrome(x: int, y: int, w: int, h: int) -> float:
    u, v = x / w, y / h
    s = max(1, w // 256)
    if 0.12 < v < 0.17 or 0.83 < v < 0.88 or 0.48 < v < 0.52:
        return 0.35
    if abs(u - 0.5) < 0.015:
        return 0.25
    return 0.75 + (_hash2(x // s, y // (8 * s)) - 0.5) * 0.07


def tex_pillar_chrome_normal(x: int, y: int, w: int, h: int):
    return _normal_from_height(_h_pillar_chrome, x, y, w, h, strength=2.4)


def tex_pillar_chrome_mr(x: int, y: int, w: int, h: int):
    v = y / h
    if 0.12 < v < 0.17 or 0.83 < v < 0.88:
        return (255, 68, 235, 255)  # anodized cyan collar
    if 0.48 < v < 0.52:
        return (255, 150, 120, 255)
    return (255, 48, 240, 255)  # crisp brushed chrome


def _h_platform_grid(x: int, y: int, w: int, h: int) -> float:
    u, v = x / w, y / h
    s = max(1, w // 256)
    edge = min(x, w - 1 - x, y, h - 1 - y)
    if edge < 10 * s:
        return 0.9
    if edge < 14 * s:
        return 0.25
    dx = abs(((u * 8.0) % 1.0) - 0.5)
    dy = abs(((v * 8.0) % 1.0) - 0.5)
    return 0.92 if (dx + dy < 0.28) else 0.42


def tex_platform_grid_normal(x: int, y: int, w: int, h: int):
    return _normal_from_height(_h_platform_grid, x, y, w, h, strength=3.0)


def tex_platform_grid_mr(x: int, y: int, w: int, h: int):
    u, v = x / w, y / h
    dx = abs(((u * 8.0) % 1.0) - 0.5)
    dy = abs(((v * 8.0) % 1.0) - 0.5)
    if dx + dy < 0.28:
        return (255, 58, 225, 255)  # raised metallic diamond tread
    return (255, 165, 110, 255)


def _h_physics_crate(x: int, y: int, w: int, h: int) -> float:
    u, v = x / w, y / h
    edge = min(u, 1.0 - u, v, 1.0 - v)
    if edge < 0.11:
        return 0.92
    if edge < 0.15:
        return 0.2
    if abs((u - 0.5) - (v - 0.5)) < 0.055 or abs((u - 0.5) + (v - 0.5)) < 0.055:
        return 0.85
    return 0.52


def tex_physics_crate_normal(x: int, y: int, w: int, h: int):
    return _normal_from_height(_h_physics_crate, x, y, w, h, strength=2.6)


def tex_physics_crate_mr(x: int, y: int, w: int, h: int):
    u, v = x / w, y / h
    edge = min(u, 1.0 - u, v, 1.0 - v)
    diag = abs((u - 0.5) - (v - 0.5)) < 0.055 or abs((u - 0.5) + (v - 0.5)) < 0.055
    if edge < 0.11 or diag:
        return (255, 92, 180, 255)
    return (255, 160, 80, 255)


def tex_beacon_emissive(x: int, y: int, w: int, h: int):
    v = y / h
    if v > 0.65:
        return (0, 0, 0, 255)
    return (255, 198, 64, 255)


def tex_hazard_emissive(x: int, y: int, w: int, h: int):
    v = y / h
    if v > 0.72:
        return (0, 0, 0, 255)
    return (255, 62, 34, 255)


def tex_bot_emissive(x: int, y: int, w: int, h: int):
    u, v = x / w, y / h
    if u >= 0.5 and v < 0.5:
        cu = (u - 0.5) * 2.0
        cv = v * 2.0
        if 0.14 < cu < 0.86 and 0.30 < cv < 0.66:
            return (65, 238, 255, 255)
    return (0, 0, 0, 255)


# ---------------------------------------------------------------------------
# 3D mesh builders (positions, normals, uvs, indices, optional skin)
# ---------------------------------------------------------------------------

class MeshBuilder:
    def __init__(self) -> None:
        self.pos: List[Tuple[float, float, float]] = []
        self.nrm: List[Tuple[float, float, float]] = []
        self.uv: List[Tuple[float, float]] = []
        self.idx: List[int] = []
        self.joints: List[Tuple[int, int, int, int]] = []
        self.weights: List[Tuple[float, float, float, float]] = []

    def add_tri(self, p0, p1, p2, n0, n1, n2, uv0, uv1, uv2, joint: int = 0) -> None:
        base = len(self.pos)
        for p, n, t in ((p0, n0, uv0), (p1, n1, uv1), (p2, n2, uv2)):
            ln = math.sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]) or 1.0
            self.pos.append((float(p[0]), float(p[1]), float(p[2])))
            self.nrm.append((n[0] / ln, n[1] / ln, n[2] / ln))
            self.uv.append((float(t[0]), float(t[1])))
            self.joints.append((joint, 0, 0, 0))
            self.weights.append((1.0, 0.0, 0.0, 0.0))
        self.idx.extend((base, base + 1, base + 2))

    def add_quad(self, p0, p1, p2, p3, n, uv_rect=(0.02, 0.02, 0.98, 0.98), joint: int = 0) -> None:
        u0, v0, u1, v1 = uv_rect
        self.add_tri(p0, p1, p2, n, n, n, (u0, v1), (u1, v1), (u1, v0), joint)
        self.add_tri(p0, p2, p3, n, n, n, (u0, v1), (u1, v0), (u0, v0), joint)

    def add_box(
        self,
        xmin: float,
        xmax: float,
        ymin: float,
        ymax: float,
        zmin: float,
        zmax: float,
        uv_front=(0.02, 0.02, 0.98, 0.98),
        uv_other=None,
        joint: int = 0,
    ) -> None:
        uo = uv_other if uv_other is not None else uv_front
        # +Z front
        self.add_quad((xmin, ymin, zmax), (xmax, ymin, zmax), (xmax, ymax, zmax), (xmin, ymax, zmax), (0, 0, 1), uv_front, joint)
        # -Z back
        self.add_quad((xmax, ymin, zmin), (xmin, ymin, zmin), (xmin, ymax, zmin), (xmax, ymax, zmin), (0, 0, -1), uo, joint)
        # +X right
        self.add_quad((xmax, ymin, zmax), (xmax, ymin, zmin), (xmax, ymax, zmin), (xmax, ymax, zmax), (1, 0, 0), uo, joint)
        # -X left
        self.add_quad((xmin, ymin, zmin), (xmin, ymin, zmax), (xmin, ymax, zmax), (xmin, ymax, zmin), (-1, 0, 0), uo, joint)
        # +Y top
        self.add_quad((xmin, ymax, zmax), (xmax, ymax, zmax), (xmax, ymax, zmin), (xmin, ymax, zmin), (0, 1, 0), uo, joint)
        # -Y bottom
        self.add_quad((xmin, ymin, zmin), (xmax, ymin, zmin), (xmax, ymin, zmax), (xmin, ymin, zmax), (0, -1, 0), uo, joint)

    def add_cylinder(
        self,
        radius: float,
        y0: float,
        y1: float,
        segments: int = 20,
        uv_v0: float = 0.02,
        uv_v1: float = 0.98,
        joint: int = 0,
    ) -> None:
        for i in range(segments):
            t0 = (i / segments) * math.tau
            t1 = ((i + 1) / segments) * math.tau
            c0, s0 = math.cos(t0), math.sin(t0)
            c1, s1 = math.cos(t1), math.sin(t1)
            u0 = 0.02 + 0.96 * (i / segments)
            u1 = 0.02 + 0.96 * ((i + 1) / segments)
            p00 = (radius * c0, y0, radius * s0)
            p10 = (radius * c1, y0, radius * s1)
            p11 = (radius * c1, y1, radius * s1)
            p01 = (radius * c0, y1, radius * s0)
            n0 = (c0, 0.0, s0)
            n1 = (c1, 0.0, s1)
            self.add_tri(p00, p10, p11, n0, n1, n1, (u0, uv_v1), (u1, uv_v1), (u1, uv_v0), joint)
            self.add_tri(p00, p11, p01, n0, n1, n0, (u0, uv_v1), (u1, uv_v0), (u0, uv_v0), joint)
            # Top & bottom caps
            self.add_tri((0.0, y1, 0.0), p01, p11, (0, 1, 0), (0, 1, 0), (0, 1, 0), (0.5, uv_v0), (u0, uv_v0), (u1, uv_v0), joint)
            self.add_tri((0.0, y0, 0.0), p10, p00, (0, -1, 0), (0, -1, 0), (0, -1, 0), (0.5, uv_v1), (u1, uv_v1), (u0, uv_v1), joint)


def build_arena_tile() -> MeshBuilder:
    # 12x12x12 m cubic floor podium; top surface subdivided into 4x4 3m tiles for ultra-crisp 512px texture.
    m = MeshBuilder()
    sub = 4
    step = 12.0 / sub
    for ix in range(sub):
        for iz in range(sub):
            x0 = -6.0 + ix * step
            x1 = x0 + step
            z0 = -6.0 + iz * step
            z1 = z0 + step
            m.add_quad((x0, 6.0, z1), (x1, 6.0, z1), (x1, 6.0, z0), (x0, 6.0, z0), (0, 1, 0), (0.01, 0.01, 0.99, 0.99))
    # Side skirts down to -6.0 so edge boundaries read as solid podium blocks
    m.add_quad((-6, -6, 6), (6, -6, 6), (6, 6, 6), (-6, 6, 6), (0, 0, 1), (0.01, 0.01, 0.99, 0.99))
    m.add_quad((6, -6, -6), (-6, -6, -6), (-6, 6, -6), (6, 6, -6), (0, 0, -1), (0.01, 0.01, 0.99, 0.99))
    m.add_quad((6, -6, 6), (6, -6, -6), (6, 6, -6), (6, 6, 6), (1, 0, 0), (0.01, 0.01, 0.99, 0.99))
    m.add_quad((-6, -6, -6), (-6, -6, 6), (-6, 6, 6), (-6, 6, -6), (-1, 0, 0), (0.01, 0.01, 0.99, 0.99))
    m.add_quad((-6, -6, -6), (6, -6, -6), (6, -6, 6), (-6, -6, 6), (0, -1, 0), (0.01, 0.01, 0.99, 0.99))
    return m


def build_wall_barrier() -> MeshBuilder:
    # 2.5x2.5x2.5 m reinforced barrier with wider base plinth, main ribbed body, and upper cap
    m = MeshBuilder()
    m.add_box(-1.25, 1.25, -1.25, -0.65, -1.25, 1.25, (0.02, 0.68, 0.98, 0.98))
    m.add_box(-1.12, 1.12, -0.65, 0.95, -1.12, 1.12, (0.02, 0.06, 0.98, 0.65))
    m.add_box(-1.22, 1.22, 0.95, 1.25, -1.22, 1.22, (0.02, 0.02, 0.98, 0.20))
    return m


def build_pillar_chrome() -> MeshBuilder:
    # 4m tall smooth cylindrical PBR chrome column within [-2,2]^3 bounding cube
    m = MeshBuilder()
    m.add_box(-1.25, 1.25, -2.0, -1.55, -1.25, 1.25, (0.05, 0.80, 0.95, 0.95))
    m.add_cylinder(0.82, -1.55, 1.55, segments=24, uv_v0=0.05, uv_v1=0.95)
    m.add_cylinder(1.02, -0.15, 0.15, segments=24, uv_v0=0.12, uv_v1=0.18)
    m.add_box(-1.25, 1.25, 1.55, 2.0, -1.25, 1.25, (0.05, 0.10, 0.95, 0.25))
    return m


def build_step_platform() -> MeshBuilder:
    m = MeshBuilder()
    m.add_box(-0.45, 0.45, -0.45, -0.32, -0.45, 0.45, (0.02, 0.02, 0.98, 0.98))
    m.add_box(-0.42, 0.42, -0.32, 0.34, -0.42, 0.42, (0.02, 0.02, 0.98, 0.98))
    m.add_box(-0.45, 0.45, 0.34, 0.45, -0.45, 0.45, (0.02, 0.02, 0.98, 0.98))
    return m


def build_physics_crate() -> MeshBuilder:
    # 1x1x1m ribbed industrial cargo crate fitting cleanly inside unit half_extents
    m = MeshBuilder()
    m.add_box(-0.46, 0.46, -0.46, 0.46, -0.46, 0.46, (0.02, 0.02, 0.98, 0.98))
    # Outer bumper frame rails
    m.add_box(-0.50, 0.50, -0.50, -0.36, -0.50, 0.50, (0.02, 0.02, 0.98, 0.98))
    m.add_box(-0.50, 0.50, 0.36, 0.50, -0.50, 0.50, (0.02, 0.02, 0.98, 0.98))
    m.add_box(-0.50, -0.36, -0.36, 0.36, -0.50, -0.36, (0.02, 0.02, 0.98, 0.98))
    m.add_box(0.36, 0.50, -0.36, 0.36, -0.50, -0.36, (0.02, 0.02, 0.98, 0.98))
    m.add_box(-0.50, -0.36, -0.36, 0.36, 0.36, 0.50, (0.02, 0.02, 0.98, 0.98))
    m.add_box(0.36, 0.50, -0.36, 0.36, 0.36, 0.50, (0.02, 0.02, 0.98, 0.98))
    return m


def build_beacon_goal() -> MeshBuilder:
    m = MeshBuilder()
    # Base pedestal
    m.add_cylinder(0.65, -0.95, -0.45, segments=8, uv_v0=0.68, uv_v1=0.98)
    # Floating bipyramid crystal in y = [-0.25 .. +0.95]
    top = (0.0, 0.95, 0.0)
    bot = (0.0, -0.25, 0.0)
    ring_y = 0.35
    r = 0.55
    segs = 8
    for i in range(segs):
        t0 = (i / segs) * math.tau
        t1 = ((i + 1) / segs) * math.tau
        p0 = (r * math.cos(t0), ring_y, r * math.sin(t0))
        p1 = (r * math.cos(t1), ring_y, r * math.sin(t1))
        mid = ((t0 + t1) * 0.5)
        nt = (math.cos(mid), 0.7, math.sin(mid))
        nb = (math.cos(mid), -0.7, math.sin(mid))
        u0, u1 = 0.05 + 0.9 * (i / segs), 0.05 + 0.9 * ((i + 1) / segs)
        m.add_tri(p0, p1, top, nt, nt, nt, (u0, 0.50), (u1, 0.50), ((u0 + u1) * 0.5, 0.05))
        m.add_tri(p1, p0, bot, nb, nb, nb, (u1, 0.50), (u0, 0.50), ((u0 + u1) * 0.5, 0.60))
    return m


def build_hazard_core() -> MeshBuilder:
    m = MeshBuilder()
    m.add_box(-0.55, 0.55, -0.95, -0.55, -0.55, 0.55, (0.05, 0.74, 0.95, 0.96))
    # Central glowing core + crossing spike beams
    m.add_box(-0.38, 0.38, -0.38, 0.38, -0.38, 0.38, (0.05, 0.05, 0.95, 0.68))
    m.add_box(-0.68, 0.68, -0.14, 0.14, -0.14, 0.14, (0.05, 0.05, 0.95, 0.68))
    m.add_box(-0.14, 0.14, -0.14, 0.14, -0.68, 0.68, (0.05, 0.05, 0.95, 0.68))
    m.add_box(-0.14, 0.14, -0.55, 0.85, -0.14, 0.14, (0.05, 0.05, 0.95, 0.68))
    return m


def build_bot_character() -> MeshBuilder:
    # Skinned humanoid robot inside [-0.48..0.48, -1.0..1.0, -0.30..0.30] facing +Z.
    # Joint palette indices:
    # 0 = Pelvis, 1 = TorsoHead, 2 = LegL, 3 = LegR, 4 = ArmL, 5 = ArmR
    m = MeshBuilder()
    uv_torso = (0.03, 0.03, 0.47, 0.47)
    uv_visor = (0.53, 0.03, 0.97, 0.47)
    uv_head_shell = (0.53, 0.03, 0.97, 0.12)
    uv_carbon = (0.03, 0.53, 0.47, 0.97)
    uv_accent = (0.53, 0.53, 0.97, 0.97)

    # Pelvis (joint 0)
    m.add_box(-0.24, 0.24, -0.18, 0.02, -0.16, 0.16, uv_carbon, joint=0)
    # Torso + backpack + Head with front cyan visor on +Z (joint 1)
    m.add_box(-0.28, 0.28, 0.02, 0.56, -0.18, 0.18, uv_torso, joint=1)
    m.add_box(-0.18, 0.18, 0.12, 0.48, -0.26, -0.18, uv_accent, joint=1)  # power pack
    m.add_box(-0.19, 0.19, 0.60, 0.98, -0.18, 0.19, uv_visor, uv_other=uv_head_shell, joint=1)
    # Left leg + boot (joint 2, pivot at (-0.14, -0.18, 0))
    m.add_box(-0.23, -0.05, -0.78, -0.18, -0.11, 0.11, uv_carbon, joint=2)
    m.add_box(-0.25, -0.03, -1.00, -0.78, -0.13, 0.18, uv_accent, joint=2)
    # Right leg + boot (joint 3, pivot at (0.14, -0.18, 0))
    m.add_box(0.05, 0.23, -0.78, -0.18, -0.11, 0.11, uv_carbon, joint=3)
    m.add_box(0.03, 0.25, -1.00, -0.78, -0.13, 0.18, uv_accent, joint=3)
    # Left shoulder + forearm (joint 4, pivot at (-0.36, 0.46, 0))
    m.add_box(-0.46, -0.29, 0.36, 0.54, -0.11, 0.11, uv_accent, joint=4)
    m.add_box(-0.44, -0.30, -0.02, 0.36, -0.09, 0.11, uv_carbon, joint=4)
    # Right shoulder + forearm (joint 5, pivot at (0.36, 0.46, 0))
    m.add_box(0.29, 0.46, 0.36, 0.54, -0.11, 0.11, uv_accent, joint=5)
    m.add_box(0.30, 0.44, -0.02, 0.36, -0.09, 0.11, uv_carbon, joint=5)
    return m


# ---------------------------------------------------------------------------
# glTF 2.0 + .bin exporter
# ---------------------------------------------------------------------------

def _pad4(buf: bytearray) -> None:
    while len(buf) % 4 != 0:
        buf.append(0)


def _quat_axis_x(rad: float) -> Tuple[float, float, float, float]:
    h = rad * 0.5
    return (math.sin(h), 0.0, 0.0, math.cos(h))


def _quat_axis_y(rad: float) -> Tuple[float, float, float, float]:
    h = rad * 0.5
    return (0.0, math.sin(h), 0.0, math.cos(h))


def _mat4_inv_translate(tx: float, ty: float, tz: float) -> List[float]:
    # Column-major 4x4 inverse translation matrix
    return [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        -tx, -ty, -tz, 1.0,
    ]


def export_static_gltf(
    stem: str,
    mesh: MeshBuilder,
    texture_filename: str,
    metallic: float,
    roughness: float,
    normal_filename: str | None = None,
    mr_filename: str | None = None,
    emissive_filename: str | None = None,
    emissive_factor: Sequence[float] | None = None,
) -> None:
    buf = bytearray()
    views = []
    accessors = []

    def push_view(data: bytes, target=None) -> int:
        _pad4(buf)
        offset = len(buf)
        buf.extend(data)
        view = {"buffer": 0, "byteOffset": offset, "byteLength": len(data)}
        if target is not None:
            view["target"] = target
        views.append(view)
        return len(views) - 1

    # Positions + min/max required by glTF spec on POSITION
    pos_bytes = bytearray()
    mins = [1e30, 1e30, 1e30]
    maxs = [-1e30, -1e30, -1e30]
    for p in mesh.pos:
        for k in range(3):
            mins[k] = min(mins[k], p[k])
            maxs[k] = max(maxs[k], p[k])
        pos_bytes.extend(struct.pack("<3f", *p))
    v_pos = push_view(bytes(pos_bytes), 34962)
    accessors.append({
        "bufferView": v_pos, "componentType": 5126, "count": len(mesh.pos),
        "type": "VEC3", "min": mins, "max": maxs,
    })

    nrm_bytes = bytearray()
    for n in mesh.nrm:
        nrm_bytes.extend(struct.pack("<3f", *n))
    v_nrm = push_view(bytes(nrm_bytes), 34962)
    accessors.append({"bufferView": v_nrm, "componentType": 5126, "count": len(mesh.nrm), "type": "VEC3"})

    uv_bytes = bytearray()
    for t in mesh.uv:
        uv_bytes.extend(struct.pack("<2f", *t))
    v_uv = push_view(bytes(uv_bytes), 34962)
    accessors.append({"bufferView": v_uv, "componentType": 5126, "count": len(mesh.uv), "type": "VEC2"})

    idx_bytes = bytearray()
    for i in mesh.idx:
        idx_bytes.extend(struct.pack("<H", i))
    v_idx = push_view(bytes(idx_bytes), 34963)
    accessors.append({"bufferView": v_idx, "componentType": 5123, "count": len(mesh.idx), "type": "SCALAR"})

    _pad4(buf)
    bin_name = f"{stem}.bin"
    (ASSETS / bin_name).write_bytes(bytes(buf))

    images = [{"uri": texture_filename}]
    textures = [{"source": 0}]
    pbr = {
        "baseColorTexture": {"index": 0},
        "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
        "metallicFactor": metallic,
        "roughnessFactor": roughness,
    }
    material = {
        "name": f"{stem}_mat",
        "pbrMetallicRoughness": pbr,
    }
    if mr_filename is not None:
        idx = len(images)
        images.append({"uri": mr_filename})
        textures.append({"source": idx})
        pbr["metallicRoughnessTexture"] = {"index": idx}
        pbr["metallicFactor"] = 1.0
        pbr["roughnessFactor"] = 1.0
    if normal_filename is not None:
        idx = len(images)
        images.append({"uri": normal_filename})
        textures.append({"source": idx})
        material["normalTexture"] = {"index": idx, "scale": 1.0}
    if emissive_filename is not None:
        idx = len(images)
        images.append({"uri": emissive_filename})
        textures.append({"source": idx})
        material["emissiveTexture"] = {"index": idx}
        material["emissiveFactor"] = list(emissive_factor or [1.0, 1.0, 1.0])

    doc = {
        "asset": {"version": "2.0", "generator": "LuxuryEngine generate_polygon3d.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": stem, "mesh": 0}],
        "meshes": [{"name": stem, "primitives": [{
            "mode": 4,
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "indices": 3,
            "material": 0,
        }]}],
        "materials": [material],
        "textures": textures,
        "images": images,
        "buffers": [{"uri": bin_name, "byteLength": len(buf)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    (ASSETS / f"{stem}.gltf").write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")


def export_skinned_bot_gltf(
    stem: str,
    mesh: MeshBuilder,
    texture_filename: str,
    emissive_filename: str | None = None,
) -> None:
    buf = bytearray()
    views = []
    accessors = []

    def push_view(data: bytes) -> int:
        _pad4(buf)
        offset = len(buf)
        buf.extend(data)
        views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(data)})
        return len(views) - 1

    # 0: POSITION
    pos_bytes = bytearray()
    mins = [1e30, 1e30, 1e30]
    maxs = [-1e30, -1e30, -1e30]
    for p in mesh.pos:
        for k in range(3):
            mins[k] = min(mins[k], p[k])
            maxs[k] = max(maxs[k], p[k])
        pos_bytes.extend(struct.pack("<3f", *p))
    accessors.append({
        "bufferView": push_view(bytes(pos_bytes)), "componentType": 5126,
        "count": len(mesh.pos), "type": "VEC3", "min": mins, "max": maxs,
    })

    # 1: NORMAL
    nrm_bytes = b"".join(struct.pack("<3f", *n) for n in mesh.nrm)
    accessors.append({"bufferView": push_view(nrm_bytes), "componentType": 5126, "count": len(mesh.nrm), "type": "VEC3"})

    # 2: TEXCOORD_0
    uv_bytes = b"".join(struct.pack("<2f", *t) for t in mesh.uv)
    accessors.append({"bufferView": push_view(uv_bytes), "componentType": 5126, "count": len(mesh.uv), "type": "VEC2"})

    # 3: INDICES
    idx_bytes = b"".join(struct.pack("<H", i) for i in mesh.idx)
    accessors.append({"bufferView": push_view(idx_bytes), "componentType": 5123, "count": len(mesh.idx), "type": "SCALAR"})

    # 4: JOINTS_0 (VEC4 u8)
    j_bytes = b"".join(struct.pack("<4B", *j) for j in mesh.joints)
    accessors.append({"bufferView": push_view(j_bytes), "componentType": 5121, "count": len(mesh.joints), "type": "VEC4"})

    # 5: WEIGHTS_0 (VEC4 f32)
    w_bytes = b"".join(struct.pack("<4f", *w) for w in mesh.weights)
    accessors.append({"bufferView": push_view(w_bytes), "componentType": 5126, "count": len(mesh.weights), "type": "VEC4"})

    # Joint pivots (6 joints -> nodes 2..7):
    pivots = [
        (0.0, 0.0, 0.0),    # 2 Pelvis
        (0.0, 0.10, 0.0),   # 3 TorsoHead
        (-0.14, -0.18, 0.0),# 4 LegL
        (0.14, -0.18, 0.0), # 5 LegR
        (-0.36, 0.46, 0.0), # 6 ArmL
        (0.36, 0.46, 0.0),  # 7 ArmR
    ]
    # 6: inverseBindMatrices
    ibm_bytes = bytearray()
    for p in pivots:
        ibm_bytes.extend(struct.pack("<16f", *_mat4_inv_translate(*p)))
    accessors.append({"bufferView": push_view(bytes(ibm_bytes)), "componentType": 5126, "count": len(pivots), "type": "MAT4"})

    # 7: Animation timestamps (5 keyframes over 0.8s loop)
    times = [0.0, 0.2, 0.4, 0.6, 0.8]
    t_bytes = struct.pack("<5f", *times)
    acc_time = len(accessors)
    accessors.append({"bufferView": push_view(t_bytes), "componentType": 5126, "count": 5, "type": "SCALAR", "min": [0.0], "max": [0.8]})

    # Animation curves for TorsoHead, LegL, LegR, ArmL, ArmR + pelvis/limb stride drop
    # so the planted foot stays close to the floor during full walk cycles.
    swing_leg = 0.42
    swing_arm = 0.42
    twist_torso = 0.12
    stride_drop = 0.055
    curves = [
        (3, [_quat_axis_y(0.0), _quat_axis_y(twist_torso), _quat_axis_y(0.0), _quat_axis_y(-twist_torso), _quat_axis_y(0.0)]),
        (4, [_quat_axis_x(0.0), _quat_axis_x(swing_leg), _quat_axis_x(0.0), _quat_axis_x(-swing_leg), _quat_axis_x(0.0)]),
        (5, [_quat_axis_x(0.0), _quat_axis_x(-swing_leg), _quat_axis_x(0.0), _quat_axis_x(swing_leg), _quat_axis_x(0.0)]),
        (6, [_quat_axis_x(0.0), _quat_axis_x(-swing_arm), _quat_axis_x(0.0), _quat_axis_x(swing_arm), _quat_axis_x(0.0)]),
        (7, [_quat_axis_x(0.0), _quat_axis_x(swing_arm), _quat_axis_x(0.0), _quat_axis_x(-swing_arm), _quat_axis_x(0.0)]),
    ]
    samplers = []
    channels = []
    for node_idx, quats in curves:
        q_bytes = b"".join(struct.pack("<4f", *q) for q in quats)
        acc_out = len(accessors)
        accessors.append({"bufferView": push_view(q_bytes), "componentType": 5126, "count": 5, "type": "VEC4"})
        s_idx = len(samplers)
        samplers.append({"input": acc_time, "output": acc_out, "interpolation": "LINEAR"})
        channels.append({"sampler": s_idx, "target": {"node": node_idx, "path": "rotation"}})
    for joint_i, (px, py, pz) in enumerate(pivots):
        node_idx = 2 + joint_i
        t_keys = [
            (px, py, pz),
            (px, py - stride_drop, pz),
            (px, py, pz),
            (px, py - stride_drop, pz),
            (px, py, pz),
        ]
        t_vals = b"".join(struct.pack("<3f", *tv) for tv in t_keys)
        acc_out = len(accessors)
        accessors.append({"bufferView": push_view(t_vals), "componentType": 5126, "count": 5, "type": "VEC3"})
        s_idx = len(samplers)
        samplers.append({"input": acc_time, "output": acc_out, "interpolation": "LINEAR"})
        channels.append({"sampler": s_idx, "target": {"node": node_idx, "path": "translation"}})

    _pad4(buf)
    bin_name = f"{stem}.bin"
    (ASSETS / bin_name).write_bytes(bytes(buf))

    images = [{"uri": texture_filename}]
    textures = [{"source": 0}]
    material = {
        "name": "BotArmorMat",
        "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0},
            "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
            "metallicFactor": 0.72,
            "roughnessFactor": 0.28,
        },
    }
    if emissive_filename is not None:
        idx = len(images)
        images.append({"uri": emissive_filename})
        textures.append({"source": idx})
        material["emissiveTexture"] = {"index": idx}
        material["emissiveFactor"] = [0.4, 1.5, 1.8]

    doc = {
        "asset": {"version": "2.0", "generator": "LuxuryEngine generate_polygon3d.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "BotRig", "children": [1, 2, 3, 4, 5, 6, 7]},
            {"name": "BotBody", "mesh": 0, "skin": 0},
            {"name": "Pelvis", "translation": list(pivots[0])},
            {"name": "TorsoHead", "translation": list(pivots[1])},
            {"name": "LegL", "translation": list(pivots[2])},
            {"name": "LegR", "translation": list(pivots[3])},
            {"name": "ArmL", "translation": list(pivots[4])},
            {"name": "ArmR", "translation": list(pivots[5])},
        ],
        "skins": [{"name": "BotSkeleton", "joints": [2, 3, 4, 5, 6, 7], "inverseBindMatrices": 6}],
        "animations": [{"name": "Walk", "samplers": samplers, "channels": channels}],
        "meshes": [{"name": "BotMesh", "primitives": [{
            "mode": 4,
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 4, "WEIGHTS_0": 5},
            "indices": 3,
            "material": 0,
        }]}],
        "materials": [material],
        "textures": textures,
        "images": images,
        "buffers": [{"uri": bin_name, "byteLength": len(buf)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    (ASSETS / f"{stem}.gltf").write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")


# ---------------------------------------------------------------------------
# Project & 3D Polygon Scene assembly (pure 3D, schema 6)
# ---------------------------------------------------------------------------

ID_FLOOR_ASSET   = "11000000-0000-4000-8000-000000000001"
ID_WALL_ASSET    = "11000000-0000-4000-8000-000000000002"
ID_PILLAR_ASSET  = "11000000-0000-4000-8000-000000000003"
ID_STEP_ASSET    = "11000000-0000-4000-8000-000000000004"
ID_BEACON_ASSET  = "11000000-0000-4000-8000-000000000005"
ID_HAZARD_ASSET  = "11000000-0000-4000-8000-000000000006"
ID_BOT_ASSET     = "11000000-0000-4000-8000-000000000007"
ID_CRATE_ASSET   = "11000000-0000-4000-8000-000000000008"


def uid(group: int, idx: int) -> str:
    return f"22{group:02x}0000-0000-4000-8000-{idx:012x}"


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)

    # 1. Textures (high-resolution crisp procedural PBR albedo, normal, metallic-roughness & emissive maps)
    write_png(ASSETS / "floor_concrete.png", 1024, 1024, tex_floor_concrete)
    write_png(ASSETS / "floor_concrete_normal.png", 512, 512, tex_floor_concrete_normal, srgb=False)
    write_png(ASSETS / "floor_concrete_mr.png", 512, 512, tex_floor_concrete_mr, srgb=False)
    write_png(ASSETS / "barrier_hazard.png", 512, 512, tex_barrier_hazard)
    write_png(ASSETS / "barrier_hazard_normal.png", 512, 512, tex_barrier_hazard_normal, srgb=False)
    write_png(ASSETS / "barrier_hazard_mr.png", 512, 512, tex_barrier_hazard_mr, srgb=False)
    write_png(ASSETS / "pillar_chrome.png", 512, 512, tex_pillar_chrome)
    write_png(ASSETS / "pillar_chrome_normal.png", 512, 512, tex_pillar_chrome_normal, srgb=False)
    write_png(ASSETS / "pillar_chrome_mr.png", 512, 512, tex_pillar_chrome_mr, srgb=False)
    write_png(ASSETS / "platform_grid.png", 512, 512, tex_platform_grid)
    write_png(ASSETS / "platform_grid_normal.png", 512, 512, tex_platform_grid_normal, srgb=False)
    write_png(ASSETS / "platform_grid_mr.png", 512, 512, tex_platform_grid_mr, srgb=False)
    write_png(ASSETS / "beacon_gold.png", 512, 512, tex_beacon_gold)
    write_png(ASSETS / "beacon_gold_emissive.png", 256, 256, tex_beacon_emissive)
    write_png(ASSETS / "hazard_core.png", 512, 512, tex_hazard_core)
    write_png(ASSETS / "hazard_core_emissive.png", 256, 256, tex_hazard_emissive)
    write_png(ASSETS / "bot_armor.png", 512, 512, tex_bot_armor)
    write_png(ASSETS / "bot_armor_emissive.png", 256, 256, tex_bot_emissive)
    write_png(ASSETS / "crate_physics.png", 512, 512, tex_physics_crate)
    write_png(ASSETS / "crate_physics_normal.png", 512, 512, tex_physics_crate_normal, srgb=False)
    write_png(ASSETS / "crate_physics_mr.png", 512, 512, tex_physics_crate_mr, srgb=False)

    # 2. glTF models
    export_static_gltf(
        "arena_tile", build_arena_tile(), "floor_concrete.png", metallic=0.08, roughness=0.86,
        normal_filename="floor_concrete_normal.png", mr_filename="floor_concrete_mr.png",
    )
    export_static_gltf(
        "wall_barrier", build_wall_barrier(), "barrier_hazard.png", metallic=0.25, roughness=0.55,
        normal_filename="barrier_hazard_normal.png", mr_filename="barrier_hazard_mr.png",
    )
    export_static_gltf(
        "pillar_chrome", build_pillar_chrome(), "pillar_chrome.png", metallic=0.92, roughness=0.18,
        normal_filename="pillar_chrome_normal.png", mr_filename="pillar_chrome_mr.png",
    )
    export_static_gltf(
        "step_platform", build_step_platform(), "platform_grid.png", metallic=0.65, roughness=0.38,
        normal_filename="platform_grid_normal.png", mr_filename="platform_grid_mr.png",
    )
    export_static_gltf(
        "beacon_goal", build_beacon_goal(), "beacon_gold.png", metallic=0.95, roughness=0.14,
        emissive_filename="beacon_gold_emissive.png", emissive_factor=[1.65, 1.25, 0.35],
    )
    export_static_gltf(
        "hazard_core", build_hazard_core(), "hazard_core.png", metallic=0.72, roughness=0.32,
        emissive_filename="hazard_core_emissive.png", emissive_factor=[1.75, 0.30, 0.22],
    )
    export_skinned_bot_gltf("bot_character", build_bot_character(), "bot_armor.png", "bot_armor_emissive.png")
    export_static_gltf(
        "crate_physics", build_physics_crate(), "crate_physics.png", metallic=0.45, roughness=0.42,
        normal_filename="crate_physics_normal.png", mr_filename="crate_physics_mr.png",
    )

    # 2b. Procedural 16-bit PCM WAV ambient harmonic hum loop (0.5 s @ 48 kHz)
    ID_HUM_WAV_ASSET = "55550000-0000-4000-8000-000000000090"
    wav_sr = 48000
    wav_samples = int(wav_sr * 0.5)
    pcm = bytearray()
    for i in range(wav_samples):
        t = i / wav_sr
        val = 0.22 * math.sin(2.0 * math.pi * 220.0 * t) + 0.14 * math.sin(2.0 * math.pi * 330.0 * t)
        pcm.extend(struct.pack("<h", int(max(-1.0, min(1.0, val)) * 32767.0)))
    riff_len = 36 + len(pcm)
    wav_header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF", riff_len, b"WAVE", b"fmt ", 16, 1, 1, wav_sr, wav_sr * 2, 2, 16, b"data", len(pcm)
    )
    (ASSETS / "beacon_hum.wav").write_bytes(wav_header + bytes(pcm))

    # 3. Manifest
    manifest = {
        "schema_version": 1,
        "project_id": "33330000-0000-4000-8000-000000000001",
        "name": "Polygon3D",
        "startup_scene": "main.scene.json",
        "assets": [
            {"id": ID_FLOOR_ASSET, "path": "assets/arena_tile.gltf"},
            {"id": ID_WALL_ASSET, "path": "assets/wall_barrier.gltf"},
            {"id": ID_PILLAR_ASSET, "path": "assets/pillar_chrome.gltf"},
            {"id": ID_STEP_ASSET, "path": "assets/step_platform.gltf"},
            {"id": ID_BEACON_ASSET, "path": "assets/beacon_goal.gltf"},
            {"id": ID_HAZARD_ASSET, "path": "assets/hazard_core.gltf"},
            {"id": ID_BOT_ASSET, "path": "assets/bot_character.gltf"},
            {"id": ID_CRATE_ASSET, "path": "assets/crate_physics.gltf"},
            {"id": ID_HUM_WAV_ASSET, "path": "assets/beacon_hum.wav"},
        ],
    }
    (OUT / "luxury.project.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    # 4. Scene 3D (pure schema 6, every physical/visual structure carries textured 3D glTF mesh)
    bodies = []
    char_id = uid(1, 1)
    bodies.append({
        "id": char_id,
        "name": "TestBot",
        "half_extents": [0.46, 1.0, 0.46],
        "center": [0.0, 1.0, 4.0],
        "dynamic": True,
        "shape": "capsule",
        "asset": {"asset_id": ID_BOT_ASSET, "node": 1},
    })

    # 3x3 tiled concrete floor slabs (36m x 36m total, top strictly at y = 0.0)
    idx = 1
    for ix in (-1, 0, 1):
        for iz in (-1, 0, 1):
            bodies.append({
                "id": uid(2, idx),
                "name": f"ArenaFloor_{idx}",
                "half_extents": [6.0, 6.0, 6.0],
                "center": [ix * 12.0, -6.0, iz * 12.0],
                "dynamic": False,
                "asset": {"asset_id": ID_FLOOR_ASSET, "node": 0},
            })
            idx += 1

    # Metallic chrome pillars framing the outer arena gallery (Schema 7 capsule colliders)
    pillar_coords = [
        (-12.0, -9.0), (-12.0, -1.5), (-12.0, 6.0),
        (12.0, -9.0), (12.0, -1.5), (12.0, 6.0),
        (-5.5, -13.0), (5.5, -13.0),
    ]
    for p_i, (px, pz) in enumerate(pillar_coords, start=1):
        bodies.append({
            "id": uid(3, p_i),
            "name": f"ChromePillar_{p_i}",
            "half_extents": [2.0, 2.0, 2.0],
            "center": [px, 2.0, pz],
            "dynamic": False,
            "shape": "capsule",
            "asset": {"asset_id": ID_PILLAR_ASSET, "node": 0},
        })

    # Slide-test reinforced barriers (east wall & north backstop, edge-touching without overlap)
    wall_coords = [
        (3.75, -1.25), (3.75, 1.25), (3.75, 3.75),
        (-3.75, -9.5), (-1.25, -9.5), (1.25, -9.5), (3.75, -9.5),
    ]
    for w_i, (wx, wz) in enumerate(wall_coords, start=1):
        bodies.append({
            "id": uid(4, w_i),
            "name": f"SlideBarrier_{w_i}",
            "half_extents": [1.25, 1.25, 1.25],
            "center": [wx, 1.25, wz],
            "dynamic": False,
            "asset": {"asset_id": ID_WALL_ASSET, "node": 0},
        })

    # Jump-test stepped metal platforms (height 0.90m, reachable with JUMP_SPEED=5.0 -> 1.27m peak)
    step_specs = [
        (-1.62, 0.45, -2.50), (-0.70, 0.45, -2.50),
        (-1.62, 0.45, -3.42), (-0.70, 0.45, -3.42),
        (1.60, 0.45, -5.50), (2.52, 0.45, -5.50),
    ]
    for s_i, (sx, sy, sz) in enumerate(step_specs, start=1):
        bodies.append({
            "id": uid(5, s_i),
            "name": f"StepPlatform_{s_i}",
            "half_extents": [0.45, 0.45, 0.45],
            "center": [sx, sy, sz],
            "dynamic": False,
            "asset": {"asset_id": ID_STEP_ASSET, "node": 0},
        })

    # 3D beacon crystals & hazard reactor visuals centered inside larger trigger volumes
    bodies.append({
        "id": uid(6, 1),
        "name": "GoalBeaconSouthEast_Mesh",
        "half_extents": [0.60, 0.60, 0.60],
        "center": [6.5, 0.60, 1.25],
        "dynamic": False,
        "asset": {"asset_id": ID_BEACON_ASSET, "node": 0},
    })
    bodies.append({
        "id": uid(6, 2),
        "name": "GoalBeaconNorth_Mesh",
        "half_extents": [0.60, 0.60, 0.60],
        "center": [0.0, 0.60, -6.5],
        "dynamic": False,
        "asset": {"asset_id": ID_BEACON_ASSET, "node": 0},
    })
    bodies.append({
        "id": uid(7, 1),
        "name": "HazardReactorWest_Mesh",
        "half_extents": [0.60, 0.60, 0.60],
        "center": [-4.2, 0.60, 4.0],
        "dynamic": False,
        "asset": {"asset_id": ID_HAZARD_ASSET, "node": 0},
    })
    bodies.append({
        "id": uid(7, 2),
        "name": "HazardReactorNorthWest_Mesh",
        "half_extents": [0.60, 0.60, 0.60],
        "center": [-6.5, 0.60, -3.0],
        "dynamic": False,
        "asset": {"asset_id": ID_HAZARD_ASSET, "node": 0},
    })

    # Dynamic 3D physics crates (pushable cargo, gravity drop & platform rest)
    crate_specs = [
        ("PhysicsCrate_1", [-2.2, 0.55, 6.2], [0.55, 0.55, 0.55]),
        ("PhysicsCrate_2", [-5.5, 3.20, 7.2], [0.55, 0.55, 0.55]),
        ("PhysicsCrate_3", [1.60, 1.46, -5.50], [0.45, 0.55, 0.45]),
    ]
    for c_i, (cname, ccenter, chalf) in enumerate(crate_specs, start=1):
        entry = {
            "id": uid(10, c_i),
            "name": cname,
            "half_extents": chalf,
            "center": ccenter,
            "dynamic": True,
            "asset": {"asset_id": ID_CRATE_ASSET, "node": 0},
        }
        if c_i == 1:
            entry["material"] = "wood"
            entry["mass_kg"] = 28.0
        bodies.append(entry)

    # Schema 7 Sector: 18-deg textured ramp (`RampWest`), 4-step staircase (`StairStep_1..4`),
    # and rotated diagonal barriers (`AngledBarrier_1..2`) in clear arena lanes visible from hero cam.
    ramp_q = _quat_axis_x(math.radians(-18.0))
    bodies.append({
        "id": uid(11, 1),
        "name": "RampWest",
        "half_extents": [0.45, 0.45, 0.45],
        "center": [-8.4, 0.95, 3.5],
        "dynamic": False,
        "rotation_xyzw": [round(v, 6) for v in ramp_q],
        "scale": [2.7, 0.45, 7.2],
        "shape": "box",
        "asset": {"asset_id": ID_STEP_ASSET, "node": 0},
    })
    for st_i in range(1, 5):
        h = 0.28 * st_i
        bodies.append({
            "id": uid(12, st_i),
            "name": f"StairStep_{st_i}",
            "half_extents": [0.45, 0.45, 0.45],
            "center": [5.2 + (st_i - 1) * 1.0, h * 0.5, 8.4],
            "dynamic": False,
            "scale": [1.1, round(h / 0.90, 6), 2.4],
            "shape": "box",
            "asset": {"asset_id": ID_STEP_ASSET, "node": 0},
        })
    angled_specs = [
        ("AngledBarrier_1", [-8.5, 1.0, -7.5], math.radians(30.0)),
        ("AngledBarrier_2", [8.5, 1.0, -7.5], math.radians(-25.0)),
    ]
    for a_i, (aname, acenter, yaw) in enumerate(angled_specs, start=1):
        aq = _quat_axis_y(yaw)
        bodies.append({
            "id": uid(13, a_i),
            "name": aname,
            "half_extents": [1.25, 1.25, 1.25],
            "center": acenter,
            "dynamic": False,
            "rotation_xyzw": [round(v, 6) for v in aq],
            "scale": [1.4, 0.8, 0.35],
            "shape": "box",
            "asset": {"asset_id": ID_WALL_ASSET, "node": 0},
        })

    # Schema 8 Sector: ElevatorPlatform (Linear Mover), SlidingGate + GateSwitch (Interactive [E]),
    # and PatrolDrone (Patrol Mover) in the clean North Sanctuary plaza (z <= -11.5).
    elevator_id = uid(14, 1)
    gate_id = uid(14, 2)
    drone_id = uid(14, 3)
    bodies.append({
        "id": elevator_id,
        "name": "ElevatorPlatform",
        "half_extents": [0.45, 0.45, 0.45],
        "center": [0.0, 0.20, -13.5],
        "dynamic": False,
        "scale": [2.6, 0.44, 2.6],
        "shape": "box",
        "tags": ["platform", "elevator"],
        "mover": {
            "kind": "linear",
            "delta": [0.0, 2.6, 0.0],
            "speed": 1.3,
            "ping_pong": True,
        },
        "asset": {"asset_id": ID_STEP_ASSET, "node": 0},
    })
    bodies.append({
        "id": gate_id,
        "name": "SlidingGate",
        "half_extents": [1.25, 1.25, 1.25],
        "center": [0.0, 1.25, -11.6],
        "dynamic": False,
        "scale": [1.0, 1.0, 0.25],
        "shape": "box",
        "active": True,
        "tags": ["gate"],
        "asset": {"asset_id": ID_WALL_ASSET, "node": 0},
    })
    bodies.append({
        "id": drone_id,
        "name": "PatrolDrone",
        "half_extents": [0.60, 0.60, 0.60],
        "center": [0.0, 2.2, -16.0],
        "dynamic": False,
        "scale": [0.80, 0.80, 0.80],
        "shape": "sphere",
        "tags": ["drone"],
        "mover": {
            "kind": "patrol",
            "waypoints": [[-2.5, 2.2, -16.0], [2.5, 2.2, -16.0]],
            "speed": 2.0,
            "ping_pong": True,
        },
        "asset": {"asset_id": ID_HAZARD_ASSET, "node": 0},
    })

    # Triggers wrap the Beacon crystals, Hazard reactors, and Schema 8 Interactive Switch
    triggers = [
        {
            "id": uid(8, 1),
            "name": "GoalAlpha",
            "kind": "goal",
            "half_extents": [1.35, 1.2, 1.35],
            "center": [6.5, 1.2, 1.25],
        },
        {
            "id": uid(8, 2),
            "name": "GoalBeta",
            "kind": "goal",
            "half_extents": [1.35, 1.2, 1.35],
            "center": [0.0, 1.2, -6.5],
        },
        {
            "id": uid(9, 1),
            "name": "HazardWest",
            "kind": "hazard",
            "half_extents": [1.25, 1.2, 1.25],
            "center": [-4.2, 1.2, 4.0],
        },
        {
            "id": uid(9, 2),
            "name": "HazardNorthWest",
            "kind": "hazard",
            "half_extents": [1.25, 1.2, 1.25],
            "center": [-6.5, 1.2, -3.0],
        },
        {
            "id": uid(15, 1),
            "name": "GateSwitch",
            "kind": "interactive",
            "half_extents": [1.1, 1.0, 1.1],
            "center": [2.2, 1.0, -11.6],
            "tags": ["switch"],
            "action": {
                "op": "toggle_body_active",
                "target_body": gate_id,
            },
        },
    ]

    scene = {
        "schema_version": 10,
        "id": "33330000-0000-4000-8000-000000000002",
        "name": "Polygon3D_Arena",
        "entities": [],
        "gameplay": None,
        "scene3d": {
            "bodies": bodies,
            "triggers": triggers,
            "character": char_id,
            "speed": 5.5,
            "gravity": 9.81,
            "camera": {
                "fov_y": 58.0,
                "near": 0.15,
                "far": 140.0,
                "eye": [0.0, 4.6, 10.6],
                "forward": [0.0, -0.30, -1.0],
                "up": [0.0, 1.0, 0.0],
            },
            "light": {"direction": [0.42, -0.78, -0.46]},
            "lights": [
                {
                    "id": uid(16, 1),
                    "name": "NorthSpot",
                    "kind": "spot",
                    "position": [0.0, 6.2, -5.5],
                    "direction": [0.0, -0.92, -0.39],
                    "color": [0.95, 0.88, 0.72],
                    "intensity": 10.0,
                    "radius": 18.0,
                    "inner_cone_deg": 20.0,
                    "outer_cone_deg": 42.0,
                },
                {
                    "id": uid(16, 2),
                    "name": "RampPoint",
                    "kind": "point",
                    "position": [-8.4, 3.6, 3.5],
                    "color": [0.40, 0.78, 1.0],
                    "intensity": 6.0,
                    "radius": 11.0,
                },
            ],
            "atmosphere": {
                "sky_zenith": [0.11, 0.27, 0.62],
                "sky_horizon": [0.56, 0.72, 0.90],
                "sky_ground": [0.10, 0.11, 0.14],
                "fog_color": [0.54, 0.68, 0.85],
                "fog_density": 0.006,
                "fog_start": 16.0,
                "fog_height_falloff": 0.14,
            },
            "audio_emitters": [
                {
                    "id": uid(17, 1),
                    "name": "GoalNorthHum",
                    "audio_asset": ID_HUM_WAV_ASSET,
                    "center": [0.0, 1.2, -6.5],
                    "radius": 18.0,
                    "volume": 0.55,
                    "bus": "ambient_music",
                    "looped": True,
                    "autoplay": True,
                }
            ],
            "particle_emitters": [
                {
                    "id": uid(18, 1),
                    "name": "BeaconNorthEmbers",
                    "center": [0.0, 1.2, -6.5],
                    "rate": 40.0,
                    "lifetime": 1.4,
                    "speed": 2.2,
                    "spread": 0.75,
                    "size": 0.22,
                    "color_start": [1.6, 1.1, 0.25, 0.95],
                    "color_end": [1.0, 0.35, 0.05, 0.0],
                    "gravity": 0.6,
                },
                {
                    "id": uid(18, 2),
                    "name": "HazardWestSparks",
                    "center": [-4.2, 1.1, 4.0],
                    "rate": 32.0,
                    "lifetime": 1.0,
                    "speed": 2.8,
                    "spread": 0.9,
                    "size": 0.18,
                    "color_start": [1.5, 0.28, 0.45, 0.95],
                    "color_end": [0.7, 0.05, 0.3, 0.0],
                    "gravity": -2.5,
                },
            ],
        },
    }
    # Verify zero dynamic pairwise overlap before writing scene file
    for i in range(len(bodies)):
        a = bodies[i]
        sa = a.get("scale", [1.0, 1.0, 1.0])
        for j in range(i + 1, len(bodies)):
            b = bodies[j]
            if not a["dynamic"] and not b["dynamic"]:
                continue
            sb = b.get("scale", [1.0, 1.0, 1.0])
            overlap = all(
                (a["center"][k] - a["half_extents"][k] * sa[k]) < (b["center"][k] + b["half_extents"][k] * sb[k])
                and (a["center"][k] + a["half_extents"][k] * sa[k]) > (b["center"][k] - b["half_extents"][k] * sb[k])
                for k in range(3)
            )
            if overlap:
                raise RuntimeError(f"Dynamic AABB overlap between {a['name']} and {b['name']}")

    (OUT / "main.scene.json").write_text(json.dumps(scene, indent=2) + "\n", encoding="utf-8")
    print(f"Generated Polygon3D project at {OUT} ({len(bodies)} 3D mesh bodies, {len(triggers)} triggers)")


if __name__ == "__main__":
    main()
