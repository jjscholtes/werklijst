//! Herkent snelle invoer zoals "gedaan: reminder gestuurd" of "Bram bellen vr".

use chrono::{Datelike, Duration, NaiveDate, Weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedStep {
    pub text: String,
    pub due: Option<NaiveDate>,
    pub done: bool,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
];

fn month_from(word: &str) -> Option<u32> {
    let w = word.trim_end_matches('.').to_lowercase();
    if w == "maart" || w == "mar" {
        return Some(3);
    }
    if w == "oct" {
        return Some(10);
    }
    if w == "may" {
        return Some(5);
    }
    MONTHS
        .iter()
        .position(|m| w.starts_with(m) && w.len() >= 3)
        .map(|i| i as u32 + 1)
}

fn weekday_from(word: &str) -> Option<Weekday> {
    let w = word.to_lowercase();
    let pairs = [
        ("ma", "maandag", Weekday::Mon),
        ("di", "dinsdag", Weekday::Tue),
        ("wo", "woensdag", Weekday::Wed),
        ("do", "donderdag", Weekday::Thu),
        ("vr", "vrijdag", Weekday::Fri),
        ("za", "zaterdag", Weekday::Sat),
        ("zo", "zondag", Weekday::Sun),
    ];
    pairs
        .iter()
        .find(|(short, long, _)| w == *short || w == *long)
        .map(|(_, _, d)| *d)
}

/// Eerstvolgende dag met deze weekdag, vandaag meegerekend.
fn next_weekday(today: NaiveDate, day: Weekday) -> NaiveDate {
    let diff = (7 + day.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64) % 7;
    today + Duration::days(diff)
}

/// Een dag en maand zonder jaar: dit jaar, of volgend jaar als die al ruim voorbij is.
fn day_month(today: NaiveDate, day: u32, month: u32) -> Option<NaiveDate> {
    let this_year = NaiveDate::from_ymd_opt(today.year(), month, day)?;
    if this_year < today - Duration::days(60) {
        NaiveDate::from_ymd_opt(today.year() + 1, month, day)
    } else {
        Some(this_year)
    }
}

/// Leest een datum aan het eind van de tekst. Geeft de datum en het aantal woorden dat hij besloeg.
fn trailing_date(words: &[&str], today: NaiveDate) -> Option<(NaiveDate, usize)> {
    let n = words.len();
    if n == 0 {
        return None;
    }
    let last = words[n - 1].to_lowercase();
    let last = last.trim_matches(|c: char| c == '(' || c == ')' || c == ',');

    // "11 dec", "11 december", ook "vr 12 dec"
    if n >= 2 {
        if let (Ok(day), Some(month)) = (words[n - 2].parse::<u32>(), month_from(last)) {
            if let Some(date) = day_month(today, day, month) {
                let used = if n >= 3 && weekday_from(words[n - 3]).is_some() { 3 } else { 2 };
                // Laat minstens één woord tekst over.
                if used < n {
                    return Some((date, used));
                }
                return Some((date, 2.min(n - 1)));
            }
        }
    }
    // "11dec"
    let digits: String = last.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && digits.len() <= 2 {
        if let (Ok(day), Some(month)) = (digits.parse::<u32>(), month_from(&last[digits.len()..])) {
            if let Some(date) = day_month(today, day, month) {
                return Some((date, 1));
            }
        }
    }
    // "11-12" of "11/12"
    if let Some((d, m)) = last.split_once(['-', '/']) {
        if let (Ok(day), Ok(month)) = (d.parse::<u32>(), m.parse::<u32>()) {
            if let Some(date) = day_month(today, day, month) {
                return Some((date, 1));
            }
        }
    }
    match last {
        "vandaag" => return Some((today, 1)),
        "morgen" => return Some((today + Duration::days(1), 1)),
        "overmorgen" => return Some((today + Duration::days(2), 1)),
        _ => {}
    }
    weekday_from(last).map(|d| (next_weekday(today, d), 1))
}

/// Ontleedt een snel getypte stap.
///
/// - `gedaan:` of `done:` vooraan: de stap staat meteen afgevinkt (een update).
/// - Een datum achteraan (`vr`, `morgen`, `11 dec`, `11-12`) wordt de datum van de stap.
pub fn parse_step(raw: &str, today: NaiveDate) -> ParsedStep {
    let mut text = raw.trim();
    let mut done = false;
    for prefix in ["gedaan:", "done:", "klaar:"] {
        if text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix) {
            text = text[prefix.len()..].trim_start();
            done = true;
            break;
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut due = None;
    let mut keep = words.len();
    // Alleen een datum als er tekst overblijft, en niet bij een afgevinkte update.
    if !done && words.len() >= 2 {
        if let Some((date, used)) = trailing_date(&words, today) {
            due = Some(date);
            keep = words.len() - used;
        }
    }
    ParsedStep { text: words[..keep].join(" "), due, done }
}

/// Korte Nederlandse weergave van een datum, zoals "11 dec" of "vr 12 dec".
pub fn short_date(date: NaiveDate) -> String {
    format!("{} {}", date.day(), MONTHS[date.month0() as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 10).unwrap() // donderdag
    }

    #[test]
    fn plain_text() {
        let p = parse_step("Story aanmaken", today());
        assert_eq!(p, ParsedStep { text: "Story aanmaken".into(), due: None, done: false });
    }

    #[test]
    fn done_prefix() {
        let p = parse_step("gedaan: besproken met Sanne", today());
        assert!(p.done);
        assert_eq!(p.text, "besproken met Sanne");
    }

    #[test]
    fn weekday_suffix() {
        let p = parse_step("Sessie inplannen met Bram vr", today());
        assert_eq!(p.text, "Sessie inplannen met Bram");
        assert_eq!(p.due, NaiveDate::from_ymd_opt(2026, 12, 11));
        let p = parse_step("Overleg do", today());
        assert_eq!(p.due, Some(today()));
    }

    #[test]
    fn day_month_suffix() {
        let p = parse_step("Weer reminder sturen 11 dec", today());
        assert_eq!(p.text, "Weer reminder sturen");
        assert_eq!(p.due, NaiveDate::from_ymd_opt(2026, 12, 11));
        let p = parse_step("Jaaropgaaf versturen 5 jan", today());
        assert_eq!(p.due, NaiveDate::from_ymd_opt(2027, 1, 5));
        let p = parse_step("Overzicht klaarzetten vr 12 dec", today());
        assert_eq!(p.text, "Overzicht klaarzetten");
        let p = parse_step("Bellen 14-12", today());
        assert_eq!(p.due, NaiveDate::from_ymd_opt(2026, 12, 14));
        let p = parse_step("Bellen 14dec", today());
        assert_eq!(p.due, NaiveDate::from_ymd_opt(2026, 12, 14));
    }

    #[test]
    fn morgen() {
        let p = parse_step("Bram bellen morgen", today());
        assert_eq!(p.due, NaiveDate::from_ymd_opt(2026, 12, 11));
    }

    #[test]
    fn single_word_is_never_a_date() {
        let p = parse_step("vrijdag", today());
        assert_eq!(p.text, "vrijdag");
        assert_eq!(p.due, None);
    }

    #[test]
    fn word_ending_in_weekday_letters_is_text() {
        let p = parse_step("Tickets maken voor do", today());
        // "do" achteraan is een datum; dat is bewust zo.
        assert_eq!(p.due, Some(today()));
        let p = parse_step("Mails van Jeanette", today());
        assert_eq!(p.due, None);
    }
}
