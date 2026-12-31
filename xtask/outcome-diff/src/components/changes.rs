//! Match a changed run of bytes to the edit that supplied the text.
use kiln_lex::literal::{CodeUnits, LiteralOptions, decode_string};

use super::Evidence;

fn middle<'a>(old: &'a [u8], new: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[start..], &new[start..]);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    (&a[..a.len() - end], &b[..b.len() - end])
}

fn token(text: &str) -> Option<Vec<u8>> {
    let decoded = decode_string(text, LiteralOptions::default());
    match decoded.units {
        CodeUnits::U8(bytes) if !decoded.has_error => Some(bytes),
        _ => None,
    }
}

// LLVM prints a byte as itself, two backslashes, or a hexadecimal escape.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut it = text.bytes();
    while let Some(b) = it.next() {
        out.push(if b == b'\\' {
            let high = it.next()?;
            if high == b'\\' {
                high
            } else {
                let digit = |d: u8| char::from(d).to_digit(16);
                u8::try_from(digit(high)? * 16 + digit(it.next()?)?).ok()?
            }
        } else {
            b
        });
    }
    Some(out)
}

pub(super) fn direct(
    before: &Evidence,
    after: &Evidence,
    old: &str,
    new: &str,
    spelled: bool,
    name: bool,
) -> bool {
    let (Some(a), Some(b)) = (bytes(old), bytes(new)) else { return false };
    let change = middle(&a, &b);
    if name
        && let Some((from, to)) = &before.rename
        && change == middle(from.as_bytes(), to.as_bytes())
    {
        return true;
    }
    spelled
        && before.texts.iter().zip(&after.texts).any(|(x, y)| {
            if x == y {
                return false;
            }
            let (Some(from), Some(to)) = (token(x), token(y)) else { return false };
            change == middle(&from, &to)
        })
}
