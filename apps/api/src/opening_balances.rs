//! Opening-balance reconciliation policy and validation.
//!
//! The approved v1 policy is documented in docs/adr/0002-proposed-fixed-asset-posting-matrix.md.

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn debit_positive_net_preserves_credit_normal_contra_balances_as_negative() {
        assert_eq!(
            debit_positive_net(Decimal::from_str("125.50").unwrap(), Decimal::ZERO).unwrap(),
            Decimal::from_str("125.50").unwrap()
        );
        assert_eq!(
            debit_positive_net(Decimal::ZERO, Decimal::from_str("125.50").unwrap()).unwrap(),
            Decimal::from_str("-125.50").unwrap()
        );
    }

    #[test]
    fn debit_positive_net_rejects_negative_source_sides() {
        assert!(debit_positive_net(Decimal::from(-1), Decimal::ZERO).is_err());
        assert!(debit_positive_net(Decimal::ZERO, Decimal::from(-1)).is_err());
    }

    #[test]
    fn closing_date_must_equal_accounting_period_end() {
        let period_end = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
        assert!(validate_closing_date(period_end, period_end).is_ok());
        assert!(validate_closing_date(
            NaiveDate::from_ymd_opt(2025, 12, 30).unwrap(),
            period_end
        ).is_err());
    }

    #[test]
    fn evidence_tier_order_is_explicit_and_stable() {
        assert!(EvidenceTier::SignedAuditedTrialBalance > EvidenceTier::ApprovedOpeningSchedule);
        assert!(EvidenceTier::ApprovedOpeningSchedule > EvidenceTier::FixedAssetRegister);
        assert!(EvidenceTier::FixedAssetRegister > EvidenceTier::OtherSupportingEvidence);
    }

    #[test]
    fn source_balance_requires_one_side_only() {
        assert!(validate_source_balance(Decimal::from(10), Decimal::ZERO).is_ok());
        assert!(validate_source_balance(Decimal::ZERO, Decimal::from(10)).is_ok());
        assert!(validate_source_balance(Decimal::ZERO, Decimal::ZERO).is_ok());
        assert!(validate_source_balance(Decimal::from(10), Decimal::from(1)).is_err());
        assert!(validate_source_balance(Decimal::from(-1), Decimal::ZERO).is_err());
    }
}
