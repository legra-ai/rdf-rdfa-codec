//! Datatypes inferred from the lexical form of an HTML `<time>` value.

use iri_rfc3987::Iri;
use rdf_structural_model::DatatypeOrigin;

use crate::statement::Datatype;

/// The XML Schema datatype that HTML+RDFa assigns to a `<time>` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeDatatype {
    Duration,
    DateTime,
    Date,
    Time,
    GYearMonth,
    GYear,
}

impl TimeDatatype {
    /// Classify a value, or `None` when it matches no lexical form.
    fn of(value: &str) -> Option<Self> {
        let value = value.as_bytes();
        if Self::duration(value) {
            return Some(Self::Duration);
        }
        if let Some((date, time)) = split_once(value, b'T') {
            return (Lexical::new(date).date() && Lexical::new(time).time_of_day())
                .then_some(Self::DateTime);
        }
        if Lexical::new(value).date() {
            return Some(Self::Date);
        }
        if Lexical::new(value).time_of_day() {
            return Some(Self::Time);
        }
        if Lexical::new(value).year_month() {
            return Some(Self::GYearMonth);
        }
        Lexical::new(value).year_only().then_some(Self::GYear)
    }

    /// The datatype that follows from the form of `value`, if one does.
    pub(crate) fn implied(value: &str) -> Option<Datatype> {
        Self::of(value).map(|datatype| Datatype {
            iri: datatype.iri(),
            origin: DatatypeOrigin::Implied,
        })
    }

    fn iri(self) -> Iri<String> {
        let local = match self {
            Self::Duration => "duration",
            Self::DateTime => "dateTime",
            Self::Date => "date",
            Self::Time => "time",
            Self::GYearMonth => "gYearMonth",
            Self::GYear => "gYear",
        };
        Iri::parse_owned(format!("http://www.w3.org/2001/XMLSchema#{local}"))
            .expect("XML Schema datatype IRI is valid")
    }

    fn duration(value: &[u8]) -> bool {
        let value = value.strip_prefix(b"-").unwrap_or(value);
        let Some(rest) = value.strip_prefix(b"P") else {
            return false;
        };
        let (date, time) = split_once(rest, b'T').map_or((rest, None), |(d, t)| (d, Some(t)));
        let date_ok = components(date, b"YMD", false);
        let time_ok = time.is_none_or(|time| !time.is_empty() && components(time, b"HMS", true));
        date_ok && time_ok && (!date.is_empty() || time.is_some())
    }
}

/// Designated duration components in order, e.g. `1Y2M` against `YMD`.
fn components(mut value: &[u8], designators: &[u8], seconds: bool) -> bool {
    let mut allowed = designators;
    while !value.is_empty() {
        let digits = value.iter().take_while(|b| b.is_ascii_digit()).count();
        let mut end = digits;
        if seconds && value.get(end) == Some(&b'.') {
            let fraction = value[end + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if fraction == 0 {
                return false;
            }
            end += 1 + fraction;
        }
        let Some(&designator) = value.get(end) else {
            return false;
        };
        let Some(position) = allowed.iter().position(|&d| d == designator) else {
            return false;
        };
        if digits == 0 || (end > digits && designator != b'S') {
            return false;
        }
        allowed = &allowed[position + 1..];
        value = &value[end + 1..];
    }
    true
}

fn split_once(value: &[u8], separator: u8) -> Option<(&[u8], &[u8])> {
    let index = value.iter().position(|&b| b == separator)?;
    Some((&value[..index], &value[index + 1..]))
}

/// A cursor over one candidate lexical form.
struct Lexical<'a> {
    rest: &'a [u8],
}

impl<'a> Lexical<'a> {
    fn new(rest: &'a [u8]) -> Self {
        Self { rest }
    }

    fn date(mut self) -> bool {
        self.year() && self.dash_two(12) && self.dash_two(31) && self.zone()
    }

    fn year_month(mut self) -> bool {
        self.year() && self.dash_two(12) && self.zone()
    }

    fn year_only(mut self) -> bool {
        self.year() && self.zone()
    }

    fn time_of_day(mut self) -> bool {
        self.two(24)
            && self.byte(b':')
            && self.two(59)
            && self.byte(b':')
            && self.two(60)
            && self.fraction()
            && self.zone()
    }

    fn year(&mut self) -> bool {
        if self.rest.first() == Some(&b'-') {
            self.rest = &self.rest[1..];
        }
        let digits = self.rest.iter().take_while(|b| b.is_ascii_digit()).count();
        self.rest = &self.rest[digits..];
        digits >= 4
    }

    fn dash_two(&mut self, max: u8) -> bool {
        self.byte(b'-') && self.two(max)
    }

    fn two(&mut self, max: u8) -> bool {
        match self.rest {
            [a, b, rest @ ..] if a.is_ascii_digit() && b.is_ascii_digit() => {
                self.rest = rest;
                (a - b'0') * 10 + (b - b'0') <= max
            }
            _ => false,
        }
    }

    fn byte(&mut self, expected: u8) -> bool {
        match self.rest.split_first() {
            Some((&b, rest)) if b == expected => {
                self.rest = rest;
                true
            }
            _ => false,
        }
    }

    fn fraction(&mut self) -> bool {
        if self.rest.first() != Some(&b'.') {
            return true;
        }
        self.rest = &self.rest[1..];
        let digits = self.rest.iter().take_while(|b| b.is_ascii_digit()).count();
        self.rest = &self.rest[digits..];
        digits > 0
    }

    fn zone(mut self) -> bool {
        match self.rest {
            [] => true,
            [b'Z'] => true,
            [b'+' | b'-', ..] => {
                self.rest = &self.rest[1..];
                self.two(14) && self.byte(b':') && self.two(59) && self.rest.is_empty()
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TimeDatatype;

    #[test]
    fn classifies_lexical_forms() {
        for (value, expected) in [
            ("2012-03-18", Some(TimeDatatype::Date)),
            ("00:00:00", Some(TimeDatatype::Time)),
            ("2012-03-18T00:00:00Z", Some(TimeDatatype::DateTime)),
            ("2012-03-18T00:00:00-08:00", Some(TimeDatatype::DateTime)),
            ("2012-03", Some(TimeDatatype::GYearMonth)),
            ("2012", Some(TimeDatatype::GYear)),
            ("P2011Y06M28DT00H00M00S", Some(TimeDatatype::Duration)),
            ("PT1.5S", Some(TimeDatatype::Duration)),
            (" 2012-03-18", None),
            ("P", None),
            ("PT", None),
            ("18 March 2012", None),
        ] {
            assert_eq!(TimeDatatype::of(value), expected, "{value}");
        }
    }
}
