"""Bundle the 3D sets in one file with a review timeline of the finished cut."""

import bpy
from pathlib import Path

exports = Path(__file__).resolve().parents[3] / "artifacts"
sources = exports / "Night-Signal-Scenes"
bpy.ops.wm.read_factory_settings(use_empty=True)
S = bpy.context.scene
S.name = "01 · Night Signal"
S.frame_start = 1
S.frame_end = 1440
S.render.resolution_x, S.render.resolution_y, S.render.resolution_percentage = (
    1920,
    1080,
    100,
)
S.render.fps = 24
S.view_settings.view_transform = "Standard"
S.sync_mode = "AUDIO_SYNC"
S.render.filepath = "//review/"
editor = S.sequence_editor_create()
from_movie = exports / "Night-Signal.mp4"
sound = editor.strips.new_sound(
    "Music and sea", str(exports / "Night-Signal.m4a"), 1, 1
)
sound.show_waveform = True
for channel, code, label in [(4, "EN", "English"), (5, "AR", "العربية")]:
    alt = editor.strips.new_sound(
        label, str(exports / f"Night-Signal-{code}.m4a"), channel, 1
    )
    alt.show_waveform = True
    alt.mute = True
beats = {
    "Memory": [
        (73, "Mum whistles"),
        (127, "The bend in her third note"),
        (155, "Tuck in"),
    ],
    "Below": [(181, "The boat on the sill"), (255, "An empty house")],
    "Lantern": [(361, "First chime"), (379, "Second chime"), (415, "Third chime")],
    "Perch": [(497, "Reach for the feather"), (530, "Blink")],
    "Listen": [(700, "Intake"), (729, "Listen")],
    "Answer": [(757, "Mum answers")],
    "Return": [
        (1060, "Flare"),
        (1080, "Feet on the rail"),
        (1098, "Kit answers"),
        (1166, "Cheek contact"),
        (1196, "Answering rub"),
        (1226, "Kit looks up"),
    ],
}
scenes = []
for filepath in sorted(sources.glob("*.blend")):
    with bpy.data.libraries.load(str(filepath), link=False) as (src, dst):
        dst.scenes = [filepath.stem]
    shot = dst.scenes[0]
    shot.use_fake_user = True
    for frame, label in beats.get(shot.name, []):
        shot.timeline_markers.new(label, frame=frame)
    if shot.name != "Cover":
        scenes.append(shot)
start = 1
for i, shot in enumerate(sorted(scenes, key=lambda obj: obj.frame_start)):
    assert start == shot.frame_start
    S.timeline_markers.new(shot.name, frame=start)
    proxy = editor.strips.new_movie(shot.name, str(from_movie), 2 + i % 2, 1)
    proxy.frame_offset_start = start - 1
    proxy.frame_offset_end = 1440 - shot.frame_end
    proxy.color_tag = ["COLOR_05", "COLOR_03", "COLOR_04", "COLOR_02"][i % 4]
    assert (
        proxy.frame_final_start == start and proxy.frame_final_end == shot.frame_end + 1
    )
    start = shot.frame_end + 1
assert start == 1441 and len(scenes) == 11
S.frame_set(1)
bpy.context.workspace.name = "Review"
for area in bpy.context.screen.areas:
    if area.type == "VIEW_3D":
        area.type = "SEQUENCE_EDITOR"
        area.spaces.active.view_type = "SEQUENCER_PREVIEW"
        area.spaces.active.show_region_ui = False
        for region in area.regions:
            if region.type == "WINDOW":
                with bpy.context.temp_override(area=area, region=region):
                    if bpy.ops.sequencer.view_all.poll():
                        bpy.ops.sequencer.view_all()
guide = bpy.data.texts.new("Night Signal • Read me")
guide.write("""NIGHT SIGNAL     /     24 frames per second     /     60 seconds

Open the Review workspace and select 01 · Night Signal for the finished film.
Channel 1 plays the score with effects. Mute it and enable channel 4 for
English or 5 for Arabic. Keep the 1080p MP4 and all three M4A files beside
this project. The review strips play the finished movie.

To work on a shot, select its scene, then open the Animation workspace.
Markers on the shot timeline identify the action. Try these frames.

    155    Memory     The first nuzzle
    361    Lantern    The first hammer hits
    497    Perch      Kit reaches toward the blue feather
    757    Answer     The distant reply in the composite
   1080    Return     Mum lands
   1166    Return     Cheek contact
   1196    Return     Kit leans into the rub
   1226    Return     Kit peeks up at Mum

In the character collections, Placement sets the planted position, Breath
moves the chest, Gaze turns the head, and Shoulder and Wrist move the wing.
The facial contour and crown down have matching Contact shape keys.
The shot cameras render transparent plates. Sky, island, water, light
effects and titles are added externally. Rebuild the reel and mux the film
to see 3D edits in Review. See samples/showcase/README.md for the commands.
""")
guide.use_fake_user = True
for screen in bpy.data.workspaces["Scripting"].screens:
    for area in screen.areas:
        if area.type == "TEXT_EDITOR":
            area.spaces.active.text = guide
bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(
    filepath=str(exports / "Night-Signal.blend"), compress=True, relative_remap=True
)
