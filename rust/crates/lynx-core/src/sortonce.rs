//! Sorting by a key that can change while the sort runs: every key is read exactly once.
//! Port of `src/core/SortOnce.h`.

// Sorts `items` by `key` (ascending; `descending`: the other way). `key` is called exactly once per
// item; equal keys are ordered by `tie` (a strict weak order on the items), so the result is
// deterministic.
pub fn by_key<Item: Clone, Key: PartialOrd, KeyFn, TieLess>(
    items: &mut [Item],
    key: KeyFn,
    tie: TieLess,
    descending: bool,
) where
    KeyFn: Fn(&Item) -> Key,
    TieLess: Fn(&Item, &Item) -> bool,
{
    let mut keyed: Vec<(Key, Item)> = Vec::with_capacity(items.len());
    for item in items.iter() {
        keyed.push((key(item), item.clone()));
    }
    keyed.sort_by(|a, b| {
        if a.0 < b.0 || b.0 < a.0 {
            return if descending { b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal) } else { a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal) };
        }
        if tie(&a.1, &b.1) {
            std::cmp::Ordering::Less
        } else if tie(&b.1, &a.1) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    for (item, (_, keyed_item)) in items.iter_mut().zip(keyed) {
        *item = keyed_item;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_by_a_key_read_once() {
        let mut items = vec![3, 1, 2, 1];
        by_key(&mut items, |x| *x, |a, b| a < b, false);
        assert_eq!(items, vec![1, 1, 2, 3]);
        by_key(&mut items, |x| *x, |a: &i32, b| a > b, true);
        assert_eq!(items, vec![3, 2, 1, 1]);
    }
}
