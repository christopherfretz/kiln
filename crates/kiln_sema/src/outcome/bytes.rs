//! The byte form of an outcome. It lives as long as the kiln build that
//! wrote it: the header names the scheme and the layout of the types, the
//! last 16 bytes are a digest of everything before them.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use kiln_snap::{Reader, SnapError, Writer};

use super::stream::digest;
use super::{SCHEME, UnitOutcome};

const MAGIC: [u8; 8] = *b"kilnoutc";
const SUM: usize = size_of::<u128>();

/// Why bytes are not an outcome of this build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutcomeBytesError {
    /// The bytes do not start as an outcome does.
    NotAnOutcome,
    /// The bytes are cut off or changed.
    Damaged,
    /// Another stream format wrote them; its name.
    OtherScheme(String),
    /// Another kiln build wrote them, whose types differ.
    OtherBuild,
}

impl fmt::Display for OutcomeBytesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnOutcome => f.write_str("not an outcome"),
            Self::Damaged => f.write_str("a damaged outcome"),
            Self::OtherScheme(s) => write!(f, "an outcome of the scheme {s:?}, not {SCHEME:?}"),
            Self::OtherBuild => f.write_str("an outcome of another kiln build"),
        }
    }
}

impl std::error::Error for OutcomeBytesError {}

impl UnitOutcome {
    /// The outcome as bytes, for [`Self::from_bytes`] in another process of
    /// the same kiln build. Equal outcomes have equal bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::canonical();
        w.bytes(&MAGIC);
        w.str(self.scheme);
        w.u64(kiln_snap::schema_hash::<Self>());
        w.put(self);
        let mut bytes = w.into_bytes();
        bytes.extend_from_slice(&digest(&bytes).to_le_bytes());
        bytes
    }

    /// The outcome [`Self::to_bytes`] wrote. Its declaration ids are those
    /// of the parse that is gone: they lead to [`Self::entities`] and to
    /// nothing else.
    ///
    /// # Errors
    ///
    /// Bytes that are damaged, or that another scheme or another build
    /// wrote, are an [`OutcomeBytesError`], never an outcome.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, OutcomeBytesError> {
        if !bytes.starts_with(&MAGIC) {
            return Err(OutcomeBytesError::NotAnOutcome);
        }
        let Some((body, sum)) = bytes.split_last_chunk::<SUM>() else {
            return Err(OutcomeBytesError::Damaged);
        };
        if digest(body) != u128::from_le_bytes(*sum) {
            return Err(OutcomeBytesError::Damaged);
        }
        let damaged = |_: SnapError| OutcomeBytesError::Damaged;
        let mut r = Reader::new(body);
        r.skip(MAGIC.len()).map_err(damaged)?;
        let scheme = r.str().map_err(damaged)?;
        if scheme != SCHEME {
            return Err(OutcomeBytesError::OtherScheme(scheme.to_owned()));
        }
        if r.u64().map_err(damaged)? != kiln_snap::schema_hash::<Self>() {
            return Err(OutcomeBytesError::OtherBuild);
        }
        let out = r.get().map_err(damaged)?;
        r.finish().map_err(damaged)?;
        Ok(out)
    }
}

/// The codec of a text that is a constant of the program.
pub(super) mod constant {
    use super::{BTreeSet, Mutex, PoisonError, Reader, SnapError, Writer};

    /// The texts decoded so far. The program has a fixed number of them.
    static DECODED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

    #[allow(clippy::trivially_copy_pass_by_ref, reason = "the `with` signature")]
    pub(in crate::outcome) fn put(v: &&'static str, w: &mut Writer) {
        w.str(v);
    }

    pub(in crate::outcome) fn get(r: &mut Reader<'_>) -> Result<&'static str, SnapError> {
        let text = r.str()?;
        let mut decoded = DECODED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&known) = decoded.get(text) {
            return Ok(known);
        }
        let known: &'static str = Box::leak(text.to_owned().into_boxed_str());
        decoded.insert(known);
        Ok(known)
    }
}
