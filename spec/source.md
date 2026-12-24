# spec: kiln_source

Owns file contents, file identity, and source locations. Every other crate
refers to source positions only through this crate's types.

Standard: [lex.phases]/1 (physical source files, phase-1 decoding),
[cpp.include] (file identity), [cpp.replace]/[cpp.rescan] (expansion
locations), [cpp.line] and [cpp.predefined] (presumed locations for
`#line`, `__LINE__`, `__FILE__`).

## Sharing model
`SourceManager` is **append-only and every method takes `&self`**. The
lexer (`Lexer<'src>` holds `&'src SourceManager` and borrows `&'src str`
text), the preprocessor (which keeps loading files and creating expansion
entries while lexers are live) and the diagnostics engine all share one
`&SourceManager`. Text and names handed out never move or change. The type
is `Send + Sync`: appends are serialized by an internal mutex; lookups are
lock-free except `presumed_line_col` (a read lock). Storage is a safe
chunked append-only arena (`OnceLock` slots, doubling chunk sizes).

## Types
- `FileId(u32)`: dense index (`FileId::index()`) of a buffer: a loaded file
  or a virtual buffer (predefines, `-D` options, scratch text). Meaningful
  only for the manager that created it; methods taking a foreign `FileId`
  panic.
- `Loc(u32)`, 4 bytes, `Copy`, ordered by raw value. Value space:
  - `0` is `Loc::INVALID`;
  - `[1, 2^31)`: *file locations*, in *file ranges*. Each buffer owns
    one range `[start, start + len]` (the extra position is its
    end-of-file location), allocated at creation; each
    `add_inclusion` allocates another range over the same text (see
    "Inclusions"). Ranges are allocated in order, contiguous. `start + n`
    is byte offset `n` of the buffer.
  - `[2^31, 2^32)`: *macro locations*. Each expansion entry owns
    `[base, base + len]` (again one extra position, so the half-open end of
    the last spelled byte stays inside the entry).
  - `Loc::is_valid()`, `is_macro()` (O(1), top bit), `is_file()`,
    `with_offset(n)` (same entry; caller keeps it in range).
  - `to_raw()` / `from_raw(u32)`: the raw value, for packing into `u32`
    slots of compact AST nodes; a never-allocated value is an unknown
    location (queries return `None`/`INVALID`).
- `Span { lo: Loc, hi: Loc }`, 8 bytes, `Copy`: half-open `[lo, hi)`.
  `Span::new`, `Span::empty(loc)`, `Span::INVALID`, `is_valid()`.
- `LineCol { file: FileId, line: u32 /*1-based*/, col: u32 /*1-based, bytes*/ }`.
- `PresumedLoc<'a> { file, file_name: &'a str, line, col }`.
- `LoadReport { replacements: Vec<Replacement> }`,
  `Replacement { offset: u32 /*of U+FFFD in decoded text*/, bytes: Box<[u8]> /*original*/ }`.
- `LoadError { Io(io::Error), LocSpaceExhausted }` (non-exhaustive);
  `LocSpaceExhausted` (unit error: clang's "ran out of source locations").
- `ExpansionKind { Macro { name: Span }, MacroArg }`,
  `ExpansionInfo { base: Loc, len: u32, spelling: Loc, expansion: Span, kind }`
  (`spelling_range()`), `ExpansionEntry { index, info, parent }`.

## SourceManager API
Buffers:
- `new()` / `Default`.
- `set_work_dir(WorkDir)` / `work_dir()` (WP-2121, WP-3941; spec/driver.md
  "Working directory"): every relative path the manager opens (`load_*`,
  `add_lazy_file`, `loaded_file`, lazy buffer reads, the GCC spelling's
  `realpath`) is joined onto a fixed `WorkDir` first; the buffer's
  `file_name` stays the path as given. Only the first call has an effect;
  the default, `WorkDir::process()`, joins nothing (the operating system
  resolves against the process's current directory). A lazy buffer added
  via `add_lazy_file` records the joined path, and reading any lazy buffer
  (such as one restored from a snapshot with a relative path) joins its
  relative path onto `work_dir`. When the first `set_work_dir` installs a
  fixed directory on a manager that already holds any relative on-disk or
  identify-only path (e.g. a restored snapshot), it rebuilds `by_path`
  against the new `work_dir`; calling `set_work_dir` with
  `WorkDir::process()` or when no existing entry has a relative path skips
  the rebuild. `WorkDir` (`at`, `of_process`, `resolve`, `join`,
  `current`, `absolute`, `canonicalize`) is the value the driver and the
  preprocessor share; nothing changes the process's directory.
- `load_file(&Path) -> Result<FileId, LoadError>`: the canonical path is
  the primary identity (WP-4114). It joins `..`, `.`, and symlinks and
  stays stable when a filesystem reports different inodes for one path.
  On Unix, device and inode provide secondary identity for a regular
  file with more than one hard link (WP-4125). If an opened file gains
  a hard link, a current metadata check of the original path can confirm
  the new alias. A canonical-path match takes precedence. When the same
  device and inode are reported for two independently known groups, that
  key stops serving as an alias for the run. Distinct hard-link spellings
  require a shared device/inode observation to discover their alias.
  When canonicalization preserves case variants, both spellings must
  exist, and each differing ASCII-case component must resolve to one
  listed entry in its parent. Case-sensitive directories may contain
  distinct entries whose names differ only in case.
  Known aliases share the current `FileId`. Replacing an invalidated lazy
  buffer updates these aliases together and preserves the old buffer's
  locations.
  `file_name` is the path as given on first load. A fresh file is opened,
  identified with one `fstat`, and read from the descriptor with one sized
  read (`read_open_file`). An already loaded file reuses its buffer.
  The source manager caches successful Unix canonicalization of an
  absolute spelling while its device and inode remain stable. The inode
  observation in this cache only validates that same spelling. On Linux
  a load can get a new canonical spelling in one `readlink` of the
  open regular file's `/proc/self/fd` entry. Path-only lookups and
  descriptors without a usable path use ordinary canonicalization.
  Resolving a new spelling does not reuse an earlier directory symlink
  target. Relative process paths resolve against the current working
  directory. Header search caches its result for each spelling and
  skips later opens and stats.
  Each include that enters the file still has its own location range.
  Invalid UTF-8 is replaced at load (below). A directory is
  `LoadError::Io` (`IsADirectory`).
- `load_regular_file(&Path)`: `load_file` that also refuses anything but
  a regular file (header search: a device or FIFO found under a header's
  name is not read as one).
- `load_regular_file_expecting(&Path, text: String) -> Result<(FileId,
  Option<String>), (LoadError, String)>` (WP-917, module-file replay,
  spec/modules.md §11.2): when the path is a regular file of exactly
  `text.len()` bytes and is not loaded yet, `text` becomes its buffer
  under the file's identity without reading it (`(id, None)`).
  Otherwise the file is loaded as `load_regular_file` does, and `text`
  is handed back (`(id, Some(text))`, or the error with `text`) so that
  the caller can compare it with the file's text.
  A subsequent live load verifies a buffer admitted by size alone
  against the bytes from the open file. Matching bytes retain the
  buffer's identity. Different bytes get a separate live buffer,
  and locations in the replayed unit continue to refer to the
  recorded bytes. A shared buffer keeps its display name, and
  live searches for quoted headers and resources use the directory
  of the first live path that reached it.
- `read_open_file(&mut File, &Metadata) -> io::Result<Vec<u8>>`: reads an
  opened file whole in one sized read, the length from the metadata
  already fetched (no second `fstat` or probe read as `fs::read` makes).
- `add_virtual(name: &str, contents: String) -> Result<FileId, LocSpaceExhausted>`:
  never deduplicated. `is_virtual(FileId)` is true for such a buffer.
- Lazy buffers (WP-1070, the declaration image's file table,
  spec/modules.md §11.11 "File table"): `add_lazy_file(name, path, len,
  hash, copy: Option<LazyCopy>) -> LazyFile` adds the file at `path`,
  recorded with decoded length `len` and content hash `hash`, under the
  buffer name `name`, without reading it. The file is only stat'ed and
  identified by the same rules as `load_file`, so a later `load_file`
  of it returns this buffer. `LazyFile` is `Added(id)`, `Loaded(id)`
  (the file is already a buffer: the caller compares its content),
  `Missing` (absent or not a regular file), `Changed` (its size is not
  `len`) or `Exhausted`. The buffer's range has length `len` at once, so
  locations in it need no text. The text is read on first use (`text`,
  `line_col`, `presumed_line_col`, line tables) and checked against
  `len` and `hash`; on a mismatch `copy` (the module file's recorded
  text, read again on demand) is used under the same check, and failing
  that the buffer is `len` spaces with no lines or columns
  (`line_col` / `presumed_line_col` are `None` in it), so a changed file
  never prints a wrong position. `lazy_fallbacks() -> Vec<(FileId,
  LazyOutcome)>` lists the lazy buffers read so far whose file had
  changed, with `LazyOutcome::Copy` or `Unavailable` (`Disk` is the
  matching case, not listed). `same_content(file, len, hash)` compares a
  buffer's content, a lazy one not read yet by what it was recorded
  with. `loaded_file(&Path) -> Option<FileId>` finds the buffer of a
  loaded file without reading it.
- `identify_regular_file(&Path) -> io::Result<FileId>` (WP-3862, WP-3865):
  Uses canonical path and metadata to identify a regular file and
  consults the overlay. It leaves overlay loaders idle and uses zero
  content bytes or `FILE_SPACE_END` location space. If the file is
  already in the source manager (loaded, lazy, or already identified-only),
  its existing `FileId` is returned; otherwise an identify-only entry
  (`FileOrigin::Identified`) is allocated with zero location space. A later
  load (`load_file`, `load_regular_file`, `load_regular_file_expecting`,
  `add_lazy_file`) promotes that same `FileId` in place, allocating its own
  range and adopting the live load's path spelling.
  `add_identified_virtual(name)` allocates an identify-only virtual entry
  (used by `MemoryResolver`), and `promote_virtual(id, name, text)` promotes
  it in place to a loaded virtual buffer. `is_loaded(FileId) -> bool` is
  false for identify-only entries and true once loaded;
  `file_loc_space_used() -> u32` returns the file-space frontier (unchanged
  by identify-only entries).
- `file_count()`, `text(FileId) -> &str` (always valid UTF-8; `""` for an
  identify-only entry), `file_name(FileId) -> &str`, `load_report(FileId) ->
  &LoadReport` (empty for virtual and identify-only entries).
- `file_ids()` (every entry in `FileId` order, including identify-only
  entries), `file_origin(FileId) -> FileOrigin` (`Disk`, `Virtual`, `Lazy`,
  `Overlay`, `Identified`: "Overlay" below), `original_bytes(FileId) ->
  Option<Cow<[u8]>>`: the bytes a buffer was decoded from, rebuilt from
  the text and the load report's replacements (borrowed when the file was
  valid UTF-8; a virtual buffer's text; an overlaid file's overlay bytes);
  `None` for an identify-only entry or a lazy buffer not read yet or whose
  text is not the file's (a copy, or unavailable). None of the three reads a
  lazy or identify-only entry (KF1, `kiln_driver::front_end`).
- `loc(FileId, offset) -> Loc` (panics on an identify-only entry or if
  `offset > len`; `offset == len` is the EOF location), `file_span(FileId)
  -> Span` (`[0, len)` in the buffer's own range, or `Span::INVALID` for an
  identify-only entry), `offset_of(Loc) -> Option<(FileId, u32)>` (file
  locations only, in any range of the buffer; `None` for invalid, unknown
  and macro locations). `add_inclusion` also panics on an identify-only
  entry.
- `loc_in_range_of(anchor: Loc, offset) -> Option<Loc>` (WP-3866): byte
  `offset` of the file range holding the file location `anchor` (its
  buffer's own range or the inclusion it is in); `None` for invalid,
  unknown and macro anchors and for `offset > len`. Code that reads a
  buffer's text after `offset_of(anchor)` maps an offset back with this,
  never with `loc`: `loc(file, offset)` is in the buffer's own range,
  which for a location in an included header is another location space
  (an end mapped by `loc` comes before a start lexed in the inclusion).

Inclusions ([cpp.include]; clang allocates a `FileID` per `#include`):
- `add_inclusion(FileId, included_from: Loc) -> Result<Loc, LocSpaceExhausted>`
  allocates a new file range of `len + 1` positions aliasing the buffer and
  returns its start. A location in it behaves exactly like the same offset
  in the buffer's own range for `offset_of`, `line_col`, `span_text`,
  `presumed_line_col` (so `#line` state is per buffer, not per inclusion:
  kiln_pp re-adds a re-entered header's directives) and `spelling_loc`;
  only `include_loc` and entry identity (`entry_bounds`,
  `same_entry_distance`) tell inclusions apart.
- `include_loc(Loc) -> Loc` (clang `getIncludeLoc`): the `included_from`
  of the range holding `expansion_loc(loc)`; `Loc::INVALID` in a buffer's
  own range (main file, virtual buffers) and for invalid/unknown locations.
  Following it until invalid gives the include stack, innermost first.
- kiln_pp lexes the main file in its own range and every `#include`d file
  in a fresh inclusion range whose `included_from` is the expansion
  location of the header-name token. kiln_diag prints "In file included
  from" lines from it (spec/diag.md §9.6).

Inclusion chains (WP-6058, `src/manager/inclusions.rs`):
- `inclusion_chain(Loc) -> (Vec<Loc>, InclusionRoot)`: the `#`s of the
  `#include` directives through which the file holding
  `expansion_loc(loc)` was entered, innermost first, and where the chain
  ends. `include_loc` alone cannot say the latter: every buffer has a
  range without an includer, the main file no more than a predefines
  buffer or a module unit's.
- `InclusionRoot::MainFile`: the last file is the run's main file.
  `CommandLine(Loc)`: an `-include` or `-imacros` entered it; the location
  is the header name in the predefines buffer. That line of the predefines
  is not an entry of the chain. The header of a PCH ends there too: the
  snapshot is written over an empty main file whose predefines include it
  (spec/pch.md). `Unknown`: none of these is known.
- The preprocessor tells the manager what the ranges do not hold:
  `set_main_file`, `add_command_line_buffer` (the predefines buffer of the
  run, a restored PCH's, and the one entered after it),
  `set_inclusion_directive` (the `#` of the directive that entered an
  inclusion range) and `note_own_range_entry` (a directive or import
  entered a buffer in its own range: location space ran out, or a header
  unit or module unit; a chain that stops there is `Unknown`). A main file
  that a restored prefix has read too is `Unknown` when the prefix may have
  run out of location space. This state belongs to one run: it
  is in no snapshot, and a restored manager starts without it.
- A range restored from a PCH snapshot or a module file's image has no
  recorded `#`. It is read back from the line before the header name when
  that line is nothing but blanks, whole comments, `#`, `include`,
  `include_next` or `import`, and blanks, and does not continue a spliced
  line. Otherwise the chain is cut there and ends `Unknown`. A leading
  UTF-8 byte order mark is none of these, so a directive on the first line
  of such a file cuts the chain too (WP-6140).
- Reading it back is the only file access of `inclusion_chain`: an includer
  that is a lazy buffer nothing has read yet is read then, once per run if
  it still matches. If the file is gone or no longer has the recorded length
  and hash, the chain is cut there, and the buffer stays unread: it does not
  become one of the `lazy_fallbacks`, so asking for a chain reports nothing
  and cannot fail a compile. Such a file is read again for each chain that
  reaches it, so for each diagnostic and note below it (WP-6140).
- A chain that stops in a module file's unit ends `Unknown`; so does a
  location in a virtual buffer that is not the main file, and an invalid
  one.

File kinds (clang `SrcMgr::CharacteristicKind`, WP-063):
- `FileKind { User, System, ExternCSystem }` (ordered; `is_system()`).
- `set_file_kind(at: Loc, kind)`: from the file location `at` to the end
  of its range, or to the next mark in that range, locations are of kind
  `kind` (clang's line-table entry with a `FileKind`). Every range starts
  `User`; re-marking a location replaces its mark; macro, invalid and
  unknown locations are ignored. Marks are per range, so two inclusions
  of one header can differ.
- `file_kind(Loc) -> FileKind` (clang `getFileCharacteristic`): of
  `expansion_loc(loc)`; `User` for invalid/unknown locations.
  `is_in_system_header(Loc)` is `file_kind(loc).is_system()`.
  `is_in_system_macro(Loc)` (clang `isInSystemMacro`) is true for a macro
  location whose spelling is in a system header, stepping out of
  `<scratch space>` spellings first; `is_written_in_scratch_space(Loc)`
  tests the buffer of `expansion_loc(loc)`: an in-memory buffer
  (`add_virtual`, `FileOrigin::Virtual`) named `<scratch space>`, not
  the presumed name, so a file whose `#line` names `<scratch space>` is
  not scratch space and a scratch buffer stays one under any `#line`
  (WP-2622). `file_kind_marks(Loc) -> Vec<(u32,
  FileKind)>`: the marks in the range containing the file location, as
  (offset in the range, kind) in offset order (the declaration image
  copies them, spec/modules.md §11.11 "Location records").
- kiln_pp marks: the start of an inclusion range entered as a system
  header, the `system_header` token of `#pragma GCC system_header`, and
  the line after a line marker (flags 3 / `3 4`, or neither: `User`).

Source path style (`-fkiln-source-path-style=`, spec/driver.md; WP-636,
WP-1262):
- `set_source_path_style(SourcePathStyle)` (first call wins; default
  `Clang`) / `source_path_style()`.
- `set_gcc_file_name(file, path, system_dir)`: kiln_pp records, under
  `Gcc`, the path GCC 16.1's header search built for an included file
  (spec/reflection.md §3.9); with `system_dir` the file's `realpath` is
  kept instead when it is strictly shorter (libcpp `maybe_shorter_path`).
  The first record of a file wins. `gcc_file_name(file)` is the record,
  else `file_name(file)`.
- `presumed_file_name(&PresumedLoc, Loc)`: `p.file_name` under `Clang`;
  under `Gcc` the `gcc_file_name` of a file reached through `#include`
  whose presumed name is not a `#line` one, else `p.file_name`.
  A header-unit capsule can supply per-range spellings through
  `add_inclusion_as`. File-name macros and source-location queries use
  `builtin_presumed_line_col` and `builtin_presumed_file_name` to read
  these spellings. Diagnostics, debug information and sanitizer locations
  use the ordinary presumed position. A `#line` filename applies to both.
  `note_source_path_use` records the builtin that observed the physical
  spelling of a file, and `source_path_uses` reports those observations
  for header-unit input comparisons.
  `#line` keeps the kind. kiln_diag suppresses warnings located in system
  headers (spec/diag.md §5.4).

Include guards (WP-376): `mark_include_guarded(file, suggestion)` records
that `file` has a controlling macro (kiln_pp calls it when it leaves the
file, with `IncludeResolver::suggest_include`'s header name);
`include_guarded_suggestion(file) -> Option<Box<str>>` reads it back.
Sema uses it for clang 22's `missing '#include <h>'` (spec/modules.md §5).

Lines (tables built lazily, once per buffer, `OnceLock`):
- Line terminators are `\n`, `\r\n` and lone `\r` (clang's line table and
  lexer agree). The terminator belongs to the line it ends; the EOF location
  after a trailing terminator is column 1 of the empty line after it.
  The table is built by scanning eight bytes at a time (a word test for
  `\n`/`\r`) and is the same as a byte-by-byte scan
  (`lex_phases_line_table_matches_bytewise_reference`).
- `line_col(Loc) -> Option<LineCol>`: macro locations are first mapped
  through `expansion_loc` (the user-visible position; call `spelling_loc`
  first for the spelling position). `None` for invalid/unknown locations.
- `line_count(FileId) -> u32` (an empty buffer has 1 line),
  `line_text(FileId, line) -> Option<&str>` (without terminator; `None` for
  line 0 or past the end).
- `span_text(Span) -> Option<&str>`: both ends mapped through
  `spelling_loc`; `None` unless they land in one buffer, in order, on char
  boundaries.

Macro expansions (modeled on clang's expansion `SLocEntry`s, index-based):
- `add_expansion(spelling: Loc, len: u32 /*bytes*/, expansion: Span, kind) -> Result<Loc, LocSpaceExhausted>`
  returns `base`; `base + n` (`n <= len`) is spelled at `spelling + n`. The
  length is in **bytes of spelled text**, not tokens: one entry covers a
  whole macro replacement list (spelling = start of the replacement list in
  the `#define`), so a body token at definition offset `k` gets `base + k`;
  one `MacroArg` entry covers a contiguous run of argument tokens.
  `spelling` may itself be a macro location (an argument written inside
  another expansion). `Macro { name }`: `expansion` is the invocation range
  (macro name through closing `)`), `name` the macro-name token there; also
  used for builtin macros, `#` and `##` results (spelled in a virtual
  buffer). `MacroArg`: `expansion` is the parameter token in the replacement
  list (a macro location of the enclosing `Macro` entry).
  Panics if `spelling`, `expansion` or `name` endpoints are not already
  allocated locations: this makes every walk strictly decreasing, so walks
  terminate. Debug builds also check `[spelling, spelling + len]` stays in
  one entry.
- `is_macro_loc(Loc)` (O(1)), `expansion_info(Loc) -> Option<ExpansionInfo>`
  (the immediate entry).
- `immediate_spelling_loc(Loc)`: one step; `spelling_loc(Loc)`: to a file
  location, O(1) after the entry lookup (each entry stores its final file
  spelling at creation). Identity for file locations.
- `entry_bounds(Loc) -> Option<(Loc, Loc)>`: the first and last location
  of the file range or expansion entry holding the location (`None` for
  invalid/unknown). `same_entry_distance(lo, hi) -> Option<u32>`: `hi - lo`
  when both are in one range/entry and `lo <= hi`. Every spelling link
  maps a whole entry by a constant offset into one entry, so within an
  entry `spelling_loc(hi) - spelling_loc(lo) == hi - lo`: the O(1) fast
  path for token lengths and gaps (clang `isInSameSLocAddrSpace`).
- **Ranges are half-open and the mapping is monotone** (WP-3866). A
  `Span` `[lo, hi)` of source text has `lo <= hi` in one location space
  (`same_entry_distance(lo, hi)` is `Some`); its `hi` is the location
  just past the last byte, which every file range and expansion entry
  holds (each has one position past its last byte, so the end of a
  name at the end of a file, at the end of an inclusion or at the end of
  a macro argument or body stays in the same space). On such a range
  `spelling_loc` is monotone: `spelling_loc(lo) <= spelling_loc(hi)`,
  both file locations in one file range, exactly `hi - lo` apart (the
  spelling of an inclusion range is itself; of an expansion entry, one
  constant offset into one file range). `editable_file_range` of that
  spelling is the same bytes. The written-reference table states its
  ranges' contract on this (spec/ast.md §18.2.1).
  Lookups use per-manager hints (relaxed atomics) before a binary
  search: for expansion entries the last entry found, then the newest
  entry and the hint's two neighbours; for file ranges the last range
  found, then the one found before it (lookups alternate between the
  file being read and the header a macro was defined in). Hints only
  change speed; every hit is checked against the range.
- **Ranges in one location space** (WP-3866): `one_space_range(Span) ->
  Option<Span>` is the range itself when it is ordered in one space;
  else the file characters the rules of "Editable file ranges" below map
  it to, before their same-file check, when those are ordered in one
  buffer range; else the first level where the same rules, applied one
  expansion at a time, put the ends in one space in order: the begin
  steps out of an expansion only from its first location (clang's
  `isAtStartOfImmediateMacroExpansion`), the end only from its last
  (`isAtEndOfImmediateMacroExpansion`), and the first begin that lies in
  one space with some end of the end's chain, in order, wins. So the
  result is exact: it never takes in a token the range does not. A
  name whose tokens come from different spaces (`OP==` with
  `#define OP operator`: `operator` from the macro, `==` from the file)
  becomes the file range from the invocation `OP` through `==`
  (`ARG(OP INT)` with `#define ARG(n) n` becomes that whole invocation);
  the same name inside a macro body that a file invocation does not
  begin and end (`#define CALL(x) (x.OP==(x))`) stays in that body; a
  name whose tokens all come from one macro body or argument keeps its
  macro locations. `None` when no level puts the ends in one space in
  order: ends in different files (`operator` before an `#include` whose
  header spells `==`), a begin inside an argument whose invocation holds
  other tokens before it (`W(R{}.OP) ==` with `#define W(x) x`: clang's
  `makeFileCharRange` is invalid there too), unknown
  locations. It costs one `same_entry_distance` when the range is
  already in one space.

  A step that leaves a macro argument for its parameter is taken only
  when the argument's own written text holds nothing but blanks
  (whitespace, line splices, comments) between the token and the
  invocation's edge: on the end side only blanks and the closing `)`
  follow the token's immediate spelling (the argument is the last); on
  the start side only the macro name, blanks and `(` come before it
  (the argument is the first). Both are read forwards, from the token
  or from the name, so a comment is skipped whole and a `(` inside one
  (`W(EF(junk) // (` before `operator) ==` on the next line) is not
  taken for the invocation's. Anything else there is text the range
  would take in without standing for it: a macro invocation that
  expanded to nothing (`W(EF(junk) operator) ==` with `#define EF(x)`)
  or another argument (`W(SEL(junk, operator)) ==` and
  `operator SEL(junk, ==)` with `#define SEL(a, b) b`: a step out of
  the body takes in the whole invocation); without the step, `None`
  (or an inner level). When the token's
  spelling is not in the invocation's own space (a pre-expanded
  argument, `W(OP) ==`), it is first walked out to that space with the
  same checked steps; failing that, the step is not taken. The edge
  checks of one walk take at most 256 steps in all (a check's steps may
  check further edges); `gap_range`, each of the two walks that check a
  `makeFileCharRange` result, and the stepwise search each have their
  own budget, and running out fails closed. The walk's own steps,
  including steps out of macro bodies, draw on no budget: they are
  bounded only by the 4096-step chain bound (so a name passed through
  128 or more forwarding macros, `W(W(...W(operator)...)) ==`, runs out
  of edge-check steps and is `None`, while one through 127 maps). The
  rule applies to the begin and the end of the mapped range, whichever
  way it is found.

  A step out of a macro body (from its first or last location to the
  start or end of the invocation) takes in the whole invocation, so for
  a function-like macro the arguments must be blank (whitespace, line
  splices, comments), except the first argument of an invocation whose
  argument the begin left and the last of one whose argument the end
  left (their edge checks made them first and last; the name's tokens
  are in them). The check is made on the level the ends meet in, over
  every body either end stepped out of on the way, including in edge
  checks; failing it, the result is `None`. So `OPN(junk) ==` with
  `#define OPN(z) operator`, `operator EQF(junk)` with
  `#define EQF(z) ==`, `W(OPN(junk)) ==`, `OPX(int x = 5, junk) ==` with
  `#define OPX(...) operator`, and an invocation whose parentheses hold
  a directive (`OPN(` and `) ==` around `#if 1`/`#endif` lines) are
  `None`, while `OPN( /**/ ) ==`, `OPF(int)` with
  `#define OPF(t) operator t` and `J0(operator)` with
  `#define J0(x) x ==` map to the invocation. An argument text holding
  a character or string literal is not split and fails closed. The
  rule fails closed on two realistic shapes as well, which are `None`
  although the text they take in is the name: a macro whose body
  invokes the one that spells `operator` with its own parameter
  (`#define NEST(x) OPN(x) ==` used as `R{}.NEST()(R{})`: the inner
  invocation's argument is the parameter `x`, not blank in the body's
  text), and an object-like macro that names it (`#define OBJ OPN`
  used as `R{}.OBJ() ==(R{})`: `OPN`'s invocation begins in `OBJ`'s
  body and ends at the `)` in the file, so it is not one run of text
  that can be read as an invocation).
  `gap_range` does not make this check: the text it gives lies between
  the invocation and the next token, not inside the invocation.

  Each step that leaves an argument records the argument's invocation
  and parameter use (the parameter token in the macro body), including
  the arguments the edge check's walk leaves. The result is `None` when
  the two ends left different parameter uses of one invocation: the
  invocation spells the comma between the arguments
  (`PK(operator, int)` with `#define PK(a, b) a const b`,
  `PB(operator, ])` with `#define PB(a, b) a [ b`). Arguments of
  different invocations (`I(operator) I(==)`) and one parameter use
  (`I(I(operator) ==)`) are fine. It is also `None` when the level the
  ends meet in is a macro body that one end reached by leaving an
  argument: the range would cover a parameter of the definition, text
  every use of the macro shares and that is not the argument
  (`o.operator x` for `M2(R{}, ==)` with
  `#define M2(o, x) o.operator x`). A range that a macro body spells
  entirely keeps its body locations.
- **Gaps between tokens** (WP-3866): `gap_range(end, start) ->
  Option<Span>`, for the end of one token and the start of the next,
  is the text between them in the first location space both reach in
  order with the same steps (the end steps out of an expansion only
  from its last location, the start only from its first); a location
  in a macro argument that cannot step out (the argument continues in
  the neighbouring entry, as a pre-expanded `ARG(OP INT)` does) steps
  to its spelling instead, where the argument was written (clang's
  `getFileLoc`). `None` when no level does (different files, an
  `#include` between the tokens, out of order), and when the two sides
  left different parameter uses of one invocation on their way to that
  space, as recorded above: the tokens come from two arguments
  (`P(operator, ==)` with `#define P(a, b) a b`, or with
  `#define P(a, b) I(a) b`, where `operator` leaves `I`'s argument and,
  in the walk that checks its edge, `P`'s), whose invocation spells the
  text between them. `I(operator) I(==)` is the space between the two
  invocations. A step that leaves
  an argument follows the edge rule of "Ranges in one location space"
  (`W(operator EF(junk)) ==` is `None`; `W( operator /**/) ==` is the
  space after the invocation). The written-reference
  table checks that every gap of a multi-token name is blank
  (spec/ast.md §18.2.1).
- `expansion_loc(Loc)`: follows `expansion.lo` to the outermost
  invocation's file location. `expansion_span(Loc) -> Span`: the outermost
  invocation's file range (start walks `expansion.lo`, end walks
  `expansion.hi`); `Span::empty(loc)` for file locations.
- `immediate_macro_caller_loc(Loc)` (clang's `getImmediateMacroCallerLoc`):
  for `MacroArg`, the immediate spelling; else `expansion.lo`. Walking it
  while `expansion_info` is `Some`, and emitting a note for each `Macro`
  entry with `span_text(name)`, produces "expanded from macro" notes
  innermost first.
- Unknown macro locations map to `Loc::INVALID` / `Span::INVALID` / `None`;
  they never panic.

Expansion entries (WP-2150; the read-only listing tooling clients and
the preprocessing record build on):
- `expansion_count() -> u32`; `expansion_entries(from: u32) ->
  ExpansionEntries` (an `ExactSizeIterator`) yields `ExpansionEntry {
  index: u32, info: ExpansionInfo, parent: Option<u32> }` for the entries
  with index `from` up to the count at the time of the call (`from`
  past it: none).
- **Order and stability**: entries are listed in creation order, which is
  also `base` order (strictly increasing). The table is append-only, so an
  entry's index, contents and parent never change, and entries added
  while iterating are not listed (list again from the old count to read
  them). The kind, the spelled range (`ExpansionInfo::spelling_range()` =
  `[spelling, spelling + len)`, a macro range when the spelling is a
  macro location) and the expansion range are those `expansion_info`
  reports for every location of the entry.
- **Parent**: the index of the entry holding `info.expansion.lo`, `None`
  when that is a file location. For a `Macro` entry it is the expansion
  the invocation's first token came from; for a `MacroArg` entry the
  macro body holding the parameter; for a `#` / `##` result the
  enclosing body. A parent's index is always below the child's (the
  `add_expansion` rule). An argument is macro-expanded before it is
  substituted ([cpp.subst]/1), so a macro invoked inside an argument
  written in the file has no parent, and its tokens reach the body
  through `MacroArg` entries spelled in its entry. An `Embed` entry
  (the bytes of an `#embed`, spec/pp.md "`#embed`"; WP-2544) has no
  parent: its expansion range is the directive's `#`. An entry is
  shorter than 2^30 positions (`add_expansion` refuses a longer one
  with `LocSpaceExhausted`), which frees a second kind bit.
- Cost: one entry read per item, and for a parent the last parent is
  tried before a binary search.

Editable file ranges (WP-2150; clang `Lexer::makeFileCharRange`,
`Lexer::isAtStartOfMacroExpansion` / `isAtEndOfMacroExpansion`,
`edit::Commit::canInsert`). The fix-its of spec/sema.md §7.10.1 use
these queries, so fix-it placement and tooling clients never differ;
`kiln_lex::token_range` (spec/lex.md "Token ranges") is the rule applied
to a pair of token starts, and the written extents of spec/ast.md §21 are
file ranges by it.
- `file_loc_at_macro_start(loc) -> Option<Loc>`: identity for a file
  location; for a macro location, when `loc` is the first location of its
  entry and of every expansion outward (an argument begins its
  parameter's expansion unless the previous entry continues the same
  argument use, i.e. has the same `expansion.lo`), the start of the
  outermost invocation; else `None`. The result of a function-like
  builtin macro (`__has_builtin(x)`) takes the location of its `)`, as
  in clang (its entry's `expansion` is the `)`), but its invocation
  starts at the name: an entry whose `name` is a file location before
  its `expansion` in the same buffer starts at the name.
- `file_loc_at_macro_end(end) -> Option<Loc>`: the same for an exclusive
  end: `end` must be the entry's last location (`base + len`) at every
  level (an argument ends its parameter's expansion unless the next entry
  continues it); the result is the exclusive end of the outermost
  invocation.
- `editable_range(Span) -> Option<Span>` and `editable_file_range(Span)
  -> Option<(FileId, u32, u32)>` (byte offsets in `text(file)`): the file
  characters that editing the range edits. **Editable** means every
  character of the range is written in one buffer and editing that file
  range edits exactly what the range stands for. The rules, in order:
  1. Both ends file locations: the range itself.
  2. A macro begin and a file end: the begin must pass
     `file_loc_at_macro_start` (the range then starts with a whole
     invocation); symmetrically a file begin and a macro end must pass
     `file_loc_at_macro_end`.
  3. Both ends macro locations: when the begin passes the start rule and
     the end the end rule, the outermost invocations' file range (the
     range covers whole invocations).
  4. Otherwise, when both ends lie in `MacroArg` entries of one use of
     one parameter (same `expansion.lo`), both ends move to their
     immediate spelling and the rules apply again (so a range inside an
     argument written in another macro's body keeps mapping). Anything
     else is `None`.
  5. The result must lie in one buffer range (one inclusion of a file)
     with the begin not after the end, else `None`.
  6. For a non-empty result `[lo, hi)`, the file bytes must not take in
     a `_Pragma` that ran or a `__COUNTER__` that was expanded (recorded
     on the source manager by `record_volatile_locs`, WP-4976), else
     `None`: replacing those bytes would drop a pragma effect (such as
     `push_macro` / `pop_macro`) or shift later `__COUNTER__` values
     outside the span. Clang-parity diagnostic fix-it mapping
     (`Sema::file_fixits`, spec/sema.md §7.10.1) uses
     `editable_range_raw` (rules 1–5 only) and skips rule 6 to match
     clang's `makeFileCharRange` / `edit::Commit`.
  An **empty range** is an insertion point: a location that passes the
  start rule moves to the invocation's start, then a `MacroArg` location
  moves to its immediate spelling (repeatedly) and the start rule applies
  again; a location inside a replacement list gives `None`.
  Invalid and unknown locations give `None`. There is no system-header
  check (clang's `canInsert` refuses one): that is the client's policy.
- **Edge cases** (all tested):
  - *A part of a replacement list* (a range not starting or not ending
    its expansion, outside any argument): `None`, as is any range that
    crosses from the file into the middle of an expansion.
  - *A range wholly inside one argument use* maps to where the argument
    is written, also when the argument run is split over several entries
    (an expansion inside the argument splits it): `F(k ONE m)` with `F(x)
    (x)` gives `k ONE m` for the range from `k` to `m`. When that
    argument is also the whole expansion (`ID(foo)` with `ID(x) x`), rule
    3 applies first and the range is the whole invocation, as in clang.
  - *An argument used twice* (`T(x) x + x`): a range in either use maps to
    the argument's text (editing it changes both uses); a range from one
    use to the other maps only when it is the whole expansion (`T(v)`),
    and with `U(x) (x + x)` it is `None`.
  - *Begin in one argument, end in another* (`G(p, q)`): two parameters,
    so `None` unless rule 3 makes it the whole invocation.
  - *`#` and `##` operands*: the result is one token spelled in a scratch
    buffer (`<scratch space>`), so the operand's text is never the
    edited range. The result maps only when it is the whole expansion
    (`S(abc)` with `S(x) #x` gives `S(abc)`); otherwise `None`, also for a
    token pasted with a file token (`CAT(foo)` with `CAT(a) a ## _s`: the
    pasted entry's expansion ends at the start of its last operand, so
    the end rule fails, a conservative `None`).
  - *`_Pragma` and `__COUNTER__`*: the operand's tokens of a `_Pragma`
    are spelled in a scratch buffer (every range of them is `None`); any
    non-empty file range taking in a `_Pragma` that ran or a
    `__COUNTER__` that was expanded (written directly, from an invocation
    or argument, or expanded in an argument and dropped) is `None` across
    rules 1–4. One in an argument that never ran or expanded (`DROP(...)`,
    `STR(...)`, direct paste operand), unrelated arguments, surrounding
    tokens, and empty insertion points stay editable.
  - *Across buffers* (a range from an included header into the file),
    *end before begin*, an invalid end: `None`.
  - *An empty range*: the insertion rule above (before `F(q)`'s `(`
    is before `F`; before `q` is at `q`; before `)` is `None`).

Presumed locations ([cpp.line]):
- `add_line_directive(FileId, at_offset, new_line: u32, new_file_name: Option<&str>)`:
  the line starting at `at_offset` (first byte *after* the directive's
  newline; `len` if the directive ends the file) has presumed line
  `new_line`; following lines count up. `None` keeps the presumed name in
  effect before `at_offset` (resolved when the directive is added).
  Directives may be added in any order; re-adding at an existing offset
  replaces (a header without guards re-entered re-adds its directives).
  Range checking of `new_line` ([cpp.line]/3) is kiln_pp's job. Panics if
  `at_offset > len`. `has_line_directives(FileId)` is true once one has
  been added.
- `presumed_line_col(Loc) -> Option<PresumedLoc>`: macro locations use
  `expansion_loc`; the last directive at or before the offset applies;
  `col` is the physical byte column; the line saturates at `u32::MAX`.
  kiln_pp chooses which location `__LINE__` reports (clang: the expansion
  location of the `__LINE__` token).

## Overlay
`Overlay` (WP-2390, WP-2391; for tooling clients: a run that parses
edited files without writing them; prior art clang's remapped file
buffers and `-ivfsoverlay`) holds the files of one run that differ from
the disk, as final states: replaced (a file that exists, with other
contents), created (a file the disk does not have) and removed (a file
the disk has and the run does not). The reference is the same command
over a copy of the tree in which each replaced file holds the overlay's
bytes, each created file exists with them (its missing parent
directories made) and each removed file is unlinked, its directory left
in place: a run with the overlay sees exactly what that run sees.

- `Overlay::new()`; `replace(&Path, Arc<[u8]>)`, `create(&Path,
  Arc<[u8]>)`, `write(&Path, Arc<[u8]>)` (replace if a regular file is
  there, else create), `remove(&Path)`, each `-> io::Result<()>`;
  `replace_with` / `create_with(&Path, Loader)` (lazy contents, below);
  `is_empty()`, `len()`, `creates_files()`, `contains(&Path)` (true for
  replaced, created and removed paths), `state(&Path) ->
  Option<EntryState>` (`Replaced`, `Created`, `Removed`),
  `bytes_of(&Path, &Metadata)`, `paths()`, `created_paths()` (sorted),
  `load_failures()`, and the resolver `resolve(&Path, &mut DirCache) ->
  Resolved` (`Disk { meta, replaced, redirected }`, `Created { key,
  content }`, `CreatedDir`, `Missing`) with its two halves `on_disk`
  (after a successful `open`/`stat`: no system call) and `absent_path`
  (after a failed one), and `created_in(dir, &mut DirCache)`. A
  `DirCache` is per run: each directory the resolver examines is
  `stat`ed once.
- Paths are resolved as the operating system resolves them (symbolic
  links followed; a relative path against the process's directory: pass
  absolute paths) when the entry is added, and the checks are made then:
  - `replace`: an existing regular file, or a file this overlay creates
    (its content changes); a removed file becomes replaced.
    `InvalidInput` for anything else; the error of examining the path.
  - `create`: a path that names nothing (no dangling symbolic link) whose
    deepest existing ancestor is a directory, with only plain components
    below it, none of them a file this overlay creates and the path not
    an ancestor of one; or a removed file, which becomes replaced.
    `AlreadyExists` when a regular file is there (on disk and not
    removed, or created); `InvalidInput` for the other refusals.
  - `remove`: a regular file on disk whose last component is not a
    symbolic link and which has no other hard link (so that unlinking
    the name is removing the identity), or a created file (its entry is
    dropped); a replaced file becomes removed. `NotFound` when no
    regular file is there (none, or already removed); `InvalidInput`
    for the other refusals.
- **Identity.** A replaced or removed file is keyed by its canonical
  path when the entry is added (WP-4124). On Unix, replacements of a
  regular file with multiple hard links also record its device and
  inode for alias lookup. Canonical-path matches take precedence.
  A created file is keyed by the canonical path of its deepest existing
  ancestor directory (the anchor) and the path below it
  (`FileKey::Created`). Verified case variants and symlinks to the
  anchor lead to the same created entry, so `#pragma once` and include
  guards work by identity as on disk. The directories below the anchor are the
  overlay's, implied by its created files: there are no empty created
  directories, and a created directory's identity is distinct from every
  directory on disk's. The entry's own path is kept for `paths()`,
  `created_paths()` and `load_failures()` only.
- **Resolution.** A path the disk has is the disk's (a removed file:
  `Missing`; a replaced one: the overlay's content). A path the disk does
  not have is resolved against the created entries: no system call
  unless some created path has the path's last component (or the path
  has a `..`), then one `stat` per missing ancestor up to the anchor.
  The anchor is canonicalized, and directory probes and their results
  are cached in `DirCache`. A `..` after a created directory
  leaves it lexically (a created directory holds no symbolic link) and
  the result is resolved again from the start (at most 64 times); a
  file on disk reached that way is `Disk { redirected: Some(path) }`,
  the path to open.
- `set_overlay(Arc<Overlay>)` on a `SourceManager`, before any load
  (only the first call has an effect; an empty overlay is none, so that
  a run with an empty overlay is byte-identical to one without);
  `overlay() -> Option<&Arc<Overlay>>`. A restored snapshot has none.
- **Loads.** `load_file` / `load_regular_file` open, `fstat` and
  identify the file as always (the file must exist and be regular where
  that is asked); then a removed identity is not found, a replaced
  identity's buffer is the overlay's bytes, else the file is read. Only
  when the `open` fails does a load ask the overlay for a created file
  (or a `..` out of a created directory, which loads what it reaches; a
  created directory is `IsADirectory`). Decoding, the load report
  (invalid UTF-8, a byte-order mark kept in the text), the
  one-buffer-per-identity rule, the location-space limit and the
  buffer's name (the path as first given: `__FILE__`, diagnostics) are
  those of the same bytes on disk. `file_origin` is `FileOrigin::Overlay`
  for replaced and created files (`Overlay::state` tells them apart);
  `original_bytes` is the overlay's bytes. A file the overlay does not
  name is `Disk`, as without an overlay. Loads reuse the source
  manager's canonical path and hard-link identity for the overlay lookup.
- `load_regular_file_expecting`: for a replaced identity the caller's
  expected text (a module file's copy of the disk's) is not used; the
  overlay's bytes are loaded and the text handed back; a created path
  loads as `load_file`.
- `add_lazy_file` of a replaced identity answers `LazyFile::Changed`
  (the recorded length and hash are the disk's), of a removed one
  `LazyFile::Missing`. `is_regular_file(path)`: through the overlay.
- **Lazy contents.** `replace_with` / `create_with` take a `Loader`
  (`Box<dyn Fn() -> io::Result<Arc<[u8]>> + Send + Sync>`) in place of
  the bytes; the path's checks and the key are taken when the entry is
  added, only the bytes wait. `Overlay` is `Send + Sync` and shared as
  `Arc<Overlay>` by any number of runs; a loader is called at most once
  per overlay, by the first run that reads the entry (others reading it
  meanwhile wait), and its result, bytes or error, is kept for the
  overlay's life. A loader must not start a run that reads the same
  entry. A file is read when it is loaded (an `#include`, a
  `__has_include` that finds it: header search loads what it finds),
  by `#embed` and by `__has_embed`; existence queries (`is_file`,
  listings, `contains`, `state`) never read it. A failed loader's file
  exists and cannot be read, which header search treats as not found;
  the run's `SourceManager::overlay_failures()` (a `LoadFailures`
  handle, which header search's `OverlayFs` notes into as well) lists
  each failed entry the run read once, with the loader's error text, in
  the order read (the front-end entry's `FrontEndReport::
  overlay_failures`); `Overlay::load_failures()` lists every failure.
- **Header search** (`kiln_pp::OverlayFs`, chosen by the driver only for
  a run with an overlay; `RealFs` has no overlay code): each of
  `HeaderFs`'s queries (`dir_identity`, `is_dir`, `is_file`, `list_dir`,
  `list_dirs`, `open`, `identify`, `read`) answers for the tree the overlay
  describes, through the one resolver; a listing has the names the
  overlay creates in the directory merged in (and keeps a removed name:
  a listed name only permits the `open`, which answers). Header search's
  caches (listings after misses, directory identities) are filled
  through it, so they hold the overlay's view. The search list is built
  over it: a directory only the overlay makes exist is kept, and `-I d
  -I ./d` is one directory. Costs over `RealFs`: a query the disk
  answers costs what it costs there (plus a map lookup for a file when
  the overlay replaces or removes files); a miss costs nothing more
  unless the overlay creates a path with its last component; a listing
  costs one more `stat` per directory when the overlay creates files.
- **Caches that hold a file's content.** A module file records its
  inputs' text and checks them by size and hash against the disk: an
  imported module file whose file table names a replaced or removed
  file is refused with the fatal `pp_module_file_overlaid` (`module file
  '<m>' was built from '<f>', which the overlay replaces or removes`). A
  module file records its inputs but not its lookups, so it cannot be
  checked against a created file that would shadow an input or answer a
  `__has_include`: under an overlay that creates any file every imported
  module file is refused with the fatal `pp_module_file_overlay_creates`
  (`module file '<m>' cannot be checked against '<f>', which the overlay
  creates`, naming the first created path), `import std;` included. The
  front-end entry refuses a module file of the command line up front
  (spec/driver.md "Front-end library entry"). A PCH is never consumed
  under the entry. Validating module files against the overlay instead
  is stage 3 (WP-2392).
- **Stated limits.** Created names match byte for byte (on a
  case-insensitive volume a copy would also find `New.h` as `new.h`);
  `-fkiln-source-path-style=gcc` keeps the search path for a created
  file (no `realpath`); a symbolic link elsewhere on disk that points
  into a created path dangles in the run (the copy would follow it); the
  tree must not change, for the paths the overlay names, between
  building the overlay and the end of the run; removed directories and
  empty created directories cannot be expressed; response files,
  ignorelists, the PCH probe, the predefines and toolchain probing read
  the disk, and an evaluation session takes no overlay.
- Snapshots: the overlay is configuration, not stored; an overlaid buffer
  is written with its text inline, as a lazy buffer whose recorded copy
  was used. An identify-only entry for an overlay-created file has no
  on-disk `identified_path`, so after a snapshot restore `rebuild_by_path`
  cannot re-index it and a later include of that overlay-created file gets
  a new `FileId` (known identity split).

## Phase-1 decoding
Files are decoded as UTF-8; each maximal invalid subsequence (as
`std::str::Utf8Chunks` defines it) becomes one U+FFFD, recorded in
`LoadReport` with its offset in the decoded text and the original bytes.
This crate never emits diagnostics; kiln_pp/kiln_diag report the
replacements (once per file, on first entry). A UTF-8 BOM is kept in the
text; skipping it is the lexer's job.

## Identifiers and hashing
- `kiln_source::symbol::{Symbol, Interner}`: the thread-safe identifier
  interner (moved here from kiln_lex, which re-exports it, so that
  kiln_ast stores `Symbol`s without linking the lexer; spec/types.md §17
  T2). `Symbol` is a 4-byte dense index; `Symbol::from_index` is the
  inverse of `index()` for packed encodings.
- Content hash: `kiln_source::hash::{content_hash, fnv1a64_extend,
  FNV_OFFSET}`, FNV-1a 64 (offset basis `0xcbf29ce484222325`, prime
  `0x100000001b3`). It is the one hash of file contents that module files
  record (spec/modules.md §11.3 capsule checksums, §11.11 file table);
  kiln_pp's `bmi::checksum` delegates to it. Not a defence against
  deliberate collisions: a module file is trusted input.
- `kiln_source::fx::{FxHasher, FxBuildHasher, FxHashMap, FxHashSet}`: the
  rustc `FxHash`, used by every compiler-internal hash table.
- `Interner::intern` / `get` first probe a small per-thread cache
  (4096 direct-mapped slots of `hash tag | Symbol`). A hit is verified by
  comparing the candidate symbol's text, so the cache is shared safely by
  every interner on the thread (strings are unique per interner); a miss
  takes the lock. The cache only changes speed, never results.

## Snapshots
`SourceManager` and `Interner` implement `kiln_snap::Snap` as hand-written
roots (spec/snap.md "Hand-written roots"; prototype WP-1377, not yet used
by the compiler). `FileId`, `Loc`, `Span`, `Symbol` and the table records
derive it. The field classification tables are at the impls
(`src/manager/snap.rs`, `src/symbol/snap.rs`).

- **Tables are data.** Buffer entries, ranges, expansion entries, macro
  names, presumed names, file kinds, include-guard suggestions, gcc
  spellings, volatile event locations (`volatile_locs`, WP-4976) and the
  allocation frontiers are written as they are, so every
  `FileId` and `Loc` is unchanged and content added after the restore gets
  the ids and locations it would have got in the original. This includes
  any captured spelling on an inclusion range. The file-name observations
  used while comparing header-unit import contexts are transient.
- **File text is not stored.** A buffer read from disk is written as its
  path and the content hash of its decoded text and restored as a lazy
  buffer of that path (`Origin::Lazy`, the `add_lazy_file` mechanism): the
  file is read on first use and checked against length and hash; a file
  that changed makes the buffer unavailable (no line or column is
  reported) and a later load of it gets a new buffer, exactly as for a
  module file's lazy buffer. Its load report is recomputed on that read.
  Virtual buffers (`<built-in>`, `<command line>`, `<scratch space>`) are
  carried inline, and so is a lazy buffer whose recorded copy was used. A
  lazy buffer not read yet loses its copy closure. An identify-only entry
  (`FileOrigin::Identified`, tag `IDENTIFIED = 3`) is written with only its
  optional on-disk `identified_path` (zero content bytes, zero hash,
  `start == 0`, `len == 0`) and restored as identify-only without reading
  the file.
- **Rebuilt**: the canonical-path and alias index (`by_path`) by
  identifying each on-disk buffer's path and each identify-only entry's
  `identified_path` (joined onto `work_dir`) in id order. The latest
  recorded buffer for an identity is its current buffer. An entry with
  `identified_path == None`, such as a virtual or overlay-created
  identify-only entry, is skipped. Line-start tables are rebuilt on
  first use.
  **Transient**: the lookup hints. **Configuration** (not stored, set by
  the consumer): the macro prefix map, the source path style, and
  `work_dir` (relative lazy buffer paths resolve against `work_dir` on
  demand, and installing a fixed `work_dir` rebuilds `by_path` when any
  restored entry has a relative disk path).
- A buffer name is its path as given (`to_string_lossy`): a non-UTF-8 path
  is restored lossily.
- Decoding validates what queries rely on: ranges tile file space in order
  and each loaded buffer's own range sits at its recorded `start` (relaxed
  from strictly `FileId`-monotonic starts because promoting an earlier
  identify-only `FileId` in place allocates its own range after already
  allocated ranges; identify-only entries own no range), expansion entries
  tile macro space with every link pointing below the entry, one macro name
  per macro entry, frontiers equal the table ends, sorted file kinds, and
  every index in range, and `volatile_locs` are sorted in-range file
  locations. The `phys_line` of a `#line` directive in a disk
  buffer
  cannot be checked before the text is read: it is checked when the
  buffer is read, and a directive that does not hold the physical line
  of its offset makes the buffer unavailable, as a changed file does
  (`presumed_line_col` also saturates instead of underflowing).
- **A changed file is reported by its consumer.** A restored buffer whose
  file no longer has the recorded length and hash is unavailable and is
  listed by `lazy_fallbacks` (as `Unavailable`); the PCH snapshot
  consumer turns that into a fatal error (spec/pch.md "Consumer"), since the restored state was built from the old text.
- `Interner` writes its strings in symbol order and restores them by
  interning in order into a fresh interner (refusing a duplicate), so
  every `Symbol` is unchanged; restore it before anything interns.

## Limits
File ranges share 2^31 positions (each buffer and each inclusion uses
`len + 1`), expansion
entries another 2^31 (`len + 1` each). Exhaustion is reported as
`LoadError::LocSpaceExhausted` / `LocSpaceExhausted`, never a panic.

## Invariants
- `Loc` and `Span` are `Copy`, 4/8 bytes (static assertions).
- Line tables are computed lazily and once per buffer.
- No dependency on diagnostics; decode errors are data (`LoadReport`).
- One own location range per buffer, allocated at first load, plus one
  range per `add_inclusion`; every range maps to exactly one buffer.

## Tests (`crates/kiln_source/tests/unit.rs`, arena unit tests in `src/arena.rs`)
- Round-trip `line_col` on CRLF, LF, mixed (incl. lone CR), empty and
  trailing-newline-less files, against a reference model, at every offset
  including EOF; `line_text` strips terminators; byte columns.
- Invalid UTF-8 replacement positions and original bytes.
- Canonical-path and device/inode identity (`..`, `.`, symlink, hard link),
  directory and missing-file errors, and distinct virtual buffers.
  Source-manager tests inject inode drift through identify, load, and
  snapshot restore and verify alias lookup after replacing a stale lazy
  buffer. Driver tests compare guard and pragma-once alias behavior,
  builtins, and dependencies with clang 19 and 22.
- The overlay (`tests/overlay.rs`): an entry keyed by identity (another
  spelling, a symbolic link, a hard link), refused for a missing file and
  a directory; loads take its bytes with `FileOrigin::Overlay` and the
  load report of the same bytes on disk; `load_regular_file_expecting`
  and `add_lazy_file` of an overlaid file; an empty overlay is none;
  `create` / `remove` / `write` and each refusal, the state of each
  sequence of edits; created and removed files (and `..` out of a
  created directory) load as in the edited tree; `resolve` of every kind
  of path; lazy contents (one call over two source managers, a sticky
  failure noted once per run). Header search's view (`kiln_pp`
  `tests/overlay_fs.rs`): each `HeaderFs` query over the overlay equals
  `RealFs` over a copy of the tree with the edit applied, path by path
  (relative, absolute, `.`, `..`, symbolic links); header search's
  listing caches and search list; a miss the overlay cannot have costs
  no query; a lookup log replayed under another view. The front-end
  runs over a copied tree: `kiln_driver` `tests/front_end_overlay.rs`
  (replacements) and `tests/front_end_overlay_create.rs` (created and
  removed files by every route, a created search directory, `#embed`,
  `#pragma once` and guards, the main input, listings, `..`, consulted
  paths, concurrent runs, module-file refusals, replacements only, lazy
  contents over sixteen concurrent runs).
- Location partitioning and `offset_of` round trip over many buffers.
- Expansion/spelling mapping for nested macro expansions (macro body inside
  macro body, macro argument spelled in another expansion, macro name
  token produced by an expansion, multi-line invocation range),
  "expanded from" walk, unknown macro locations.
- Presumed locations: name change and inheritance, out-of-order and
  replacing directives, macro locations, saturation.
- Text borrows survive concurrent appends; sharing across threads.
- Editable file ranges and expansion entries: hand-built split argument
  runs and the entry listing (`tests/unit.rs`); end to end over real
  expansions, every edge case above pinned (including `_Pragma` and
  `__COUNTER__` refusals across rules 1–4, WP-4976) plus a soundness check of
  every token pair of macro-heavy sources (the edited text holds a
  location of each token of the range and no token outside it, other
  than another use of an argument of the range) in `kiln_pp`
  `tests/editable_range.rs`.
- Same-entry fast paths (`entry_bounds`, `same_entry_distance`,
  `spelling_loc`, `span_text`) agree with the slow walk on randomized
  nested expansions.
- Inclusion ranges alias their buffer (offsets, lines, presumed lines,
  text) and report their include location, also for macro locations.
- The gcc source path style: recorded spelling, canonicalized only for a
  system directory and only when shorter, first record wins, `#line`
  names and the main file kept.
- Snapshots (`tests/snap.rs`): every query over every location and buffer
  equal after a round trip; content added after the restore gets the same
  ids and locations; equal canonical bytes; disk text not stored and a
  changed file unavailable; truncation and bit flips are errors or
  decode to a value whose queries do not panic; interner symbols kept.

## Open questions
1. **`#line` state per inclusion.** Inclusion ranges (WP-056) give
   every location its include stack, but `#line` directives are still
   stored per buffer: a diagnostic about an earlier inclusion emitted
   after a later inclusion re-added different directives would see the
   later ones. clang keeps line tables per `FileID`. Not observable for
   `-E` or for diagnostics emitted while preprocessing.
2. **Scratch buffer.** `##`/`#`/builtin-macro results need spelling text.
   `add_virtual` per result works but costs one entry per pasted token; a
   chunked scratch buffer (clang's `ScratchBuffer`) would be cheaper.
3. GNU line-marker flags 1/2 (`# 33 "x.h" 1`: enter/leave) are not
   stored; needed only for preprocessed input. Flags 3/4 are file-kind
   marks (WP-063).
