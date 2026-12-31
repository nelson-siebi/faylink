use crate::DownloadError;

/// Non-empty half-open byte range [start, end).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentRange {
    start: u64,
    end: u64,
}

impl SegmentRange {
    pub fn new(start: u64, end: u64) -> Result<Self, DownloadError> {
        if start >= end {
            return Err(DownloadError::InvalidRange);
        }
        Ok(Self { start, end })
    }

    pub fn start(self) -> u64 {
        self.start
    }

    pub fn end(self) -> u64 {
        self.end
    }

    pub fn byte_len(self) -> u64 {
        self.end - self.start
    }

    pub fn http_bounds(self) -> (u64, u64) {
        (self.start, self.end - 1)
    }

    pub fn split_at(self, offset: u64) -> Result<(Self, Self), DownloadError> {
        Ok((Self::new(self.start, offset)?, Self::new(offset, self.end)?))
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_reversed() {
        assert!(SegmentRange::new(4, 4).is_err());
        assert!(SegmentRange::new(5, 4).is_err());
    }

    #[test]
    fn inclusive_http_bounds_at_integer_limit() {
        let range = SegmentRange::new(u64::MAX - 1, u64::MAX).unwrap();
        assert_eq!(range.http_bounds(), (u64::MAX - 1, u64::MAX - 1));
        assert_eq!(range.byte_len(), 1);
    }

    #[test]
    fn all_small_splits_preserve_exact_coverage() {
        for start in 0..16 {
            for end in start + 2..32 {
                let range = SegmentRange::new(start, end).unwrap();
                for offset in start + 1..end {
                    let (left, right) = range.split_at(offset).unwrap();
                    assert_eq!(left.start(), start);
                    assert_eq!(right.end(), end);
                    assert_eq!(left.end(), right.start());
                    assert_eq!(left.byte_len() + right.byte_len(), range.byte_len());
                    assert!(!left.overlaps(right));
                }
                assert!(range.split_at(start).is_err());
                assert!(range.split_at(end).is_err());
            }
        }
    }
}
