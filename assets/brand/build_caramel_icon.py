import math
import os
import bpy
import bmesh
from mathutils import Vector


def script_dir():
    """Folder of this script. Run from Blender's Text Editor, `__file__` points inside the
    open .blend file, so use the text block's own file path instead."""
    here = os.path.dirname(os.path.abspath(__file__))
    if os.path.isdir(here):
        return here
    text = getattr(bpy.context, "edit_text", None)
    if text is not None and text.filepath:
        return os.path.dirname(bpy.path.abspath(text.filepath))
    return os.getcwd()


# Output folder: $CARAMEL_ICON_OUT, or assets/brand/out/ (ignored by git).
OUT_DIR = os.environ.get("CARAMEL_ICON_OUT", os.path.join(script_dir(), "out"))
os.makedirs(OUT_DIR, exist_ok=True)


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def superellipse_points(rx, ry, n=5.0, segments=160):
    pts = []
    for i in range(segments):
        t = (2.0 * math.pi * i) / segments
        ct = math.cos(t)
        st = math.sin(t)
        x = math.copysign(abs(ct) ** (2.0 / n), ct) * rx
        y = math.copysign(abs(st) ** (2.0 / n), st) * ry
        pts.append((x, y))
    return pts


def create_lofted_superellipse(
    name,
    profile_rings,
    n=5.0,
    segments=160,
    close_bottom=True,
    close_top=True,
):
    """
    profile_rings: list of (radius, z) or (radius, z, n_override) tuples.
    Creates a smooth closed surface of revolution around a superellipse cross-section.
    """
    mesh = bpy.data.meshes.new(name)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)

    bm = bmesh.new()
    rings = []
    for ring in profile_rings:
        if len(ring) == 3:
            r, z, ring_n = ring
        else:
            r, z = ring
            ring_n = n
        ring_verts = []
        for x, y in superellipse_points(r, r, n=ring_n, segments=segments):
            ring_verts.append(bm.verts.new((x, y, z)))
        rings.append(ring_verts)

    for ri in range(len(rings) - 1):
        r1 = rings[ri]
        r2 = rings[ri + 1]
        for i in range(segments):
            ni = (i + 1) % segments
            bm.faces.new((r1[i], r1[ni], r2[ni], r2[i]))

    if close_bottom:
        c_bot = bm.verts.new((0.0, 0.0, profile_rings[0][1]))
        r0 = rings[0]
        for i in range(segments):
            ni = (i + 1) % segments
            bm.faces.new((c_bot, r0[ni], r0[i]))

    if close_top:
        c_top = bm.verts.new((0.0, 0.0, profile_rings[-1][1]))
        rl = rings[-1]
        for i in range(segments):
            ni = (i + 1) % segments
            bm.faces.new((c_top, rl[i], rl[ni]))

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()

    for poly in mesh.polygons:
        poly.use_smooth = True

    return obj


def make_champagne_metal_mat():
    """Machined satin champagne-silver anodized aluminum bezel."""
    mat = bpy.data.materials.new("Champagne_Aluminum")
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")

    bsdf.inputs["Base Color"].default_value = (0.76, 0.71, 0.64, 1.0)
    bsdf.inputs["Metallic"].default_value = 0.90
    bsdf.inputs["Roughness"].default_value = 0.23
    if "Anisotropic" in bsdf.inputs:
        bsdf.inputs["Anisotropic"].default_value = 0.35
    if "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = 0.22
        bsdf.inputs["Coat Roughness"].default_value = 0.10

    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_seam_mat():
    """Dark machined micro-groove between bezel and porcelain."""
    mat = bpy.data.materials.new("Bezel_Seam")
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = (0.03, 0.026, 0.022, 1.0)
    bsdf.inputs["Metallic"].default_value = 0.45
    bsdf.inputs["Roughness"].default_value = 0.45
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_porcelain_mat():
    """Warm cream-ivory porcelain body with soft architectural satin sheen."""
    mat = bpy.data.materials.new("Warm_Porcelain")
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = (0.86, 0.81, 0.73, 1.0)
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Roughness"].default_value = 0.32
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.40
    if "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = 0.16
        bsdf.inputs["Coat Roughness"].default_value = 0.24

    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_caramel_caustic_bed_mat():
    """
    Luminous sculpted burnt-caramel optical bed directly beneath the glass cube.
    Creates rich translucent cognac/caramel depth across the entire interior,
    deep warm amber shadows in the upper-right and bottom-left, a broad golden-honey
    caustic pool in the bottom-right, and a soft warm amber-gold glow in the upper-left.
    """
    mat = bpy.data.materials.new("Caramel_Caustic_Bed")
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Metallic"].default_value = 0.25
    bsdf.inputs["Roughness"].default_value = 0.30

    tex_coord = nt.nodes.new("ShaderNodeTexCoord")

    def make_elliptical_glow(cx, cy, sx, sy, angle_deg, power=1.6):
        sub = nt.nodes.new("ShaderNodeVectorMath")
        sub.operation = "SUBTRACT"
        sub.inputs[1].default_value = (cx, cy, 0.0)
        nt.links.new(tex_coord.outputs["Object"], sub.inputs[0])

        rot_map = nt.nodes.new("ShaderNodeMapping")
        rot_map.vector_type = "POINT"
        rot_map.inputs["Rotation"].default_value = (0.0, 0.0, math.radians(angle_deg))
        rot_map.inputs["Scale"].default_value = (1.0, 1.0, 1.0)
        nt.links.new(sub.outputs["Vector"], rot_map.inputs["Vector"])

        scale_v = nt.nodes.new("ShaderNodeVectorMath")
        scale_v.operation = "MULTIPLY"
        scale_v.inputs[1].default_value = (1.0 / sx, 1.0 / sy, 0.0)
        nt.links.new(rot_map.outputs["Vector"], scale_v.inputs[0])

        length = nt.nodes.new("ShaderNodeVectorMath")
        length.operation = "LENGTH"
        nt.links.new(scale_v.outputs["Vector"], length.inputs[0])

        inv = nt.nodes.new("ShaderNodeMath")
        inv.operation = "SUBTRACT"
        inv.use_clamp = True
        inv.inputs[0].default_value = 1.0
        nt.links.new(length.outputs["Value"], inv.inputs[1])

        pow_n = nt.nodes.new("ShaderNodeMath")
        pow_n.operation = "POWER"
        pow_n.use_clamp = True
        pow_n.inputs[1].default_value = power
        nt.links.new(inv.outputs["Value"], pow_n.inputs[0])
        return pow_n.outputs["Value"]

    # 1. Broad luminous burnt-caramel core filling the cube
    body_glow = make_elliptical_glow(cx=0.05, cy=-0.06, sx=0.72, sy=0.62, angle_deg=42.0, power=1.2)

    # 2. Secondary warm golden-amber caustic wedge in upper-left interior
    caustic_ul = make_elliptical_glow(cx=-0.22, cy=0.21, sx=0.44, sy=0.28, angle_deg=40.0, power=1.6)

    # 3. Broad glowing golden-honey caustic pool in bottom-right quadrant
    caustic_br = make_elliptical_glow(cx=0.23, cy=-0.25, sx=0.46, sy=0.30, angle_deg=42.0, power=1.5)

    # 4. Bright honey-gold caustic core tucked near bottom-right corner
    caustic_br_core = make_elliptical_glow(cx=0.27, cy=-0.28, sx=0.26, sy=0.17, angle_deg=42.0, power=1.8)

    # Rich golden burnt-caramel color layering (high G/R ratio so it reads honey-amber, never tomato-orange)
    mix1 = nt.nodes.new("ShaderNodeMix")
    mix1.data_type = "RGBA"
    mix1.inputs[6].default_value = (0.14, 0.042, 0.002, 1.0)   # Deep burnt-caramel shadow
    mix1.inputs[7].default_value = (0.58, 0.22, 0.008, 1.0)    # Rich cognac-caramel body
    nt.links.new(body_glow, mix1.inputs[0])

    mix2 = nt.nodes.new("ShaderNodeMix")
    mix2.data_type = "RGBA"
    mix2.inputs[7].default_value = (0.92, 0.50, 0.02, 1.0)     # Upper-left golden honey
    nt.links.new(caustic_ul, mix2.inputs[0])
    nt.links.new(mix1.outputs[2], mix2.inputs[6])

    mix3 = nt.nodes.new("ShaderNodeMix")
    mix3.data_type = "RGBA"
    mix3.inputs[7].default_value = (1.0, 0.66, 0.03, 1.0)      # Bottom-right glowing honey
    nt.links.new(caustic_br, mix3.inputs[0])
    nt.links.new(mix2.outputs[2], mix3.inputs[6])

    mix4 = nt.nodes.new("ShaderNodeMix")
    mix4.data_type = "RGBA"
    mix4.inputs[7].default_value = (1.0, 0.80, 0.08, 1.0)      # Focused warm golden core
    nt.links.new(caustic_br_core, mix4.inputs[0])
    nt.links.new(mix3.outputs[2], mix4.inputs[6])

    nt.links.new(mix4.outputs[2], bsdf.inputs["Base Color"])

    # Sweet-spot internal luminance (rich golden depth without AgX highlight desaturation!)
    # Base = 0.22 + 0.70 * body_glow + 1.15 * caustic_ul + 2.0 * caustic_br + 2.4 * caustic_br_core
    m_body = nt.nodes.new("ShaderNodeMath")
    m_body.operation = "MULTIPLY"
    m_body.inputs[1].default_value = 0.70
    nt.links.new(body_glow, m_body.inputs[0])

    add_base = nt.nodes.new("ShaderNodeMath")
    add_base.operation = "ADD"
    add_base.inputs[0].default_value = 0.22
    nt.links.new(m_body.outputs["Value"], add_base.inputs[1])

    m_ul = nt.nodes.new("ShaderNodeMath")
    m_ul.operation = "MULTIPLY"
    m_ul.inputs[1].default_value = 1.15
    nt.links.new(caustic_ul, m_ul.inputs[0])

    m_br = nt.nodes.new("ShaderNodeMath")
    m_br.operation = "MULTIPLY"
    m_br.inputs[1].default_value = 2.0
    nt.links.new(caustic_br, m_br.inputs[0])

    m_core = nt.nodes.new("ShaderNodeMath")
    m_core.operation = "MULTIPLY"
    m_core.inputs[1].default_value = 2.4
    nt.links.new(caustic_br_core, m_core.inputs[0])

    add1 = nt.nodes.new("ShaderNodeMath")
    add1.operation = "ADD"
    nt.links.new(add_base.outputs["Value"], add1.inputs[0])
    nt.links.new(m_ul.outputs["Value"], add1.inputs[1])

    add2 = nt.nodes.new("ShaderNodeMath")
    add2.operation = "ADD"
    nt.links.new(m_br.outputs["Value"], add2.inputs[0])
    nt.links.new(m_core.outputs["Value"], add2.inputs[1])

    add_total = nt.nodes.new("ShaderNodeMath")
    add_total.operation = "ADD"
    nt.links.new(add1.outputs["Value"], add_total.inputs[0])
    nt.links.new(add2.outputs["Value"], add_total.inputs[1])

    if "Emission Color" in bsdf.inputs:
        nt.links.new(mix4.outputs[2], bsdf.inputs["Emission Color"])
        nt.links.new(add_total.outputs["Value"], bsdf.inputs["Emission Strength"])

    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_amber_glass_mat():
    """Thick refractive burnt-caramel optical glass with jewel-like Beer-Lambert absorption."""
    mat = bpy.data.materials.new("Caramel_Amber_Glass")
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")

    # Warm crystal-clear glass surface (slightly amber-tinted rim so edges never look cold gray)
    bsdf.inputs["Base Color"].default_value = (0.99, 0.85, 0.62, 1.0)
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Roughness"].default_value = 0.018
    bsdf.inputs["IOR"].default_value = 1.54
    if "Transmission Weight" in bsdf.inputs:
        bsdf.inputs["Transmission Weight"].default_value = 1.0
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.60
    if "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = 0.90
        bsdf.inputs["Coat Roughness"].default_value = 0.012

    # Golden-amber volume absorption (higher G/R ratio = rich honey-caramel, never red-orange!)
    vol_abs = nt.nodes.new("ShaderNodeVolumeAbsorption")
    vol_abs.inputs["Color"].default_value = (0.76, 0.40, 0.02, 1.0)
    vol_abs.inputs["Density"].default_value = 6.2

    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    nt.links.new(vol_abs.outputs["Volume"], out.inputs["Volume"])
    return mat


def build_geometry():
    # 1. Outer Champagne Anodized Aluminum Bezel Housing (crisp Apple macOS squircle n=5.2)
    bezel_profile = [
        (0.955, -0.14),
        (0.992, -0.11),
        (1.000, -0.04),
        (1.000,  0.075),
        (0.994,  0.105),
        (0.978,  0.126),
        (0.952,  0.135),
        (0.928,  0.135),
        (0.920,  0.128),
        (0.918,  0.095),
    ]
    bezel = create_lofted_superellipse(
        "Outer_Bezel", bezel_profile, n=5.2, segments=180, close_bottom=True, close_top=False
    )
    bezel.data.materials.append(make_champagne_metal_mat())

    # 1b. Crisp Dark Seam Groove between Bezel and Porcelain
    seam_profile = [
        (0.920, 0.118),
        (0.916, 0.113),
        (0.912, 0.118),
    ]
    seam = create_lofted_superellipse(
        "Bezel_Seam_Groove", seam_profile, n=5.2, segments=180, close_bottom=False, close_top=False
    )
    seam.data.materials.append(make_seam_mat())

    # 2. Warm Cream-Porcelain Face with Smooth Recessed Center Dish
    porcelain_profile = [
        (0.914, 0.060, 5.2),
        (0.914, 0.123, 5.2),
        (0.908, 0.133, 5.2),
        (0.892, 0.136, 5.2),
        (0.700, 0.136, 4.9),
        (0.678, 0.134, 4.8),
        (0.660, 0.125, 4.8),
        (0.642, 0.105, 4.75),
        (0.624, 0.072, 4.7),
        (0.606, 0.038, 4.7),
        (0.585, 0.016, 4.7),
        (0.555, 0.008, 4.7),
    ]
    porcelain = create_lofted_superellipse(
        "Porcelain_Body", porcelain_profile, n=5.0, segments=180, close_bottom=False, close_top=True
    )
    porcelain.data.materials.append(make_porcelain_mat())

    # 3. Sculpted Concave Caramel Caustic Bed directly underneath the Glass Cube
    # Extends slightly into the glass base footprint so perimeter rays see warm caramel, not gray porcelain
    bed_profile = [
        (0.570, 0.010, 4.6),
        (0.562, 0.024, 4.6),
        (0.510, 0.018, 4.6),
        (0.380, 0.012, 4.6),
        (0.180, 0.009, 4.6),
    ]
    bed = create_lofted_superellipse(
        "Amber_Caustic_Bed", bed_profile, n=4.6, segments=160, close_bottom=False, close_top=True
    )
    bed.data.materials.append(make_caramel_caustic_bed_mat())

    # 4. Sculpted Thick Translucent Caramel-Amber Optical Glass Cube (Pillow Squircle)
    glass_profile = [
        (0.520, 0.014, 4.6),
        (0.554, 0.028, 4.6),
        (0.574, 0.062, 4.6),
        (0.582, 0.115, 4.6),
        (0.584, 0.185, 4.6),
        (0.580, 0.250, 4.6),
        (0.566, 0.308, 4.6),
        (0.542, 0.352, 4.6),
        (0.504, 0.385, 4.6),
        (0.452, 0.404, 4.6),
        (0.380, 0.413, 4.6),
        (0.275, 0.417, 4.6),
        (0.140, 0.419, 4.6),
    ]
    glass = create_lofted_superellipse(
        "Caramel_Glass_Cube", glass_profile, n=4.6, segments=120, close_bottom=True, close_top=True
    )
    glass.data.materials.append(make_amber_glass_mat())

    sub = glass.modifiers.new(name="Subsurf", type="SUBSURF")
    sub.levels = 1
    sub.render_levels = 1


def add_area_light(
    name,
    location,
    rotation_deg,
    energy,
    size,
    size_y,
    color,
    shape="RECTANGLE",
    visible_glossy=True,
    spread_deg=180.0,
):
    ldata = bpy.data.lights.new(name=name, type="AREA")
    ldata.energy = energy
    ldata.shape = shape
    ldata.size = size
    if shape in ("RECTANGLE", "ELLIPSE"):
        ldata.size_y = size_y
    ldata.color = color
    if hasattr(ldata, "spread"):
        ldata.spread = math.radians(spread_deg)
    lobj = bpy.data.objects.new(name=name, object_data=ldata)
    bpy.context.collection.objects.link(lobj)
    lobj.location = location
    lobj.rotation_euler = tuple(math.radians(a) for a in rotation_deg)
    lobj.visible_glossy = visible_glossy
    return lobj


def setup_lighting_and_camera():
    # Studio environment: warm-neutral overhead dome, dark charcoal lower horizon for crisp bezel rim
    world = bpy.data.worlds.new("Studio_World")
    bpy.context.scene.world = world
    nt = world.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputWorld")
    bg = nt.nodes.new("ShaderNodeBackground")
    bg.inputs["Strength"].default_value = 0.72

    tex_coord = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(tex_coord.outputs["Generated"], sep.inputs["Vector"])

    ramp = nt.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].position = 0.18
    ramp.color_ramp.elements[0].color = (0.02, 0.018, 0.016, 1.0)
    ramp.color_ramp.elements[1].position = 0.85
    ramp.color_ramp.elements[1].color = (0.46, 0.42, 0.37, 1.0)
    nt.links.new(sep.outputs["Z"], ramp.inputs["Fac"])

    nt.links.new(ramp.outputs["Color"], bg.inputs["Color"])
    nt.links.new(bg.outputs["Background"], out.inputs["Surface"])

    # 1. Primary Key Softbox (top-left): creates the lush curved white specular highlight on the glass corner
    add_area_light(
        "Key_TopLeft_Spec",
        location=(-2.2, 2.2, 2.85),
        rotation_deg=(-38, -38, 0),
        energy=250.0,
        size=2.3,
        size_y=2.3,
        color=(1.0, 0.99, 0.97),
        shape="DISK",
        visible_glossy=True,
        spread_deg=115.0,
    )

    # 2. Broad Overhead Fill (diffuse-only so it never clutters glass reflections)
    add_area_light(
        "Overhead_Soft_Fill",
        location=(-0.5, 0.6, 4.5),
        rotation_deg=(-8, -8, 0),
        energy=105.0,
        size=4.5,
        size_y=4.5,
        color=(1.0, 0.97, 0.92),
        shape="DISK",
        visible_glossy=False,
    )

    # 3. Soft Top-Left Rim Fill for Champagne Bezel sheen (visible_glossy=False on glass via soft position)
    add_area_light(
        "Bezel_Top_Rim",
        location=(-0.9, 3.4, 2.4),
        rotation_deg=(-52, -16, 0),
        energy=125.0,
        size=4.0,
        size_y=1.6,
        color=(1.0, 0.96, 0.90),
        shape="ELLIPSE",
        visible_glossy=False,
    )

    # 4. Warm Amber Fill from Bottom-Right (diffuse-only warm bounce onto porcelain dish)
    add_area_light(
        "Warm_BottomRight_Bounce",
        location=(2.2, -2.2, 1.8),
        rotation_deg=(46, 42, 0),
        energy=65.0,
        size=2.4,
        size_y=2.4,
        color=(1.0, 0.76, 0.42),
        shape="DISK",
        visible_glossy=False,
    )

    # Telephoto top-down camera framed tightly edge-to-edge (matches reference framing)
    cam_data = bpy.data.cameras.new("Icon_Camera")
    cam_data.type = "PERSP"
    cam_data.lens = 150.0
    cam_data.sensor_width = 36.0
    cam_obj = bpy.data.objects.new("Icon_Camera", cam_data)
    bpy.context.collection.objects.link(cam_obj)
    cam_obj.location = (0.0, 0.0, 8.48)
    cam_obj.rotation_euler = (0.0, 0.0, 0.0)
    bpy.context.scene.camera = cam_obj


def configure_render():
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 96
    scene.cycles.use_adaptive_sampling = True
    scene.cycles.adaptive_threshold = 0.015
    scene.cycles.use_denoising = True
    scene.cycles.denoiser = "OPENIMAGEDENOISE"
    scene.cycles.max_bounces = 12
    scene.cycles.transmission_bounces = 10
    scene.cycles.volume_bounces = 0
    scene.cycles.transparent_max_bounces = 8

    scene.render.resolution_x = 1024
    scene.render.resolution_y = 1024
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"

    # AgX tone mapping for rich cinematic glass highlights
    try:
        scene.view_settings.view_transform = "AgX"
        scene.view_settings.look = "AgX - Medium High Contrast"
        scene.view_settings.exposure = 0.05
    except Exception:
        pass


def main():
    clear_scene()
    build_geometry()
    setup_lighting_and_camera()
    configure_render()

    blend_path = os.path.join(OUT_DIR, "caramel_amber_glass.blend")
    glb_path = os.path.join(OUT_DIR, "caramel_amber_glass.glb")
    png_path = os.path.join(OUT_DIR, "caramel_amber_glass_render.png")

    bpy.ops.wm.save_as_mainfile(filepath=blend_path)
    print("Saved .blend:", blend_path)

    # Export GLB for Three.js / web
    try:
        bpy.ops.export_scene.gltf(
            filepath=glb_path,
            export_format="GLB",
            export_apply=True,
        )
        print("Exported .glb:", glb_path)
    except Exception as e:
        print("GLB export warning:", e)

    # Render 1024x1024 transparent PNG with Cycles
    bpy.context.scene.render.filepath = png_path
    bpy.ops.render.render(write_still=True)
    print("Rendered PNG:", png_path)


if __name__ == "__main__":
    main()
