#[cfg(test)]
mod reconciliation_tests {
    use super::*;

    #[test]
    fn identifies_a_moved_asset_when_observed_location_differs() {
        assert_eq!(
            classify_observation(
                Some("branch-a"),
                Some("room-1"),
                Some("custodian-1"),
                Some("branch-a"),
                Some("room-2"),
                Some("custodian-1"),
            ),
            Some(DiscrepancyKind::Moved),
        );
    }

    #[test]
    fn identifies_custody_mismatch_when_location_matches() {
        assert_eq!(
            classify_observation(
                Some("branch-a"),
                Some("room-1"),
                Some("custodian-1"),
                Some("branch-a"),
                Some("room-1"),
                Some("custodian-2"),
            ),
            Some(DiscrepancyKind::CustodyMismatch),
        );
    }

    #[test]
    fn does_not_report_discrepancy_when_observation_matches() {
        assert_eq!(
            classify_observation(
                Some("branch-a"),
                Some("room-1"),
                Some("custodian-1"),
                Some("branch-a"),
                Some("room-1"),
                Some("custodian-1"),
            ),
            None,
        );
    }
}
