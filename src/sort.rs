//! Sort keys shared by the tools.

/// Sorts `items` with the largest `count` first, breaking ties by the smallest
/// `key`, for lists ranked by how often something occurs.
pub fn most_first<T, C, K, F, G>(items: &mut [T], count: F, key: G)
where
    C: Ord,
    K: Ord + ?Sized,
    F: Fn(&T) -> C,
    G: for<'a> Fn(&'a T) -> &'a K,
{
    items.sort_by(|a, b| count(b).cmp(&count(a)).then_with(|| key(a).cmp(key(b))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biggest_count_first_then_smallest_key() {
        let mut items = vec![("B".to_string(), 2), ("C".to_string(), 1), ("A".to_string(), 2)];
        most_first(&mut items, |(_, count)| *count, |(title, _)| title);
        assert_eq!(items, [("A".to_string(), 2), ("B".to_string(), 2), ("C".to_string(), 1)]);
    }
}
