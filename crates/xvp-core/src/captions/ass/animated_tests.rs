use super::Script;
use crate::captions::{Cue, sample};

const HEADER: &str = "PlayResX: 128\nPlayResY: 72\n[V4+ Styles]\nFormat: Name, Fontsize, PrimaryColour, SecondaryColour, Alignment\nStyle: Default,36,&H00FFFFFF,&H000000FF,5";

fn event(text: &str) -> Cue {
    let packet = format!("0,0,Default,,0,0,0,,{text}");
    sample("ass", packet.as_bytes(), &Script::parse(HEADER), 4., 7.)
        .unwrap()
        .0
}

#[test]
fn the_karaoke_clip_retains_its_three_second_fill() {
    let karaoke = event(r"{\kf300}AA");
    assert_ne!(karaoke, event("AA"));
    assert!(karaoke.animated());
    let first = frame(&karaoke, 0.);
    assert_eq!(first.karaoke[0].secondary, 0xff0000ff);
    assert_eq!(first.karaoke[0].progress, 0.);
    assert_eq!(frame(&karaoke, 1.5).karaoke[0].progress, 0.5);
    assert_eq!(frame(&karaoke, 3.).karaoke[0].progress, 1.);
    assert_eq!(frame(&karaoke, 0.), first);
}

fn frame(cue: &Cue, elapsed: f64) -> super::Frame {
    let source = cue.appearance.as_ref().unwrap();
    let direct = source.frame(elapsed, cue.end - cue.start).unwrap();
    let sampled = cue.sample(cue.start + elapsed);
    let style = sampled.appearance.as_ref().unwrap();
    let drawing = style.sampled().unwrap();
    assert_eq!(drawing.opacity, direct.opacity);
    assert_eq!(drawing.scale, direct.scale);
    assert_eq!(drawing.rotation, direct.rotation);
    assert_eq!(drawing.karaoke, direct.karaoke);
    assert_eq!(style.rgba, direct.style.rgba);
    assert_eq!(sampled.placement, direct.placement);
    assert!(!sampled.animated());
    assert_eq!(sampled.sample(cue.start), sampled);
    direct
}

#[test]
fn karaoke_counts_plain_utf16_and_respects_pauses_seeks_and_outlines() {
    let line = event(r"{\2c&HFF0000&\2a&H40&\k25}{\K100}🌅{\p1}m 1 1{\p0\ko25}a{\k25}\N世界");
    assert_eq!(line.text, "🌅a\n世界");
    let syllables = frame(&line, 0.75).karaoke;
    assert_eq!(syllables.len(), 3);
    assert_eq!((syllables[0].start, syllables[0].end), (0, 2));
    assert_eq!(syllables[0].secondary, 0x0000ffbf);
    assert_eq!(syllables[0].progress, 0.5);
    assert!(!syllables[1].outline);
    assert_eq!(syllables[1].progress, 0.);
    assert_eq!((syllables[2].start, syllables[2].end), (3, 6));
    assert_eq!(syllables[2].progress, 0.);
    assert!(frame(&line, 1.25).karaoke[1].outline);
    assert_eq!(frame(&line, 1.5).karaoke[2].progress, 1.);
    assert_eq!(frame(&line, 0.75).karaoke, syllables);
}

#[test]
fn motion_and_fades_follow_event_milliseconds_on_both_paths() {
    let body = r"{\an8\move(0,0,128,72,500,2500)\fad(500,1000)}Text";
    let cue = event(body);
    let file =
        format!("{HEADER}\n[Events]\nDialogue: 0,0:00:04.00,0:00:07.00,Default,,0,0,0,,{body}");
    assert_eq!(
        crate::captions::parse(&file).unwrap(),
        std::slice::from_ref(&cue)
    );
    let start = frame(&cue, -1.);
    assert_eq!(start.style.position, Some([0., 0.]));
    assert_eq!(start.opacity, 0.);
    assert_eq!(frame(&cue, 0.25).opacity, 0.5);
    let mid = frame(&cue, 1.5);
    assert_eq!(mid.style.position, Some([0.5, 0.5]));
    assert_eq!(mid.placement.unwrap().anchor_y, 0.);
    assert_eq!(mid.opacity, 1.);
    assert_eq!(frame(&cue, 2.5).opacity, 0.5);
    assert_eq!(frame(&cue, 4.).style.position, Some([1., 1.]));
    assert_eq!(frame(&cue, 4.).opacity, 0.);
}

#[test]
fn a_complex_fade_multiplies_existing_opacity_and_respects_zero_length_steps() {
    let cue = event(r"{\1a&H80&\move(64,36,128,0)\fade(255,0,255,500,500,1000,2000)}Text");
    assert_eq!(frame(&cue, 0.25).opacity, 0.);
    assert_eq!(frame(&cue, 0.5).opacity, 1.);
    let mid = frame(&cue, 1.5);
    assert_eq!(mid.opacity, 0.5);
    assert_eq!(mid.style.rgba, 0xffffff7f);
    assert_eq!(mid.style.position, Some([0.75, 0.25]));
    assert_eq!(frame(&cue, 2.25).opacity, 0.);
}

#[test]
fn transforms_interpolate_each_component_from_its_own_initial_value() {
    let cue = event(
        r"{\fs9\fr-30\fscx50\fscy100\bord2\shad1\1c&H0000FF&\t(500,2500,2,\fs27\frz90\fscx150\fscy200\bord6\shad5\1c&HFF0000&\2c&HFFFFFF&\3c&HFFFFFF&\4a&HFF&)\kf300}A{\c&H00FF00&}B",
    );
    let mid = frame(&cue, 1.5);
    assert_eq!(mid.scale, [0.75, 1.25]);
    assert_eq!(mid.rotation, 0.);
    assert_eq!(mid.style.size, 13.5 / 72.);
    assert_eq!(mid.style.rgba, 0xbf0040ff);
    assert_eq!(mid.style.outline, Some((3. / 72., 0x404040ff)));
    assert_eq!(mid.style.shadow, Some((2. / 72., 0xbf)));
    assert_eq!(mid.karaoke[0].secondary, 0xff4040ff);
    let visible = cue.sample(5.5);
    assert_eq!(visible.styles[0].color, Some(0xbf0040));
    assert_eq!(visible.styles[1].color, Some(0x00ff00));
    let end = frame(&cue, 3.);
    assert_eq!(end.style.rgba, 0x0000ffff);
    assert_eq!(end.rotation, 90.);
    assert_eq!(frame(&cue, 0.).style.size, 9. / 72.);
}

#[test]
fn transforms_use_event_duration_unless_a_time_range_is_given() {
    let cue =
        event(r"{\frz20\t(\alpha&H80&)\t(2,\fr100)\t(1000,2000,\c&H000000&\clip(0,0,10,10))}Text");
    let mid = frame(&cue, 1.5);
    assert_eq!(mid.rotation, 40.);
    assert_eq!(mid.style.rgba, 0x808080bf);
    assert_eq!(frame(&cue, 3.).style.rgba, 0x0000007f);
    let unknown = Script::default()
        .event("Unknown", r"{\fad(100,0)}Plain")
        .unwrap();
    assert!(unknown.animated());
    assert_eq!(unknown.frame(0., 1.).unwrap().opacity, 0.);
}

#[test]
fn malformed_targets_keep_static_text_and_invalid_clocks_do_not_poison_a_frame() {
    for command in [
        r"\t(1,2,3,4,\fs1)",
        r"\t(0,\fs1)",
        r"\t(2,1,\fs1)",
        r"\t(22\fr45)",
        r"\t(\3x\foo\fr9000\fscy600)",
        r"\t(0,100,\clip(1,2,3,4)\fs40",
        r"\fad(inf,0)",
        r"\fad(200,100",
        r"\fade(1,2,3,4,5,6,7,8)",
        r"\fade(1,2,3,5,4,6,7)",
        r"\move(0,0,128,90)",
        r"\move(0,0,0,1,1,0)",
        r"\move(10,20)",
        r"\kf400000",
    ] {
        let cue = event(&format!("{{{command}}}Text"));
        assert!(!cue.animated(), "{command}");
        assert_eq!(cue.text, "Text");
        assert_eq!(cue.sample(5.), cue);
    }
    let animated = event(r"{\k100}A");
    let source = animated.appearance.as_ref().unwrap();
    assert!(source.sampled().is_none());
    for (time, duration) in [(0., f64::INFINITY), (0., 0.), (f64::NAN, 1.)] {
        assert!(source.frame(time, duration).is_none());
    }
}

#[test]
fn large_inputs_bound_the_number_of_updates_per_frame() {
    let cue = event(&format!(
        r"{{\t({}\frz180)}}{}",
        r"\frz90".repeat(32),
        r"{\kf1}X".repeat(1900)
    ));
    let frame = frame(&cue, 3.);
    assert_eq!(frame.rotation, 90.);
    assert_eq!(frame.karaoke.len(), 64);
}

#[test]
fn absolute_syllable_times_and_late_line_effects() {
    let line = event(r"{\k25}A{\kt100\kf100\move(0,0,128,72)\fad(500,500)}B");
    let at = frame(&line, 1.5);
    assert_eq!(at.karaoke[1].progress, 0.5);
    assert_eq!(at.style.position, Some([0.5, 0.5]));
    assert_eq!(frame(&line, 0.25).opacity, 0.5);
}

#[test]
fn resets_truncated_transforms_and_non_ass_packets_do_not_start_animation() {
    assert!(!event(r"{\t(\fs9\clip(1,2,3,4)}A").animated());
    assert!(!event(r"{\t(\fs9)\r}A").animated());
    assert!(!event(r"{\pos(10,20)\move(0,0,64,36)}A").animated());
    for codec in ["subrip", "webvtt"] {
        let cue = sample(
            codec,
            br"{\k20\fad(200,100)\an8}A",
            &Script::default(),
            0.,
            1.,
        )
        .unwrap()
        .0;
        assert!(!cue.animated());
        assert_eq!(cue.placement.unwrap().anchor_y, 0.);
    }
}
