//! Documents and what each is read as, written as data: what both runtimes read a document as,
//! since both read it through this crate.

use souther_json_syntax::{DEEPEST, Event, Malformed};

/// The events a document is read as, written one per word, or where it stopped being one.
fn read(document: &[u8]) -> Result<String, usize> {
    said(document, |document, on| {
        souther_json_syntax::read(document, on)
    })
}

/// The events [`souther_json_syntax::read_at_any_depth`] reads a document as.
fn read_at_any_depth(document: &[u8]) -> Result<String, usize> {
    said(document, |document, on| {
        souther_json_syntax::read_at_any_depth(document, on)
    })
}

fn said<'a>(
    document: &'a [u8],
    reading: impl FnOnce(&'a [u8], &mut dyn FnMut(Event<'a>)) -> Result<(), Malformed>,
) -> Result<String, usize> {
    let mut said = Vec::new();
    reading(document, &mut |event| {
        said.push(match event {
            Event::Null => "null".to_string(),
            Event::Bool(truth) => truth.to_string(),
            Event::Number(written) => format!("#{}", String::from_utf8_lossy(written)),
            Event::String(text) => {
                format!("'{}'", String::from_utf8(text.bytes().collect()).unwrap())
            }
            Event::Key(text) => format!("{}:", String::from_utf8(text.bytes().collect()).unwrap()),
            Event::BeginArray => "[".to_string(),
            Event::EndArray => "]".to_string(),
            Event::BeginObject => "{".to_string(),
            Event::EndObject => "}".to_string(),
        })
    })
    .map_err(|Malformed { at }| at)?;
    Ok(said.join(" "))
}

/// Documents that are one, and what they say.
const READ: &[(&str, &str)] = &[
    ("null", "null"),
    (" \t\r\ntrue \n", "true"),
    ("false", "false"),
    ("0", "#0"),
    ("-0", "#-0"),
    ("12", "#12"),
    ("1.0", "#1.0"),
    ("1e0", "#1e0"),
    ("-1.25E+3", "#-1.25E+3"),
    ("9223372036854775808", "#9223372036854775808"),
    ("\"\"", "''"),
    ("\"a\\\"b\\\\c\\/d\"", "'a\"b\\c/d'"),
    ("\"\\b\\f\\n\\r\\t\"", "'\u{8}\u{c}\n\r\t'"),
    ("\"\\u00e9\\u3042\"", "'é\u{3042}'"),
    ("\"\\ud842\\udfb7\"", "'𠮷'"),
    ("\"𠮷￥\"", "'𠮷￥'"),
    ("[]", "[ ]"),
    ("[ 1 , [ ] , { } ]", "[ #1 [ ] { } ]"),
    ("{}", "{ }"),
    (
        "{\"a\":1,\"b\":{\"c\":[null]}}",
        "{ a: #1 b: { c: [ null ] } }",
    ),
    ("{\"a/b~c\":true}", "{ a/b~c: true }"),
    // One name in two objects is two members, and so is one name at two depths.
    ("[{\"a\":1},{\"a\":2}]", "[ { a: #1 } { a: #2 } ]"),
    ("{\"a\":{\"a\":1}}", "{ a: { a: #1 } }"),
    // Two names whose text differs are two members, however alike a reader may take them to be:
    // `é` written as one character and as `e` and a combining accent are one string in NFC, which
    // is the decoder's to ask.
    ("{\"\\u00e9\":1,\"e\\u0301\":2}", "{ é: #1 e\u{301}: #2 }"),
];

/// Documents that are not one, and the offset each stopped being one at.
const REFUSED: &[(&str, usize)] = &[
    ("", 0),
    ("   ", 3),
    ("nul", 3),
    ("nulls", 4),
    ("True", 0),
    ("01", 1),
    ("-", 1),
    ("1.", 2),
    (".5", 0),
    ("1e", 2),
    ("+1", 0),
    ("[1,]", 3),
    ("[1 2]", 3),
    ("{\"a\"}", 4),
    ("{\"a\":1,}", 7),
    ("{a:1}", 1),
    ("{\"a\":1", 6),
    ("[", 1),
    ("]", 0),
    ("1 2", 2),
    // A whole value followed by anything but whitespace is not one document, however whole the
    // first value was.
    ("1x", 1),
    ("{}x", 2),
    ("{\"a\":1}{\"b\":2}", 7),
    ("[] []", 3),
    ("\"open", 5),
    ("\"\\x\"", 2),
    ("\"\\u12\"", 3),
    // Half a surrogate pair spells no character.
    ("\"\\ud842\"", 7),
    ("\"\\udfb7\"", 1),
    ("\"\\ud842\\u0041\"", 9),
    // A control character written bare.
    ("\"a\nb\"", 2),
    ("\"\u{1}\"", 1),
    // A member named twice, refused where it is named the second time, and only once the object it
    // stands in closes.
    ("{\"a\":1,\"a\":2}", 7),
    ("{\"a\":1,\"b\":2,\"a\":3,\"b\":4}", 13),
    ("{\"b\":1,\"a\":2,\"b\":3,\"a\":4}", 13),
    // Named the same once its escapes are read.
    ("{\"a\":1,\"\\u0061\":2}", 7),
    ("{\"\\/\":1,\"/\":2}", 8),
    ("[{\"x\":{\"a\":1,\"a\":2}}]", 13),
];

#[test]
fn a_document_is_read_as_the_pieces_it_was_written_as() {
    for (document, said) in READ {
        assert_eq!(
            read(document.as_bytes()),
            Ok(said.to_string()),
            "{document}"
        );
    }
}

#[test]
fn a_document_that_is_not_one_says_where_it_stopped_being_one() {
    for (document, at) in REFUSED {
        assert_eq!(read(document.as_bytes()), Err(*at), "{document:?}");
    }
}

/// Bytes that are not UTF-8 are not text, escaped or not.
#[test]
fn bytes_that_are_not_utf_8_refuse_the_document() {
    assert_eq!(read(b"\"a\xffb\""), Err(2));
    assert_eq!(read(b"\"\xe3\x81\""), Err(1));
    assert_eq!(read(b"[\"ok\", \"\xc0\xaf\"]"), Err(8));
}

/// Nested as deep as a document may be is read; one deeper is refused where it opens.
///
/// Counted by what is open at once and not by how many containers a document holds.
#[test]
fn how_deep_a_document_may_be_is_how_many_containers_are_open_at_once() {
    let deepest = format!("{}{}", "[".repeat(DEEPEST), "]".repeat(DEEPEST));
    assert!(read(deepest.as_bytes()).is_ok());

    let deeper = format!("{}{}", "[".repeat(DEEPEST + 1), "]".repeat(DEEPEST + 1));
    assert_eq!(read(deeper.as_bytes()), Err(DEEPEST));

    let wide = format!("[{}]", vec!["[]"; DEEPEST * 2].join(","));
    assert!(read(wide.as_bytes()).is_ok());
}

/// A document read at any depth is read however deep it was written, and held to everything else
/// a document is held to.
#[test]
fn a_document_read_at_any_depth_is_held_to_all_but_the_depth() {
    let deeper = format!("{}{}", "[".repeat(DEEPEST + 1), "]".repeat(DEEPEST + 1));
    assert!(read_at_any_depth(deeper.as_bytes()).is_ok());

    for (document, at) in REFUSED {
        assert_eq!(
            read_at_any_depth(document.as_bytes()),
            Err(*at),
            "{document:?}"
        );
    }
    for (document, said) in READ {
        assert_eq!(
            read_at_any_depth(document.as_bytes()),
            Ok(said.to_string()),
            "{document}"
        );
    }
}

/// An object of many members, each named once, is read in time that does not grow with the square
/// of how many there are; one that names its last member as it named its first is refused there.
#[test]
fn many_members_are_held_to_naming_each_once() {
    let members = 20_000;
    let named: Vec<String> = (0..members).map(|i| format!("\"k{i}\":{i}")).collect();
    let object = format!("{{{}}}", named.join(","));
    assert!(read(object.as_bytes()).is_ok());

    let again = format!("{{{},\"k0\":0}}", named.join(","));
    assert_eq!(read(again.as_bytes()), Err(again.len() - 7));
}

#[test]
fn a_text_says_the_bytes_it_unescapes_to() {
    let mut read = None;
    souther_json_syntax::read(br#""a\u00e9\n""#, |event| read = Some(event)).unwrap();
    let Some(Event::String(text)) = read else {
        panic!("a string");
    };
    assert!(text.says("aé\n".as_bytes()));
    assert!(!text.says(b"a"));
    assert!(!text.says("aé\nx".as_bytes()));
    assert_eq!(text.written(), br"a\u00e9\n");
}

/// However the names of an object stand, a name written a second time is found, and the document
/// is refused where it was written the second time: names in order, in reverse, and interleaved,
/// with the name written again at every place.
#[test]
fn a_name_written_again_is_found_wherever_it_stands() {
    for count in 1..10usize {
        let orders: [Vec<usize>; 3] = [
            (0..count).collect(),
            (0..count).rev().collect(),
            (0..count)
                .step_by(2)
                .chain((1..count).step_by(2).rev())
                .collect(),
        ];
        for order in &orders {
            for again in 0..count {
                for place in 0..=count {
                    let mut names: Vec<String> = order.iter().map(|i| format!("n{i}")).collect();
                    names.insert(place, format!("n{again}"));
                    let members: Vec<String> =
                        names.iter().map(|name| format!("\"{name}\":0")).collect();
                    let object = format!("{{{}}}", members.join(","));
                    let first = names
                        .iter()
                        .position(|it| *it == format!("n{again}"))
                        .unwrap();
                    let second = names
                        .iter()
                        .skip(first + 1)
                        .position(|it| *it == format!("n{again}"))
                        .unwrap()
                        + first
                        + 1;
                    let at: usize = 1 + members[..second]
                        .iter()
                        .map(|it| it.len() + 1)
                        .sum::<usize>();
                    assert_eq!(read(object.as_bytes()), Err(at), "{object}");
                }
            }
        }
    }
}
