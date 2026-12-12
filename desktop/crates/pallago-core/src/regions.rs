//! Groups the location checks into regions for the tracker (the former Swift `Regions`).

use crate::api::TrackerFilter;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::iter::Peekable;
use std::str::Chars;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub id: i64,
    pub name: String,
    pub done: bool,
    pub available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub checks: Vec<Check>,
}

impl Region {
    pub fn done(&self) -> usize {
        self.checks.iter().filter(|c| c.done).count()
    }

    pub fn available(&self) -> usize {
        self.checks.iter().filter(|c| c.available).count()
    }

    pub fn total(&self) -> usize {
        self.checks.len()
    }

    pub fn finished(&self) -> bool {
        self.total() > 0 && self.done() == self.total()
    }
}

const REGION_SEPARATOR: &str = " - ";

/// `names`: location id -> full name. Grouped by the text before the first " - " when at least
/// half the names contain it; otherwise one region named "All checks".
pub fn build_regions(
    names: &BTreeMap<i64, String>,
    checked: &BTreeSet<i64>,
    available: &BTreeSet<i64>,
) -> Vec<Region> {
    let with_separator = names
        .values()
        .filter(|n| n.contains(REGION_SEPARATOR))
        .count();
    let grouped = with_separator * 2 >= names.len();
    let mut buckets: BTreeMap<String, Vec<Check>> = BTreeMap::new();
    for (&id, full) in names {
        let (region, name) = if !grouped {
            ("All checks".to_string(), full.clone())
        } else if let Some((region, name)) = full.split_once(REGION_SEPARATOR) {
            (region.to_string(), name.to_string())
        } else {
            ("Other".to_string(), full.clone())
        };
        let done = checked.contains(&id);
        buckets.entry(region).or_default().push(Check {
            id,
            name,
            done,
            available: available.contains(&id) && !done,
        });
    }
    let mut regions: Vec<Region> = buckets
        .into_iter()
        .map(|(name, mut checks)| {
            checks.sort_by(check_order);
            Region { name, checks }
        })
        .collect();
    regions.sort_by(region_order);
    regions
}

/// Not-done first, then available, then by name, then by id.
fn check_order(a: &Check, b: &Check) -> Ordering {
    a.done
        .cmp(&b.done)
        .then_with(|| b.available.cmp(&a.available))
        .then_with(|| natural_cmp(&a.name, &b.name))
        .then_with(|| a.id.cmp(&b.id))
}

/// Regions with something available first, unfinished before finished, then by name.
fn region_order(a: &Region, b: &Region) -> Ordering {
    (b.available() > 0)
        .cmp(&(a.available() > 0))
        .then_with(|| a.finished().cmp(&b.finished()))
        .then_with(|| natural_cmp(&a.name, &b.name))
}

/// Keeps the checks matching the filter and drops regions left empty; region order is preserved.
pub fn filter(regions: &[Region], filter: TrackerFilter) -> Vec<Region> {
    if filter == TrackerFilter::All {
        return regions.to_vec();
    }
    regions
        .iter()
        .filter_map(|region| {
            let checks: Vec<Check> = region
                .checks
                .iter()
                .filter(|c| match filter {
                    TrackerFilter::Available => c.available,
                    TrackerFilter::Done => c.done,
                    _ => !c.done,
                })
                .cloned()
                .collect();
            (!checks.is_empty()).then(|| Region {
                name: region.name.clone(),
                checks,
            })
        })
        .collect()
}

/// Stands in for the former Swift `localizedStandardCompare`: case-insensitive, with runs of ASCII digits
/// compared as numbers ("Item 2" < "Item 10"). Ties fall back to a plain byte comparison so the
/// order is total.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural_fold(a, b).then_with(|| a.cmp(b))
}

fn natural_fold(left: &str, right: &str) -> Ordering {
    let (mut a, mut b) = (left.chars().peekable(), right.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let ord = digits_cmp(&take_digits(&mut a), &take_digits(&mut b));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = fold(x).cmp(&fold(y));
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn take_digits(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(c) = chars.peek().copied().filter(|c| c.is_ascii_digit()) {
        digits.push(c);
        chars.next();
    }
    digits
}

/// Compares two digit runs by value, without parsing them, so long runs cannot overflow.
fn digits_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(values: &[i64]) -> BTreeSet<i64> {
        values.iter().copied().collect()
    }

    fn names(pairs: &[(i64, &str)]) -> BTreeMap<i64, String> {
        pairs.iter().map(|(id, n)| (*id, n.to_string())).collect()
    }

    fn emerald() -> BTreeMap<i64, String> {
        names(&[
            (1, "Route 102 - Item"),
            (2, "Route 102 - Hidden Item"),
            (3, "Petalburg City - Gym Leader"),
            (4, "Champion"),
        ])
    }

    fn region_names(regions: &[Region]) -> Vec<&str> {
        regions.iter().map(|r| r.name.as_str()).collect()
    }

    fn check_names(region: &Region) -> Vec<&str> {
        region.checks.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn groups_by_prefix() {
        let r = build_regions(&emerald(), &ids(&[]), &ids(&[]));
        assert_eq!(region_names(&r), ["Other", "Petalburg City", "Route 102"]);
        assert_eq!(check_names(&r[2]), ["Hidden Item", "Item"]);
    }

    #[test]
    fn names_without_separator_share_one_other_region() {
        let r = build_regions(
            &names(&[(1, "A - x"), (2, "A - y"), (3, "Boss"), (4, "Champion")]),
            &ids(&[]),
            &ids(&[]),
        );
        assert_eq!(region_names(&r), ["A", "Other"]);
        assert_eq!(check_names(&r[1]), ["Boss", "Champion"]);
    }

    #[test]
    fn exactly_half_with_separator_still_groups() {
        let r = build_regions(&names(&[(1, "A - x"), (2, "Boss")]), &ids(&[]), &ids(&[]));
        assert_eq!(region_names(&r), ["A", "Other"]);
    }

    #[test]
    fn few_separators_means_one_flat_list() {
        let r = build_regions(
            &names(&[(1, "Boss Key"), (2, "Ancient Chest"), (3, "Cave - Pot")]),
            &ids(&[]),
            &ids(&[]),
        );
        assert_eq!(region_names(&r), ["All checks"]);
        assert_eq!(
            check_names(&r[0]),
            ["Ancient Chest", "Boss Key", "Cave - Pot"]
        );
    }

    #[test]
    fn done_checks_sink_and_finished_regions_sort_last() {
        let r = build_regions(&emerald(), &ids(&[1, 4]), &ids(&[]));
        assert_eq!(region_names(&r), ["Petalburg City", "Route 102", "Other"]);
        let done: Vec<bool> = r[1].checks.iter().map(|c| c.done).collect();
        assert_eq!(done, [false, true]);
        assert_eq!((r[1].done(), r[1].total(), r[2].finished()), (1, 2, true));
    }

    #[test]
    fn filters() {
        let r = build_regions(&emerald(), &ids(&[1, 4]), &ids(&[]));
        assert_eq!(
            region_names(&filter(&r, TrackerFilter::Left)),
            ["Petalburg City", "Route 102"]
        );
        let mut done_ids: Vec<i64> = filter(&r, TrackerFilter::Done)
            .iter()
            .flat_map(|r| r.checks.iter().map(|c| c.id))
            .collect();
        done_ids.sort();
        assert_eq!(done_ids, [1, 4]);
        assert_eq!(filter(&r, TrackerFilter::All), r);
    }

    #[test]
    fn empty_input_gives_no_regions() {
        assert!(build_regions(&BTreeMap::new(), &ids(&[]), &ids(&[])).is_empty());
    }

    #[test]
    fn regions_with_something_available_sort_first() {
        let r = build_regions(&emerald(), &ids(&[]), &ids(&[1]));
        assert_eq!(region_names(&r), ["Route 102", "Other", "Petalburg City"]);
        assert_eq!(r[0].available(), 1);
    }

    #[test]
    fn available_checks_list_first_and_done_never_available() {
        let r = build_regions(&emerald(), &ids(&[2]), &ids(&[1, 2]));
        let route = r
            .iter()
            .find(|r| r.name == "Route 102")
            .expect("route region");
        let route_ids: Vec<i64> = route.checks.iter().map(|c| c.id).collect();
        assert_eq!(route_ids, [1, 2]);
        let available: Vec<bool> = route.checks.iter().map(|c| c.available).collect();
        assert_eq!(available, [true, false]);
    }

    #[test]
    fn available_filter_keeps_only_available() {
        let r = build_regions(&emerald(), &ids(&[]), &ids(&[1, 3]));
        let mut kept: Vec<i64> = filter(&r, TrackerFilter::Available)
            .iter()
            .flat_map(|r| r.checks.iter().map(|c| c.id))
            .collect();
        kept.sort();
        assert_eq!(kept, [1, 3]);
    }

    #[test]
    fn natural_cmp_orders_digit_runs_as_numbers_and_ignores_case() {
        assert_eq!(natural_cmp("Item 2", "Item 10"), Ordering::Less);
        assert_eq!(natural_cmp("apple", "Banana"), Ordering::Less);
        assert_ne!(natural_cmp("item 2", "Item 2"), Ordering::Equal);
    }
}
