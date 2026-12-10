//! Herhaling voor terugkerende items: "elke di", "elke werkdag", "elke 2 weken vr", "elke maand de 1e".

use chrono::{Datelike, Duration, NaiveDate, Weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// Elke dag.
    Daily,
    /// Op deze weekdagen, elke `every` weken (1 = elke week).
    Weekly { every: u32, days: Vec<Weekday> },
    /// Elke maand op deze dag (31 = laatste dag als de maand korter is).
    Monthly { day: u32 },
}

const DAYS: [(&str, &str, Weekday); 7] = [
    ("ma", "maandag", Weekday::Mon),
    ("di", "dinsdag", Weekday::Tue),
    ("wo", "woensdag", Weekday::Wed),
    ("do", "donderdag", Weekday::Thu),
    ("vr", "vrijdag", Weekday::Fri),
    ("za", "zaterdag", Weekday::Sat),
    ("zo", "zondag", Weekday::Sun),
];

fn weekday(word: &str) -> Option<Weekday> {
    let w = word.trim_matches(|c: char| c == ',' || c == '.').to_lowercase();
    // "dinsdagen", "maandags" tellen ook
    DAYS.iter()
        .find(|(s, l, _)| w == *s || w == *l || w == format!("{l}en") || w == format!("{l}s") || w == format!("{s}."))
        .map(|(_, _, d)| *d)
}

fn short(d: Weekday) -> &'static str {
    DAYS.iter().find(|(_, _, x)| *x == d).map(|(s, _, _)| *s).unwrap()
}

fn number(word: &str) -> Option<u32> {
    let w = word.to_lowercase();
    match w.as_str() {
        "twee" => return Some(2),
        "drie" => return Some(3),
        "vier" => return Some(4),
        _ => {}
    }
    let digits: String = w.chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest = &w[digits.len()..];
    if digits.is_empty() || !matches!(rest, "" | "e" | "ste" | "de") {
        return None;
    }
    digits.parse().ok()
}

/// Weekdagen uit "ma", "ma en do", "ma, wo en vr", "ma/do".
fn day_list(words: &[&str]) -> Option<Vec<Weekday>> {
    let mut days = vec![];
    for w in words.iter().flat_map(|w| w.split('/')) {
        let lw = w.to_lowercase();
        if lw.is_empty() || lw == "en" || lw == "op" || lw == "," {
            continue;
        }
        let d = weekday(w)?;
        if !days.contains(&d) {
            days.push(d);
        }
    }
    if days.is_empty() {
        return None;
    }
    days.sort_by_key(|d| d.num_days_from_monday());
    Some(days)
}

impl Rule {
    /// Leest een herhaling. `today` geeft de weekdag voor "elke week" zonder dag.
    pub fn parse(text: &str, today: NaiveDate) -> Option<Rule> {
        let lower = text.trim().to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        let (head, rest): (&str, &[&str]) = words.split_first().map(|(h, r)| (*h, r))?;
        let rest: Vec<&str> = rest.iter().copied().filter(|w| *w != "op" && *w != "de").collect();
        let weekly = |every: u32, rest: &[&str]| -> Option<Rule> {
            let days = if rest.is_empty() { vec![today.weekday()] } else { day_list(rest)? };
            Some(Rule::Weekly { every, days })
        };
        let monthly = |rest: &[&str]| -> Option<Rule> {
            match rest {
                [] => Some(Rule::Monthly { day: today.day() }),
                [n] if *n == "laatste" => Some(Rule::Monthly { day: 31 }),
                [n] | [n, _] => number(n).filter(|d| (1..=31).contains(d)).map(|day| Rule::Monthly { day }),
                _ => None,
            }
        };
        match head {
            "dagelijks" if rest.is_empty() => Some(Rule::Daily),
            "wekelijks" => weekly(1, &rest),
            "tweewekelijks" => weekly(2, &rest),
            "maandelijks" => monthly(&rest),
            "elke" | "iedere" => match rest.as_slice() {
                ["dag"] => Some(Rule::Daily),
                ["werkdag"] | ["werkdagen"] | ["doordeweekse", "dag"] => Some(Rule::Weekly {
                    every: 1,
                    days: vec![Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri],
                }),
                ["week", r @ ..] => weekly(1, r),
                ["maand", r @ ..] => monthly(r),
                [n, unit, r @ ..] if matches!(*unit, "weken" | "week") => weekly(number(n).filter(|n| (1..=8).contains(n))?, r),
                days => weekly(1, days),
            },
            // "om de week di", "om de 2 weken vr"
            "om" => {
                let after: Vec<&str> = words[1..].iter().copied().filter(|w| *w != "de" && *w != "op").collect();
                match after.as_slice() {
                    ["week", r @ ..] => weekly(2, r),
                    [n, "weken", r @ ..] => weekly(number(n).filter(|n| (1..=8).contains(n))?, r),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Vaste schrijfwijze, zo staat hij ook in de database.
    pub fn label(&self) -> String {
        match self {
            Rule::Daily => "elke dag".into(),
            Rule::Weekly { every, days } => {
                let workdays = days.len() == 5 && !days.contains(&Weekday::Sat) && !days.contains(&Weekday::Sun);
                let list = if workdays && *every == 1 {
                    return "elke werkdag".into();
                } else {
                    let names: Vec<&str> = days.iter().map(|d| short(*d)).collect();
                    match names.as_slice() {
                        [one] => one.to_string(),
                        [init @ .., last] => format!("{} en {last}", init.join(", ")),
                        [] => String::new(),
                    }
                };
                if *every == 1 { format!("elke {list}") } else { format!("elke {every} weken {list}") }
            }
            Rule::Monthly { day: 31 } => "elke maand de laatste".into(),
            Rule::Monthly { day } => format!("elke maand de {day}e"),
        }
    }

    /// Eerste keer op of na `from`. `anchor` is de eerste keer ooit; die bepaalt bij "elke 2 weken" welke week telt.
    pub fn first_on_or_after(&self, from: NaiveDate, anchor: Option<NaiveDate>) -> NaiveDate {
        let mut d = from;
        for _ in 0..800 {
            if self.matches(d, anchor) {
                return d;
            }
            d += Duration::days(1);
        }
        from
    }

    /// Eerste keer na `after`.
    pub fn first_after(&self, after: NaiveDate, anchor: Option<NaiveDate>) -> NaiveDate {
        self.first_on_or_after(after + Duration::days(1), anchor)
    }

    fn matches(&self, d: NaiveDate, anchor: Option<NaiveDate>) -> bool {
        match self {
            Rule::Daily => true,
            Rule::Weekly { every, days } => {
                if !days.contains(&d.weekday()) {
                    return false;
                }
                let Some(a) = anchor.filter(|_| *every > 1) else { return true };
                let monday = |x: NaiveDate| x - Duration::days(x.weekday().num_days_from_monday() as i64);
                let weeks = (monday(d) - monday(a)).num_days().div_euclid(7);
                weeks.rem_euclid(*every as i64) == 0
            }
            Rule::Monthly { day } => {
                let last = last_day(d.year(), d.month());
                d.day() == (*day).min(last)
            }
        }
    }
}

fn last_day(year: i32, month: u32) -> u32 {
    let (y, m) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    (NaiveDate::from_ymd_opt(y, m, 1).unwrap() - Duration::days(1)).day()
}

/// Haalt een herhaling van het eind van een titel: "Refinement agenda rondsturen elke di".
/// Geeft de titel zonder herhaling en de regel. Laat altijd minstens één woord titel over.
pub fn split_title(title: &str, today: NaiveDate) -> Option<(String, Rule)> {
    let words: Vec<&str> = title.split_whitespace().collect();
    for i in 1..words.len() {
        let w = words[i].to_lowercase();
        if !matches!(w.as_str(), "elke" | "iedere" | "om" | "wekelijks" | "tweewekelijks" | "maandelijks" | "dagelijks") {
            continue;
        }
        if let Some(rule) = Rule::parse(&words[i..].join(" "), today) {
            let rest = words[..i].join(" ");
            let rest = rest.trim_end_matches([',', '-', '(']).trim().to_string();
            if !rest.is_empty() {
                return Some((rest, rule));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    // Donderdag
    const TODAY: &str = "2026-12-10";

    fn p(s: &str) -> Option<String> {
        Rule::parse(s, d(TODAY)).map(|r| r.label())
    }

    #[test]
    fn parses_common_forms() {
        assert_eq!(p("elke di").as_deref(), Some("elke di"));
        assert_eq!(p("elke dinsdag").as_deref(), Some("elke di"));
        assert_eq!(p("iedere maandag en donderdag").as_deref(), Some("elke ma en do"));
        assert_eq!(p("elke ma, wo en vr").as_deref(), Some("elke ma, wo en vr"));
        assert_eq!(p("elke werkdag").as_deref(), Some("elke werkdag"));
        assert_eq!(p("elke dag").as_deref(), Some("elke dag"));
        assert_eq!(p("elke 2 weken vr").as_deref(), Some("elke 2 weken vr"));
        assert_eq!(p("elke twee weken op vrijdag").as_deref(), Some("elke 2 weken vr"));
        assert_eq!(p("om de week di").as_deref(), Some("elke 2 weken di"));
        assert_eq!(p("tweewekelijks wo").as_deref(), Some("elke 2 weken wo"));
        assert_eq!(p("elke week").as_deref(), Some("elke do"));
        assert_eq!(p("elke maand de 1e").as_deref(), Some("elke maand de 1e"));
        assert_eq!(p("maandelijks 15").as_deref(), Some("elke maand de 15e"));
        assert_eq!(p("elke maand de laatste").as_deref(), Some("elke maand de laatste"));
        assert_eq!(p("elke keer"), None);
        assert_eq!(p("morgen"), None);
    }

    #[test]
    fn label_round_trips() {
        for s in ["elke di", "elke ma en do", "elke werkdag", "elke 2 weken vr", "elke maand de 1e", "elke maand de laatste", "elke dag"] {
            assert_eq!(p(s).as_deref(), Some(s));
        }
    }

    #[test]
    fn next_dates() {
        let t = d(TODAY);
        let di = Rule::parse("elke di", t).unwrap();
        assert_eq!(di.first_on_or_after(t, None), d("2026-12-15"));
        assert_eq!(di.first_after(d("2026-12-15"), None), d("2026-12-22"));
        let werk = Rule::parse("elke werkdag", t).unwrap();
        assert_eq!(werk.first_after(d("2026-12-11"), None), d("2026-12-14"));
        let twee = Rule::parse("elke 2 weken vr", t).unwrap();
        let anchor = twee.first_on_or_after(t, None);
        assert_eq!(anchor, d("2026-12-11"));
        assert_eq!(twee.first_after(anchor, Some(anchor)), d("2026-12-25"));
        let laatste = Rule::parse("elke maand de laatste", t).unwrap();
        assert_eq!(laatste.first_after(d("2026-12-31"), None), d("2027-01-31"));
        assert_eq!(laatste.first_after(d("2027-01-31"), None), d("2027-02-28"));
        let eerste = Rule::parse("elke maand de 1e", t).unwrap();
        assert_eq!(eerste.first_on_or_after(t, None), d("2027-01-01"));
    }

    #[test]
    fn splits_titles() {
        let t = d(TODAY);
        let (title, rule) = split_title("Refinement agenda rondsturen elke di", t).unwrap();
        assert_eq!(title, "Refinement agenda rondsturen");
        assert_eq!(rule.label(), "elke di");
        let (title, rule) = split_title("Sprint review voorbereiden, om de 2 weken vr", t).unwrap();
        assert_eq!(title, "Sprint review voorbereiden");
        assert_eq!(rule.label(), "elke 2 weken vr");
        assert!(split_title("Elke dag", t).is_none());
        assert!(split_title("Mail aan iedereen sturen", t).is_none());
        assert!(split_title("Om de hoek kijken", t).is_none());
    }
}
