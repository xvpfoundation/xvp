//! What the head of a frame says.

use crate::file::avi::frames::{self, Kind};

/// As much as it takes to know a frame.
pub const HEAD: usize = 8;

/// How the frames of a file are marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marks {
    /// By a few fixed bits, with numbers that tell the length.
    Usual(Kind),
    /// By the number of a speed of AMR, and nothing else. That one has a wide band or not.
    Speech { wide: bool },
}

/// What a frame is to the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Something new begins.
    Main,
    /// It adds channels.
    More,
    /// It belongs to something else in the same file, which nobody hears.
    Other,
}

/// One frame of sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Length in bytes.
    pub size: u32,
    /// How many samples each channel has.
    pub samples: u32,
    /// How much comes before what a decoder wants.
    pub head: u32,
    pub channels: u32,
    pub role: Role,
}

/// What all frames of a file have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    marks: Marks,
    pub codec: &'static str,
    /// Samples per second.
    pub rate: u32,
    /// How many of them a frame has. Only E-AC-3 can change that.
    pub samples: u32,
    /// The configuration that stands for the head.
    pub config: Option<[u8; 2]>,
}

/// Lengths of the frames of AMR by the number of their speed, without and with the wide
/// band: RFC 4867, section 5.3. The last ones have no speech, because there was none or it
/// was lost. Those without a length do not occur in files.
const NARROW: [u32; 16] = [13, 14, 16, 18, 20, 21, 27, 32, 6, 0, 0, 0, 0, 0, 0, 1];
const WIDE: [u32; 16] = [18, 24, 33, 37, 41, 47, 51, 59, 61, 6, 0, 0, 0, 0, 1, 1];

impl Sound {
    /// What a file has if this frame is one of it.
    pub fn new(data: &[u8]) -> Option<Self> {
        let kind = match data.first()? {
            0x0b => Kind::Dolby,
            0xff if data.get(1)? & 0xf6 == 0xf0 => Kind::Aac,
            0xff => Kind::Mpeg,
            _ => return None,
        };
        let frame = frames::read(kind, data)?;
        let sound = Self {
            marks: Marks::Usual(kind),
            codec: frame.codec,
            rate: frame.rate,
            samples: frame.samples,
            config: frame.config,
        };
        (sound.read(data)?.role == Role::Main).then_some(sound)
    }

    /// What a file of AMR has, and where its first frame begins. Those with more than one
    /// channel have another name, and nobody has them.
    pub fn speech(data: &[u8]) -> Option<(usize, Self)> {
        let names = [(&b"#!AMR\n"[..], false), (b"#!AMR-WB\n", true)];
        let mut names = names.into_iter();
        let (name, wide) = names.find(|(name, _)| data.starts_with(name))?;
        let sound = Self {
            marks: Marks::Speech { wide },
            codec: if wide { "amr_wb" } else { "amr_nb" },
            rate: if wide { 16_000 } else { 8_000 },
            samples: if wide { 320 } else { 160 },
            config: None,
        };
        Some((name.len(), sound))
    }

    /// The frame that begins here. None if there is none, or one of another kind.
    pub fn read(&self, data: &[u8]) -> Option<Frame> {
        let frame = match self.marks {
            Marks::Speech { wide } => {
                let &head = data.first()?;
                let sizes = if wide { WIDE } else { NARROW };
                let &size = sizes.get(usize::from(head >> 3 & 15))?;
                return (head & 0x83 == 0 && size > 0).then_some(Frame {
                    size,
                    samples: self.samples,
                    head: 0,
                    channels: 1,
                    role: Role::Main,
                });
            }
            Marks::Usual(kind) => frames::read(kind, data)?,
        };
        let role = match (frame.codec, data.get(2)? >> 3) {
            // The kind of the stream, and its number.
            ("eac3", stream) if self.codec == "eac3" => match (stream >> 3, stream & 7) {
                (1, _) => Role::More,
                (_, 0) => Role::Main,
                _ => Role::Other,
            },
            // More channels in a newer codec, which only a few players know.
            ("eac3", _) if self.codec == "ac3" => Role::Other,
            _ => Role::Main,
        };
        let known = frame.codec == self.codec || role == Role::Other;
        let same = known && frame.rate == self.rate && frame.config == self.config;
        (same && frame.size as usize >= HEAD).then_some(Frame {
            size: frame.size,
            samples: frame.samples,
            head: frame.head,
            channels: frame.channels,
            role,
        })
    }

    /// How many frames in a row prove that they are some where nothing vouches for them.
    /// The heads of AMR have three fixed bits.
    pub fn proof(&self) -> usize {
        match self.marks {
            Marks::Speech { .. } => 8,
            _ => 2,
        }
    }

    /// By how many bytes a frame can lie off its place in a file of one speed. Where the
    /// speed does not come out even, some frames are a step longer than others. That never
    /// happens in AMR.
    pub fn step(&self) -> u64 {
        match self.codec {
            "amr_nb" | "amr_wb" => 0,
            "mp1" => 4,
            "ac3" | "eac3" => 2,
            _ => 1,
        }
    }

    /// Whether files of this kind often have a tag at the end. Others hardly ever do, and
    /// looking for one takes a server another request.
    pub fn has_old_tags(&self) -> bool {
        matches!(self.codec, "mp1" | "mp2" | "mp3")
    }

    /// The short name of the format, as FFmpeg spells it.
    pub fn format(&self) -> &'static str {
        match self.codec {
            "amr_nb" | "amr_wb" => "amr",
            "mp1" | "mp2" => "mp3",
            codec => codec,
        }
    }

    /// How long a decoder needs until what it puts out is right, in samples, if no frame is
    /// shorter than this.
    ///
    /// A frame of MP3 can begin its sound in the ones before it, up to half a kilobyte
    /// back. At a low speed those are many.
    pub fn settles(&self, least: u32) -> i64 {
        let usual = self.rate / 10;
        if self.codec != "mp3" {
            return usual.into();
        }
        // How far back it can begin, and how much of each frame has no sound.
        let (back, other) = if self.samples == 1152 {
            (511, 38)
        } else {
            (255, 23)
        };
        let frames = 2 + back / least.saturating_sub(other).max(1);
        (frames * self.samples).clamp(usual, self.rate / 2).into()
    }
}
