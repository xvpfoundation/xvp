"""Measure the gap between evaluated cheek surfaces in the saved Blender shots."""

import bpy
import numpy as np


def surface_points(obj, graph):
    mesh = obj.evaluated_get(graph)
    points = np.empty(3 * len(mesh.data.vertices), dtype=np.float32)
    mesh.data.vertices.foreach_get("co", points)
    transform = np.array(mesh.matrix_world)
    return points.reshape(-1, 3) @ transform[:3, :3].T + transform[:3, 3]


def clearance(a, b):
    # Maximize the distance between supporting planes of the two convex heads.
    # Limit the search to the opposing sides, then refine close to the tangent.
    normal = a.mean(axis=0) - b.mean(axis=0)
    normal /= np.linalg.norm(normal)
    a = a[a @ normal < (a @ normal).min() + 0.2]
    b = b[b @ normal > (b @ normal).max() - 0.2]
    best = -np.inf
    for step in range(48):
        delta = a[np.argmin(a @ normal)] - b[np.argmax(b @ normal)]
        gap = delta @ normal
        best = max(best, gap)
        normal += (delta - gap * normal) * (0.36 * 0.868**step)
        normal /= np.linalg.norm(normal)
    return best


scene = bpy.context.scene
start = {"Memory": 155, "Return": 1166}[scene.name]
heads = [o for o in scene.objects if o.name.startswith("Facial contour")]
assert len(heads) == 2, "Open either the Memory or Return shot file"
gaps = {}
for frame in range(start, scene.frame_end + 1):
    scene.frame_set(frame)
    graph = bpy.context.evaluated_depsgraph_get()
    gaps[frame] = clearance(*(surface_points(o, graph) for o in heads))
print(
    scene.name,
    len(gaps),
    "held frames",
    "minimum",
    min(gaps.values()),
    "at",
    min(gaps, key=gaps.get),
    "maximum",
    max(gaps.values()),
    "at",
    max(gaps, key=gaps.get),
)
# The two layers of guard feathers extend up to .0029 each, in world units.
# Allow a little overlap in the soft surfaces while keeping the cores close.
assert max(abs(g) for g in gaps.values()) < 0.0025, "Inspect cheek contact in this shot"
