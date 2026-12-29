//! `shared/pricing.yaml`: reading it, checking it, and checking every number in a reply bullet
//! against it. A card may show a price only if this file holds exactly that price.

use serde::Deserialize;
use std::collections::HashSet;

pub const PRICING_FILE: &str = "shared/pricing.yaml";
const PLACEHOLDER: &str = "[fill in";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Billing {
    Monthly,
    Annual,
    OneTime,
}

impl Billing {
    fn label(self) -> &'static str {
        match self {
            Self::Monthly => "per month",
            Self::Annual => "per year",
            Self::OneTime => "one time",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Package {
    pub sku: String,
    pub name: String,
    pub price: f64,
    pub billing: Billing,
    #[serde(default)]
    pub includes: Vec<String>,
    #[serde(default)]
    pub limits: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Discount {
    pub id: String,
    pub rule: String,
    #[serde(default)]
    pub max_percent: f64,
    #[serde(default)]
    pub needs_approval_above_percent: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Terms {
    #[serde(default)]
    pub min_contract_months: u32,
    #[serde(default)]
    pub payment: String,
}

#[derive(Deserialize)]
struct PricingFile {
    currency: String,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    discounts: Vec<Discount>,
    #[serde(default)]
    terms: Option<Terms>,
}

/// The usable part of the file. Entries that are not filled in, or are wrong, are left out, so
/// neither the AI nor a card ever sees them.
#[derive(Debug, Clone, Default)]
pub struct Pricing {
    pub currency: String,
    pub packages: Vec<Package>,
    pub discounts: Vec<Discount>,
    pub terms: Terms,
}

/// Reads and checks the file. Problems come back as plain sentences for the user.
pub fn parse(raw: &str) -> (Pricing, Vec<String>) {
    let file: PricingFile = match serde_yaml_ng::from_str(raw) {
        Ok(file) => file,
        Err(err) => {
            return (
                Pricing::default(),
                vec![format!(
                    "pricing.yaml can't be read, so no prices are shown: {err}"
                )],
            );
        }
    };
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    let duplicate = file
        .packages
        .iter()
        .find(|p| !seen.insert(p.sku.trim().to_ascii_lowercase()));
    if let Some(package) = duplicate {
        return (
            Pricing::default(),
            vec![format!(
                "pricing.yaml has two packages with sku `{}`, so no prices are shown",
                package.sku
            )],
        );
    }
    let currency = file.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_alphabetic()) {
        return (
            Pricing::default(),
            vec![
                "pricing.yaml needs a 3-letter currency such as INR, so no prices are shown".into(),
            ],
        );
    }

    let mut packages = Vec::new();
    for mut package in file.packages {
        package.sku = package.sku.trim().to_string();
        package.name = package.name.trim().to_string();
        let problem = if package.sku.is_empty() || package.sku.contains(char::is_whitespace) {
            Some("needs a sku without spaces")
        } else if package.name.is_empty() || is_placeholder(&package.name) {
            Some("has no name yet")
        } else if !package.price.is_finite() || package.price <= 0.0 {
            Some("has no price above 0")
        } else {
            None
        };
        if let Some(problem) = problem {
            problems.push(format!("pricing.yaml: package `{}` {problem}", package.sku));
            continue;
        }
        package.includes.retain(|item| !is_placeholder(item));
        package.limits.retain(|item| !is_placeholder(item));
        packages.push(package);
    }

    let mut discounts = Vec::new();
    for discount in file.discounts {
        let range = 0.0..=100.0;
        if is_placeholder(&discount.rule) || discount.rule.trim().is_empty() {
            problems.push(format!(
                "pricing.yaml: discount `{}` has no rule yet",
                discount.id
            ));
        } else if !range.contains(&discount.max_percent)
            || !range.contains(&discount.needs_approval_above_percent)
        {
            problems.push(format!(
                "pricing.yaml: discount `{}` has a percentage outside 0-100",
                discount.id
            ));
        } else {
            discounts.push(discount);
        }
    }

    let mut terms = file.terms.unwrap_or_default();
    if is_placeholder(&terms.payment) {
        terms.payment.clear();
    }
    (
        Pricing {
            currency,
            packages,
            discounts,
            terms,
        },
        problems,
    )
}

pub fn is_placeholder(text: &str) -> bool {
    text.to_ascii_lowercase().contains(PLACEHOLDER)
}

/// Why a bullet can't be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    Price(String),
    Number(String),
}

/// Numbers a bullet may repeat besides prices.
#[derive(Debug, Default)]
pub struct KnownNumbers {
    /// From the knowledge base files.
    pub kb: Vec<f64>,
    /// Said on this call or an earlier one. Allowed only as a count ("your 40 users"), a date or a
    /// time, never as a bare figure that could read as a price.
    pub call: Vec<f64>,
}

impl Pricing {
    /// The text the AI sees: only checked entries, each with its source tag.
    pub fn to_prompt(&self) -> String {
        if self.packages.is_empty() && self.discounts.is_empty() {
            return "No prices are filled in yet. Never state a price or a discount.".to_string();
        }
        let mut out = format!("Currency: {}\n", self.currency);
        for p in &self.packages {
            out.push_str(&format!(
                "\nPackage {} (source {PRICING_FILE}#{})\n- Price: {} {} {}\n",
                p.name,
                p.sku,
                self.currency,
                format_amount(p.price),
                p.billing.label()
            ));
            for item in &p.includes {
                out.push_str(&format!("- Includes: {item}\n"));
            }
            for item in &p.limits {
                out.push_str(&format!("- Limit: {item}\n"));
            }
        }
        for d in &self.discounts {
            out.push_str(&format!(
                "\nDiscount {} (source {PRICING_FILE}#{})\n- Rule: {}\n",
                d.id, d.id, d.rule
            ));
            if d.max_percent > 0.0 {
                out.push_str(&format!(
                    "- Maximum: {}%. Above {}% say \"I'll confirm\".\n",
                    d.max_percent, d.needs_approval_above_percent
                ));
            }
        }
        if self.terms.min_contract_months > 0 {
            out.push_str(&format!(
                "\nMinimum contract: {} months (source {PRICING_FILE}#terms)\n",
                self.terms.min_contract_months
            ));
        }
        if !self.terms.payment.is_empty() {
            out.push_str(&format!(
                "\nPayment: {} (source {PRICING_FILE}#terms)\n",
                self.terms.payment
            ));
        }
        out
    }

    /// True when `anchor` (after `pricing.yaml#`) names an entry.
    pub fn has_anchor(&self, anchor: &str) -> bool {
        anchor == "terms"
            || self.packages.iter().any(|p| p.sku == anchor)
            || self.discounts.iter().any(|d| d.id == anchor)
    }

    /// Checks every number in a bullet. Returns the source tags of the prices it states.
    pub fn check_bullet(
        &self,
        bullet: &str,
        known: &KnownNumbers,
    ) -> Result<Vec<String>, Violation> {
        if let Some(word) = spelled_out_amount(bullet) {
            return Err(Violation::Price(format!("\"{word}\" is not in digits")));
        }
        let mut sources = Vec::new();
        let mentioned = self.mentioned_packages(bullet);
        for number in numbers(bullet) {
            match number.kind {
                Kind::Money => sources.push(self.check_money(&number, &mentioned)?),
                Kind::Percent => self.check_percent(&number, bullet, known)?,
                Kind::Plain => {
                    let said =
                        (number.is_count || number.is_date) && contains(&known.call, number.value);
                    if !said && !contains(&known.kb, number.value) {
                        return Err(Violation::Number(number.text));
                    }
                }
            }
        }
        Ok(sources)
    }

    fn check_money(&self, number: &Number, mentioned: &[&Package]) -> Result<String, Violation> {
        let reject = || Violation::Price(number.text.clone());
        if !number.currency_fits(&self.currency) {
            return Err(reject());
        }
        let fits = |p: &&Package| {
            same(p.price, number.value)
                && match number.period {
                    None => true,
                    Some(period) => p.billing == period,
                }
        };
        let package = if mentioned.is_empty() {
            self.packages.iter().find(fits)
        } else {
            mentioned.iter().copied().find(fits)
        };
        if let Some(package) = package {
            return Ok(format!("{PRICING_FILE}#{}", package.sku));
        }
        // An amount inside a discount rule or the payment terms, such as "500 off setup".
        let in_text = |text: &str| {
            numbers(text).any(|n| n.kind == Kind::Money && same(n.value, number.value))
        };
        if let Some(d) = self.discounts.iter().find(|d| in_text(&d.rule)) {
            return Ok(format!("{PRICING_FILE}#{}", d.id));
        }
        if in_text(&self.terms.payment) {
            return Ok(format!("{PRICING_FILE}#terms"));
        }
        Err(reject())
    }

    fn check_percent(
        &self,
        number: &Number,
        bullet: &str,
        known: &KnownNumbers,
    ) -> Result<(), Violation> {
        let lower = bullet.to_lowercase();
        let is_discount = ["discount", " off", "save", "less", "reduc", "cheaper"]
            .iter()
            .any(|word| lower.contains(word));
        if !is_discount {
            return if contains(&known.kb, number.value) {
                Ok(())
            } else {
                Err(Violation::Number(number.text.clone()))
            };
        }
        let promises_check = ["confirm", "check", "approv"]
            .iter()
            .any(|word| lower.contains(word));
        let allowed = self.discounts.iter().any(|d| {
            let listed = (d.max_percent > 0.0 && same(d.max_percent, number.value))
                || (d.needs_approval_above_percent > 0.0
                    && same(d.needs_approval_above_percent, number.value))
                || numbers(&d.rule).any(|n| n.kind == Kind::Percent && same(n.value, number.value));
            let needs_approval =
                d.max_percent > 0.0 && number.value > d.needs_approval_above_percent;
            listed && (!needs_approval || promises_check)
        });
        if allowed {
            Ok(())
        } else {
            Err(Violation::Price(number.text.clone()))
        }
    }

    /// Packages that the bullet names. Longer names are matched first, so "Pro Plus" is not
    /// also read as "Pro".
    fn mentioned_packages(&self, bullet: &str) -> Vec<&Package> {
        let mut text = words_of(bullet);
        let mut names: Vec<(String, &Package)> = self
            .packages
            .iter()
            .flat_map(|p| [(words_of(&p.name), p), (words_of(&p.sku), p)])
            .filter(|(name, _)| !name.trim().is_empty())
            .collect();
        names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        let mut found: Vec<&Package> = Vec::new();
        for (name, package) in names {
            if text.contains(&name) {
                text = text.replace(&name, " | ");
                if !found.iter().any(|p| p.sku == package.sku) {
                    found.push(package);
                }
            }
        }
        found
    }
}

/// Lower-case words with one space on both sides of each, for whole-word matching.
fn words_of(text: &str) -> String {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    format!(" {} ", words.join(" "))
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.005
}

fn contains(list: &[f64], value: f64) -> bool {
    list.iter().any(|v| same(*v, value))
}

fn format_amount(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.2}")
    }
}

/// All numbers in a text, whatever they mean.
pub fn plain_numbers(text: &str) -> Vec<f64> {
    numbers(text).map(|n| n.value).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Money,
    Percent,
    Plain,
}

#[derive(Debug)]
struct Number {
    text: String,
    value: f64,
    kind: Kind,
    currency: Option<&'static str>,
    period: Option<Billing>,
    /// Followed by the thing it counts, as in "40 users".
    is_count: bool,
    /// Part of a date or a time, as in "January 5" or "Tuesday at 10".
    is_date: bool,
}

impl Number {
    fn currency_fits(&self, code: &str) -> bool {
        match self.currency {
            None => true,
            // Several dollar currencies share the sign.
            Some("$") => code.ends_with('D'),
            Some(currency) => currency == code,
        }
    }
}

fn currency_of(word: &str) -> Option<&'static str> {
    Some(match word {
        "₹" | "rs" | "inr" | "rupee" | "rupees" => "INR",
        "$" | "dollar" | "dollars" => "$",
        "usd" => "USD",
        "€" | "eur" | "euro" | "euros" => "EUR",
        "£" | "gbp" | "pound" | "pounds" => "GBP",
        "aed" | "dirham" | "dirhams" => "AED",
        _ => return None,
    })
}

fn magnitude_of(word: &str) -> Option<f64> {
    Some(match word {
        "hundred" => 1e2,
        "k" | "thousand" => 1e3,
        "l" | "lac" | "lakh" | "lakhs" => 1e5,
        "mn" | "million" => 1e6,
        "cr" | "crore" | "crores" => 1e7,
        _ => return None,
    })
}

fn period_of(word: &str) -> Option<Billing> {
    Some(match word {
        "month" | "mo" | "monthly" | "pm" => Billing::Monthly,
        "year" | "yr" | "annum" | "annual" | "annually" | "yearly" | "pa" => Billing::Annual,
        _ => return None,
    })
}

fn is_month(word: &str) -> bool {
    const MONTHS: &[&str] = &[
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
        "jan",
        "feb",
        "mar",
        "apr",
        "jun",
        "jul",
        "aug",
        "sep",
        "sept",
        "oct",
        "nov",
        "dec",
    ];
    MONTHS.contains(&word)
}

fn is_day(word: &str) -> bool {
    matches!(word, "today" | "tomorrow" | "tonight") || (word.len() > 5 && word.ends_with("day"))
}

/// True when the number belongs to a date or a time. `before` and `after` are the text around it.
fn is_date_or_time(value: f64, word_before: &str, before: &str, after: &str) -> bool {
    if value.fract() != 0.0 {
        return false;
    }
    let has = |test: fn(&str) -> bool| {
        before
            .split(|c: char| !c.is_alphabetic())
            .chain(after.split(|c: char| !c.is_alphabetic()))
            .any(|word| test(&word.to_lowercase()))
    };
    let two_digits_after_colon = after
        .strip_prefix(':')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    let ends_with_hour = before
        .strip_suffix(':')
        .is_some_and(|rest| rest.ends_with(|c: char| c.is_ascii_digit()));
    if two_digits_after_colon || ends_with_hour {
        return value < 60.0;
    }
    let half_of_day = after.trim_start().to_lowercase();
    if ["am", "a.m", "pm", "p.m"].iter().any(|half| {
        half_of_day
            .strip_prefix(half)
            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    }) {
        // "₹9 pm" is a price per month. "Tuesday at 9 pm" is not.
        return (1.0..=12.0).contains(&value) && (word_before == "at" || has(is_day));
    }
    if (1.0..=31.0).contains(&value) {
        let (mut next, mut rest) = next_word(after);
        while matches!(next.as_str(), "st" | "nd" | "rd" | "th" | "of") {
            (next, rest) = next_word(rest);
        }
        return is_month(word_before) || is_month(&next) || (word_before == "at" && has(is_day));
    }
    (2020.0..2100.0).contains(&value) && has(is_month)
}

/// Splits off the first word (letters only) of `rest`, after spaces and hyphens.
fn next_word(rest: &str) -> (String, &str) {
    let rest = rest.trim_start_matches([' ', '-', '\u{a0}']);
    let end = rest
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len());
    (rest[..end].to_lowercase(), &rest[end..])
}

fn numbers(text: &str) -> impl Iterator<Item = Number> + '_ {
    let mut pos = 0;
    std::iter::from_fn(move || {
        loop {
            let start = pos + text[pos..].find(|c: char| c.is_ascii_digit())?;
            let mut end = start;
            let bytes = text.as_bytes();
            while end < bytes.len() {
                let digit_next = bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
                if bytes[end].is_ascii_digit() || (matches!(bytes[end], b',' | b'.') && digit_next)
                {
                    end += 1;
                } else {
                    break;
                }
            }
            pos = end;
            if let Some(number) = read_number(text, start, end) {
                return Some(number);
            }
        }
    })
}

fn read_number(text: &str, start: usize, end: usize) -> Option<Number> {
    let mut value: f64 = text[start..end].replace(',', "").parse().ok()?;
    let before = &text[..start];

    // The word or sign right before: "Rs. 4999", "INR 4999", "₹4999".
    let trimmed = before.trim_end_matches([' ', '.', '\u{a0}']);
    let sign = trimmed.chars().next_back().unwrap_or(' ').to_string();
    let word_start = trimmed.rfind(|c: char| !c.is_alphabetic()).map_or(0, |i| {
        i + trimmed[i..].chars().next().map_or(1, char::len_utf8)
    });
    let word_before = trimmed[word_start..].to_lowercase();
    let mut currency = currency_of(&sign).or_else(|| currency_of(&word_before));
    // Part of a name such as "B2B" or "v2", not a number.
    if currency.is_none() && before.chars().next_back().is_some_and(char::is_alphabetic) {
        return None;
    }

    let mut rest = &text[end..];
    let (word, after) = next_word(rest);
    if let Some(factor) = magnitude_of(&word) {
        value *= factor;
        rest = after;
    }
    let tail = rest.trim_start();
    let (word, after) = next_word(rest);
    let is_percent = tail.starts_with('%') || matches!(word.as_str(), "percent" | "pct");
    let sign_after = tail.chars().next().unwrap_or(' ').to_string();
    if let Some(found) = currency_of(&word) {
        currency = currency.or(Some(found));
        rest = after;
    } else if let Some(found) = currency_of(&sign_after) {
        currency = currency.or(Some(found));
        rest = &tail[sign_after.len()..];
    }

    // "/-", then "per user per month", "/mo", "a year", "monthly".
    let mut period = None;
    let mut cursor = rest.trim_start().trim_start_matches("/-");
    for _ in 0..3 {
        let slash = cursor.trim_start().starts_with('/');
        let (mut word, mut after) = next_word(cursor.trim_start().trim_start_matches('/'));
        let connector = matches!(word.as_str(), "per" | "a" | "an" | "each" | "every");
        if connector {
            (word, after) = next_word(after);
        }
        period = period_of(&word);
        if period.is_some() || !(slash || connector) {
            break;
        }
        cursor = after;
    }
    // "3 months" is a length of time; "4999 month" does not occur without a connector.
    let is_date = !is_percent
        && currency.is_none()
        && is_date_or_time(value, &word_before, before, &text[end..]);
    let kind = if is_percent {
        Kind::Percent
    } else if currency.is_some() || (period.is_some() && !is_date) {
        Kind::Money
    } else {
        Kind::Plain
    };
    let (noun, _) = next_word(rest);
    let is_count = noun.len() > 2
        && !matches!(
            noun.as_str(),
            "and" | "for" | "each" | "per" | "all" | "total" | "only" | "with" | "flat" | "plus"
        );
    let shown_from = if currency.is_some() && !sign.trim().is_empty() {
        trimmed.len() - sign.len()
    } else {
        start
    };
    Some(Number {
        text: text[shown_from..end].trim().to_string(),
        value,
        kind,
        currency,
        period,
        is_count,
        is_date,
    })
}

/// Finds an amount written in words ("five thousand", "ten percent"), which can't be checked.
fn spelled_out_amount(text: &str) -> Option<String> {
    let mut previous = String::new();
    let mut previous_ok = false;
    for raw in text.split(|c: char| c.is_whitespace() || c == '-') {
        let word: String = raw
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        if word.is_empty() {
            continue;
        }
        let has_digit = word.chars().any(|c| c.is_ascii_digit());
        let is_unit = word.len() > 2
            && (magnitude_of(&word).is_some()
                || word == "percent"
                || matches!(word.as_str(), "rupees" | "dollars" | "euros" | "pounds"));
        if is_unit && !previous_ok {
            return Some(format!("{previous} {word}").trim().to_string());
        }
        previous_ok = has_digit || (is_unit && previous_ok);
        previous = word;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SAMPLE: &str = r#"
currency: INR
updated: 2026-12-29
packages:
  - sku: starter
    name: "Starter"
    price: 4999
    billing: monthly
    includes: ["2 calls a week", "[fill in]"]
    limits: ["up to 5 users"]
  - sku: pro
    name: "Pro"
    price: 9999
    billing: monthly
  - sku: pro-plus
    name: "Pro Plus"
    price: 120000
    billing: annual
  - sku: setup
    name: "Setup"
    price: 15000
    billing: one_time
discounts:
  - id: annual
    rule: "2 months free on annual billing"
  - id: volume
    rule: "Up to 15% off for 10 or more users"
    max_percent: 15
    needs_approval_above_percent: 10
terms:
  min_contract_months: 3
  payment: "net 15"
"#;

    fn sample() -> Pricing {
        let (pricing, problems) = parse(SAMPLE);
        assert!(problems.is_empty(), "{problems:?}");
        pricing
    }

    fn check(bullet: &str) -> Result<Vec<String>, Violation> {
        let known = KnownNumbers {
            kb: vec![2.0, 5.0, 3.0, 90.0],
            call: vec![40.0, 2000.0],
        };
        sample().check_bullet(bullet, &known)
    }

    #[test]
    fn dates_and_times_that_were_said_pass() {
        let known = KnownNumbers {
            kb: vec![],
            call: plain_numbers("- Agreed: 2027-01-05 at 10:30. Later: 9 PM, room for 14"),
        };
        let check = |bullet: &str| sample().check_bullet(bullet, &known);
        for bullet in [
            "Last time we agreed on January 5",
            "We said Tuesday, January 5th, 2027",
            "Is the 5th of January still good?",
            "We said Tuesday at 10:30",
            "Can we talk on Tuesday at 9 PM?",
        ] {
            assert_eq!(check(bullet), Ok(vec![]), "{bullet}");
        }
        for bullet in [
            "Let's meet on January 6",
            "Can we talk at 11 AM?",
            "It is only 10",
            "It costs 9 pm",
            "You pay ₹9 at 10 pm",
            "It is 2027 in total",
        ] {
            assert!(check(bullet).is_err(), "{bullet}");
        }
    }

    #[test]
    fn listed_prices_pass_in_every_usual_spelling() {
        for (bullet, sku) in [
            ("Starter is ₹4,999 per month", "starter"),
            ("Starter costs Rs. 4999/-", "starter"),
            ("INR 4999 monthly for Starter", "starter"),
            ("It is 4,999 rupees a month", "starter"),
            ("Pro is ₹9,999/mo", "pro"),
            ("Pro is ₹9999 per user per month", "pro"),
            ("Pro Plus is ₹1,20,000 a year", "pro-plus"),
            ("Pro Plus is ₹1.2 lakh per year", "pro-plus"),
            ("Setup is ₹15k one time", "setup"),
        ] {
            assert_eq!(
                check(bullet),
                Ok(vec![format!("shared/pricing.yaml#{sku}")]),
                "{bullet}"
            );
        }
    }

    #[test]
    fn wrong_prices_are_refused() {
        for bullet in [
            "Starter is ₹4,500 per month",
            "Starter is ₹9,999 per month", // Pro's price
            "Pro Plus is ₹9,999",          // "Pro Plus" is not "Pro"
            "Pro is ₹9,999 per year",      // wrong billing period
            "Setup is ₹15,000 per month",
            "Pro is $9,999",
            "Pro is 8000 per month",
            "Go with 2000", // the client's figure, not ours
            "Pro is nine thousand rupees",
            "Take twenty percent off",
        ] {
            assert!(check(bullet).is_err(), "{bullet}");
        }
    }

    #[test]
    fn discounts_must_be_listed_and_flag_approval() {
        assert!(check("I can offer 10% off").is_ok());
        assert!(check("15% off, I'll confirm it today").is_ok());
        assert!(check("I can offer 15% off").is_err());
        assert!(check("I can offer 20% off").is_err());
        assert!(check("Annual billing gets 2 months free").is_ok());
        assert!(check("Annual billing gets 4 months free").is_err());
    }

    #[test]
    fn other_numbers_come_from_the_kb_or_the_call() {
        assert!(check("Live in 90 days").is_ok());
        assert!(check("Live in 30 days").is_err());
        assert!(check("That covers your 40 users").is_ok());
        assert!(check("How do your B2B clients find you?").is_ok());
        assert!(check("Who else decides on this?").is_ok());
    }

    #[test]
    fn the_unfilled_template_gives_no_prices() {
        let raw = r#"
currency: INR
packages:
  - {sku: starter, name: "[fill in]", price: 0, billing: monthly}
  - {sku: pro, name: "Pro", price: 0, billing: monthly}
discounts:
  - {id: annual, rule: "[fill in: e.g. 2 months free]"}
terms: {payment: "[fill in]"}
"#;
        let (pricing, problems) = parse(raw);
        assert!(pricing.packages.is_empty() && pricing.discounts.is_empty());
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(pricing.to_prompt().contains("No prices"));
        assert!(
            pricing
                .check_bullet("Pro is ₹0", &KnownNumbers::default())
                .is_err()
        );
    }

    #[test]
    fn a_broken_file_shows_no_prices_and_says_why() {
        for raw in [
            "currency: INR\npackages:\n  - {sku: a, name: A, price: cheap, billing: monthly}",
            "currency: INR\npackages:\n  - {sku: a, name: A, price: 5, billing: weekly}",
            "currency: rupees\npackages: []",
            "currency: INR\npackages:\n  - {sku: a, name: A, price: 5, billing: monthly}\n  - {sku: A, name: B, price: 6, billing: monthly}",
        ] {
            let (pricing, problems) = parse(raw);
            assert!(pricing.packages.is_empty(), "{raw}");
            assert_eq!(problems.len(), 1, "{raw}");
        }
    }

    #[test]
    fn the_ai_sees_only_checked_entries() {
        let prompt = sample().to_prompt();
        assert!(prompt.contains("INR 4999 per month"));
        assert!(prompt.contains("shared/pricing.yaml#pro-plus"));
        assert!(!prompt.contains("fill in"));
    }
}
