#!/usr/bin/env python3
"""Generates all low-poly 3D assets for Quiet Bay Beacon via Sculta (--strict),
saves 4-view PNG previews, and converts Sculta GLB exports into LuxuryEngine's
strict relative-URI .gltf + .bin subset (node 0 = root subtree, POSITION +
NORMAL + TEXCOORD_0, PBR metallic/roughness + emissiveFactor).
Also synthesizes seamless procedural PCM .wav ambient coastal audio."""
from __future__ import annotations

import json
import math
import random
import struct
import subprocess
import sys
import wave
from pathlib import Path
from typing import Dict, List, Tuple

GAME_DIR = Path(__file__).resolve().parent.parent
TOOLS_DIR = GAME_DIR / "tools"
SCULTA_DIR = TOOLS_DIR / "sculta"
PREVIEWS_DIR = GAME_DIR / "previews"
ASSETS_DIR = GAME_DIR / "assets"

SCULTA_DIR.mkdir(parents=True, exist_ok=True)
PREVIEWS_DIR.mkdir(parents=True, exist_ok=True)
ASSETS_DIR.mkdir(parents=True, exist_ok=True)

# ---------------------------------------------------------------------------
# Sculta-Pipe low-poly Nordic dusk assets (Z-up, meters, WT=ok NM=0)
# ---------------------------------------------------------------------------

ASSETS_SCULTA: Dict[str, str] = {
    "lighthouse": """
// Quiet Bay Beacon - Hero Lighthouse (Z-up, ~18 m tall, door facing +Y -> -Z/+Z in glTF)
plinth = cyl(3.4, 1.8, segs=10, z0=0.0)
  | mat("stone_base", color=(0.34, 0.37, 0.42), roughness=0.92)

shaft_bot = cone(2.85, 2.45, 3.6, z0=1.7)
  | mat("cream_plaster", color=(0.90, 0.86, 0.78), roughness=0.78)
shaft_red1 = cone(2.48, 2.12, 3.2, z0=5.2)
  | mat("rust_red", color=(0.74, 0.22, 0.17), roughness=0.72)
shaft_mid = cone(2.14, 1.82, 3.0, z0=8.3)
  | mat("cream_plaster2", color=(0.90, 0.86, 0.78), roughness=0.78)
shaft_red2 = cone(1.84, 1.62, 2.1, z0=11.2)
  | mat("rust_red2", color=(0.74, 0.22, 0.17), roughness=0.72)

gallery = cyl(2.65, 0.42, segs=12, z0=13.2)
  | mat("dark_iron", color=(0.16, 0.19, 0.23), metallic=0.75, roughness=0.45)

rail_ring = torus(2.48, 0.08)
  | move(0, 0, 14.55)
  | mat("rail_iron", color=(0.14, 0.17, 0.21), metallic=0.75, roughness=0.42)

def rail_post(i) = cyl(0.06, 1.0, segs=6, z0=13.58)
  | move(2.48 * cos(2 * pi * i / 8), 2.48 * sin(2 * pi * i / 8), 0)
posts = rail_post(0)
  | add(rail_post(1)) | add(rail_post(2)) | add(rail_post(3))
  | add(rail_post(4)) | add(rail_post(5)) | add(rail_post(6)) | add(rail_post(7))
  | mat("rail_posts", color=(0.14, 0.17, 0.21), metallic=0.75, roughness=0.42)

lantern_room = cyl(1.38, 2.05, segs=8, z0=13.6)
  | mat("lantern_glass", color=(0.95, 0.85, 0.62), roughness=0.22, emissive=(1.0, 0.76, 0.36), emissive_strength=0.35)

roof = cone(1.85, 0.08, 1.85, z0=15.6)
  | mat("slate_roof", color=(0.18, 0.23, 0.28), metallic=0.4, roughness=0.55)

finial = sphere(0.24)
  | move(0, 0, 17.65)
  | mat("brass_finial", color=(0.86, 0.68, 0.28), metallic=0.9, roughness=0.28)

door_frame = box(1.35, 0.85, 2.35, z0=1.7)
  | move(0, -2.55, 0)
  | mat("door_timber", color=(0.24, 0.16, 0.11), roughness=0.88)

door_lamp = sphere(0.22)
  | move(0, -3.05, 3.25)
  | mat("warm_lamp", color=(1.0, 0.82, 0.44), emissive=(1.0, 0.74, 0.32), emissive_strength=2.2)

win_1 = box(0.65, 0.45, 0.95, z0=6.3)
  | move(0, -2.28, 0)
  | mat("win_glow", color=(1.0, 0.82, 0.48), emissive=(1.0, 0.72, 0.30), emissive_strength=1.4)
win_2 = box(0.55, 0.45, 0.85, z0=9.6)
  | move(0, -1.96, 0)
  | mat("win_glow2", color=(1.0, 0.82, 0.48), emissive=(1.0, 0.72, 0.30), emissive_strength=1.4)
""",

    "beacon_beam": """
core = sphere(1.18)
  | move(0, 0, 0)
  | mat("fresnel_core", color=(1.0, 0.94, 0.68), emissive=(1.0, 0.84, 0.36), emissive_strength=3.6)

beam_fwd = cone(0.38, 1.95, 20.0, z0=0.0)
  | rot(-90, 0, 0)
  | move(0, 1.0, 0)
  | mat("beam_gold", color=(1.0, 0.90, 0.50), emissive=(1.0, 0.82, 0.36), emissive_strength=2.2)

beam_back = cone(0.38, 1.95, 20.0, z0=0.0)
  | rot(90, 0, 0)
  | move(0, -1.0, 0)
  | mat("beam_gold2", color=(1.0, 0.90, 0.50), emissive=(1.0, 0.82, 0.36), emissive_strength=2.2)
""",

    "keepers_cabin": """
base = box(5.4, 4.4, 0.65, z0=0.0)
  | mat("stone_plinth", color=(0.32, 0.35, 0.40), roughness=0.92)
walls = box(5.0, 4.0, 2.75, z0=0.60)
  | mat("cabin_wood", color=(0.46, 0.31, 0.21), roughness=0.86)

porch = box(5.0, 1.8, 0.35, z0=0.30)
  | move(0, -2.8, 0)
  | mat("porch_deck", color=(0.36, 0.25, 0.17), roughness=0.88)

_rp1 = [(-2.95, 0.0), (0.0, 2.05), (2.95, 0.0)]
roof = extrude2d(_rp1, -2.6, 2.6)
  | rot(90, 0, 0)
  | move(0, 0, 3.25)
  | mat("cabin_roof", color=(0.18, 0.24, 0.30), roughness=0.72)

porch_roof = box(5.2, 2.1, 0.18)
  | rot(14, 0, 0)
  | move(0, -2.85, 2.88)
  | mat("porch_roof_mat", color=(0.19, 0.25, 0.31), roughness=0.75)

def post(x) = box(0.16, 0.16, 2.22, z0=0.6) | move(x, -3.55, 0)
porch_posts = post(-2.2) | add(post(2.2))
  | mat("post_wood", color=(0.28, 0.19, 0.13), roughness=0.88)

chimney = box(0.75, 0.75, 2.5, z0=3.4)
  | move(1.65, 1.0, 0)
  | mat("chimney_stone", color=(0.36, 0.36, 0.40), roughness=0.92)

door = box(0.95, 0.16, 1.95, z0=0.62)
  | move(-0.7, -2.02, 0)
  | mat("door_red", color=(0.58, 0.21, 0.16), roughness=0.75)

win_front = box(1.15, 0.16, 0.95, z0=1.55)
  | move(1.1, -2.02, 0)
  | mat("window_warm", color=(1.0, 0.80, 0.42), emissive=(1.0, 0.72, 0.28), emissive_strength=2.2)

win_side = box(0.16, 1.15, 0.95, z0=1.55)
  | move(-2.52, 0.0, 0)
  | mat("window_warm2", color=(1.0, 0.80, 0.42), emissive=(1.0, 0.72, 0.28), emissive_strength=2.0)

porch_lamp = sphere(0.18)
  | move(-1.55, -2.25, 2.45)
  | mat("cabin_lamp", color=(1.0, 0.84, 0.46), emissive=(1.0, 0.75, 0.30), emissive_strength=2.8)
""",

    "boathouse": """
// Low-poly coastal timber boathouse with open slipway bay & gable roof
foundation = box(5.8, 7.2, 0.5, z0=0.0)
  | mat("dock_stone", color=(0.30, 0.33, 0.38), roughness=0.92)
wall_l = box(0.45, 6.8, 2.8, z0=0.45) | move(-2.5, 0, 0)
  | mat("shed_wood_l", color=(0.24, 0.34, 0.42), roughness=0.86)
wall_r = box(0.45, 6.8, 2.8, z0=0.45) | move(2.5, 0, 0)
  | mat("shed_wood_r", color=(0.24, 0.34, 0.42), roughness=0.86)
wall_back = box(5.45, 0.45, 2.8, z0=0.45) | move(0, 3.15, 0)
  | mat("shed_wood_b", color=(0.22, 0.31, 0.39), roughness=0.86)
lintel = box(5.45, 0.45, 0.65, z0=2.6) | move(0, -3.15, 0)
  | mat("shed_trim", color=(0.82, 0.78, 0.70), roughness=0.8)

roof = extrude2d([(-3.2, 0.0), (0.0, 2.1), (3.2, 0.0)], -3.9, 3.9)
  | rot(90, 0, 0)
  | move(0, 0, 3.18)
  | mat("shed_roof", color=(0.46, 0.24, 0.19), roughness=0.78)

lamp = sphere(0.20)
  | move(0, -3.45, 2.95)
  | mat("shed_lamp", color=(1.0, 0.80, 0.44), emissive=(1.0, 0.74, 0.32), emissive_strength=2.4)
""",

    "stone_arch": """
_pL = box(2.6, 2.8, 5.2) | rot(0, 10, 0) | move(-3.2, 0, 2.2)
_pR = box(2.6, 2.8, 5.2) | rot(0, -10, 0) | move(3.2, 0, 2.2)
_top = box(8.0, 2.6, 1.9, z0=3.95)
_cap = box(5.4, 2.2, 1.1, z0=5.55)
arch = _pL | add(_pR) | add(_top) | add(_cap)
  | cut(box(12.0, 12.0, 2.0, z0=-2.0))
  | bevel(sharp, 0.28, segs=1)
  | mat("arch_basalt", color=(0.30, 0.34, 0.38), roughness=0.94)

moss_cap = box(4.8, 1.9, 0.38, z0=6.45)
  | bevel(sharp, 0.14, segs=1)
  | mat("arch_moss", color=(0.24, 0.38, 0.26), roughness=0.92)
""",

    "watchtower": """
// Braced timber coastal watchtower overlooking the western sea
def leg(x, y) = box(0.32, 0.32, 6.2, z0=0.0) | move(x, y, 0)
legs = leg(-1.6, -1.6) | add(leg(1.6, -1.6)) | add(leg(-1.6, 1.6)) | add(leg(1.6, 1.6))
  | mat("tower_legs", color=(0.34, 0.24, 0.16), roughness=0.88)

brace_1 = box(3.6, 0.22, 0.22, z0=2.2) | move(0, -1.6, 0) | mat("b1", color=(0.30, 0.21, 0.14), roughness=0.88)
brace_2 = box(3.6, 0.22, 0.22, z0=2.2) | move(0, 1.6, 0) | mat("b2", color=(0.30, 0.21, 0.14), roughness=0.88)
brace_3 = box(0.22, 3.6, 0.22, z0=2.2) | move(-1.6, 0, 0) | mat("b3", color=(0.30, 0.21, 0.14), roughness=0.88)
brace_4 = box(0.22, 3.6, 0.22, z0=2.2) | move(1.6, 0, 0) | mat("b4", color=(0.30, 0.21, 0.14), roughness=0.88)

deck = box(4.2, 4.2, 0.36, z0=5.8)
  | mat("tower_deck", color=(0.42, 0.29, 0.19), roughness=0.86)
rail = box(4.2, 4.2, 0.95, z0=6.16)
  | cut(box(3.7, 3.7, 1.5, z0=6.0))
  | mat("tower_rail", color=(0.34, 0.24, 0.16), roughness=0.88)

def rpost(x, y) = box(0.18, 0.18, 2.35, z0=6.1) | move(x, y, 0)
rposts = rpost(-1.7, -1.7) | add(rpost(1.7, -1.7)) | add(rpost(-1.7, 1.7)) | add(rpost(1.7, 1.7))
  | mat("rposts", color=(0.30, 0.21, 0.14), roughness=0.88)

roof = cone(3.2, 0.2, 1.65, z0=8.35)
  | rot(0, 0, 45)
  | mat("tower_roof", color=(0.20, 0.26, 0.32), roughness=0.72)

lamp = sphere(0.22)
  | move(0, 0, 7.65)
  | mat("tower_lamp", color=(1.0, 0.80, 0.44), emissive=(1.0, 0.72, 0.30), emissive_strength=2.2)
""",

    "dock_pier": """
deck = box(4.6, 12.0, 0.32, z0=0.0)
  | mat("pier_planks", color=(0.44, 0.32, 0.21), roughness=0.86)
""",

    "dock_pilings": """
def piling(x, y) = cyl(0.24, 2.6, segs=8, z0=0.0) | move(x, y, 0)
pilings = piling(-2.0, -5.2) | add(piling(2.0, -5.2))
  | add(piling(-2.0, -1.8)) | add(piling(2.0, -1.8))
  | add(piling(-2.0, 1.8)) | add(piling(2.0, 1.8))
  | add(piling(-2.0, 5.2)) | add(piling(2.0, 5.2))
  | mat("pier_pilings", color=(0.24, 0.18, 0.13), roughness=0.92)
""",

    "rowboat": """
_outer = loft([
  (0.0, [(-0.42, -1.25), (0.42, -1.25), (0.55, 0.0), (0.38, 1.15), (0.0, 1.55), (-0.38, 1.15), (-0.55, 0.0)]),
  (0.68, [(-0.62, -1.45), (0.62, -1.45), (0.85, 0.0), (0.56, 1.35), (0.0, 1.95), (-0.56, 1.35), (-0.85, 0.0)])
], segs=12)
hull = _outer
  | mat("boat_hull", color=(0.64, 0.28, 0.20), roughness=0.78)
seat1 = box(1.18, 0.34, 0.10, z0=0.62) | move(0, -0.45, 0)
  | mat("seat_wood", color=(0.48, 0.35, 0.23), roughness=0.85)
seat2 = box(1.06, 0.34, 0.10, z0=0.62) | move(0, 0.55, 0)
  | mat("seat_wood2", color=(0.48, 0.35, 0.23), roughness=0.85)
""",

    "pine_tree": """
// Stylized tiered Nordic coastal pine
trunk = cyl(0.24, 1.9, segs=6, z0=0.0)
  | mat("pine_trunk", color=(0.28, 0.19, 0.13), roughness=0.92)
t1 = cone(1.95, 0.42, 2.4, z0=1.35)
  | mat("pine_leaf1", color=(0.14, 0.29, 0.22), roughness=0.88)
t2 = cone(1.52, 0.30, 2.2, z0=2.95)
  | mat("pine_leaf2", color=(0.16, 0.34, 0.25), roughness=0.88)
t3 = cone(1.06, 0.08, 1.9, z0=4.45)
  | mat("pine_leaf3", color=(0.19, 0.39, 0.28), roughness=0.86)
""",

    "coastal_rock": """
r1 = box(2.4, 1.9, 1.35) | bevel(sharp, 0.45, segs=1) | rot(8, -10, 22) | move(0, 0, 0.55)
r2 = box(1.5, 1.6, 1.05) | bevel(sharp, 0.35, segs=1) | rot(-12, 14, 58) | move(1.15, 0.45, 0.40)
r3 = box(1.3, 1.2, 0.85) | bevel(sharp, 0.28, segs=1) | rot(6, 16, -24) | move(-1.0, -0.4, 0.32)
rocks = r1 | add(r2) | add(r3)
  | mat("basalt_rock", color=(0.30, 0.34, 0.40), roughness=0.95)
""",

    "lantern_post": """
// Harbor timber lantern post with glowing warm oil lamp
post = box(0.20, 0.20, 3.2, z0=0.0)
  | mat("lantern_wood", color=(0.25, 0.18, 0.13), roughness=0.88)
arm = box(0.14, 0.85, 0.14, z0=2.98) | move(0, -0.35, 0)
  | mat("lantern_arm", color=(0.20, 0.22, 0.26), metallic=0.65, roughness=0.5)
cap = cone(0.28, 0.06, 0.22, z0=2.76) | move(0, -0.70, 0)
  | mat("lantern_cap", color=(0.16, 0.18, 0.22), metallic=0.75, roughness=0.45)
bulb = sphere(0.17) | move(0, -0.70, 2.58)
  | mat("lantern_bulb", color=(1.0, 0.84, 0.46), emissive=(1.0, 0.74, 0.28), emissive_strength=3.0)
""",

    "radio_desk": """
// Keeper's radio desk with vintage brass receiver and open logbook
top = box(1.55, 0.82, 0.10, z0=0.78)
  | mat("desk_wood", color=(0.44, 0.28, 0.18), roughness=0.82)
def dleg(x, y) = box(0.10, 0.10, 0.78, z0=0.0) | move(x, y, 0)
legs = dleg(-0.68, -0.32) | add(dleg(0.68, -0.32)) | add(dleg(-0.68, 0.32)) | add(dleg(0.68, 0.32))
  | mat("desk_legs", color=(0.30, 0.20, 0.13), roughness=0.86)
radio = box(0.58, 0.36, 0.34, z0=0.88) | move(-0.32, 0.05, 0)
  | mat("radio_box", color=(0.22, 0.28, 0.30), metallic=0.55, roughness=0.48)
dial = cyl(0.08, 0.06, segs=12, axis=y) | move(-0.32, -0.14, 1.05)
  | mat("radio_dial", color=(1.0, 0.82, 0.42), emissive=(1.0, 0.74, 0.30), emissive_strength=2.6)
antenna = cyl(0.015, 0.75, segs=6, z0=1.20) | move(-0.52, 0.10, 0)
  | mat("radio_ant", color=(0.75, 0.76, 0.80), metallic=0.9, roughness=0.25)
book = box(0.42, 0.32, 0.06, z0=0.88) | move(0.38, -0.05, 0) | rot(0, 0, -14)
  | mat("log_book", color=(0.86, 0.80, 0.66), roughness=0.86)
""",

    "energy_cell_off": """
// Unpowered beacon energy cell (dim slate-blue core)
base = cyl(0.52, 0.28, segs=8, z0=0.0)
  | mat("cell_base", color=(0.20, 0.23, 0.27), metallic=0.8, roughness=0.45)
core = cyl(0.32, 1.15, segs=8, z0=0.28)
  | mat("cell_off_core", color=(0.22, 0.34, 0.44), metallic=0.3, roughness=0.38)
top = cyl(0.48, 0.22, segs=8, z0=1.42)
  | mat("cell_top", color=(0.22, 0.25, 0.30), metallic=0.8, roughness=0.42)
def rib(i) = box(0.08, 0.14, 1.25, z0=0.22)
  | rot(0, 0, i * 90)
  | move(0.40 * cos(i * pi / 2), 0.40 * sin(i * pi / 2), 0)
ribs = rib(0) | add(rib(1)) | add(rib(2)) | add(rib(3))
  | mat("cell_ribs", color=(0.56, 0.42, 0.24), metallic=0.75, roughness=0.38)
""",

    "energy_cell_on": """
// Powered beacon energy cell (radiant amber-cyan emissive core)
base = cyl(0.52, 0.28, segs=8, z0=0.0)
  | mat("cell_base_on", color=(0.22, 0.25, 0.30), metallic=0.8, roughness=0.42)
core = cyl(0.34, 1.18, segs=8, z0=0.28)
  | mat("cell_on_core", color=(0.48, 0.96, 1.0), emissive=(0.28, 0.92, 1.0), emissive_strength=3.6)
halo = torus(0.52, 0.06) | move(0, 0, 0.88)
  | mat("cell_halo", color=(1.0, 0.84, 0.42), emissive=(1.0, 0.76, 0.32), emissive_strength=3.2)
top = cyl(0.48, 0.22, segs=8, z0=1.42)
  | mat("cell_top_on", color=(0.24, 0.28, 0.33), metallic=0.82, roughness=0.38)
def rib(i) = box(0.08, 0.14, 1.25, z0=0.22)
  | rot(0, 0, i * 90)
  | move(0.40 * cos(i * pi / 2), 0.40 * sin(i * pi / 2), 0)
ribs = rib(0) | add(rib(1)) | add(rib(2)) | add(rib(3))
  | mat("cell_ribs_on", color=(0.76, 0.56, 0.28), metallic=0.85, roughness=0.32)
""",

    "beacon_console": """
pedestal = box(0.88, 0.62, 1.12, z0=0.0)
  | bevel(vertical, 0.08, segs=1)
  | mat("console_iron", color=(0.20, 0.24, 0.29), metallic=0.78, roughness=0.45)
panel = box(0.82, 0.58, 0.16)
  | rot(-24, 0, 0)
  | move(0, 0.0, 1.14)
  | mat("console_brass", color=(0.76, 0.58, 0.28), metallic=0.85, roughness=0.32)
btn = sphere(0.15)
  | move(0, -0.06, 1.24)
  | mat("console_btn", color=(1.0, 0.68, 0.24), emissive=(1.0, 0.62, 0.18), emissive_strength=2.8)
""",

    "player_explorer": """
boot_l = box(0.20, 0.30, 0.32, z0=0.0) | move(-0.16, 0, 0)
  | mat("boots", color=(0.16, 0.16, 0.19), roughness=0.85)
boot_r = box(0.20, 0.30, 0.32, z0=0.0) | move(0.16, 0, 0)
  | mat("boots2", color=(0.16, 0.16, 0.19), roughness=0.85)
coat = cone(0.42, 0.28, 0.92, z0=0.30)
  | mat("slicker_yellow", color=(0.92, 0.68, 0.18), roughness=0.62)
pack = box(0.40, 0.26, 0.50, z0=0.64) | move(0, 0.20, 0)
  | mat("backpack", color=(0.28, 0.36, 0.32), roughness=0.86)
head = sphere(0.25) | move(0, 0, 1.40)
  | mat("head_skin", color=(0.86, 0.68, 0.54), roughness=0.72)
hood = sphere(0.29) | move(0, 0.05, 1.46)
  | mat("hood_yellow", color=(0.88, 0.62, 0.16), roughness=0.64)
""",
}

# ---------------------------------------------------------------------------
# Pure-Python GLB -> strict relative-URI .gltf + .bin converter
# ---------------------------------------------------------------------------

COMPONENT_SIZE = {5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4}
COMPONENT_FMT = {5120: "b", 5121: "B", 5122: "h", 5123: "H", 5125: "I", 5126: "f"}
TYPE_COUNT = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def _read_accessor(j: dict, bin_bytes: bytes, idx: int):
    acc = j["accessors"][idx]
    bv = j["bufferViews"][acc["bufferView"]]
    cnt = acc["count"]
    ctype = acc["componentType"]
    tcnt = TYPE_COUNT[acc["type"]]
    csize = COMPONENT_SIZE[ctype]
    stride = bv.get("byteStride", tcnt * csize)
    base = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    fmt = "<" + COMPONENT_FMT[ctype] * tcnt
    out = []
    for i in range(cnt):
        off = base + i * stride
        vals = struct.unpack_from(fmt, bin_bytes, off)
        out.append(vals[0] if tcnt == 1 else list(vals))
    return out


def _cross(a, b):
    return [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]


def _normalize(v):
    l = math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
    return [v[0] / l, v[1] / l, v[2] / l] if l > 1e-8 else [0.0, 1.0, 0.0]


def _box_uv(pos: List[float], nrm: List[float]) -> List[float]:
    ax, ay, az = abs(nrm[0]), abs(nrm[1]), abs(nrm[2])
    if ax >= ay and ax >= az:
        return [pos[2] * 0.5, pos[1] * 0.5]
    if ay >= az:
        return [pos[0] * 0.5, pos[2] * 0.5]
    return [pos[0] * 0.5, pos[1] * 0.5]


def glb_to_gltf(glb_path: Path, out_dir: Path, name: str) -> Tuple[int, int]:
    raw = glb_path.read_bytes()
    magic, version, total_len = struct.unpack_from("<III", raw, 0)
    if magic != 0x46546C67 or version != 2:
        raise ValueError(f"{glb_path}: invalid GLB header")

    pos = 12
    gltf_json = None
    bin_chunk = b""
    while pos < total_len and pos + 8 <= len(raw):
        clen, ctype = struct.unpack_from("<II", raw, pos)
        pos += 8
        payload = raw[pos : pos + clen]
        pos += clen
        if ctype == 0x4E4F534A:
            gltf_json = json.loads(payload.decode("utf-8"))
        elif ctype == 0x004E4942:
            bin_chunk = payload
    if gltf_json is None:
        raise ValueError(f"{glb_path}: missing JSON chunk")

    out_bin = bytearray()
    out_bvs = []
    out_accs = []

    def push_bytes(data: bytes, target: int | None = None) -> int:
        while len(out_bin) % 4 != 0:
            out_bin.append(0)
        offset = len(out_bin)
        out_bin.extend(data)
        bv = {"buffer": 0, "byteOffset": offset, "byteLength": len(data)}
        if target is not None:
            bv["target"] = target
        idx = len(out_bvs)
        out_bvs.append(bv)
        return idx

    def push_vec_acc(items: List[List[float]], kind: str, with_minmax: bool = False) -> int:
        flat = [v for row in items for v in row]
        data = struct.pack(f"<{len(flat)}f", *flat)
        bv = push_bytes(data, target=34962)
        acc = {
            "bufferView": bv,
            "componentType": 5126,
            "count": len(items),
            "type": kind,
        }
        if with_minmax and items:
            dims = len(items[0])
            acc["min"] = [min(r[d] for r in items) for d in range(dims)]
            acc["max"] = [max(r[d] for r in items) for d in range(dims)]
        idx = len(out_accs)
        out_accs.append(acc)
        return idx

    def push_idx_acc(indices: List[int]) -> int:
        data = struct.pack(f"<{len(indices)}I", *indices)
        bv = push_bytes(data, target=34963)
        acc = {
            "bufferView": bv,
            "componentType": 5125,
            "count": len(indices),
            "type": "SCALAR",
        }
        idx = len(out_accs)
        out_accs.append(acc)
        return idx

    # Convert materials strictly to core glTF 2.0 pbrMetallicRoughness + emissiveFactor
    out_mats = []
    for mat in gltf_json.get("materials", []):
        pbr = mat.get("pbrMetallicRoughness", {})
        bc = list(pbr.get("baseColorFactor", [0.8, 0.8, 0.8, 1.0]))
        metallic = float(pbr.get("metallicFactor", 0.0))
        roughness = float(pbr.get("roughnessFactor", 0.8))
        em = list(mat.get("emissiveFactor", [0.0, 0.0, 0.0]))
        em_ext = mat.get("extensions", {}).get("KHR_materials_emissive_strength", {})
        em_str = float(em_ext.get("emissiveStrength", 1.0)) if isinstance(em_ext, dict) else 1.0
        # Bake emissiveStrength safely (clamped so tone mapping stays vivid, not blown out)
        em_scaled = [min(c * em_str, 8.0) for c in em]
        out_mat = {
            "name": mat.get("name", "mat"),
            "pbrMetallicRoughness": {
                "baseColorFactor": [round(x, 5) for x in bc],
                "metallicFactor": round(max(0.0, min(1.0, metallic)), 5),
                "roughnessFactor": round(max(0.04, min(1.0, roughness)), 5),
            },
        }
        if any(c > 0.001 for c in em_scaled):
            out_mat["emissiveFactor"] = [round(x, 5) for x in em_scaled]
        out_mats.append(out_mat)

    out_meshes = []
    total_verts = 0
    total_tris = 0
    for mesh in gltf_json.get("meshes", []):
        out_prims = []
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            positions = _read_accessor(gltf_json, bin_chunk, attrs["POSITION"])
            if "indices" in prim:
                indices = [int(i) for i in _read_accessor(gltf_json, bin_chunk, prim["indices"])]
            else:
                indices = list(range(len(positions)))

            # Build clean flat-shaded triangles with unit normals + box-projected UVs
            if "NORMAL" in attrs and "TEXCOORD_0" in attrs:
                normals = [_normalize(n) for n in _read_accessor(gltf_json, bin_chunk, attrs["NORMAL"])]
                uvs = _read_accessor(gltf_json, bin_chunk, attrs["TEXCOORD_0"])
                new_pos, new_nrm, new_uv, new_idx = positions, normals, uvs, indices
            else:
                new_pos, new_nrm, new_uv, new_idx = [], [], [], []
                for t in range(0, len(indices) - 2, 3):
                    a, b, c = indices[t], indices[t + 1], indices[t + 2]
                    pa, pb, pc = positions[a], positions[b], positions[c]
                    ab = [pb[k] - pa[k] for k in range(3)]
                    ac = [pc[k] - pa[k] for k in range(3)]
                    n = _normalize(_cross(ab, ac))
                    base_i = len(new_pos)
                    for p in (pa, pb, pc):
                        new_pos.append(list(p))
                        new_nrm.append(list(n))
                        new_uv.append(_box_uv(p, n))
                    new_idx.extend([base_i, base_i + 1, base_i + 2])

            total_verts += len(new_pos)
            total_tris += len(new_idx) // 3

            p_acc = push_vec_acc(new_pos, "VEC3", with_minmax=True)
            n_acc = push_vec_acc(new_nrm, "VEC3")
            uv_acc = push_vec_acc(new_uv, "VEC2")
            i_acc = push_idx_acc(new_idx)
            out_prim = {
                "attributes": {
                    "POSITION": p_acc,
                    "NORMAL": n_acc,
                    "TEXCOORD_0": uv_acc,
                },
                "indices": i_acc,
                "mode": 4,
            }
            if "material" in prim:
                out_prim["material"] = prim["material"]
            out_prims.append(out_prim)
        out_meshes.append({"name": mesh.get("name", "mesh"), "primitives": out_prims})

    # Re-home all scene nodes under a single root node 0 so node:0 renders the full assembly!
    src_nodes = gltf_json.get("nodes", [])
    src_scene_idx = gltf_json.get("scene", 0)
    src_roots = (
        gltf_json["scenes"][src_scene_idx].get("nodes", [])
        if gltf_json.get("scenes")
        else list(range(len(src_nodes)))
    )
    out_nodes = [{"name": name, "children": [r + 1 for r in src_roots]}]
    for n in src_nodes:
        nd = {}
        if "name" in n:
            nd["name"] = n["name"]
        if "mesh" in n:
            nd["mesh"] = n["mesh"]
        if "children" in n:
            nd["children"] = [c + 1 for c in n["children"]]
        if "translation" in n:
            nd["translation"] = n["translation"]
        if "rotation" in n:
            nd["rotation"] = n["rotation"]
        if "scale" in n:
            nd["scale"] = n["scale"]
        if "matrix" in n:
            nd["matrix"] = n["matrix"]
        out_nodes.append(nd)

    bin_name = f"{name}.bin"
    gltf_name = f"{name}.gltf"
    (out_dir / bin_name).write_bytes(bytes(out_bin))
    doc = {
        "asset": {"version": "2.0", "generator": "QuietBayBeacon Sculta->glTF"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": out_nodes,
        "meshes": out_meshes,
        "materials": out_mats,
        "buffers": [{"uri": bin_name, "byteLength": len(out_bin)}],
        "bufferViews": out_bvs,
        "accessors": out_accs,
    }
    (out_dir / gltf_name).write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    return total_verts, total_tris


def write_wav_ocean(path: Path, seconds: float = 8.0, sr: int = 22050) -> None:
    """Seamless low-pass filtered coastal surf + dusk wind loop."""
    rng = random.Random(42)
    n = int(seconds * sr)
    raw = []
    lp1 = 0.0
    lp2 = 0.0
    for i in range(n):
        t = i / sr
        swell = 0.55 + 0.45 * math.sin(2.0 * math.pi * t / seconds)
        swell2 = 0.65 + 0.35 * math.sin(4.0 * math.pi * t / seconds + 1.1)
        white = rng.uniform(-1.0, 1.0)
        lp1 += 0.045 * (white - lp1)
        lp2 += 0.012 * (lp1 - lp2)
        wind = math.sin(2.0 * math.pi * 62.0 * t) * 0.04 + math.sin(2.0 * math.pi * 93.0 * t) * 0.02
        sample = (lp2 * 2.6 * swell + lp1 * 0.45 * swell2 + wind) * 0.34
        raw.append(max(-0.98, min(0.98, sample)))
    # Crossfade edges gently for seamless looping
    fade = int(sr * 0.25)
    for i in range(fade):
        a = i / fade
        raw[i] = raw[i] * a + raw[n - fade + i] * (1.0 - a)
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(struct.pack(f"<{n}h", *(int(s * 32767) for s in raw)))


def write_wav_hum(path: Path, seconds: float = 4.0, sr: int = 22050) -> None:
    """Subtle warm lighthouse dynamo / radio hum loop."""
    n = int(seconds * sr)
    samples = []
    for i in range(n):
        t = i / sr
        mod = 0.8 + 0.2 * math.sin(2.0 * math.pi * t / seconds)
        s = (
            math.sin(2.0 * math.pi * 55.0 * t) * 0.22
            + math.sin(2.0 * math.pi * 110.0 * t) * 0.14
            + math.sin(2.0 * math.pi * 165.0 * t) * 0.06
            + math.sin(2.0 * math.pi * 220.0 * t) * 0.03
        ) * mod * 0.28
        samples.append(max(-0.95, min(0.95, s)))
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(struct.pack(f"<{n}h", *(int(s * 32767) for s in samples)))


def main() -> int:
    only = set(sys.argv[1:])
    failed = 0
    for name, code in ASSETS_SCULTA.items():
        if only and name not in only:
            continue
        sc_path = SCULTA_DIR / f"{name}.sculta"
        glb_path = PREVIEWS_DIR / f"{name}.glb"
        png_path = PREVIEWS_DIR / f"{name}.png"
        clean_lines = [ln for ln in code.splitlines() if not ln.lstrip().startswith("//")]
        sc_path.write_text("\n".join(clean_lines).strip() + "\n", encoding="utf-8", newline="\n")
        cmd = [
            "sculta", "eval", "--strict", "--scene",
            "--out", str(glb_path),
            "--render", str(png_path),
            str(sc_path),
        ]
        res = subprocess.run(cmd, capture_output=True, text=True)
        if res.returncode != 0:
            print(f"[FAIL] {name}: {res.stderr.strip() or res.stdout.strip()}")
            failed += 1
            continue
        verts, tris = glb_to_gltf(glb_path, ASSETS_DIR, name)
        summary = " ".join(l.strip() for l in res.stdout.splitlines() if "WT=" in l)[:100]
        print(f"[OK] {name:18s} verts={verts:5d} tris={tris:5d}  {summary}")

    if not only:
        write_wav_ocean(ASSETS_DIR / "ocean_wind.wav")
        write_wav_hum(ASSETS_DIR / "beacon_hum.wav")
        print("[OK] ocean_wind.wav + beacon_hum.wav synthesized")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
