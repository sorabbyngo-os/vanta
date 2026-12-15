/// One portion of an active interval belonging to a local calendar day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageSegment {
    pub start_unix_seconds: u64,
    pub end_unix_seconds: u64,
}

impl UsageSegment {
    pub fn duration_seconds(self) -> u64 {
        self.end_unix_seconds
            .saturating_sub(self.start_unix_seconds)
    }
}

/// Split `[start, end)` at supplied local-midnight Unix timestamps.
///
/// The timezone-aware platform adapter supplies these boundaries. This
/// supports daylight-saving days of 23 or 25 hours without assuming that
/// a local calendar day is always 86,400 seconds.
pub fn split_interval_at_boundaries(start: u64, end: u64, boundaries: &[u64]) -> Vec<UsageSegment> {
    if end <= start {
        return Vec::new();
    }

    let mut segments = Vec::with_capacity(boundaries.len() + 1);
    let mut segment_start = start;

    for &boundary in boundaries {
        if boundary > segment_start && boundary < end {
            segments.push(UsageSegment {
                start_unix_seconds: segment_start,
                end_unix_seconds: boundary,
            });
            segment_start = boundary;
        }
    }

    segments.push(UsageSegment {
        start_unix_seconds: segment_start,
        end_unix_seconds: end,
    });
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_interval_at_midnight() {
        let parts = split_interval_at_boundaries(86_000, 90_000, &[86_400]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].duration_seconds(), 400);
        assert_eq!(parts[1].duration_seconds(), 3_600);
    }

    #[test]
    fn accepts_short_and_long_calendar_days() {
        let short_day = split_interval_at_boundaries(0, 172_800, &[82_800]);
        let long_day = split_interval_at_boundaries(0, 172_800, &[90_000]);
        assert_eq!(short_day[0].duration_seconds(), 82_800);
        assert_eq!(long_day[0].duration_seconds(), 90_000);
    }

    #[test]
    fn ignores_boundaries_outside_interval_or_not_increasing() {
        let parts = split_interval_at_boundaries(10, 30, &[5, 20, 15, 30, 40]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts.iter().map(|p| p.duration_seconds()).sum::<u64>(), 20);
    }

    #[test]
    fn rejects_empty_or_reversed_intervals() {
        assert!(split_interval_at_boundaries(10, 10, &[11]).is_empty());
        assert!(split_interval_at_boundaries(20, 10, &[]).is_empty());
    }
}
