//! JSON as a run of bytes and nothing else: which of them make one document, and what each piece
//! of it is.
//!
//! Nothing here knows a Souther type, an arena or a runtime. What a document is read as — whether
//! `1.0` is an `Int`, which member a field is — is decided by whoever reads the events this answers,
//! and where what it reads is kept is theirs too. It takes a slice and answers events that borrow
//! from it, which is all either runtime has to hand it and all it hands back: the native runtime
//! builds its own nodes from the events, and the WebAssembly runtime its own cells.
//!
//! Whether the bytes are one document is answered by [`read`] and by nothing else. A reader of the
//! events is handed every one of them and is told the document is whole only once nothing but
//! whitespace follows it, so no reader can take the first value it built for the document: `1 2`
//! and `{}x` are refused however early a reader would have been content.
//!
//! What a document is, is RFC 8259, with two limits of Souther's own: how deep one may be nested
//! ([`DEEPEST`]), and that an object names each member once.
//!
//! - Text is UTF-8, and bytes that are not refuse the document. A string a reader is handed is text
//!   and never a run of bytes it has to check again.
//! - A character below U+0020 is written escaped inside a string, and one written bare refuses the
//!   document.
//! - A `\u` escape of half a surrogate pair is written with its other half straight after it, and one
//!   written alone refuses the document: it spells no character.
//! - A number is kept as it was written. `1`, `1.0` and `1e0` are three spellings, and which one a
//!   document chose is something a reader may want to know — the scale of a `Decimal` is exactly
//!   that — so nothing here reads a number as an amount.
//! - An object's members are answered in the order they were written. One that names a member twice
//!   refuses the document: a reader that took one of the two values would drop the other with
//!   nothing said, which a reader MUST NOT do (spec §decoder-role), and Raoh's reader of JSON
//!   refuses it as no document too. Two names are the same where the text they say is, escapes
//!   read: `"a"` and `"\u0061"` are one name. Whether two names are one value of a declared key
//!   type — in NFC, say — is the decoder's, and not asked here.

#![no_std]

extern crate alloc;

mod number;
mod pointer;

pub use number::{NotAnInt, integer};
pub use pointer::{reference_token, reference_token_length};

use alloc::vec::Vec;
use core::cmp::Ordering;

/// How deep one document may be nested, counting every array and object that is open at once.
///
/// A reader of the events walks into each level as it opens, and one that walks with a frame per
/// level — as a reader compiled per declaration does — is bounded by its stack. Past this the
/// document is refused as any other that is not one document is, so that how deep a document may
/// be is a number written down and not how much stack happened to be left.
pub const DEEPEST: usize = 200;

/// One piece of a document, in the order it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    Null,
    Bool(bool),
    /// The number as it was written: a minus, digits, a fraction, an exponent, whichever of those
    /// the document wrote.
    Number(&'a [u8]),
    /// A string standing as a value.
    String(Text<'a>),
    BeginArray,
    EndArray,
    BeginObject,
    /// A member's key. The member's value is the next value answered.
    Key(Text<'a>),
    EndObject,
}

/// Where a document stopped being one: the offset of the byte that could not be read as the next
/// piece, or the length of the document where it ended before it was whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed {
    pub at: usize,
}

/// A string's text as the document wrote it, between the quotes and with its escapes, already held
/// to be text: every escape is one JSON has, and what is not escaped is UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text<'a> {
    written: &'a [u8],
    /// Whether an escape was written, which the reader saw as it read the text.
    escaped: bool,
}

impl<'a> Text<'a> {
    /// The bytes between the quotes, escapes and all.
    pub fn written(&self) -> &'a [u8] {
        self.written
    }

    /// Whether an escape was written, so that what the text says is not what it wrote: where none
    /// was, [`Text::written`] is the UTF-8 the text says.
    pub fn escaped(&self) -> bool {
        self.escaped
    }

    /// The UTF-8 the text says, an escape read as the character it stands for.
    pub fn bytes(&self) -> Unescaped<'a> {
        Unescaped {
            written: self.written,
            at: 0,
            pending: [0; 4],
            from: 0,
            to: 0,
        }
    }

    /// Whether the text says exactly these bytes.
    pub fn says(&self, bytes: &[u8]) -> bool {
        let mut said = self.bytes();
        for &byte in bytes {
            if said.next() != Some(byte) {
                return false;
            }
        }
        said.next().is_none()
    }

    /// Whether two texts say the same, escapes read.
    fn says_what(&self, other: &Text) -> bool {
        if self.escaped || other.escaped {
            self.bytes().eq(other.bytes())
        } else {
            self.written == other.written
        }
    }

    /// The order of what two texts say, escapes read. Where neither wrote an escape, what each says
    /// is what it wrote.
    fn said_order(&self, other: &Text) -> Ordering {
        if self.escaped || other.escaped {
            self.bytes().cmp(other.bytes())
        } else {
            self.written.cmp(other.written)
        }
    }
}

/// The UTF-8 a [`Text`] says, one byte at a time.
#[derive(Debug, Clone)]
pub struct Unescaped<'a> {
    written: &'a [u8],
    at: usize,
    /// What an escape stood for and has not been answered yet: `pending[from..to]`.
    pending: [u8; 4],
    from: usize,
    to: usize,
}

impl Iterator for Unescaped<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        if self.from < self.to {
            self.from += 1;
            return Some(self.pending[self.from - 1]);
        }
        let byte = *self.written.get(self.at)?;
        self.at += 1;
        if byte != b'\\' {
            return Some(byte);
        }
        // The text was held to be well formed when it was read, so what follows a backslash is one
        // of the escapes below, and a `\u` of a high surrogate is followed by its low half.
        let escaped = self.written[self.at];
        self.at += 1;
        let plain = match escaped {
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => {
                let mut point = hex4(&self.written[self.at..]).expect("held to be four digits");
                self.at += 4;
                if (0xd800..0xdc00).contains(&point) {
                    let low = hex4(&self.written[self.at + 2..]).expect("held to be a low half");
                    self.at += 6;
                    point = 0x10000 + ((point - 0xd800) << 10) + (low - 0xdc00);
                }
                let character = char::from_u32(point).expect("held to be a character");
                let written = character.encode_utf8(&mut self.pending).len();
                self.from = 1;
                self.to = written;
                return Some(self.pending[0]);
            }
            // `"`, `\` and `/` stand for themselves.
            other => other,
        };
        Some(plain)
    }
}

/// Four hexadecimal digits as the number they write, or `None` where they are not four of them.
fn hex4(bytes: &[u8]) -> Option<u32> {
    let digits = bytes.get(..4)?;
    let mut value = 0;
    for &digit in digits {
        let nibble = match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'f' => digit - b'a' + 10,
            b'A'..=b'F' => digit - b'A' + 10,
            _ => return None,
        };
        value = (value << 4) | u32::from(nibble);
    }
    Some(value)
}

/// Where the first name that says what a name before it said was written, among an object's names
/// in the order they were written; nothing where each says something of its own.
///
/// A few names are compared each with those before it, which is fewer steps than putting them in
/// order and takes no room. More are sorted, so that two names that are one stand next to each
/// other: an object is as long as whoever wrote it wanted, and comparing each name with every other
/// costs the square of that. The sort is stable, so where two are one the later stands second.
fn named_again<'a>(names: &mut [Held<'a>], room: &mut Vec<Held<'a>>) -> Option<usize> {
    const FEW: usize = 16;
    if names.len() <= FEW {
        return (1..names.len()).find_map(|later| {
            let (name, at) = names[later].name();
            names[..later]
                .iter()
                .any(|earlier| earlier.name().0.says_what(name))
                .then_some(at)
        });
    }
    sort_names(names, room);
    names
        .windows(2)
        .filter(|pair| pair[0].name().0.says_what(pair[1].name().0))
        .map(|pair| pair[1].name().1)
        .min()
}

/// Names in the order of what they say, those that say the same in the order they were written.
///
/// Merged in runs that double, from the names into `room` and back: in time that grows as
/// `n log n` however the names stand, and a few lines that a WebAssembly module reading documents
/// carries instead of the library's sort. Stable, so of two names that say the same the one written
/// first stays first.
///
/// `room` is the reading's, and is what every object it sorts is merged through: taken once for the
/// longest, and not again for each, which a WebAssembly runtime that takes nothing back would keep
/// for the length of the call.
fn sort_names<'a>(names: &mut [Held<'a>], room: &mut Vec<Held<'a>>) {
    let length = names.len();
    if length < 2 {
        return;
    }
    room.clear();
    room.extend_from_slice(names);
    let room = room.as_mut_slice();
    let mut width = 1;
    let mut in_room = false;
    while width < length {
        if in_room {
            merged(room, names, width);
        } else {
            merged(names, room, width);
        }
        in_room = !in_room;
        width *= 2;
    }
    if in_room {
        names.copy_from_slice(room);
    }
}

/// Each two neighbouring runs of `from` that are `width` long, sorted, merged into one in `to`.
fn merged<'a>(from: &[Held<'a>], to: &mut [Held<'a>], width: usize) {
    let length = from.len();
    let mut start = 0;
    while start < length {
        let middle = length.min(start + width);
        let end = length.min(start + 2 * width);
        let (mut left, mut right) = (start, middle);
        for slot in &mut to[start..end] {
            let take_left = right == end
                || (left < middle
                    && from[right].name().0.said_order(from[left].name().0) != Ordering::Less);
            if take_left {
                *slot = from[left];
                left += 1;
            } else {
                *slot = from[right];
                right += 1;
            }
        }
        start = end;
    }
}

/// What the reader is ready to read next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// A value. `closes` is whether the array it would stand in may close here instead, which it
    /// may straight after it opened.
    Value { closes: bool },
    /// A member's key, or the object closing where `closes` says it may.
    Key { closes: bool },
    /// What follows a value: a comma or a close inside a container, the end at the top.
    After,
    /// Nothing: the document was answered whole, or refused.
    Done,
}

/// Reads `bytes` as one document, handing `on` every event it is written as, in order, and answers
/// whether the bytes were one: `Ok` only once the last value is whole and nothing but whitespace
/// follows it.
///
/// Where the bytes stop being a document, `on` has been handed the events before that point and
/// the answer says where. What `on` built from them is not a document, and nothing here lets it be
/// taken for one: the one way to learn a document is whole is this answering `Ok`.
pub fn read<'a>(bytes: &'a [u8], mut on: impl FnMut(Event<'a>)) -> Result<(), Malformed> {
    read_within(bytes, DEEPEST, &mut on)
}

/// Reads `bytes` as [`read`] does, nested as deep as it was written.
///
/// For a document its reader wrote itself, from a value it walked to that depth to write: whatever
/// bounded the walk bounded the writing, and [`DEEPEST`] is a limit on what a stranger may hand in.
/// Everything else a document is held to, it is held to here.
pub fn read_at_any_depth<'a>(
    bytes: &'a [u8],
    mut on: impl FnMut(Event<'a>),
) -> Result<(), Malformed> {
    read_within(bytes, usize::MAX, &mut on)
}

/// The reading itself, written once for every reader: what it hands the events to is one argument
/// and not a type it is built again for, since a runtime reads documents for several reasons and
/// carries what it is built as once.
fn read_within<'a>(
    bytes: &'a [u8],
    deepest: usize,
    on: &mut dyn FnMut(Event<'a>),
) -> Result<(), Malformed> {
    let mut parser = Parser::new(bytes, deepest);
    while let Some(event) = parser.step() {
        on(event?);
    }
    Ok(())
}

/// Where a reading of one document stands. Driven only by [`read`], which is what holds every
/// reader to reading a document to its end.
#[derive(Debug, Clone)]
struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    next: Next,
    /// The open containers, and the names each open object has written so far after it: an
    /// object's names stand between it and the next container opened inside it, which is closed,
    /// and what was held above it given back, before the object writes another.
    held: Stack<'a>,
    /// Where in `held` the innermost open container is, or nothing at the top.
    innermost: Option<usize>,
    /// How many containers are open.
    depth: usize,
    /// What an object's names are sorted through, kept for the length of the reading.
    room: Vec<Held<'a>>,
    deepest: usize,
}

/// What a reading holds while containers are open.
#[derive(Debug, Clone, Copy)]
enum Held<'a> {
    /// A container that is open, and where the one it stands in is held.
    Open { object: bool, outer: Option<usize> },
    /// A name an open object wrote, and where it was written.
    Name(Text<'a>, usize),
}

impl<'a> Held<'a> {
    /// The name and where it was written; nothing for a container, which never stands among the
    /// names of an object.
    fn name(&self) -> (&Text<'a>, usize) {
        match self {
            Held::Name(text, at) => (text, *at),
            Held::Open { .. } => (&NO_NAME, 0),
        }
    }
}

/// What a reading holds, kept beside the reading itself while it is little, as a document's is
/// while it is shallow and its objects are small: taking room for it from the allocator cost a
/// short document as long again as reading it.
///
/// Where it is held is a case of its own, and how many it holds is counted only where they are.
/// It once said both with a count beside a vector, and read which one held from whether the vector
/// was empty: a stack that had outgrown its own room and was emptied read as holding again what
/// its own room had held before. Once it has outgrown that room it stays where it went.
#[derive(Debug, Clone)]
#[allow(
    clippy::large_enum_variant,
    reason = "the room beside the reading is the point: boxed, it is room from the allocator again"
)]
enum Stack<'a> {
    /// As many as `length` of `near`, while they fit there.
    Near {
        near: [Held<'a>; NEAR],
        length: usize,
    },
    /// Everything held, once there was more than `near` holds.
    Far(Vec<Held<'a>>),
}

const NEAR: usize = 32;

impl<'a> Stack<'a> {
    fn new() -> Self {
        Stack::Near {
            near: [Held::Name(NO_NAME, 0); NEAR],
            length: 0,
        }
    }

    fn push(&mut self, held: Held<'a>) {
        match self {
            Stack::Near { near, length } if *length < NEAR => {
                near[*length] = held;
                *length += 1;
            }
            Stack::Near { near, .. } => {
                let mut far = Vec::with_capacity(2 * NEAR);
                far.extend_from_slice(near);
                far.push(held);
                *self = Stack::Far(far);
            }
            Stack::Far(far) => far.push(held),
        }
    }

    fn len(&self) -> usize {
        self.as_slice().len()
    }

    fn truncate(&mut self, to: usize) {
        match self {
            Stack::Near { length, .. } => *length = (*length).min(to),
            Stack::Far(far) => far.truncate(to),
        }
    }

    fn as_slice(&self) -> &[Held<'a>] {
        match self {
            Stack::Near { near, length } => &near[..*length],
            Stack::Far(far) => far,
        }
    }

    fn as_mut_slice(&mut self) -> &mut [Held<'a>] {
        match self {
            Stack::Near { near, length } => &mut near[..*length],
            Stack::Far(far) => far,
        }
    }
}

const NO_NAME: Text<'static> = Text {
    written: &[],
    escaped: false,
};

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8], deepest: usize) -> Self {
        Parser {
            bytes,
            at: 0,
            next: Next::Value { closes: false },
            held: Stack::new(),
            innermost: None,
            depth: 0,
            room: Vec::new(),
            deepest,
        }
    }

    fn malformed(&mut self, at: usize) -> Malformed {
        self.next = Next::Done;
        Malformed { at }
    }

    fn spaces(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.bytes.get(self.at) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// Where the reader goes once a value is whole.
    fn after_a_value(&mut self) {
        self.next = Next::After;
    }

    fn open(&mut self, object: bool) -> Result<(), Malformed> {
        if self.depth == self.deepest {
            return Err(Malformed { at: self.at });
        }
        self.held.push(Held::Open {
            object,
            outer: self.innermost,
        });
        self.innermost = Some(self.held.len() - 1);
        self.depth += 1;
        self.at += 1;
        self.next = if object {
            Next::Key { closes: true }
        } else {
            Next::Value { closes: true }
        };
        Ok(())
    }

    /// Closes the innermost container, which is an object where `object` says so: where that object
    /// named a member twice, the document is refused at the second time.
    fn close(&mut self, object: bool) -> Result<(), Malformed> {
        let Some(container) = self.innermost else {
            return Err(Malformed { at: self.at });
        };
        if let Held::Open { outer, .. } = self.held.as_slice()[container] {
            self.innermost = outer;
        }
        self.depth -= 1;
        if object
            && let Some(at) = named_again(
                &mut self.held.as_mut_slice()[container + 1..],
                &mut self.room,
            )
        {
            return Err(Malformed { at });
        }
        self.held.truncate(container);
        self.at += 1;
        self.after_a_value();
        Ok(())
    }

    fn value(&mut self) -> Result<Event<'a>, Malformed> {
        let start = self.at;
        match self.peek() {
            Some(b'n') => self.keyword(b"null", Event::Null),
            Some(b't') => self.keyword(b"true", Event::Bool(true)),
            Some(b'f') => self.keyword(b"false", Event::Bool(false)),
            Some(b'"') => {
                let text = self.string()?;
                self.after_a_value();
                Ok(Event::String(text))
            }
            Some(b'[') => {
                self.open(false)?;
                Ok(Event::BeginArray)
            }
            Some(b'{') => {
                self.open(true)?;
                Ok(Event::BeginObject)
            }
            Some(b'-' | b'0'..=b'9') => {
                self.number()?;
                self.after_a_value();
                Ok(Event::Number(&self.bytes[start..self.at]))
            }
            _ => Err(Malformed { at: start }),
        }
    }

    fn keyword(&mut self, word: &[u8], event: Event<'a>) -> Result<Event<'a>, Malformed> {
        for &expected in word {
            if self.peek() != Some(expected) {
                return Err(Malformed { at: self.at });
            }
            self.at += 1;
        }
        self.after_a_value();
        Ok(event)
    }

    /// `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`. What stands after it is the next
    /// piece's to be, so `01` is a `0` followed by something that is not a comma.
    fn number(&mut self) -> Result<(), Malformed> {
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits()?,
            _ => return Err(Malformed { at: self.at }),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            self.digits()?;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.at += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.at += 1;
            }
            self.digits()?;
        }
        Ok(())
    }

    fn digits(&mut self) -> Result<(), Malformed> {
        let start = self.at;
        while let Some(b'0'..=b'9') = self.peek() {
            self.at += 1;
        }
        if self.at == start {
            return Err(Malformed { at: self.at });
        }
        Ok(())
    }

    /// A string, from its opening quote to past its closing one.
    fn string(&mut self) -> Result<Text<'a>, Malformed> {
        self.at += 1;
        let start = self.at;
        let mut escaped = false;
        loop {
            let Some(byte) = self.peek() else {
                return Err(Malformed { at: self.at });
            };
            match byte {
                b'"' => break,
                b'\\' => {
                    escaped = true;
                    self.escape()?;
                }
                0x00..=0x1f => return Err(Malformed { at: self.at }),
                _ => self.at += 1,
            }
        }
        let written = &self.bytes[start..self.at];
        // Everything an escape wrote is ASCII, so whether the run is UTF-8 is whether what was
        // written bare is.
        if let Err(error) = core::str::from_utf8(written) {
            return Err(Malformed {
                at: start + error.valid_up_to(),
            });
        }
        self.at += 1;
        Ok(Text { written, escaped })
    }

    fn escape(&mut self) -> Result<(), Malformed> {
        let backslash = self.at;
        self.at += 1;
        match self.peek() {
            Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                self.at += 1;
                Ok(())
            }
            Some(b'u') => {
                self.at += 1;
                let point = self.hex4()?;
                if (0xd800..0xdc00).contains(&point) {
                    if self.bytes.get(self.at..self.at + 2) != Some(b"\\u") {
                        return Err(Malformed { at: self.at });
                    }
                    self.at += 2;
                    let low_at = self.at;
                    let low = self.hex4()?;
                    if !(0xdc00..0xe000).contains(&low) {
                        return Err(Malformed { at: low_at });
                    }
                } else if (0xdc00..0xe000).contains(&point) {
                    return Err(Malformed { at: backslash });
                }
                Ok(())
            }
            _ => Err(Malformed { at: self.at }),
        }
    }

    fn hex4(&mut self) -> Result<u32, Malformed> {
        let at = self.at;
        let point = hex4(&self.bytes[at..]).ok_or(Malformed { at })?;
        self.at += 4;
        Ok(point)
    }

    fn step(&mut self) -> Option<Result<Event<'a>, Malformed>> {
        self.spaces();
        let answer = match self.next {
            Next::Done => return None,
            Next::Value { closes } => {
                if closes && self.peek() == Some(b']') {
                    self.close(false).map(|()| Event::EndArray)
                } else {
                    self.value()
                }
            }
            Next::Key { closes } => match self.peek() {
                Some(b'}') if closes => self.close(true).map(|()| Event::EndObject),
                Some(b'"') => {
                    let at = self.at;
                    self.string().and_then(|key| {
                        self.held.push(Held::Name(key, at));
                        self.spaces();
                        if self.peek() != Some(b':') {
                            return Err(Malformed { at: self.at });
                        }
                        self.at += 1;
                        self.next = Next::Value { closes: false };
                        Ok(Event::Key(key))
                    })
                }
                _ => Err(Malformed { at: self.at }),
            },
            Next::After => {
                let Some(innermost) = self.innermost else {
                    return if self.at == self.bytes.len() {
                        self.next = Next::Done;
                        None
                    } else {
                        Some(Err(self.malformed(self.at)))
                    };
                };
                let object = matches!(
                    self.held.as_slice()[innermost],
                    Held::Open { object: true, .. }
                );
                match (self.peek(), object) {
                    (Some(b','), _) => {
                        self.at += 1;
                        self.next = if object {
                            Next::Key { closes: false }
                        } else {
                            Next::Value { closes: false }
                        };
                        return self.step();
                    }
                    (Some(b']'), false) => self.close(false).map(|()| Event::EndArray),
                    (Some(b'}'), true) => self.close(true).map(|()| Event::EndObject),
                    _ => Err(Malformed { at: self.at }),
                }
            }
        };
        match answer {
            Ok(event) => Some(Ok(event)),
            Err(malformed) => Some(Err(self.malformed(malformed.at))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(at: usize) -> Held<'static> {
        Held::Name(NO_NAME, at)
    }

    fn places(stack: &Stack) -> Vec<usize> {
        stack.as_slice().iter().map(|held| held.name().1).collect()
    }

    /// Emptied after it outgrew its own room, a stack holds nothing, and holds after that only what
    /// is pushed again: it does not read what its own room held before as held again.
    #[test]
    fn a_stack_holds_what_was_pushed_and_not_given_back_wherever_it_is_held() {
        for pushed in [NEAR, NEAR + 1] {
            let mut stack = Stack::new();
            for at in 0..pushed {
                stack.push(named(at));
            }
            assert_eq!(stack.len(), pushed);

            stack.truncate(2);
            assert_eq!(places(&stack), [0, 1], "after {pushed}");
            stack.truncate(0);
            assert_eq!(stack.len(), 0, "after {pushed}");

            stack.push(named(100));
            assert_eq!(places(&stack), [100], "after {pushed}");
        }
    }
}
