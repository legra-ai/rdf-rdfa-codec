//! Document-level settings shared by the (X)HTML host languages.

use crate::{ByteLimit, Config, Error};

/// The configuration of a document whose `<base>` names `base`.
pub(crate) fn based(
    config: &Config,
    base: Option<&str>,
    max_bytes: ByteLimit,
) -> Result<Config, Error> {
    let base = match base {
        // The base element sets the document base without its fragment.
        Some(reference) => config.base.join(reference)?.without_fragment()?,
        None => config.base.clone(),
    };
    Ok(config.rebased(base, max_bytes))
}
