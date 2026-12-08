//! Pure helpers for bracket matching: which bracket the caret touches and where the bracket
//! that balances it is. Works on byte iterators so the editor rope is scanned without a copy.

/// How far from the caret the partner is looked for; keeps a caret move cheap in huge files.
pub const MAX_SCAN_BYTES: usize = 512 * 1024;

const PAIRS: [(u8, u8); 3] = [(b'(', b')'), (b'[', b']'), (b'{', b'}')];

/// The opening and closing byte of the pair `byte` belongs to, and whether it opens it.
fn pair_of(byte: u8) -> Option<(u8, u8, bool)> {
    PAIRS.iter().find_map(|&(open, close)| {
        (byte == open)
            .then_some((open, close, true))
            .or((byte == close).then_some((open, close, false)))
    })
}

/// Whether `byte` is a bracket and the partner lies after it (an opening bracket).
pub fn bracket_direction(byte: u8) -> Option<bool> {
    pair_of(byte).map(|(_, _, opens)| opens)
}

/// Distance to the bracket that balances `bracket`. `away` yields the bytes next to it in
/// the search direction (after an opening bracket, before a closing one); the partner is
/// the `n`-th of them for a result `Some(n)`. Brackets are ASCII, so UTF-8 continuation
/// bytes never match by accident.
pub fn find_partner(bracket: u8, away: impl Iterator<Item = u8>) -> Option<usize> {
    let (open, close, opens) = pair_of(bracket)?;
    let (same, partner) = if opens { (open, close) } else { (close, open) };
    let mut depth = 0usize;
    for (index, byte) in away.take(MAX_SCAN_BYTES).enumerate() {
        if byte == same {
            depth += 1;
        } else if byte == partner {
            if depth == 0 {
                return Some(index);
            }
            depth -= 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forward(text: &str, at: usize) -> Option<usize> {
        let bytes = text.as_bytes();
        find_partner(bytes[at], bytes[at + 1..].iter().copied()).map(|n| at + 1 + n)
    }

    fn backward(text: &str, at: usize) -> Option<usize> {
        let bytes = text.as_bytes();
        find_partner(bytes[at], bytes[..at].iter().rev().copied()).map(|n| at - 1 - n)
    }

    #[test]
    fn opening_bracket_finds_its_closing_one() {
        assert_eq!(forward("f(a, (b), c)", 1), Some(11));
        assert_eq!(forward("{ [ ] }", 0), Some(6));
    }

    #[test]
    fn closing_bracket_finds_its_opening_one() {
        assert_eq!(backward("f(a, (b), c)", 11), Some(1));
        assert_eq!(backward("f(a, (b), c)", 7), Some(5));
    }

    #[test]
    fn other_bracket_kinds_do_not_count() {
        assert_eq!(forward("( ] [ )", 0), Some(6));
    }

    #[test]
    fn unbalanced_bracket_has_no_partner() {
        assert_eq!(forward("(( )", 0), None);
        assert_eq!(backward("x )", 2), None);
    }

    #[test]
    fn multibyte_text_keeps_byte_offsets() {
        let text = "(hello)";
        assert_eq!(forward(text, 0), Some(text.len() - 1));
    }

    #[test]
    fn direction_of_non_bracket_is_none() {
        assert_eq!(bracket_direction(b'a'), None);
        assert_eq!(bracket_direction(b'['), Some(true));
        assert_eq!(bracket_direction(b'}'), Some(false));
    }
}
