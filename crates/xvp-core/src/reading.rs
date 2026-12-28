//! Which subtitles are on before a viewer has chosen any.

use crate::{engine::Subtitle, language};

/// What a viewer wants to read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// The languages that the viewer understands, the best one first.
    pub languages: Vec<String>,
    /// Whether to show subtitles in any case. Otherwise they are there for a sound in none
    /// of these languages.
    pub always: bool,
    /// Whether to show only what everybody should read, such as the words of an alien.
    pub forced_only: bool,
    /// Whether those are better that also say what can be heard.
    pub captions: bool,
}

/// Subtitles that a viewer can have, with what counts for the choice.
#[derive(Clone, Copy, Debug, Default)]
pub struct Text<'a> {
    /// Empty if the source does not say.
    pub language: &'a str,
    /// Whether everybody should see them.
    pub forced: bool,
    /// Whether the source prefers them among others in the same language.
    pub default: bool,
    /// Whether the picture carries them. Those also say what can be heard.
    pub inside: bool,
}

impl<'a> From<&'a Subtitle> for Text<'a> {
    fn from(subtitle: &'a Subtitle) -> Self {
        Self {
            language: &subtitle.language,
            forced: subtitle.forced,
            default: false,
            inside: subtitle.inside.is_some(),
        }
    }
}

/// A language, as BCP 47 writes it.
#[derive(Debug, PartialEq, Eq)]
struct Tag {
    language: String,
    /// Empty if there is only one that people expect.
    script: String,
    region: String,
}

impl Tag {
    /// None if it names no language.
    fn new(tag: &str) -> Option<Self> {
        let is_part =
            |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric());
        if !tag.split(['-', '_']).all(is_part) {
            return None;
        }
        let (language, rest) = language::parts(tag);
        let language = language.to_ascii_lowercase();
        if matches!(&*language, "" | "und" | "mul" | "mis" | "zxx") {
            return None;
        }
        let mut found = Self {
            language,
            script: String::new(),
            region: String::new(),
        };
        for part in rest.split(['-', '_']) {
            let place = match part.len() {
                4 => &mut found.script,
                2 | 3 => &mut found.region,
                // Nothing that a viewer chooses by.
                _ => break,
            };
            if place.is_empty() {
                *place = part.to_ascii_lowercase();
            }
        }
        if found.script.is_empty() {
            // Whoever reads one of these often cannot read the other.
            found.script = match (&*found.language, &*found.region) {
                ("zh", "tw" | "hk" | "mo") | ("yue", _) => "hant",
                ("zh", _) => "hans",
                ("az" | "ku", "iq" | "ir") | ("uz", "af") | ("kk", "cn") | ("pa", "pk") => "arab",
                ("az" | "bs" | "ha" | "ku" | "ms" | "tk" | "uz", _) | ("sr", "me") => "latn",
                ("kk" | "ky" | "sr" | "tg", _) => "cyrl",
                ("mn", "cn") => "mong",
                ("mn", _) => "cyrl",
                ("pa", _) => "guru",
                ("sd", "in") => "deva",
                ("sd" | "ug", _) => "arab",
                _ => "",
            }
            .to_owned();
        }
        Some(found)
    }

    /// Whether somebody who reads one of them can read the other.
    fn is_related(&self, other: &Self) -> bool {
        let same = self.script == other.script;
        self.language == other.language
            && (same || self.script.is_empty() || other.script.is_empty())
    }
}

impl Reading {
    /// The place in the offer of the subtitles to begin with. `sound` is the language that
    /// can be heard, or empty if nobody knows.
    pub fn pick<'a, T: Into<Text<'a>>>(
        &self,
        offer: impl IntoIterator<Item = T>,
        sound: &str,
    ) -> Option<usize> {
        let offer: Vec<_> = offer.into_iter().map(Into::into).collect();
        self.first(&offer, sound)
    }

    fn first(&self, offer: &[Text], sound: &str) -> Option<usize> {
        let languages = tags(&self.languages);
        let sound = Tag::new(sound);
        let is_foreign = sound.as_ref().is_some_and(|sound| {
            let mut known = languages.iter();
            !known.any(|known| known.language == sound.language)
        });
        let wants_all = !self.forced_only && (self.always || is_foreign);
        // Something that nobody describes is better than nothing for a viewer who always
        // wants to read.
        let unnamed = || {
            let places = offer.iter().enumerate().filter(|(_, text)| {
                self.always && !text.forced && Tag::new(text.language).is_none()
            });
            let places = places.map(|(at, text)| (text.inside != self.captions, at));
            places.min().map(|(_, at)| at)
        };
        if wants_all {
            let full = nearest(offer, &languages, false, self.captions).or_else(unnamed);
            if full.is_some() {
                return full;
            }
        }
        // These belong to the sound, whatever the viewer reads.
        let spoken = sound.as_ref().map_or(&*languages, std::slice::from_ref);
        nearest(offer, spoken, true, self.captions)
    }
}

/// The place in the offer of the text in one of these languages, the best one first. It is one
/// for everybody, or a full one, but never the other of the two.
pub fn best(offer: &[Text], languages: &[String], forced: bool) -> Option<usize> {
    nearest(offer, &tags(languages), forced, false)
}

fn tags(languages: &[String]) -> Vec<Tag> {
    languages.iter().filter_map(|tag| Tag::new(tag)).collect()
}

fn nearest(offer: &[Text], languages: &[Tag], forced: bool, captions: bool) -> Option<usize> {
    // The earlier language comes first, then the exact tag, then the default of the source,
    // and then the kind that the viewer prefers. Equal ones keep the order of the offer.
    let rank = |text: &Text| {
        let tag = Tag::new(text.language).filter(|_| text.forced == forced)?;
        let at = languages.iter().position(|known| known.is_related(&tag))?;
        let is_other = languages[at] != tag;
        Some((at, is_other, !text.default, text.inside != captions))
    };
    let ranks = offer.iter().enumerate();
    let ranks = ranks.filter_map(|(at, text)| Some((rank(text)?, at)));
    ranks.min().map(|(_, at)| at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Making;

    fn offer(names: &[&str]) -> Vec<Subtitle> {
        let subtitle = |name: &&str| {
            let (language, forced) = match name.strip_suffix('!') {
                Some(language) => (language, true),
                None => (*name, false),
            };
            Subtitle {
                label: String::new(),
                language: language.to_owned(),
                codec: "webvtt",
                forced,
                making: Making::default(),
                captions: false,
                inside: None,
            }
        };
        names.iter().map(subtitle).collect()
    }

    fn reading(languages: &[&str]) -> Reading {
        Reading {
            languages: languages.iter().map(|&tag| tag.to_owned()).collect(),
            ..Reading::default()
        }
    }

    #[test]
    fn a_viewer_reads_what_cannot_be_understood() {
        let offer = offer(&["en", "de", "ger!", "fra"]);
        let viewer = reading(&["de-AT", "en"]);
        for (sound, expected) in [
            ("ja", Some(1)),
            ("en", None),
            // The film says when everybody has to read.
            ("de", Some(2)),
            ("deu", Some(2)),
            // Nobody knows whether anything has to be read.
            ("", Some(2)),
            ("und", Some(2)),
        ] {
            assert_eq!(viewer.pick(&offer, sound), expected, "{sound}");
        }
        assert_eq!(reading(&["it"]).pick(&offer, "ja"), None);
        assert_eq!(reading(&[]).pick(&offer, "fr"), None);
    }

    #[test]
    fn a_viewer_can_want_all_or_only_what_is_needed() {
        let offer = offer(&["en", "de", "de!", ""]);
        let always = |languages| Reading {
            always: true,
            ..reading(languages)
        };
        assert_eq!(always(&["de"]).pick(&offer, "de"), Some(1));
        assert_eq!(always(&["en-GB", "de"]).pick(&offer, "de"), Some(0));
        assert_eq!(always(&["it"]).pick(&offer, "de"), Some(3));
        let only = Reading {
            forced_only: true,
            ..always(&["en"])
        };
        assert_eq!(only.pick(&offer, "de"), Some(2));
        assert_eq!(only.pick(&offer, "ja"), None);
    }

    #[test]
    fn the_nearest_kind_of_a_language_counts() {
        let pick = |languages: &[&str], names: &[&str]| {
            let viewer = Reading {
                always: true,
                ..reading(languages)
            };
            viewer.pick(&offer(names), "")
        };
        assert_eq!(pick(&["pt-PT"], &["pt-BR", "pt", "pt-pt"]), Some(2));
        assert_eq!(pick(&["pt-PT"], &["es", "pt-BR"]), Some(1));
        assert_eq!(pick(&["fr"], &["fr-FR", "fr"]), Some(1));
        assert_eq!(pick(&["fr-CA", "en"], &["en", "fr-FR"]), Some(1));
        assert_eq!(pick(&["zh-TW"], &["zh-Hans", "zh-Hant"]), Some(1));
        assert_eq!(pick(&["zh-Hant-HK"], &["zh-CN", "zh-TW"]), Some(1));
        assert_eq!(pick(&["zh-TW"], &["zh-CN"]), None);
        assert_eq!(pick(&["en-Latn"], &["en"]), Some(0));
        assert_eq!(pick(&["de_DE"], &["GER"]), Some(0));
    }

    #[test]
    fn captions_say_what_can_be_heard() {
        use crate::{captions::broadcast::Service, engine::Inside};
        let mut offer = offer(&["en", "en"]);
        offer[1].inside = Some(Inside {
            group: 0,
            service: Service::Analog(1),
        });
        for captions in [false, true] {
            let viewer = Reading {
                always: true,
                captions,
                ..reading(&["en"])
            };
            assert_eq!(viewer.pick(&offer, "en"), Some(usize::from(captions)));
        }
    }

    #[test]
    fn a_script_that_somebody_cannot_read_is_no_help() {
        let offer = ["uz-Cyrl", "ku-IQ", "pa-PK", "kk", "sr-ME", "sd-IN", "mn"];
        let offer = offer.map(|language| Text {
            language,
            ..Text::default()
        });
        for (language, expected) in [
            ("uz", None),
            ("uz-Cyrl-UZ", Some(0)),
            ("ku", None),
            ("ckb", None),
            ("ku-Arab", Some(1)),
            ("pa-IN", None),
            ("kaz-KZ", Some(3)),
            ("kk-CN", None),
            ("sr", None),
            ("sr-Latn", Some(4)),
            ("sd", None),
            ("mon-Cyrl", Some(6)),
        ] {
            assert_eq!(best(&offer, &[language.to_owned()], false), expected);
        }
    }

    /// The rows of an application on Apple platforms that asks for one track.
    #[test]
    fn a_track_is_found_for_languages_in_their_order() {
        let text = |language, default, forced| Text {
            language,
            default,
            forced,
            inside: false,
        };
        let offer = [
            text("eng", true, false),
            text("fra", true, false),
            text("fr-CA", false, false),
            text("fr-ca", false, false),
            text("fr-FR", false, true),
            text("zh-Hant", false, false),
            text("und", false, false),
            text("en-AU", false, false),
        ];
        for (languages, forced, expected) in [
            (&["FR_ca"][..], false, Some(2)),
            (&["fr-FR", "eng"], false, Some(1)),
            (&["es", "en-AU"], false, Some(7)),
            (&["fr-CA"], true, Some(4)),
            (&["en"], true, None),
            (&["zh-TW"], false, Some(5)),
            (&["zh-Hans"], false, None),
            // Nobody guesses what has no name.
            (&[], false, None),
            (&["und", "", "eng\0", "en-", "fr--CA", "fr/CA"], false, None),
        ] {
            let languages: Vec<_> = languages.iter().map(|&tag| tag.to_owned()).collect();
            assert_eq!(best(&offer, &languages, forced), expected, "{languages:?}");
        }
    }

    #[test]
    fn the_language_counts_before_the_tag_and_the_tag_before_the_default() {
        let text = |language, default, forced| Text {
            language,
            default,
            forced,
            inside: false,
        };
        for (languages, offer, expected) in [
            // Something related to the first language is better than the second one.
            (&["fr-CA", "en"][..], [("en", true), ("fr", false)], 1),
            (&["fr"], [("fr-FR", true), ("fr", false)], 1),
            (&["fr"], [("fr", false), ("fr", true)], 1),
            (&["fr"], [("fr", true), ("fr", true)], 0),
            // What is only related to the first language gains nothing as the second one.
            (&["de-AT", "de"], [("de", false), ("de-CH", true)], 1),
            (&["de-AT", "de"], [("de", true), ("de-AT", false)], 1),
        ] {
            let offer = offer.map(|(language, default)| text(language, default, false));
            let languages: Vec<_> = languages.iter().map(|&tag| tag.to_owned()).collect();
            assert_eq!(best(&offer, &languages, false), Some(expected), "{offer:?}");
        }
        // One for everybody never stands in for a full one, nor the other way round.
        let french = ["fr".to_owned()];
        for forced in [false, true] {
            let both = [text("fr", true, !forced), text("fr-FR", false, forced)];
            assert_eq!(best(&both, &french, forced), Some(1));
            assert_eq!(best(&both[..1], &french, forced), None);
        }
    }
}
