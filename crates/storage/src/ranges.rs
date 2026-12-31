use crate::StorageError;
use faylink_domain::SegmentRange;

pub(crate) const MAX_RANGES: usize = 1024;

/// Canonical union. Overlap in external checkpoint input is rejected separately.
pub(crate) fn union(mut ranges: Vec<SegmentRange>) -> Vec<SegmentRange> {
    ranges.sort_unstable_by_key(|r| r.start());
    let mut out: Vec<SegmentRange> = Vec::new();
    for r in ranges {
        if let Some(last) = out.last_mut() {
            if r.start() <= last.end() {
                *last =
                    SegmentRange::new(last.start(), last.end().max(r.end())).expect("valid union");
                continue;
            }
        }
        out.push(r);
    }
    out
}

pub(crate) fn validate(
    ranges: &[SegmentRange],
    total: u64,
) -> Result<Vec<SegmentRange>, StorageError> {
    if ranges.len() > MAX_RANGES || ranges.iter().any(|r| r.end() > total) {
        return Err(StorageError::InvalidRange);
    }
    let mut sorted = ranges.to_vec();
    sorted.sort_unstable_by_key(|r| r.start());
    if sorted.windows(2).any(|pair| pair[0].overlaps(pair[1])) {
        return Err(StorageError::InvalidRange);
    }
    Ok(union(sorted))
}

pub(crate) fn contains(cover: &[SegmentRange], ranges: &[SegmentRange]) -> bool {
    ranges.iter().all(|r| {
        cover
            .iter()
            .any(|c| c.start() <= r.start() && c.end() >= r.end())
    })
}

pub(crate) fn complete(ranges: &[SegmentRange], total: u64) -> bool {
    if total == 0 {
        return ranges.is_empty();
    }
    ranges.len() == 1 && ranges[0].start() == 0 && ranges[0].end() == total
}
