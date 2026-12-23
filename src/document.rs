//! Document-level settings shared by the (X)HTML host languages.

use iri_rfc3987::Iri;

use crate::terms::resolve_declared;
use crate::{ByteLimit, Config, Error};

/// The configuration of a document whose `<base>` names `base`.
pub(crate) fn based(
    config: &Config,
    base: Option<&str>,
    max_bytes: ByteLimit,
) -> Result<Config, Error> {
    let base = match base {
        // The base element sets the document base without its fragment.
        Some(reference) => {
            let mut base = resolve_declared(reference, &config.base)?
                .as_str()
                .to_owned();
            if let Some(fragment) = base.find('#') {
                base.truncate(fragment);
            }
            Iri::parse_owned(base).map_err(|_| Error::Syntax("invalid base element IRI"))?
        }
        None => config.base.clone(),
    };
    Ok(config.rebased(base, max_bytes))
}
