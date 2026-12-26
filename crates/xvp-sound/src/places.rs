//! Where channels play that come without a word about it.

use crate::Place::{
    self, BackCenter, BackLeft, BackRight, Center, Left, LeftOfCenter, Low, Right, RightOfCenter,
    SideLeft, SideRight, TopBackCenter, TopBackLeft, TopBackRight, TopCenter, TopFrontCenter,
    TopFrontLeft, TopFrontRight,
};

/// The places that WAV files have a bit for, the first one in the lowest bit.
const MASK: [Place; 18] = [
    Left,
    Right,
    Center,
    Low,
    BackLeft,
    BackRight,
    LeftOfCenter,
    RightOfCenter,
    BackCenter,
    SideLeft,
    SideRight,
    TopCenter,
    TopFrontLeft,
    TopFrontCenter,
    TopFrontRight,
    TopBackLeft,
    TopBackCenter,
    TopBackRight,
];

/// The usual places of up to eight channels, in their order.
pub(crate) fn usual(channels: usize) -> Option<&'static [Place]> {
    Some(match channels {
        1 => &[Center],
        2 => &[Left, Right],
        3 => &[Left, Right, Center],
        4 => &[Left, Right, BackLeft, BackRight],
        5 => &[Left, Right, Center, BackLeft, BackRight],
        6 => &[Left, Right, Center, Low, BackLeft, BackRight],
        7 => &[Left, Right, Center, Low, BackCenter, SideLeft, SideRight],
        8 => &[
            Left, Right, Center, Low, BackLeft, BackRight, SideLeft, SideRight,
        ],
        _ => return None,
    })
}

/// The places in the mask of a WAV file, in the order of the channels.
pub(crate) fn masked(mask: u32) -> Vec<Place> {
    let all = MASK.iter().enumerate();
    all.filter(|(bit, _)| mask >> bit & 1 == 1)
        .map(|(_, place)| *place)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_names_the_places_by_their_numbers() {
        for (bit, place) in MASK.iter().enumerate() {
            assert_eq!(*place as usize, bit);
            assert_eq!(masked(1 << bit), [*place]);
        }
        assert_eq!(masked(0x5003), [Left, Right, TopFrontLeft, TopFrontRight]);
        // Nobody knows the bits above.
        assert_eq!(masked(0xfffc_0000), []);
    }

    #[test]
    fn so_many_channels_have_so_many_places_in_order() {
        for channels in 1..=8 {
            let places = usual(channels).unwrap();
            assert_eq!(places.len(), channels);
            assert!(places.is_sorted());
        }
        assert_eq!(usual(0), None);
        assert_eq!(usual(9), None);
    }
}
