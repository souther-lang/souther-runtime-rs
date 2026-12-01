//! A step of a JSON Pointer.
//!
//! A decoder says where in a document it found something as a JSON Pointer (spec §decoder-error),
//! and each step of one — a field, an element's index, a map's key, a tag — is a reference token as
//! RFC 6901 writes one: `~` written `~0` and `/` written `~1`, so that the member `a/b` and the
//! member `b` of `a` are two paths. How a runtime holds a path and where it writes one are its own;
//! how a step is spelled is this.

/// The bytes `step` is written as in a pointer, after the `/` that starts it.
pub fn reference_token(step: &[u8]) -> impl Iterator<Item = u8> + '_ {
    step.iter().flat_map(|&byte| {
        let (first, second) = match byte {
            b'~' => (b'~', Some(b'0')),
            b'/' => (b'~', Some(b'1')),
            other => (other, None),
        };
        core::iter::once(first).chain(second)
    })
}

/// How many bytes [`reference_token`] writes `step` as, for a writer that takes its room first.
pub fn reference_token_length(step: &[u8]) -> usize {
    step.len()
        + step
            .iter()
            .filter(|&&byte| byte == b'~' || byte == b'/')
            .count()
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn a_tilde_and_a_slash_are_escaped_and_nothing_else_is() {
        for (step, written) in [
            ("", ""),
            ("name", "name"),
            ("a/b", "a~1b"),
            ("~", "~0"),
            ("~1", "~01"),
            ("/~/", "~1~0~1"),
            ("日本", "日本"),
        ] {
            let token: Vec<u8> = reference_token(step.as_bytes()).collect();
            assert_eq!(token, written.as_bytes(), "{step}");
            assert_eq!(
                reference_token_length(step.as_bytes()),
                written.len(),
                "{step}"
            );
        }
    }
}
