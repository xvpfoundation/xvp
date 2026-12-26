//! What a sample is kept in while a frame is unpacked.

/// 32 bits are enough for everything but the difference of two channels that have as many
/// themselves. Sums go around at the end of a type: a correct stream never gets there with a
/// sample, only on the way to one.
pub(super) trait Number: Copy + Default {
    /// The lowest bits of a number.
    fn keep(value: i64) -> Self;

    fn wide(self) -> i64;

    fn add(self, other: Self) -> Self;

    fn less(self, other: Self) -> Self;

    fn times(self, weight: i32) -> Self;

    fn shifted(self, up: u32) -> Self;
}

impl Number for i32 {
    #[inline(always)]
    fn keep(value: i64) -> Self {
        value as Self
    }

    #[inline(always)]
    fn wide(self) -> i64 {
        self.into()
    }

    #[inline(always)]
    fn add(self, other: Self) -> Self {
        self.wrapping_add(other)
    }

    #[inline(always)]
    fn less(self, other: Self) -> Self {
        self.wrapping_sub(other)
    }

    #[inline(always)]
    fn times(self, weight: i32) -> Self {
        self.wrapping_mul(weight)
    }

    #[inline(always)]
    fn shifted(self, up: u32) -> Self {
        self << up
    }
}

impl Number for i64 {
    #[inline(always)]
    fn keep(value: i64) -> Self {
        value
    }

    #[inline(always)]
    fn wide(self) -> i64 {
        self
    }

    #[inline(always)]
    fn add(self, other: Self) -> Self {
        self.wrapping_add(other)
    }

    #[inline(always)]
    fn less(self, other: Self) -> Self {
        self.wrapping_sub(other)
    }

    #[inline(always)]
    fn times(self, weight: i32) -> Self {
        self.wrapping_mul(weight.into())
    }

    #[inline(always)]
    fn shifted(self, up: u32) -> Self {
        self << up
    }
}
