use wasm_bindgen::prelude::*;
use xvp_sound::ac3;

/// Turns the packets of one track into samples.
#[wasm_bindgen]
#[derive(Default)]
pub struct SoundDecoder {
    ac3: ac3::Decoder,
    rate: u32,
    places: u64,
}

#[wasm_bindgen]
impl SoundDecoder {
    /// Start without any sound from before.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// The samples of a packet, one channel after the other. Nothing for a packet that
    /// is damaged.
    pub fn decode(&mut self, packet: &[u8]) -> Option<Vec<f32>> {
        let sound = self.ac3.decode(packet).ok()?;
        self.rate = sound.rate;
        self.places = sound.places();
        let channels: Vec<_> = sound.channels.into_iter().map(|(_, all)| all).collect();
        Some(channels.concat())
    }

    /// Samples per second in the last packet.
    #[wasm_bindgen(getter)]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// How many channels the last packet had.
    #[wasm_bindgen(getter)]
    pub fn channels(&self) -> u32 {
        self.places.count_ones()
    }

    /// Where they play, as one bit each.
    #[wasm_bindgen(getter)]
    pub fn places(&self) -> f64 {
        self.places as f64
    }
}
