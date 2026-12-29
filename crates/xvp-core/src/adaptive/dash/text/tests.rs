use crate::{
    adaptive::{MAX_SEGMENTS, MAX_VARIANTS, dash::parse_at},
    time::{Time, seconds},
};

const MEDIA: &str = r#"
    <AdaptationSet contentType="video" codecs="avc1.42E01E">
        <SegmentTemplate duration="2" media="video-$Number$.m4s"/><Representation/>
    </AdaptationSet>
    <AdaptationSet contentType="audio" codecs="mp4a.40.2">
        <SegmentTemplate duration="2" media="audio-$Number$.m4s"/><Representation/>
    </AdaptationSet>"#;

fn manifest(text: &str) -> String {
    format!(
        r#"<MPD mediaPresentationDuration="PT6S"><BaseURL>../</BaseURL>
        <Period>{text}{MEDIA}</Period></MPD>"#
    )
}

#[test]
fn a_caption_service_has_one_name_even_among_bad_descriptors() {
    let input = r#"<AdaptationSet>
        <Accessibility schemeIdUri="urn:scte:dash:cc:cea-608:2015" value="eng;fra;deu;ita;spa"/>
        <Accessibility schemeIdUri="urn:scte:dash:cc:cea-708:2015" value="eng;fra"/>
        <Accessibility schemeIdUri="urn:scte:dash:cc:cea-708:2015" value="0=lang:spa;64=lang:por;1=lang:rus;3=bad;4=lang:eng!;5=lang:ita"/>
    </AdaptationSet>"#;
    let doc = roxmltree::Document::parse(input).unwrap();
    let services = super::closed_captions(doc.root_element());
    let names: Vec<_> = services
        .iter()
        .map(|s| (s.label.as_str(), s.language.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("CC1", "eng"),
            ("CC2", "fra"),
            ("CC3", "deu"),
            ("CC4", "ita"),
            ("SERVICE1", "eng"),
            ("SERVICE2", "fra"),
            ("SERVICE5", "ita"),
        ]
    );
}

#[test]
fn heavily_padded_inherited_labels_and_bases_keep_their_trimmed_values() {
    let padding = " ".repeat(512 * 1024);
    let reps = "<Representation/>".repeat(MAX_VARIANTS);
    let xml = format!(
        r#"<MPD mediaPresentationDuration="PT6S"><BaseURL>{padding}../</BaseURL>
        <Period>{MEDIA}
            <AdaptationSet mimeType="text/vtt">
                <Label>English{padding}</Label>
                <BaseURL>caption.vtt{padding}</BaseURL>{reps}
            </AdaptationSet>
        </Period></MPD>"#
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    let period = &p.periods[0];
    assert_eq!(period.audio[0].bases, ["../"]);
    assert_eq!(period.video[0].bases, ["../"]);
    assert_eq!(period.text.len(), MAX_VARIANTS);
    for track in &period.text {
        assert_eq!(track.label, "English");
        assert_eq!(track.bases, ["../", "caption.vtt"]);
    }
}

#[test]
fn malformed_inherited_list_does_not_hide_a_local_override() {
    let urls = r#"<SegmentURL media="a.vtt"/>"#.repeat(8_000);
    let reps = "<Representation/>".repeat(MAX_VARIANTS - 1);
    let xml = manifest(&format!(
        r#"<AdaptationSet mimeType="text/vtt">
            <SegmentList duration="1">{urls}<SegmentURL media=""/></SegmentList>
            {reps}
            <Representation>
                <SegmentList duration="6"><SegmentURL media="ok.vtt"/></SegmentList>
            </Representation>
        </AdaptationSet>"#
    ));
    let p = parse_at(&xml, false, |_| None).unwrap();
    let period = &p.periods[0];
    assert_eq!(period.video[0].segments.len(), 3);
    assert_eq!(period.audio[0].segments.len(), 3);
    assert_eq!(period.text.len(), 1);
    assert_eq!(period.text[0].segments.get(0).unwrap().media.path, "ok.vtt");
}

#[test]
fn shared_ranges_still_require_a_file_for_each_representation() {
    let xml = manifest(
        r#"<AdaptationSet mimeType="text/vtt">
            <SegmentList duration="6"><SegmentURL mediaRange="0-99"/></SegmentList>
            <Representation/>
            <Representation><BaseURL>one.vtt</BaseURL></Representation>
            <Representation><BaseURL>directory/</BaseURL></Representation>
            <Representation><BaseURL>two.vtt</BaseURL></Representation>
        </AdaptationSet>"#,
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    let tracks = &p.periods[0].text;
    assert_eq!(tracks.len(), 2);
    for (track, file) in tracks.iter().zip(["one.vtt", "two.vtt"]) {
        assert_eq!(track.bases, ["../", file]);
        assert_eq!(track.segments.get(0).unwrap().media.range, Some((0, 99)));
    }
}

#[test]
fn oversized_inherited_numeric_fields_skip_only_the_bad_tracks() {
    let zeros = "0".repeat(512 * 1024);
    let xml = manifest(&format!(
        r#"<AdaptationSet mimeType="text/vtt" bandwidth="{zeros}1">
            <BaseURL>bad.vtt</BaseURL><Representation/>
        </AdaptationSet>
        <AdaptationSet mimeType="text/vtt">
            <SegmentList duration="6"><SegmentURL media="bad.vtt" mediaRange="{zeros}1-5"/></SegmentList>
            <Representation/>
        </AdaptationSet>
        <AdaptationSet mimeType="text/vtt" bandwidth="000001">
            <BaseURL>ok.vtt</BaseURL><Representation/>
        </AdaptationSet>"#
    ));
    let p = parse_at(&xml, false, |_| None).unwrap();
    let tracks = &p.periods[0].text;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].bases, ["../", "ok.vtt"]);
    assert_eq!(tracks[0].bandwidth, 1);
}

#[test]
fn documents_keep_period_boundaries_and_url_queries() {
    let xml = format!(
        r#"<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" mediaPresentationDuration="PT6S">
            <BaseURL>../</BaseURL>
            <Period>{MEDIA}
                <AdaptationSet contentType="text" lang="ar">
                    <Label>العربية</Label><BaseURL>captions/</BaseURL>
                    <Representation mimeType="text/vtt"><BaseURL>one.vtt?key=a&amp;b=c</BaseURL></Representation>
                </AdaptationSet>
            </Period>
            <Period start="PT2.25S"><BaseURL>next/</BaseURL>{MEDIA}
                <AdaptationSet mimeType="application/ttml+xml" lang="de">
                    <Representation><BaseURL>two.xml</BaseURL>
                        <SegmentBase presentationTimeOffset="90000" timescale="90000"/>
                    </Representation>
                </AdaptationSet>
            </Period>
        </MPD>"#
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    assert_eq!(p.periods.len(), 2);
    let first = &p.periods[0].text[0];
    assert_eq!(first.mime, "text/vtt");
    assert_eq!(first.language, "ar");
    assert_eq!(first.label, "العربية");
    assert_eq!(first.bases, ["../", "captions/", "one.vtt?key=a&b=c"]);
    assert_eq!(first.segments.end(), seconds(2.25));
    let second = &p.periods[1].text[0];
    assert_eq!(second.mime, "application/ttml+xml");
    assert_eq!(second.bases, ["../", "next/", "two.xml"]);
    assert_eq!(second.label, "de");
    assert_eq!(second.segments.offset, Time::ZERO);
    assert_eq!(second.segments.len(), 1);
    let segment = second.segments.get(0).unwrap();
    assert_eq!(segment.media.path, "");
    assert!(
        segment.init.is_none() && segment.media.range.is_none() && second.index_range.is_none()
    );
    assert_eq!(segment.start + p.periods[1].start, seconds(2.25));
    assert_eq!(segment.duration, seconds(3.75));
    assert!(second.segments.get(1).is_err());
}

#[test]
fn text_templates_and_lists_keep_offsets_and_byte_ranges() {
    let xml = manifest(
        r#"<AdaptationSet contentType="text" mimeType="text/vtt">
          <SegmentTemplate timescale="10" presentationTimeOffset="90" startNumber="4"
               media="$RepresentationID$/$Number$-$Time$.vtt">
            <SegmentTimeline><S t="95" d="20" r="-1"/></SegmentTimeline>
          </SegmentTemplate>
          <Representation id="cc"/>
        </AdaptationSet>
        <AdaptationSet mimeType="application/ttml+xml">
          <Representation><SegmentList duration="30" timescale="10" presentationTimeOffset="100">
            <SegmentURL media="a.xml"/><SegmentURL media="b.xml" mediaRange="10-20"/>
          </SegmentList></Representation>
        </AdaptationSet>"#,
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    let tracks = &p.periods[0].text;
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].segments.offset, seconds(9.));
    let vtt = tracks[0].segments.get(1).unwrap();
    assert_eq!(vtt.media.path, "cc/5-115.vtt");
    assert_eq!(vtt.start, seconds(2.5));
    assert!(vtt.init.is_none());
    assert_eq!(tracks[1].segments.offset, seconds(10.));
    let ttml = tracks[1].segments.get(1).unwrap();
    assert_eq!(ttml.start, seconds(3.));
    assert_eq!(ttml.media.path, "b.xml");
    assert_eq!(ttml.media.range, Some((10, 20)));
}

#[test]
fn fragmented_text_requires_an_initialization_and_a_supported_sample_entry() {
    let xml = manifest(
        r#"<AdaptationSet mimeType="application/mp4" codecs="stpp">
            <SegmentTemplate duration="2" initialization="$RepresentationID$.mp4" media="$Number$.m4s"/>
            <Representation id="main"/>
            <Representation id="imsc" codecs="stpp.ttml.im1t"/>
            <Representation id="image" codecs="stpp.ttml.im1i"/>
            <Representation id="other" codecs="unknown"/>
        </AdaptationSet>
        <AdaptationSet contentType="text" mimeType="application/mp4">
            <Representation codecs="wvtt"><BaseURL>cc.mp4</BaseURL>
                <SegmentList duration="6">
                    <Initialization range="0-99"/><SegmentURL mediaRange="100-200"/>
                </SegmentList>
            </Representation>
            <Representation codecs="wvtt"><SegmentTemplate duration="2" media="$Number$.m4s"/></Representation>
            <Representation codecs="wvtt"><SegmentList duration="6">
                <Initialization range="0-99"/><SegmentURL media="a.m4s"/>
            </SegmentList></Representation>
            <Representation codecs="stpp"><BaseURL>unindexed.mp4</BaseURL></Representation>
        </AdaptationSet>"#,
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    let tracks = &p.periods[0].text;
    assert_eq!(tracks.len(), 4);
    for (track, path) in tracks.iter().zip(["main.mp4", "imsc.mp4", "image.mp4"]) {
        assert_eq!(track.mime, "stpp");
        let segment = track.segments.get(2).unwrap();
        assert_eq!(segment.init.unwrap().path, path);
        assert_eq!(segment.media.path, "3.m4s");
    }
    assert_eq!(tracks[3].mime, "wvtt");
    let segment = tracks[3].segments.get(0).unwrap();
    assert_eq!(segment.init.unwrap().range, Some((0, 99)));
    assert_eq!(segment.media.range, Some((100, 200)));
}

#[test]
fn text_protection_is_local_and_never_relaxes_media_key_requirements() {
    let xml = manifest(
        r#"<AdaptationSet contentType="text" mimeType="application/mp4" codecs="wvtt">
            <ContentProtection/><Representation>
                <SegmentTemplate duration="1" media="$Number$.m4s" initialization="init.mp4"/>
            </Representation>
        </AdaptationSet>
        <AdaptationSet mimeType="text/vtt">
            <Representation><ContentProtection/><BaseURL>protected.vtt</BaseURL></Representation>
            <Representation><BaseURL>clear.vtt</BaseURL></Representation>
        </AdaptationSet>"#,
    );
    for keys in [false, true] {
        let p = parse_at(&xml, keys, |_| None).unwrap();
        assert_eq!(p.periods[0].text.len(), 1);
        assert_eq!(p.periods[0].text[0].bases, ["../", "clear.vtt"]);
    }
    let mixed = xml.replace(
        "<ContentProtection/>",
        r#"<ContentProtection/><Representation contentType="audio" codecs="mp4a.40.2"/>"#,
    );
    // The clear sound plays. Without it, the locked one is all there is.
    let p = parse_at(&mixed, false, |_| None).unwrap();
    assert_eq!(p.periods[0].audio.len(), 1);
    let only = mixed.replace(r#"Set contentType="audio""#, r#"Set contentType="text""#);
    assert_eq!(
        parse_at(&only, false, |_| None).err(),
        Some("Protected DASH requires a configured key system.")
    );
}

#[test]
fn malformed_text_does_not_hide_the_next_valid_representation_or_damage_media() {
    let xml = manifest(
        r#"<AdaptationSet mimeType="text/vtt">
            <Representation/>
            <Representation><BaseURL> </BaseURL></Representation>
            <Representation><BaseURL>directory/</BaseURL></Representation>
            <Representation><SegmentTemplate duration="0" media="x"/></Representation>
            <Representation><SegmentTemplate duration="1" media="$Bad$"/></Representation>
            <Representation><SegmentTemplate duration="1" media="x" initialization="init"/></Representation>
            <Representation><SegmentList duration="6"><SegmentURL mediaRange="1-8"/></SegmentList></Representation>
            <Representation><SegmentList duration="1"><SegmentURL media="x" mediaRange="6-1"/></SegmentList></Representation>
            <Representation><SegmentTemplate media="x"><SegmentTimeline><S d="1" r="9999999"/></SegmentTimeline></SegmentTemplate></Representation>
            <Representation><BaseURL>ok.vtt</BaseURL></Representation>
        </AdaptationSet>"#,
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    let period = &p.periods[0];
    assert_eq!(period.video[0].segments.len(), 3);
    assert_eq!(period.audio[0].segments.len(), 3);
    assert_eq!(period.text.len(), 1);
    assert_eq!(period.text[0].bases, ["../", "ok.vtt"]);
}

#[test]
fn text_with_too_many_segments_costs_neither_other_text_nor_media() {
    let remaining = MAX_SEGMENTS;
    let xml = format!(
        r#"<MPD mediaPresentationDuration="PT4S"><Period>
          <AdaptationSet mimeType="text/vtt">
            <Representation><SegmentTemplate media="$Number$.vtt">
              <SegmentTimeline><S d="1" r="{remaining}"/></SegmentTimeline>
            </SegmentTemplate></Representation>
            <Representation><BaseURL>small.vtt</BaseURL></Representation>
          </AdaptationSet>{MEDIA}
        </Period><Period start="PT2S">{MEDIA}</Period></MPD>"#
    );
    let p = parse_at(&xml, false, |_| None).unwrap();
    assert_eq!(p.periods.len(), 2);
    assert_eq!(p.periods[0].text.len(), 1);
    assert_eq!(p.periods[0].text[0].bases, ["small.vtt"]);
    assert_eq!(p.periods[1].video[0].segments.len(), 1);
    let many = manifest(&format!(
        r#"<AdaptationSet mimeType="text/vtt">{}</AdaptationSet>"#,
        "<Representation><BaseURL>one.vtt</BaseURL></Representation>".repeat(MAX_VARIANTS + 1)
    ));
    assert_eq!(
        parse_at(&many, false, |_| None).unwrap().periods[0]
            .text
            .len(),
        MAX_VARIANTS
    );
}

#[test]
fn pending_text_cannot_cancel_a_live_period_or_move_the_join_point() {
    let xml = format!(
        r#"<MPD type="dynamic" availabilityStartTime="epoch" timeShiftBufferDepth="PT6S">
            <Period>{MEDIA}
              <AdaptationSet mimeType="text/vtt">
                <Representation><SegmentTemplate duration="120" media="$Number$.vtt"/></Representation>
                <Representation><SegmentTemplate duration="3" media="$Time$.vtt"/></Representation>
              </AdaptationSet>
            </Period>
        </MPD>"#
    );
    let p = parse_at(&xml, false, |_| Some(seconds(10.))).unwrap();
    assert_eq!(p.periods[0].text.len(), 1);
    assert_eq!(p.periods[0].text[0].segments.end(), seconds(9.));
    let window = p.window.unwrap();
    assert_eq!((window.start, window.end), (seconds(4.), seconds(10.)));
    assert_eq!(window.join, seconds(4.));
}
