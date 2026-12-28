#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn accepts_balanced_debit_and_credit_lines() {
        let lines = vec![
            DraftLine { debit: Decimal::from(125), credit: Decimal::ZERO },
            DraftLine { debit: Decimal::ZERO, credit: Decimal::from(125) },
        ];
        assert_eq!(journal_totals(&lines).unwrap(), (Decimal::from(125), Decimal::from(125)));
    }

    #[test]
    fn rejects_unbalanced_journal_totals() {
        let lines = vec![
            DraftLine { debit: Decimal::from(125), credit: Decimal::ZERO },
            DraftLine { debit: Decimal::ZERO, credit: Decimal::from(120) },
        ];
        assert!(journal_totals(&lines).is_err());
    }

    #[test]
    fn rejects_lines_with_both_sides_or_no_amount() {
        assert!(validate_line(Decimal::from(1), Decimal::from(1)).is_err());
        assert!(validate_line(Decimal::ZERO, Decimal::ZERO).is_err());
        assert!(validate_line(Decimal::from(-1), Decimal::ZERO).is_err());
    }

    #[test]
    fn keeps_decimal_precision_without_float_conversion() {
        let lines = vec![
            DraftLine { debit: Decimal::from_str("0.1001").unwrap(), credit: Decimal::ZERO },
            DraftLine { debit: Decimal::ZERO, credit: Decimal::from_str("0.1001").unwrap() },
        ];
        assert_eq!(journal_totals(&lines).unwrap().0, Decimal::from_str("0.1001").unwrap());
    }
}
