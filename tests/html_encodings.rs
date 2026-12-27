//! HTML pages in every encoding, found as the HTML standard says.

mod html_pages;
mod readers;

use encoding_rs::Encoding;
use html_pages::{Page, encode, given, malformed, page, utf16};
use rdf_rdfa_codec::{EncodingError, Error, HtmlReader};
use readers::config;

/// Such pages lost their characters without an error.
#[tokio::test]
async fn the_page_names_its_encoding() {
    let content = "http-equiv=content-type content";
    for (name, head, encoding) in [
        (
            "iso-8859-1",
            "<meta charset=iso-8859-1>".to_owned(),
            "windows-1252",
        ),
        (
            "ISO-8859-1",
            "<META\nCharset = 'ISO-8859-1' />".to_owned(),
            "windows-1252",
        ),
        (
            "us-ascii",
            "<meta/charset=\"us-ascii\">".to_owned(),
            "windows-1252",
        ),
        (
            "windows-1252",
            format!("<meta {content}='text/html; charset=windows-1252'>"),
            "windows-1252",
        ),
        (
            "latin1",
            format!(
                "<meta content='a charset b; CHARSET = \"latin1\"' {}>",
                "http-equiv='Content-Type'"
            ),
            "windows-1252",
        ),
        ("utf-8", "<meta charset=utf-8>".to_owned(), "UTF-8"),
        // It could not have been read in UTF-16.
        ("UTF-16", "<meta charset=UTF-16>".to_owned(), "UTF-8"),
        (
            "windows-1252",
            "<?xml version='1.0' encoding=\"windows-1252\"?>".to_owned(),
            "windows-1252",
        ),
    ] {
        let mut page = page(&head, "caf\u{E9} \u{20AC} \u{201C}a\u{201D}");
        if head.starts_with("<?xml") {
            // It counts only as the first bytes.
            page = page.replacen("<!DOCTYPE html>", "", 1);
        }
        let bytes = encode(if encoding == "UTF-8" { "utf-8" } else { name }, &page);
        Page::read(&bytes, &config("e")).await.check(
            "caf\u{E9} \u{20AC} \u{201C}a\u{201D}",
            encoding,
            Some(name),
        );
    }
    for (name, text) in [
        ("Shift_JIS", "日本語ソ能"),
        ("EUC-JP", "日本語"),
        ("gb18030", "中文"),
        ("euc-kr", "한국어"),
        ("big5", "中文"),
        ("koi8-r", "Привет"),
        ("windows-1251", "Привет"),
        ("iso-8859-15", "10 €"),
    ] {
        let page = page(
            &format!("<title>{text}</title><meta charset={name}>"),
            &text.repeat(1500),
        );
        let expected = Encoding::for_label(name.as_bytes()).unwrap().name();
        Page::read(&encode(name, &page), &config("e")).await.check(
            &text.repeat(1500),
            expected,
            Some(name),
        );
    }
}

#[tokio::test]
async fn a_mark_outranks_the_caller_and_the_caller_the_page() {
    let text = "a\u{E9}€日";
    let html = page("<meta charset=koi8-r>", text);
    let marked = format!("\u{FEFF}{html}");
    for config in [
        config("e"),
        given("utf-8"),
        given("windows-1252"),
        given("utf-16"),
    ] {
        for (bytes, encoding) in [
            (marked.clone().into_bytes(), "UTF-8"),
            (utf16(&marked, u16::to_be_bytes), "UTF-16BE"),
            (utf16(&marked, u16::to_le_bytes), "UTF-16LE"),
        ] {
            Page::read(&bytes, &config)
                .await
                .check(text, encoding, Some("koi8-r"));
        }
    }
    Page::read(html.as_bytes(), &given("utf-8"))
        .await
        .check(text, "UTF-8", Some("koi8-r"));
    let bytes = utf16(&html, u16::to_le_bytes);
    for name in ["utf-16", "utf-16le"] {
        Page::read(&bytes, &given(name))
            .await
            .check(text, "UTF-16LE", Some("koi8-r"));
    }
    // The names of the caller mean what they mean in HTML too.
    let html = page("", "10 €");
    for (name, encoding) in [
        ("iso-8859-1", "windows-1252"),
        ("us-ascii", "windows-1252"),
        ("iso-8859-9", "windows-1254"),
        ("iso-8859-11", "windows-874"),
    ] {
        Page::read(&encode(encoding, &html), &given(name))
            .await
            .check("10 €", encoding, None);
    }
}

#[tokio::test]
async fn a_page_that_names_nothing_is_in_utf8() {
    let content = "<meta content='text/html; charset=koi8-r'>";
    for head in [
        "",
        "<!-- <meta charset=koi8-r> -->",
        "<!--><title><meta charset></title>",
        "<a title='<meta charset=koi8-r>'>",
        "<metadata charset=koi8-r>",
        "<meta name=charset content=koi8-r>",
        "</p <meta charset=koi8-r>",
        "<!x <meta charset=koi8-r>",
        // Not without `http-equiv`.
        content,
        "<?xml version='1.0' encoding='koi8-r'?>",
        "<meta http-equiv=refresh content='text/html; charset=koi8-r'>",
        "<meta http-equiv=content-type content='text/html; charset=\"koi8-r'>",
    ] {
        let html = page(head, "\u{E9}");
        Page::read(html.as_bytes(), &config("e"))
            .await
            .check("\u{E9}", "UTF-8", None);
    }
}

/// The next `<meta>` counts then. If none does, the first name is told.
#[tokio::test]
async fn a_name_that_nobody_knows_is_passed_over() {
    let both = "<meta charset=x-one><meta charset=x-two>";
    let html = page(both, "\u{E9}");
    Page::read(html.as_bytes(), &config("e"))
        .await
        .check("\u{E9}", "UTF-8", Some("x-one"));
    let html = page(&format!("{both}<meta charset=windows-1252>"), "\u{E9}");
    let bytes = encode("windows-1252", &html);
    Page::read(&bytes, &config("e"))
        .await
        .check("\u{E9}", "windows-1252", Some("windows-1252"));
}

/// The standard knows it, but it cannot be read.
#[tokio::test]
async fn an_encoding_that_cannot_be_read_is_refused() {
    let html = page("<meta charset=ISO-2022-JP>", "a");
    let page = Page::read(html.as_bytes(), &config("e")).await;
    let name = "ISO-2022-JP".into();
    let error = Error::Encoding(EncodingError::Unsupported { name });
    assert_eq!(page.failure, Some((format!("{error:?}"), 0)));
    assert_eq!(
        (page.encoding, page.declared.as_deref()),
        (None, Some("ISO-2022-JP"))
    );
    let page = Page::read(html.as_bytes(), &given("utf-8")).await;
    page.check("a", "UTF-8", Some("ISO-2022-JP"));
}

#[tokio::test]
async fn wrong_bytes_are_an_error_with_its_place() {
    let long = "x\n".repeat(6000);
    for (name, wrong, encoding) in [
        ("", &b"\xE9 b"[..], "UTF-8"),
        ("windows-1252", b"\xE9 b", "UTF-8"),
        ("windows-1252", b"\xE4\xB8", "UTF-8"),
        ("", b"\xED\xA0\x80", "UTF-8"),
        ("shift_jis", b"\x81 b", "Shift_JIS"),
        ("shift_jis", b"\x81", "Shift_JIS"),
    ] {
        for before in ["", "a\n b", &long] {
            // The caller says UTF-8, though the page says something else.
            let config = if name == "windows-1252" {
                given("utf-8")
            } else {
                config("e")
            };
            let head = if name.is_empty() {
                String::new()
            } else {
                format!("<meta charset={name}>")
            };
            let start = page(&head, "good") + "<p property='dc:title'>";
            let bytes = [start.as_bytes(), before.as_bytes(), wrong].concat();
            let page = Page::read(&bytes, &config).await;
            let text = format!("{start}{before}");
            let line = 1 + text.matches('\n').count() as u64;
            let (error, _) = page.failure.unwrap();
            assert_eq!(error, malformed(encoding, text.len(), line), "{name}");
            assert_eq!(page.texts, ["good"]);
            assert_eq!(page.encoding, Some(encoding));
            assert_eq!(
                page.declared.as_deref(),
                Some(name).filter(|name| !name.is_empty())
            );
        }
    }
    let html = utf16("\u{FEFF}<p>a", u16::to_le_bytes);
    let page = Page::read(&[&html[..], b"\x00\xD8a\0"].concat(), &config("e")).await;
    assert_eq!(
        page.failure.unwrap().0,
        malformed("UTF-16LE", html.len(), 1)
    );
}

/// The place of every tag is that in the bytes of the page.
#[tokio::test]
async fn places_count_the_bytes_of_the_page() {
    let text = "日本語 \u{1F600}\r\n".repeat(700);
    let html = page("<meta charset=utf-8>", &text)
        + "<p property='dc:title' inlist datatype='x' resource='http://[' about='http://['>";
    let html = html + &"<b>".repeat(100);
    let utf8 = Page::read(html.as_bytes(), &config("e"))
        .await
        .failure
        .unwrap();
    let at = usize::try_from(utf8.1).unwrap();
    assert!(html[at..].starts_with('<'));
    let marked = format!("\u{FEFF}{html}");
    let page = Page::read(&utf16(&marked, u16::to_be_bytes), &config("e")).await;
    let expected = 2 + utf16(&html[..at], u16::to_be_bytes).len() as u64;
    assert_eq!(page.failure.unwrap(), (utf8.0, expected));
}

/// U+FFFD in the page is a character as any other.
#[tokio::test]
async fn a_replacement_character_of_the_page_is_read() {
    let html = page("", "\u{FFFD}&#xFFFD;&#0;");
    let page = Page::read(html.as_bytes(), &config("e")).await;
    page.check("\u{FFFD}\u{FFFD}\u{FFFD}", "UTF-8", None);
}

#[tokio::test]
async fn decoded_text_is_what_it_is() {
    let html = page("<meta charset=windows-1252>", "\u{E9}€");
    for config in [config("e"), given("koi8-r")] {
        let page = Page::of(HtmlReader::from_text(&html, &config)).await;
        page.check("\u{E9}€", "UTF-8", Some("windows-1252"));
    }
}
