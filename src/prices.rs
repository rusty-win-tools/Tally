use crate::estimate::{Item, LIMIT, Period, money, price};
use anyhow::{Result, ensure};
use regex::Regex;
use std::sync::LazyLock;

static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?ix)(?P<sign>[-+]?)\s*
        (?P<before>US\$|CA\$|AU\$|R\$|USD|EUR|GBP|INR|CAD|AUD|CHF|BRL|MXN|\$|\x{20ac}|\x{00a3}|\x{20b9})?
        \s*(?P<value>[-+]?(?:\d[\d,.]*\d|\d|\.\d+))
        (?:\s*(?P<after>(?:USD|EUR|GBP|INR|CAD|AUD|CHF|BRL|MXN)\b|\x{20ac}|\x{00a3}|\x{20b9}))?"
).unwrap()
});

static BILLING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)\b(daily|day|wk|week(?:ly)?|mo|mth|month(?:ly)?|qtr|quarter(?:ly)?|yr|year(?:ly)?|annual(?:ly)?|once|one[- ]time)\b"
).unwrap()
});

fn cadence(text: &str) -> Option<Period> {
    let token = BILLING.find(text)?.as_str().to_ascii_lowercase();
    Some(match token.as_bytes()[0] {
        b'd' => Period::Day,
        b'w' => Period::Week,
        b'm' => Period::Month,
        b'q' => Period::Quarter,
        b'y' | b'a' => Period::Year,
        _ => Period::Once,
    })
}

fn currency(marker: &str, base: &str) -> String {
    match marker.to_ascii_uppercase().as_str() {
        "$" if matches!(base, "AUD" | "CAD" | "MXN") => base.into(),
        "$" | "US$" => "USD".into(),
        "CA$" => "CAD".into(),
        "AU$" => "AUD".into(),
        "R$" => "BRL".into(),
        "\u{20ac}" => "EUR".into(),
        "\u{a3}" => "GBP".into(),
        "\u{20b9}" => "INR".into(),
        "" => base.into(),
        s => s.into(),
    }
}

pub fn extract(text: &str, base: &str) -> Result<Vec<Item>> {
    ensure!(
        text.len() <= 128 * 1024,
        "Select a shorter passage (up to 128 KiB)"
    );
    let mut items = Vec::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let matches = AMOUNT.captures_iter(line).collect::<Vec<_>>();
        let has_marker = matches
            .iter()
            .any(|m| m.name("before").is_some() || m.name("after").is_some());
        for (i, cap) in matches.iter().enumerate() {
            let span = cap.get(0).unwrap();
            let start = i
                .checked_sub(1)
                .map_or(0, |j| matches[j].get(0).unwrap().end());
            let end = matches
                .get(i + 1)
                .map_or(line.len(), |m| m.get(0).unwrap().start());
            let prefix = &line[start..span.start()];
            let suffix = &line[span.end()..end];
            let marker = cap
                .name("before")
                .or_else(|| cap.name("after"))
                .map(|m| m.as_str())
                .unwrap_or("");
            if suffix.trim_start().starts_with('%')
                || marker.is_empty()
                    && (has_marker
                        || prefix.ends_with(['/', '#'])
                        || suffix.starts_with(['/', '-'])
                        || (prefix.ends_with(char::is_alphabetic)
                            && !span.as_str().starts_with(char::is_whitespace)))
            {
                continue;
            }
            let sign = if prefix.trim_end().ends_with('(') && suffix.trim_start().starts_with(')') {
                "-"
            } else {
                &cap["sign"]
            };
            let raw = format!("{sign}{}", &cap["value"]);
            let amount = price(&raw)
                .map(money)
                .unwrap_or_else(|_| raw.chars().take(40).collect());
            let period = cadence(suffix)
                .or_else(|| if i == 0 { cadence(prefix) } else { None })
                .unwrap_or(Period::Once);
            let label = if i == 0 {
                prefix
            } else {
                BILLING.find(prefix).map_or(prefix, |m| &prefix[m.end()..])
            };
            let name = label
                .trim_matches(|c: char| c.is_whitespace() || ":,;|-(/".contains(c))
                .chars()
                .take(100)
                .collect();
            ensure!(
                items.len() < LIMIT,
                "Too many prices. Select a smaller area."
            );
            items.push(Item {
                name,
                price: amount,
                period,
                source: line.chars().take(300).collect(),
                ..Item::blank(&currency(marker, base))
            });
        }
    }
    ensure!(
        !items.is_empty(),
        "No prices found. Paste a selection such as Internet $65 / month."
    );
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estimate::Estimate;

    #[test]
    fn extracts_distinct_sources_and_skips_ids_and_percentages() {
        let items = extract(
            "Order #2026  $19/mo\t8.25%\nAnnual PDF USD 99\nStorage $8 per month",
            "USD",
        )
        .unwrap();
        let totals = Estimate {
            items,
            ..Default::default()
        }
        .totals()
        .unwrap();
        assert_eq!(
            (totals.rows, totals.recurring, totals.monthly()),
            (3, 42300, 3525)
        );
    }

    #[test]
    fn recognizes_multiple_prices_and_keeps_credit_sign() {
        let rows = extract(
            "A $14.99 / month; B EUR 9,50/year\nCredit ($8.50)\n100.25 GBP",
            "CAD",
        )
        .unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].currency, "CAD");
        assert_eq!(rows[0].period, Period::Month);
        assert_eq!(rows[1].period, Period::Year);
        assert_eq!(rows[1].name, "B");
        assert_eq!(rows[1].currency, "EUR");
        assert_eq!(rows[1].price, "9.50");
        assert_eq!(rows[2].price, "-8.50");
        assert_eq!(rows[3].currency, "GBP");
    }
}
