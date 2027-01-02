//! Datatypes that follow from the lexical form of an HTML `<time>` value.

use iri_rfc3987::Iri;
use rdf_structural_model::DatatypeOrigin;
use xsd_datatypes::{XsdCalendarDatatype, XsdDurationDatatype};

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
    /// The order in which HTML+RDFa matches them.
    const ORDER: [Self; 6] = [
        Self::Duration,
        Self::DateTime,
        Self::Date,
        Self::Time,
        Self::GYearMonth,
        Self::GYear,
    ];

    /// The first datatype whose lexical space has `value`, or `None`.
    fn of(value: &str) -> Option<Self> {
        Self::ORDER
            .into_iter()
            .find(|datatype| datatype.admits(value))
    }

    /// Whether `value` is valid for this datatype, as XML Schema defines it.
    fn admits(self, value: &str) -> bool {
        let calendar = match self {
            Self::Duration => return XsdDurationDatatype::Duration.check_lexical(value).is_ok(),
            Self::DateTime => XsdCalendarDatatype::DateTime,
            Self::Date => XsdCalendarDatatype::Date,
            Self::Time => XsdCalendarDatatype::Time,
            Self::GYearMonth => XsdCalendarDatatype::GYearMonth,
            Self::GYear => XsdCalendarDatatype::GYear,
        };
        calendar.check_lexical(value).is_ok()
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
            ("2012-02-29", Some(TimeDatatype::Date)),
            ("2011-02-29", None),
            ("2012-02-30", None),
            ("2012-00-00", None),
            ("2012-02-30T12:00:00", None),
            ("2012-00", None),
            ("2012-13", None),
            ("24:00:00", Some(TimeDatatype::Time)),
            ("24:30:00", None),
            ("12:00:60", None),
            ("2012-03-18T12:00:60Z", None),
            ("12:00:00+14:00", Some(TimeDatatype::Time)),
            ("12:00:00+14:59", None),
            ("12012", Some(TimeDatatype::GYear)),
            ("02012", None),
            ("02012-03-18", None),
            ("PT.5S", Some(TimeDatatype::Duration)),
            ("-P1Y", Some(TimeDatatype::Duration)),
            ("P1M1Y", None),
        ] {
            assert_eq!(TimeDatatype::of(value), expected, "{value}");
        }
    }
}
