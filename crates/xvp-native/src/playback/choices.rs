//! What the viewer chose of a source.

use super::{Lane, Offer};
use xvp_core::{
    captions::pictures::are_pictures,
    engine::{Quality, Subtitle},
    time::Time,
};

/// The choices of a viewer. A new connection can number what it offers in another way,
/// so this goes by what they are.
#[derive(Default)]
pub(super) struct Choices {
    /// What the last connection offered.
    offer: Offer,
    picture: Option<Quality>,
    sound: Option<Quality>,
    subtitles: [Option<(usize, Subtitle)>; 2],
    /// How much later to show the subtitles.
    pub delay: [Time; 2],
}

fn quality(wanted: &Quality, list: &[Quality]) -> Option<usize> {
    let name = |quality: &Quality| {
        let Quality {
            label, language, ..
        } = quality.clone();
        let range = quality.formats.video_range;
        (label, language, quality.description, range)
    };
    let known = list.iter().enumerate();
    let known = known.filter(|(_, quality)| name(quality) == name(wanted));
    let near = known.min_by_key(|(_, quality)| quality.bandwidth.abs_diff(wanted.bandwidth));
    near.map(|(at, _)| at)
}

impl Choices {
    /// Everything to choose from.
    pub fn offer(&mut self, offer: Offer) {
        self.offer = offer;
    }

    fn list(&self, lane: Lane) -> &[Quality] {
        match lane {
            Lane::Picture => &self.offer.pictures,
            Lane::Sound => &self.offer.sounds,
        }
    }

    /// Whether there is something to choose from for an output, as far as anybody knows.
    pub fn has(&self, lane: Lane) -> bool {
        !self.list(lane).is_empty()
    }

    /// Remember a choice, or that there is none. False if nobody offered it.
    pub fn choose(&mut self, lane: Lane, choice: Option<usize>) -> bool {
        let chosen = choice.and_then(|at| self.list(lane).get(at).cloned());
        let known = chosen.is_some() == choice.is_some();
        if known {
            match lane {
                Lane::Picture => self.picture = chosen,
                Lane::Sound => self.sound = chosen,
            }
        }
        known
    }

    /// The same for subtitles.
    pub fn read(&mut self, slot: usize, choice: Option<usize>) -> bool {
        let chosen = choice.and_then(|at| self.offer.subtitles.get(at).cloned());
        if chosen.is_none() && choice.is_some() {
            return false;
        }
        if slot == 1
            && !self.offer.two_subtitles
            && chosen.as_ref().is_some_and(|track| track.inside.is_none())
        {
            return false;
        }
        self.subtitles[slot] = choice.zip(chosen);
        true
    }

    /// Where a choice is in the offer.
    pub fn find(&self, lane: Lane) -> Option<usize> {
        let chosen = match lane {
            Lane::Picture => &self.picture,
            Lane::Sound => &self.sound,
        };
        quality(chosen.as_ref()?, self.list(lane))
    }

    /// Where the subtitles are in the offer.
    pub fn text(&self, slot: usize) -> Option<usize> {
        let (index, wanted) = self.subtitles[slot].as_ref()?;
        // Two tracks can have the same name and language.
        if self.offer.subtitles.get(*index) == Some(wanted) {
            return Some(*index);
        }
        self.offer.subtitles.iter().position(|one| one == wanted)
    }

    /// Whether they are pictures.
    pub fn draws(&self) -> bool {
        self.subtitles
            .iter()
            .flatten()
            .any(|(_, track)| are_pictures(track.codec))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(label: &str, language: &str, bandwidth: u64) -> Quality {
        Quality {
            label: label.to_owned(),
            language: language.to_owned(),
            bandwidth,
            ..Quality::default()
        }
    }

    #[test]
    fn a_second_text_track_must_be_supported_and_can_change_number() {
        let mut choices = Choices::default();
        let track = |codec| Subtitle {
            codec,
            language: "en".into(),
            label: "English".into(),
            making: Default::default(),
            captions: false,
            forced: false,
            inside: None,
        };
        let mut offer = Offer {
            subtitles: vec![track("subrip"), track("hdmv_pgs_subtitle")],
            ..Offer::default()
        };
        choices.offer(offer.clone());
        assert!(!choices.read(1, Some(0)));
        assert!(!choices.read(1, Some(1)));
        offer.two_subtitles = true;
        choices.offer(offer.clone());
        assert!(choices.read(1, Some(1)));
        assert!(choices.draws());
        assert!(choices.read(1, Some(0)));
        offer.subtitles.swap(0, 1);
        choices.offer(offer);
        assert_eq!(choices.text(1), Some(1));
    }

    #[test]
    fn a_choice_is_found_again_by_what_it_is() {
        let mut choices = Choices::default();
        assert!(!choices.choose(Lane::Sound, Some(0)));
        let pictures = vec![quality("720p", "", 2), quality("1080p", "", 4)];
        let sounds = vec![quality("English", "en", 1), quality("Deutsch", "de", 1)];
        choices.offer(Offer {
            pictures: pictures.clone(),
            sounds: sounds.clone(),
            ..Offer::default()
        });
        assert!(choices.choose(Lane::Picture, Some(1)));
        assert!(choices.choose(Lane::Sound, Some(1)));
        assert!(!choices.choose(Lane::Sound, Some(2)));
        let other = quality("1080p", "", 9);
        choices.offer(Offer {
            pictures: vec![other, pictures[0].clone(), quality("1080p", "", 5)],
            sounds: vec![sounds[1].clone()],
            ..Offer::default()
        });
        assert_eq!(choices.find(Lane::Picture), Some(2));
        assert_eq!(choices.find(Lane::Sound), Some(0));
        assert!(choices.choose(Lane::Picture, None));
        assert_eq!(choices.find(Lane::Picture), None);
    }
}
