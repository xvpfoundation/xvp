//! Opens segments that a stream has locked with AES-128, as HLS does.
//!
//! It is a crate of its own because Cargo sets the level of optimization for a crate. This
//! goes through every byte of a stream, and with the level that `xvp-native` has in the
//! Android library it would take four times as long.

use aes::Aes128;
use cbc::{
    Decryptor,
    cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7},
};

/// Decrypt all of a segment in its place, and cut off what fills its last block. Nothing if
/// it is damaged, or the key is not its own.
pub fn open(bytes: &mut Vec<u8>, key: [u8; 16], start: [u8; 16]) -> Option<()> {
    let opener = Decryptor::<Aes128>::new(&key.into(), &start.into());
    let size = opener.decrypt_padded::<Pkcs7>(bytes).ok()?.len();
    bytes.truncate(size);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cbc::{Encryptor, cipher::BlockModeEncrypt};

    fn locked(plain: &[u8]) -> Vec<u8> {
        let mut bytes = plain.to_vec();
        bytes.resize(plain.len() + 16, 0);
        let lock = Encryptor::<Aes128>::new(&[1; 16].into(), &[2; 16].into());
        let size = lock.encrypt_padded::<Pkcs7>(&mut bytes, plain.len());
        let size = size.unwrap().len();
        bytes.truncate(size);
        bytes
    }

    #[test]
    fn a_segment_opens_only_with_its_key() {
        for len in [0, 1, 15, 16, 17, 500] {
            let plain: Vec<u8> = (0..len).map(|at| at as u8).collect();
            let mut bytes = locked(&plain);
            open(&mut bytes, [1; 16], [2; 16]).unwrap();
            assert_eq!(bytes, plain);
        }
        assert_eq!(open(&mut locked(b"film"), [9; 16], [2; 16]), None);
        assert_eq!(open(&mut vec![0; 15], [1; 16], [2; 16]), None);
        assert_eq!(open(&mut Vec::new(), [1; 16], [2; 16]), None);
    }
}
