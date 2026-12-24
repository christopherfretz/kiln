//! Throwaway (WP-5816): counts where the new pack rule can answer otherwise than main. Never committed.
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(crate) enum Mark {
    /// `deduce_trailing_pack` entered (no difference by itself).
    Entered,
    /// S: a failed element is accepted, the pattern deduces nothing.
    Swallowed,
    /// D: a pattern without template parameters, at least one argument.
    NotDependent,
    /// I: the length check fails.
    Inconsistent,
    /// P: a pack is left with an element nothing deduces.
    Incomplete,
    /// T: a template template parameter pack is now found in a type.
    TemplateName,
}

static N: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];

pub(crate) fn mark(m: Mark) {
    N[m as usize].fetch_add(1, Relaxed);
}

/// One line per finished unit, appended to `$KILN_MARK_FILE`; `ok`: no fatal error stopped it.
pub fn end(ok: bool) {
    let Some(path) = std::env::var_os("KILN_MARK_FILE") else { return };
    let v: Vec<u32> = N.iter().map(|x| x.load(Relaxed)).collect();
    let line = format!(
        "END {} entered={} S={} D={} I={} P={} T={}\n",
        if ok { "ok" } else { "stopped" },
        v[0],
        v[1],
        v[2],
        v[3],
        v[4],
        v[5]
    );
    let f = std::fs::OpenOptions::new().create(true).append(true).open(path);
    f.and_then(|mut f| f.write_all(line.as_bytes())).expect("KILN_MARK_FILE");
}
