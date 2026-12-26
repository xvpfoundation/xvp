//! A small ordered map in one allocation.
//!
//! Manifests and captions name a handful of groups, styles or services. A
//! sorted vector finds those as fast as a tree, takes less memory, and spares
//! the web build the tree's code for every pair of types.

use std::{borrow::Borrow, fmt};

/// Keys in ascending order, each with one value.
#[derive(Clone, PartialEq, Eq)]
pub struct Map<K, V>(Vec<(K, V)>);

impl<K, V> Default for Map<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(self.0.iter().map(|(k, v)| (k, v)))
            .finish()
    }
}

impl<K: Ord, V> Map<K, V> {
    /// An empty map without an allocation.
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn find<Q: Ord + ?Sized>(&self, key: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
    {
        // Entries usually arrive in order, so look at the end first.
        match self.0.last() {
            Some((last, _)) if last.borrow() < key => Err(self.0.len()),
            _ => self.0.binary_search_by(|(k, _)| k.borrow().cmp(key)),
        }
    }

    /// The value of a key.
    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.find(key).ok().map(|at| &self.0[at].1)
    }

    /// Whether a key has a value.
    pub fn contains_key<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.find(key).is_ok()
    }

    /// Set the value of a key and return the one it replaces.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.find(&key) {
            Ok(at) => Some(std::mem::replace(&mut self.0[at].1, value)),
            Err(at) => {
                self.0.insert(at, (key, value));
                None
            }
        }
    }

    /// The value of a key, after setting it if it has none.
    pub fn or_insert_with(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        let at = self.find(&key).unwrap_or_else(|at| {
            self.0.insert(at, (key, value()));
            at
        });
        &mut self.0[at].1
    }

    /// Remove a key and return its value.
    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.find(key).ok().map(|at| self.0.remove(at).1)
    }

    /// Remove every entry and keep the allocation.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The entry with the smallest key.
    pub fn first(&self) -> Option<(&K, &V)> {
        self.0.first().map(|(k, v)| (k, v))
    }

    /// The entry with the greatest key up to and including this one.
    pub fn at_most(&self, key: &K) -> Option<(&K, &V)> {
        let end = self.find(key).map_or_else(|at| at, |at| at + 1);
        self.0[..end].last().map(|(k, v)| (k, v))
    }

    /// Entries in ascending order of their keys.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.0.iter().map(|(k, v)| (k, v))
    }

    /// Keys in ascending order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.0.iter().map(|(k, _)| k)
    }

    /// The same keys with changed values.
    pub fn map<W>(self, mut change: impl FnMut(V) -> W) -> Map<K, W> {
        Map(self.0.into_iter().map(|(k, v)| (k, change(v))).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::Map;

    #[test]
    fn behaves_like_a_tree_map_for_any_order_of_changes() {
        let mut map = Map::new();
        let mut tree = std::collections::BTreeMap::new();
        let mut seed = 7_u32;
        for step in 0..4_000 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let key = seed >> 16 & 255;
            match step % 5 {
                0 => assert_eq!(map.remove(&key), tree.remove(&key)),
                1 => assert_eq!(
                    map.or_insert_with(key, || step),
                    tree.entry(key).or_insert(step)
                ),
                _ => assert_eq!(map.insert(key, step), tree.insert(key, step)),
            }
            assert_eq!(map.get(&key), tree.get(&key));
            assert_eq!(map.contains_key(&key), tree.contains_key(&key));
            assert_eq!(map.at_most(&key), tree.range(..=key).next_back());
        }
        assert!(map.iter().eq(tree.iter()) && map.keys().eq(tree.keys()));
        assert_eq!((map.len(), map.first()), (tree.len(), tree.iter().next()));
        map.clear();
        assert!(map.is_empty() && map.at_most(&9).is_none());
    }

    #[test]
    fn finds_owned_keys_by_reference() {
        let mut map = Map::new();
        map.insert(String::from("b"), 1);
        map.insert(String::from("a"), 2);
        assert_eq!(map.get("a"), Some(&2));
        assert_eq!(format!("{:?}", map.map(|n| n * 2)), r#"{"a": 4, "b": 2}"#);
    }
}
