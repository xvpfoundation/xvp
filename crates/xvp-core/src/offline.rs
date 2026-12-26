//! Offline storage policy. The host commits the retained prefix and the new
//! file in a single transaction. Input is most recent first, excluding the
//! previous version of the key being replaced.
use crate::source::DOWNLOAD_LIMIT;

/// Keep index reads and the work per commit bounded, even for tiny files.
pub const MAX_ENTRIES: usize = 1024;

/// Select the longest most-recent prefix that fits both quotas. Returning
/// None rejects the write without evicting any existing file.
pub fn retain(budget: u64, capacity: usize, incoming: u64, sizes: &[u32]) -> Option<usize> {
    if !(1..=MAX_ENTRIES).contains(&capacity)
        || !(1..=DOWNLOAD_LIMIT).contains(&incoming)
        || sizes.len() > MAX_ENTRIES
        || sizes
            .iter()
            .any(|&size| size == 0 || u64::from(size) > DOWNLOAD_LIMIT)
    {
        return None;
    }
    let mut left = budget.checked_sub(incoming)?;
    for (index, &size) in sizes.iter().enumerate() {
        if index + 1 == capacity || u64::from(size) > left {
            return Some(index);
        }
        left -= u64::from(size);
    }
    Some(sizes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_indices_and_oversize_writes_without_selecting_victims() {
        assert_eq!(retain(1, 1, 2, &[]), None);
        assert_eq!(retain(u64::MAX, 1, DOWNLOAD_LIMIT + 1, &[]), None);
        assert_eq!(retain(5, 0, 1, &[]), None);
        assert_eq!(retain(5, MAX_ENTRIES + 1, 1, &[]), None);
        assert_eq!(retain(5, 1, 0, &[]), None);
        assert_eq!(retain(5, 1, 1, &[3, 0]), None);
        assert_eq!(retain(5, 1, 1, &[u32::MAX]), None);
        assert_eq!(retain(5, 1, 1, &[1; MAX_ENTRIES + 1]), None);
    }

    #[test]
    fn eviction_never_skips_a_newer_file_to_save_an_older_small_one() {
        let sizes = [4, 9, 1, 2];
        for budget in 3..25 {
            for capacity in 1..7 {
                let count = retain(budget, capacity, 3, &sizes).unwrap();
                let mut expected = sizes.to_vec();
                while expected.len() >= capacity
                    || u64::from(expected.iter().sum::<u32>()) + 3 > budget
                {
                    expected.pop();
                }
                assert_eq!(count, expected.len());
            }
        }
        assert_eq!(retain(10, 4, 3, &sizes), Some(1));
    }
}
