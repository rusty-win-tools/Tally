use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CURRENCIES: [&str; 9] = [
    "USD", "EUR", "GBP", "INR", "CAD", "AUD", "CHF", "BRL", "MXN",
];
pub const LIMIT: usize = 1000;
const RATE_SCALE: i128 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Period {
    Once,
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

impl Period {
    pub const ALL: [Self; 6] = [
        Self::Once,
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Quarter,
        Self::Year,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "Once",
            Self::Day => "Daily",
            Self::Week => "Weekly",
            Self::Month => "Monthly",
            Self::Quarter => "Quarterly",
            Self::Year => "Yearly",
        }
    }

    fn payments(self) -> i128 {
        match self {
            Self::Once | Self::Year => 1,
            Self::Day => 365,
            Self::Week => 52,
            Self::Month => 12,
            Self::Quarter => 4,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    pub price: String,
    pub currency: String,
    pub quantity: u32,
    pub period: Period,
    pub taxable: bool,
    pub included: bool,
    pub source: String,
}

impl Item {
    pub fn blank(currency: &str) -> Self {
        Self {
            name: String::new(),
            price: String::new(),
            currency: currency.to_owned(),
            quantity: 1,
            period: Period::Once,
            taxable: true,
            included: true,
            source: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Estimate {
    pub base: String,
    pub rates: BTreeMap<String, String>,
    pub tax: String,
    pub items: Vec<Item>,
}

impl Default for Estimate {
    fn default() -> Self {
        Self {
            base: "USD".into(),
            rates: BTreeMap::new(),
            tax: "0".into(),
            items: vec![],
        }
    }
}

#[derive(Default, Debug)]
pub struct Totals {
    pub recurring: i128,
    pub once: i128,
    pub tax: i128,
    pub rows: usize,
}

impl Totals {
    pub fn monthly(&self) -> i128 {
        round(self.recurring, 12)
    }
    pub fn first_year(&self) -> i128 {
        self.recurring + self.once
    }
}

fn round(value: i128, divisor: i128) -> i128 {
    (value + value.signum() * (divisor / 2)) / divisor
}

pub fn money(cents: i128) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let n = cents.unsigned_abs();
    format!("{sign}{}.{:02}", n / 100, n % 100)
}

// Price fields accept either decimal separator. A comma with exactly three
// following digits is a thousands separator for prices, never for exchange rates.
fn scaled(input: &str, places: u32, max: i128, grouped_price: bool) -> Result<i128> {
    let s = input.trim();
    ensure!(s.len() <= 40 && !s.is_empty(), "Enter a number");
    let unsigned = s.strip_prefix(['-', '+']).unwrap_or(s);
    let comma = unsigned.rfind(',');
    let dot = unsigned.rfind('.');
    let decimal = match (dot, comma) {
        (Some(d), Some(c)) => Some(d.max(c)),
        (None, Some(c)) if grouped_price && unsigned.len() - c == 4 => None,
        (a, b) => a.or(b),
    };
    let (whole, frac) = decimal
        .map(|i| (&unsigned[..i], &unsigned[i + 1..]))
        .unwrap_or((unsigned, ""));
    ensure!(
        frac.len() <= places as usize && frac.bytes().all(|c| c.is_ascii_digit()),
        "Use at most {places} decimal places"
    );
    ensure!(
        decimal.is_none() || !frac.is_empty(),
        "Missing decimal digits"
    );
    let group = if decimal.is_some_and(|i| unsigned.as_bytes()[i] == b',') {
        '.'
    } else {
        ','
    };
    let integral = if whole.contains(group) {
        let mut parts = whole.split(group);
        let first = parts.next().unwrap();
        ensure!(
            grouped_price
                && (1..=3).contains(&first.len())
                && !first.starts_with('0')
                && parts.all(|p| p.len() == 3),
            "Check the thousands separators"
        );
        whole.replace(group, "")
    } else {
        whole.to_owned()
    };
    ensure!(
        (!integral.is_empty() || !frac.is_empty()) && integral.bytes().all(|c| c.is_ascii_digit()),
        "Expected a numeric value"
    );
    let number = format!("0{integral}{frac}")
        .parse::<i128>()
        .context("Value too large")?;
    let value = number
        .checked_mul(10_i128.pow(places - frac.len() as u32))
        .context("Value too large")?;
    ensure!(value <= max, "Value outside supported range");
    Ok(if s.starts_with('-') { -value } else { value })
}

pub fn price(s: &str) -> Result<i128> {
    scaled(s, 2, 1_000_000_000_000, true)
}

pub fn rate(s: &str) -> Result<i128> {
    let n = scaled(s, 6, 1_000_000 * RATE_SCALE, false)?;
    ensure!(n > 0, "Rate must be positive");
    Ok(n)
}

impl Estimate {
    pub fn load(bytes: &[u8]) -> Result<Self> {
        let data: Self = serde_json::from_slice(bytes).context("Not a Tally estimate")?;
        ensure!(
            data.items.len() <= LIMIT && CURRENCIES.contains(&data.base.as_str()),
            "Unsupported currency or too many lines"
        );
        ensure!(
            data.tax.len() <= 40
                && data.rates.iter().all(|(code, value)| code != &data.base
                    && CURRENCIES.contains(&code.as_str())
                    && value.len() <= 88),
            "Unsupported tax or exchange rate field"
        );
        ensure!(
            data.items
                .iter()
                .all(|i| CURRENCIES.contains(&i.currency.as_str())
                    && i.name.len() <= 1024
                    && i.price.len() <= 128
                    && (1..=100_000).contains(&i.quantity)
                    && i.source.len() <= 2048),
            "Check the estimate's currencies or field lengths"
        );
        Ok(data)
    }

    pub fn tax_bps(&self) -> Result<i128> {
        let tax = scaled(&self.tax, 2, 10_000, false)?;
        ensure!(tax >= 0, "Tax must be 0 to 100%");
        Ok(tax)
    }

    fn payment(&self, item: &Item, tax_bps: i128) -> Result<(i128, i128)> {
        ensure!(
            (1..=100_000).contains(&item.quantity),
            "Quantity must be between 1 and 100,000"
        );
        let conversion = if item.currency == self.base {
            RATE_SCALE
        } else {
            let fx = self
                .rates
                .get(&item.currency)
                .map(String::as_str)
                .unwrap_or("");
            rate(fx).with_context(|| {
                format!("Set the {} to {} rate in Rates", item.currency, self.base)
            })?
        };
        let net = round(
            price(&item.price)? * i128::from(item.quantity) * conversion,
            RATE_SCALE,
        );
        let tax = if item.taxable {
            round(net * tax_bps, 10_000)
        } else {
            0
        };
        Ok((net + tax, tax))
    }

    pub fn totals(&self) -> Result<Totals> {
        let tax = self.tax_bps().context("Tax must be 0 to 100%")?;
        let mut out = Totals::default();
        for (n, item) in self.items.iter().enumerate().filter(|(_, it)| it.included) {
            let (gross, paid) = self
                .payment(item, tax)
                .with_context(|| format!("Line {}", n + 1))?;
            let payments = item.period.payments();
            if item.period == Period::Once {
                out.once += gross;
            } else {
                out.recurring += gross * payments;
            }
            out.tax += paid * payments;
            out.rows += 1;
        }
        Ok(out)
    }

    pub fn export(&self, delimiter: char) -> Result<String> {
        let totals = self.totals()?;
        ensure!(totals.rows > 0, "Include at least one line before export");
        let tax = self.tax_bps()?;
        let mut out = String::new();
        let mut row = |cells: [String; 9]| {
            for (n, cell) in cells.iter().enumerate() {
                if n > 0 {
                    out.push(delimiter);
                }
                if delimiter == ',' {
                    out.push('"');
                    out.push_str(&cell.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(cell);
                }
            }
            out.push_str("\r\n");
        };
        row([
            "Item",
            "Unit price",
            "Currency",
            "Quantity",
            "Billing",
            "Tax per payment",
            "First year",
            "Base",
            "Source",
        ]
        .map(str::to_owned));
        for item in self.items.iter().filter(|it| it.included) {
            let (gross, tx) = self.payment(item, tax)?;
            row([
                safe_cell(&item.name),
                money(price(&item.price)?),
                item.currency.clone(),
                item.quantity.to_string(),
                item.period.label().to_string(),
                money(tx),
                money(gross * item.period.payments()),
                self.base.clone(),
                safe_cell(&item.source),
            ]);
        }
        for (label, value) in [
            ("Monthly equivalent", totals.monthly()),
            ("Annual recurring", totals.recurring),
            ("One-time charges", totals.once),
            ("First year", totals.first_year()),
        ] {
            let mut cells = [const { String::new() }; 9];
            cells[0] = label.to_owned();
            cells[6] = money(value);
            cells[7].clone_from(&self.base);
            row(cells);
        }
        Ok(out)
    }
}

fn safe_cell(text: &str) -> String {
    let clean = text.replace(['\t', '\r', '\n'], " ");
    let value = clean.trim();
    if value.starts_with(['=', '+', '-', '@']) {
        format!("'{value}")
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(price: &str, period: Period) -> Item {
        Item {
            price: price.into(),
            period,
            ..Item::blank("USD")
        }
    }

    #[test]
    fn combines_cadences_without_spreading_setup_charges() {
        let sheet = Estimate {
            items: vec![
                item("17.99", Period::Month),
                item("65", Period::Month),
                item("960", Period::Year),
                item("2.99", Period::Month),
                item("83", Period::Once),
            ],
            ..Default::default()
        };
        let totals = sheet.totals().unwrap();
        assert_eq!(
            (totals.monthly(), totals.recurring, totals.first_year()),
            (16598, 199176, 207476)
        );
    }

    #[test]
    fn rounds_each_invoice_and_requires_explicit_rates() {
        let mut sheet = Estimate {
            tax: "10".into(),
            items: vec![
                Item {
                    currency: "EUR".into(),
                    quantity: 2,
                    ..item("5.25", Period::Month)
                },
                Item {
                    taxable: false,
                    ..item("-2", Period::Once)
                },
            ],
            ..Default::default()
        };
        assert!(sheet.totals().is_err());
        sheet.rates.insert("EUR".into(), "1.10".into());
        let totals = sheet.totals().unwrap();
        assert_eq!(
            (totals.tax, totals.recurring, totals.first_year()),
            (116 * 12, 1271 * 12, 1271 * 12 - 200)
        );
        sheet.items[0].included = false;
        assert_eq!(sheet.totals().unwrap().first_year(), -200);
    }

    #[test]
    fn price_input_is_unambiguous_and_bounded() {
        assert_eq!(price("1,250.07").unwrap(), 125007);
        assert_eq!(price("-2.500,30").unwrap(), -250030);
        assert_eq!(price(".05").unwrap(), 5);
        for s in [
            "",
            "-",
            "0,125",
            "12.345",
            "1,20,000.00",
            "-3-4",
            "10e9",
            "NaN",
            "9999999999999999999",
        ] {
            assert!(price(s).is_err(), "{s}");
        }
        assert_eq!(rate("0.000051").unwrap(), 51);
        assert!(rate("0").is_err());
        assert!(rate("1,234.56").is_err());
    }

    #[test]
    fn invalid_saved_fields_cannot_silently_change_on_open() {
        let mut doc = Estimate {
            items: vec![item("25", Period::Once)],
            ..Default::default()
        };
        doc.items[0].quantity = 0;
        assert!(Estimate::load(&serde_json::to_vec(&doc).unwrap()).is_err());
        doc.items[0].quantity = 1;
        doc.rates.insert("XYZ".into(), "2".into());
        assert!(Estimate::load(&serde_json::to_vec(&doc).unwrap()).is_err());
    }

    #[test]
    fn exported_prices_round_trip_and_text_is_not_a_formula() {
        let original = Estimate {
            items: vec![Item {
                name: "  =now()".into(),
                source: "X,\t\"Y\"".into(),
                ..item("12.50", Period::Once)
            }],
            ..Default::default()
        };
        let saved = serde_json::to_vec(&original).unwrap();
        let doc = Estimate::load(&saved).unwrap();
        let csv = doc.export(',').unwrap();
        assert!(csv.contains("\"'=now()\",\"12.50\""));
        assert!(csv.contains("\"X, \"\"Y\"\"\""));
        assert!(
            doc.export('\t')
                .unwrap()
                .lines()
                .all(|line| line.split('\t').count() == 9)
        );
    }
}
