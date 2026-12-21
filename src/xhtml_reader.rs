//! XHTML+RDFa 1.1 and the XML serialization of HTML+RDFa 1.1.

use std::io::Cursor;

use rdf_structural_model::Triple;
use tokio::io::{AsyncRead, AsyncReadExt, Chain, Take};

use crate::budget::RETAINED_TEXT;
use crate::copy::PatternCopier;
use crate::document::based;
use crate::extraction::Extraction;
use crate::head::Head;
use crate::host::Host;
use crate::xml_reader::XmlEvents;
use crate::{Config, Error, ReaderBuffers};

/// The read-ahead head followed by the rest of the same source.
type Resumed<R> = Chain<Cursor<Vec<u8>>, Take<R>>;

/// Where an XHTML document's extraction stands.
enum Phase<R> {
    /// The head has not been read yet.
    Head {
        source: R,
        config: Box<Config>,
        buffers: Box<ReaderBuffers>,
    },
    /// Statements are being pulled.
    Body(Box<Extraction<XmlEvents<Resumed<R>>>>),
    /// The document failed before extraction began.
    Failed,
}

/// Pulls statements from one document of an XHTML host language.
struct XhtmlDocument<R> {
    host: Host,
    phase: Phase<R>,
}

impl<R: AsyncRead + Unpin> XhtmlDocument<R> {
    fn new(source: R, config: &Config, host: Host, buffers: ReaderBuffers) -> Self {
        Self {
            host,
            phase: Phase::Head {
                source,
                config: Box::new(config.clone()),
                buffers: Box::new(buffers),
            },
        }
    }

    async fn next(&mut self) -> Result<Option<Triple>, Error> {
        if matches!(self.phase, Phase::Head { .. }) {
            let Phase::Head {
                source,
                config,
                buffers,
            } = std::mem::replace(&mut self.phase, Phase::Failed)
            else {
                unreachable!("phase checked above");
            };
            self.phase = Phase::Body(Box::new(self.begin(source, &config, *buffers).await?));
        }
        match &mut self.phase {
            Phase::Body(extraction) => extraction.next().await,
            Phase::Head { .. } | Phase::Failed => Ok(None),
        }
    }

    /// Read the head ahead, then resume the same source from its start.
    async fn begin(
        &self,
        source: R,
        config: &Config,
        mut buffers: ReaderBuffers,
    ) -> Result<Extraction<XmlEvents<Resumed<R>>>, Error> {
        let limit = config.max_bytes.get() as u64;
        let head = Head::read(
            source.take(limit.saturating_add(1)),
            config.memory,
            &mut buffers,
        )
        .await;
        let based_config = based(config, head.base.as_deref(), config.max_bytes)?;
        let resumed = Cursor::new(head.bytes).chain(head.rest);
        let out = std::mem::take(&mut buffers.out);
        let events = XmlEvents::new(resumed, based_config, self.host, buffers);
        let copier = self
            .host
            .copies_properties()
            .then(|| PatternCopier::new(config.max_bytes.get()));
        Ok(Extraction::new(events, copier, out))
    }

    fn into_buffers(self) -> ReaderBuffers {
        match self.phase {
            Phase::Head { buffers, .. } => *buffers,
            Phase::Body(extraction) => {
                let (events, out) = extraction.into_parts();
                let (resumed, mut buffers) = events.into_parts();
                let mut head = resumed.into_inner().0.into_inner();
                head.clear();
                head.shrink_to(RETAINED_TEXT);
                buffers.xml.head = head;
                buffers.out = out;
                buffers
            }
            Phase::Failed => ReaderBuffers::new(),
        }
    }
}

/// Pulls statements from one XML-serialized HTML+RDFa 1.1 (XHTML5) document.
///
/// The document head is read ahead, within the byte limit, so that its
/// `<base>` applies to the whole document. A `<base>` outside the head is
/// not honoured. `rdfa:copy` statements and pattern statements are held
/// back until the document ends. An error ends the document.
pub struct XhtmlReader<R> {
    document: XhtmlDocument<R>,
}

impl<R: AsyncRead + Unpin> XhtmlReader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        Self::with_buffers(source, config, ReaderBuffers::new())
    }

    /// As [`XhtmlReader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, buffers: ReaderBuffers) -> Self {
        Self {
            document: XhtmlDocument::new(source, config, Host::Html, buffers),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        self.document.into_buffers()
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        self.document.next().await
    }
}

/// Pulls statements from one XHTML+RDFa 1.1 document of the XHTML 1.1 family.
///
/// The document head is read ahead, within the byte limit, so that its
/// `<base>` applies to the whole document. An error ends the document.
pub struct Xhtml1Reader<R> {
    document: XhtmlDocument<R>,
}

impl<R: AsyncRead + Unpin> Xhtml1Reader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        Self::with_buffers(source, config, ReaderBuffers::new())
    }

    /// As [`Xhtml1Reader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, buffers: ReaderBuffers) -> Self {
        Self {
            document: XhtmlDocument::new(source, config, Host::Xhtml1, buffers),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        self.document.into_buffers()
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        self.document.next().await
    }
}
