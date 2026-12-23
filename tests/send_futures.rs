//! The readers run on a work-stealing executor: their futures are `Send`
//! whenever the source is.

use rdf_rdfa_codec::{HtmlReader, Xhtml1Reader, XhtmlReader, XmlReader};
use tokio::io::AsyncRead;

fn assert_send<T: Send>(_: T) {}

fn futures<R: AsyncRead + Unpin + Send>(
    mut xml: XmlReader<R>,
    mut html: HtmlReader<R>,
    mut xhtml: XhtmlReader<R>,
    mut xhtml1: Xhtml1Reader<R>,
) {
    assert_send(xml.next());
    assert_send(html.next());
    assert_send(xhtml.next());
    assert_send(xhtml1.next());
}

type Source = &'static [u8];

#[test]
fn reading_is_send() {
    let _: fn(XmlReader<Source>, HtmlReader<Source>, XhtmlReader<Source>, Xhtml1Reader<Source>) =
        futures;
}
