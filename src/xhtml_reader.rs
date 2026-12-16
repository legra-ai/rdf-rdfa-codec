//! XHTML+RDFa 1.1 and the XML serialization of HTML+RDFa 1.1.

use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

use crate::document::{based, read_bounded, run, xhtml_base};
use crate::host::Host;
use crate::{Config, Error};

/// Read one XML-serialized HTML+RDFa 1.1 (XHTML5) document.
///
/// The document is held, within the byte limit, so that `<base>` applies
/// to the whole document and `rdfa:copy` can replay it. Errors stop
/// processing. Earlier triples already accepted by the sink remain.
pub async fn read_xhtml<R, F, E>(source: R, config: &Config, mut sink: F) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    read(source, config, Host::Html, &mut sink).await
}

/// Read one XHTML+RDFa 1.1 document of the XHTML 1.1 family.
///
/// The document is held, within the byte limit, so that `<base>` applies
/// to the whole document. Errors stop processing. Earlier triples already
/// accepted by the sink remain.
pub async fn read_xhtml1<R, F, E>(source: R, config: &Config, mut sink: F) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    read(source, config, Host::Xhtml1, &mut sink).await
}

async fn read<R, F, E>(source: R, config: &Config, host: Host, sink: &mut F) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let bytes = read_bounded(source, config.max_bytes).await?;
    let based_config = based(config, xhtml_base(&bytes).as_deref(), config.max_bytes)?;
    run(
        bytes.as_slice(),
        &based_config,
        host,
        config.max_bytes,
        sink,
    )
    .await
}
