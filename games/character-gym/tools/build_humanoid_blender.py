"""Generates a proportional low/mid-poly rigged humanoid (~1.78 m, +Y up, +Z forward)
with 20 bones and 4 animations (Idle, Walk, Run, Jump) including real Root Motion on Walk/Run.

Run headless with Blender 5.3+:
    blender --background --python games/character-gym/tools/build_humanoid_blender.py -- \
        --out games/character-gym/assets
"""

from __future__ import annotations

import math
import os
import sys
import bpy
from mathutils import Euler, Matrix, Vector


def parse_args() -> tuple[str, str]:
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    out_dir = "games/character-gym/assets"
    preview = ""
    i = 0
    while i < len(argv):
        if argv[i] == "--out" and i + 1 < len(argv):
            out_dir = argv[i + 1]
            i += 2
        elif argv[i] == "--preview" and i + 1 < len(argv):
            preview = argv[i + 1]
            i += 2
        else:
            i += 1
    return os.path.abspath(out_dir), os.path.abspath(preview) if preview else ""


def clear_scene() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)


def make_material(name: str, rgba: tuple[float, float, float, float], roughness: float = 0.65, metallic: float = 0.05) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Roughness"].default_value = roughness
        bsdf.inputs["Metallic"].default_value = metallic
    return mat


def make_armature() -> bpy.types.Object:
    """20-bone humanoid armature in Blender Z-up, facing -Y (becomes +Y-up, +Z-forward in glTF)."""
    arm_data = bpy.data.armatures.new("HumanoidRig")
    arm_obj = bpy.data.objects.new("HumanoidRig", arm_data)
    bpy.context.collection.objects.link(arm_obj)
    bpy.context.view_layer.objects.active = arm_obj
    arm_obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")

    eb = arm_data.edit_bones

    def add_bone(name: str, head: tuple[float, float, float], tail: tuple[float, float, float], parent: str | None) -> None:
        b = eb.new(name)
        b.head = Vector(head)
        b.tail = Vector(tail)
        b.roll = 0.0
        if parent is not None:
            b.parent = eb[parent]
            b.use_connect = False

    # Note: In Blender Z-up with glTF export_yup=True:
    # Blender +X -> glTF +X, Blender +Z -> glTF +Y, Blender -Y -> glTF +Z (forward!)
    add_bone("Root", (0.0, 0.0, 0.0), (0.0, -0.25, 0.0), None)
    add_bone("Hips", (0.0, 0.0, 0.96), (0.0, 0.0, 1.10), "Root")
    add_bone("Spine", (0.0, 0.0, 1.10), (0.0, 0.0, 1.28), "Hips")
    add_bone("Chest", (0.0, 0.0, 1.28), (0.0, 0.0, 1.48), "Spine")
    add_bone("Neck", (0.0, 0.0, 1.48), (0.0, 0.0, 1.57), "Chest")
    add_bone("Head", (0.0, 0.0, 1.57), (0.0, 0.0, 1.78), "Neck")

    # Left (+X) & Right (-X) arms
    for side, sx in (("L", 1.0), ("R", -1.0)):
        add_bone(f"{side}_UpperArm", (0.19 * sx, 0.0, 1.42), (0.21 * sx, 0.0, 1.14), "Chest")
        add_bone(f"{side}_LowerArm", (0.21 * sx, 0.0, 1.14), (0.22 * sx, 0.0, 0.88), f"{side}_UpperArm")
        add_bone(f"{side}_Hand", (0.22 * sx, 0.0, 0.88), (0.22 * sx, -0.02, 0.77), f"{side}_LowerArm")

    # Left (+X) & Right (-X) legs
    for side, sx in (("L", 1.0), ("R", -1.0)):
        add_bone(f"{side}_Thigh", (0.105 * sx, 0.0, 0.94), (0.105 * sx, 0.0, 0.50), "Hips")
        add_bone(f"{side}_Shin", (0.105 * sx, 0.0, 0.50), (0.105 * sx, 0.02, 0.09), f"{side}_Thigh")
        add_bone(f"{side}_Foot", (0.105 * sx, 0.02, 0.09), (0.105 * sx, -0.11, 0.04), f"{side}_Shin")
        add_bone(f"{side}_Toe", (0.105 * sx, -0.11, 0.04), (0.105 * sx, -0.20, 0.02), f"{side}_Foot")

    bpy.ops.object.mode_set(mode="OBJECT")
    return arm_obj


def add_body_part(
    name: str,
    bone_name: str,
    shape: str,
    location: tuple[float, float, float],
    scale: tuple[float, float, float],
    material: bpy.types.Material,
    arm_obj: bpy.types.Object,
) -> bpy.types.Object:
    if shape == "box":
        bpy.ops.mesh.primitive_cube_add(size=2.0, location=location)
    elif shape == "uv_sphere":
        bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, radius=1.0, location=location)
    else:
        bpy.ops.mesh.primitive_cylinder_add(vertices=10, radius=1.0, depth=2.0, location=location)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = scale
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    # Bevel boxes slightly for crisp low-poly specular silhouettes.
    if shape == "box":
        mod = obj.modifiers.new("Bevel", type="BEVEL")
        mod.width = min(scale) * 0.16
        mod.segments = 1
        bpy.ops.object.modifier_apply(modifier=mod.name)
    # Ensure UV map exists.
    if not obj.data.uv_layers:
        obj.data.uv_layers.new(name="UVMap")
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.cube_project(cube_size=1.0)
    bpy.ops.object.mode_set(mode="OBJECT")

    obj.data.materials.clear()
    obj.data.materials.append(material)

    # Assign 100% rigid skin weight to target bone (clean, normalized sum == 1.0, 0 bleed).
    vg = obj.vertex_groups.new(name=bone_name)
    vg.add([v.index for v in obj.data.vertices], 1.0, "REPLACE")
    obj.parent = arm_obj
    return obj


def build_humanoid_mesh(arm_obj: bpy.types.Object) -> bpy.types.Object:
    mat_suit = make_material("Suit", (0.16, 0.34, 0.56, 1.0), roughness=0.58, metallic=0.10)
    mat_armor = make_material("ChestAccent", (0.90, 0.55, 0.16, 1.0), roughness=0.38, metallic=0.25)
    mat_dark = make_material("JointsBoots", (0.12, 0.14, 0.18, 1.0), roughness=0.72, metallic=0.15)
    mat_skin = make_material("HelmetVisor", (0.86, 0.89, 0.94, 1.0), roughness=0.25, metallic=0.40)
    mat_visor = make_material("Visor", (0.10, 0.78, 0.92, 1.0), roughness=0.12, metallic=0.65)
    mat_l_boot = make_material("BootLeft", (0.86, 0.25, 0.24, 1.0), roughness=0.48, metallic=0.10)
    mat_r_boot = make_material("BootRight", (0.20, 0.74, 0.42, 1.0), roughness=0.48, metallic=0.10)

    parts = [
        ("Pelvis", "Hips", "box", (0.0, 0.0, 0.97), (0.155, 0.095, 0.09), mat_dark),
        ("Belt", "Hips", "box", (0.0, 0.0, 1.055), (0.165, 0.105, 0.028), mat_armor),
        ("Waist", "Spine", "box", (0.0, 0.0, 1.19), (0.14, 0.09, 0.105), mat_suit),
        ("Torso", "Chest", "box", (0.0, 0.0, 1.38), (0.185, 0.115, 0.135), mat_armor),
        ("Backpack", "Chest", "box", (0.0, 0.145, 1.37), (0.11, 0.055, 0.12), mat_dark),
        ("NeckMesh", "Neck", "cyl", (0.0, 0.0, 1.525), (0.052, 0.052, 0.055), mat_dark),
        ("HeadMesh", "Head", "uv_sphere", (0.0, -0.005, 1.675), (0.105, 0.112, 0.115), mat_skin),
        ("VisorMesh", "Head", "box", (0.0, -0.092, 1.685), (0.082, 0.032, 0.042), mat_visor),
    ]

    for side, sx, boot_mat in (("L", 1.0, mat_l_boot), ("R", -1.0, mat_r_boot)):
        parts.extend([
            (f"{side}_Shoulder", f"{side}_UpperArm", "uv_sphere", (0.20 * sx, 0.0, 1.42), (0.068, 0.068, 0.068), mat_dark),
            (f"{side}_UArm", f"{side}_UpperArm", "cyl", (0.205 * sx, 0.0, 1.28), (0.050, 0.050, 0.145), mat_suit),
            (f"{side}_LArm", f"{side}_LowerArm", "cyl", (0.215 * sx, 0.0, 1.01), (0.042, 0.042, 0.135), mat_dark),
            (f"{side}_HandM", f"{side}_Hand", "box", (0.22 * sx, -0.015, 0.82), (0.042, 0.048, 0.058), mat_armor),
            (f"{side}_ThighM", f"{side}_Thigh", "cyl", (0.105 * sx, 0.0, 0.72), (0.072, 0.072, 0.22), mat_suit),
            (f"{side}_KneeCap", f"{side}_Shin", "uv_sphere", (0.105 * sx, -0.025, 0.50), (0.062, 0.062, 0.058), mat_armor),
            (f"{side}_ShinM", f"{side}_Shin", "cyl", (0.105 * sx, 0.01, 0.29), (0.058, 0.058, 0.205), mat_dark),
            (f"{side}_Boot", f"{side}_Foot", "box", (0.105 * sx, -0.045, 0.065), (0.062, 0.095, 0.060), boot_mat),
            (f"{side}_ToeM", f"{side}_Toe", "box", (0.105 * sx, -0.155, 0.032), (0.058, 0.052, 0.032), boot_mat),
        ])

    objs = [add_body_part(*p, arm_obj) for p in parts]
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    body = bpy.context.active_object
    body.name = "HumanoidMesh"

    # Add Armature modifier pointing at HumanoidRig.
    mod = body.modifiers.new(name="Armature", type="ARMATURE")
    mod.object = arm_obj
    body.parent = arm_obj
    return body


def reset_pose(arm_obj: bpy.types.Object) -> None:
    for pb in arm_obj.pose.bones:
        pb.rotation_mode = "XYZ"
        pb.location = (0.0, 0.0, 0.0)
        pb.rotation_euler = (0.0, 0.0, 0.0)
        pb.scale = (1.0, 1.0, 1.0)


def key_all(arm_obj: bpy.types.Object, frame: int) -> None:
    for pb in arm_obj.pose.bones:
        pb.keyframe_insert(data_path="location", frame=frame)
        pb.keyframe_insert(data_path="rotation_euler", frame=frame)


def build_actions(arm_obj: bpy.types.Object) -> None:
    bpy.context.scene.render.fps = 30
    bpy.context.view_layer.objects.active = arm_obj
    arm_obj.animation_data_create()

    def new_action(name: str, frame_end: int) -> bpy.types.Action:
        act = bpy.data.actions.new(name=name)
        act.use_fake_user = True
        arm_obj.animation_data.action = act
        bpy.context.scene.frame_start = 0
        bpy.context.scene.frame_end = frame_end
        reset_pose(arm_obj)
        return act

    def rot(bone: str, rx_deg: float = 0.0, ry_deg: float = 0.0, rz_deg: float = 0.0) -> None:
        pb = arm_obj.pose.bones[bone]
        pb.rotation_euler = (math.radians(rx_deg), math.radians(ry_deg), math.radians(rz_deg))

    # 1. Idle (0..60 = 2.0 s)
    act_idle = new_action("Idle", 60)
    for f, phase in ((0, 0.0), (15, 0.25), (30, 0.5), (45, 0.75), (60, 1.0)):
        reset_pose(arm_obj)
        breath = math.sin(phase * math.tau)
        arm_obj.pose.bones["Hips"].location = (0.0, 0.012 * breath, 0.0)
        rot("Chest", rx_deg=2.0 * breath)
        rot("Head", rx_deg=-1.5 * breath)
        rot("L_UpperArm", rx_deg=2.0 * breath, rz_deg=-8.0)
        rot("R_UpperArm", rx_deg=-2.0 * breath, rz_deg=8.0)
        rot("L_LowerArm", rx_deg=-10.0)
        rot("R_LowerArm", rx_deg=-10.0)
        key_all(arm_obj, f)

    # 2. Walk (0..30 = 1.0 s) with real forward root motion (-Y in Blender = +Z in glTF, 1.8 m/cycle)
    act_walk = new_action("Walk", 30)
    for f in range(0, 31, 3):
        t = f / 30.0
        s = math.sin(t * math.tau)
        c = math.cos(t * math.tau)
        reset_pose(arm_obj)
        # Root bone forward along its local +Y axis (tail is at (0, -0.25, 0) -> local +Y is forward!).
        arm_obj.pose.bones["Root"].location = (0.0, 1.8 * t, 0.0)
        arm_obj.pose.bones["Hips"].location = (0.0, 0.032 * abs(c), 0.0)
        rot("Hips", ry_deg=4.5 * s)
        rot("Chest", rx_deg=-4.0, ry_deg=-6.0 * s)
        rot("L_Thigh", rx_deg=28.0 * s)
        rot("R_Thigh", rx_deg=-28.0 * s)
        rot("L_Shin", rx_deg=-max(0.0, -c) * 38.0)
        rot("R_Shin", rx_deg=-max(0.0, c) * 38.0)
        rot("L_Foot", rx_deg=-14.0 * s + 8.0 * max(0.0, -c))
        rot("R_Foot", rx_deg=14.0 * s + 8.0 * max(0.0, c))
        rot("L_UpperArm", rx_deg=-22.0 * s, rz_deg=-7.0)
        rot("R_UpperArm", rx_deg=22.0 * s, rz_deg=7.0)
        rot("L_LowerArm", rx_deg=-18.0 - 10.0 * max(0.0, s))
        rot("R_LowerArm", rx_deg=-18.0 - 10.0 * max(0.0, -s))
        key_all(arm_obj, f)

    # 3. Run (0..18 = 0.6 s) with real forward root motion (2.7 m/cycle = 4.5 m/s)
    act_run = new_action("Run", 18)
    for f in range(0, 19, 2):
        t = f / 18.0
        s = math.sin(t * math.tau)
        c = math.cos(t * math.tau)
        reset_pose(arm_obj)
        arm_obj.pose.bones["Root"].location = (0.0, 2.7 * t, 0.0)
        arm_obj.pose.bones["Hips"].location = (0.0, 0.065 * abs(s), 0.0)
        rot("Hips", rx_deg=-8.0, ry_deg=8.0 * s)
        rot("Chest", rx_deg=-10.0, ry_deg=-11.0 * s)
        rot("L_Thigh", rx_deg=52.0 * s)
        rot("R_Thigh", rx_deg=-52.0 * s)
        rot("L_Shin", rx_deg=-max(0.0, -c) * 68.0 - 8.0)
        rot("R_Shin", rx_deg=-max(0.0, c) * 68.0 - 8.0)
        rot("L_Foot", rx_deg=-18.0 * s)
        rot("R_Foot", rx_deg=18.0 * s)
        rot("L_UpperArm", rx_deg=-48.0 * s, rz_deg=-10.0)
        rot("R_UpperArm", rx_deg=48.0 * s, rz_deg=10.0)
        rot("L_LowerArm", rx_deg=-55.0)
        rot("R_LowerArm", rx_deg=-55.0)
        key_all(arm_obj, f)

    # 4. Jump (0..18 = 0.6 s)
    act_jump = new_action("Jump", 18)
    for f, t in ((0, 0.0), (6, 0.33), (12, 0.67), (18, 1.0)):
        reset_pose(arm_obj)
        arc = math.sin(t * math.pi)
        arm_obj.pose.bones["Hips"].location = (0.0, 0.08 * arc, 0.0)
        rot("Chest", rx_deg=-6.0 * arc)
        rot("L_Thigh", rx_deg=34.0 * arc)
        rot("R_Thigh", rx_deg=18.0 * arc)
        rot("L_Shin", rx_deg=-48.0 * arc)
        rot("R_Shin", rx_deg=-28.0 * arc)
        rot("L_UpperArm", rx_deg=38.0 * arc, rz_deg=-22.0)
        rot("R_UpperArm", rx_deg=38.0 * arc, rz_deg=22.0)
        rot("L_LowerArm", rx_deg=-28.0)
        rot("R_LowerArm", rx_deg=-28.0)
        key_all(arm_obj, f)

    # Push each action onto its own NLA track so glTF exporter outputs all 4 cleanly.
    for idx, act in enumerate((act_idle, act_walk, act_run, act_jump)):
        track = arm_obj.animation_data.nla_tracks.new()
        track.name = act.name
        strip = track.strips.new(act.name, 0, act)
        strip.action_frame_start = 0
        strip.action_frame_end = act.frame_range[1]
    arm_obj.animation_data.action = act_idle


def render_preview(preview_path: str) -> None:
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = 960
    scene.render.resolution_y = 720
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = preview_path
    cam_data = bpy.data.cameras.new("PreviewCam")
    cam_obj = bpy.data.objects.new("PreviewCam", cam_data)
    scene.collection.objects.link(cam_obj)
    cam_obj.location = (2.1, -3.1, 1.35)
    direction = Vector((0.0, 0.0, 0.92)) - cam_obj.location
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam_obj
    bpy.ops.render.render(write_still=True)


def main() -> None:
    out_dir, preview_path = parse_args()
    os.makedirs(out_dir, exist_ok=True)
    clear_scene()
    arm_obj = make_armature()
    build_humanoid_mesh(arm_obj)
    build_actions(arm_obj)

    if preview_path:
        os.makedirs(os.path.dirname(preview_path), exist_ok=True)
        # Render a dynamic mid-stride Walk pose so knees/arms/boots are clearly verified!
        arm_obj.animation_data.action = bpy.data.actions["Walk"]
        bpy.context.scene.frame_set(8)
        render_preview(preview_path)
        arm_obj.animation_data.action = bpy.data.actions["Idle"]
        bpy.context.scene.frame_set(0)

    out_gltf = os.path.join(out_dir, "humanoid.gltf")
    bpy.ops.export_scene.gltf(
        filepath=out_gltf,
        export_format="GLTF_SEPARATE",
        export_yup=True,
        export_apply=False,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        export_skins=True,
        export_all_influences=False,
        export_def_bones=True,
        export_animations=True,
        export_animation_mode="NLA_TRACKS",
        export_force_sampling=True,
        export_frame_step=1,
        export_optimize_animation_size=False,
        export_reset_pose_bones=True,
    )
    print(f"EXPORTED: {out_gltf}")


if __name__ == "__main__":
    main()
