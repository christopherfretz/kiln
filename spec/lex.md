# spec: kiln_lex — translation phases 1–3

Standard: [lex.phases] phases 1–3, [lex.charset], [lex.pptoken], [lex.comment],
[lex.header], [lex.ppnumber], [lex.name], [lex.universal.char],
[lex.operators], [lex.digraph], [lex.ccon]/[lex.string]/[lex.ext],
[lex.icon]/[lex.fcon] (classification and values, module
`kiln_lex::literal`; types and exact floating values are kiln_sema's /
kiln_oven's). Keyword classification ([lex.key]) is the parser's job.

Status: implemented by WP-010 (pp-tokens) and WP-011 (literals, `\N{}`
names, header-name diagnostics, full NFC check) in `crates/kiln_lex`.

## Scope
Input: one buffer (a `FileId` of kiln_source, whole or a byte range).
Output: a pull stream of **pp-tokens** with spans and flags, plus
diagnostics **as data**. The lexer never expands macros, never processes
directives and never evaluates literals. kiln_pp drives it one token at a
time and steers it with two controls: `in_directive` and `LexMode`.

`kiln_lex` depends only on `kiln_source`. It does **not** depend on
`kiln_diag`: it records `LexDiag { kind, span }` and kiln_pp maps each
`LexDiagKind` to a `kiln_diag` id (and drops them in skipped groups).

## Interface
```rust
pub struct Lexer<'a> { /* private */ }
impl<'a> Lexer<'a> {
    // `base` = Loc of byte 0 of the file text (sm.loc(file, 0), or the
    // per-inclusion range base); token Loc = base.with_offset(byte offset).
    pub fn new(sm: &'a SourceManager, interner: &'a Interner, file: FileId,
               base: Loc, opts: LexOptions) -> Self;
    // Sub-range (scratch buffers, _Pragma): panics if the range is not on
    // char boundaries. BOM skipped only if range starts at 0. No NoNewlineAtEof.
    pub fn new_in_range(sm, interner, file, range: Range<u32>, base, opts) -> Self;
    pub fn next(&mut self) -> Token;            // Eof forever after the end
    pub fn set_mode(&mut self, LexMode);  pub fn mode(&self) -> LexMode;
    pub fn set_in_directive(&mut self, bool); pub fn in_directive(&self) -> bool;
    pub fn set_keep_comments(&mut self, bool);
    pub fn spelling(&self, &Token) -> Cow<'a, str>;
    pub fn diagnostics(&self) -> &[LexDiag]; pub fn take_diagnostics(&mut self) -> Vec<LexDiag>;
    pub fn offset(&self) -> u32; // + options(), file(), interner(), source_manager()
    pub fn skip_plain_line_rest(&mut self) -> bool; // skipped-group fast path (WP-056)
    pub fn peek_macro_name_readonly(&self, dir_hi: Loc, is_define: bool)
        -> (Option<String>, Span, bool); // read-only skipped #define/#undef name peek (WP-3970)
}
pub struct Token { pub kind: TokKind, pub span: Span, pub flags: TokFlags } // Copy, <= 20 bytes
pub enum TokKind {
    Identifier(Symbol),     // interned, UCNs resolved ([lex.name]/1: same identifier)
    PpNumber,
    CharLit(Encoding), StringLit(Encoding), RawStringLit(Encoding), // incl. ud-suffix
    HeaderName,             // only in LexMode::HeaderName
    Punct(Punct),           // digraphs map to the primary Punct + DIGRAPH flag
    Other(char),            // [lex.pptoken]/2 single character (ill-formed if non-ASCII)
    Unknown,                // recovery token: unterminated/empty literal, bad UCN
    Comment,                // only with keep_comments
    Eod, Eof,
}
pub enum Encoding { Ordinary, Wide, Utf8, Utf16, Utf32 }
pub struct TokFlags(u8); // LEADING_SPACE START_OF_LINE NEEDS_CLEANING DIGRAPH HAS_UCN UD_SUFFIX
pub struct LexOptions { std: Std, c: Option<CStd> /*None = C++*/, gnu: bool /*false*/,
                        trigraphs: bool /*false*/, dollar_in_identifiers: bool /*true*/,
                        keep_comments: bool /*false*/, reflection: bool /*false*/,
                        preprocessed_output: bool /*false*/ }   // Default: Std::Cxx26
pub enum CStd { C89, C99, C11, C17, C23 }  // ordered; see "C mode"
pub enum LexMode { Normal, HeaderName }
pub struct Interner;  // thread-safe (&self), Symbol(u32); shared by all lexers of a TU
pub fn spelling(sm, &Token, &LexOptions) -> Cow<str>; pub fn clean(text, TokKind, trigraphs) -> String;
pub fn source_offset(text, TokKind, trigraphs, spelling_offset: usize) -> usize; // spelling -> source byte
pub enum NameMatch { Exact(char), Loose(char) }        // + .char()
pub fn lookup_char_name(name: &str) -> Option<NameMatch>; // \N{} names; never allocates
pub mod literal;                                         // see "Literals" below
pub fn dump(sm, &LexOptions, &[Token]) -> String; pub fn dump_source(text, LexOptions) -> String;
pub fn token_end(sm, &Interner, loc: Loc, LexOptions) -> Option<Loc>;  // see "End of a token"
pub fn token_range(sm, &Interner, first: Loc, last: Loc, LexOptions)
    -> Option<(FileId, u32, u32)>;                                   // see "Token ranges"
pub fn token_end_split(sm, &Interner, loc, LexOptions, &HashSet<Loc, S>) -> Option<Loc>;
pub fn token_range_split(sm, &Interner, first, last, LexOptions, &HashSet<Loc, S>)
    -> Option<(FileId, u32, u32)>;                                   // split `>` (WP-2542)
```
`Punct` covers every [lex.operators] token plus `^^`, `[:`, `:]` (C++26
with `LexOptions::reflection`, P2996). `Punct::as_str()` is the primary spelling, `name()` clang's kind name.

### End of a token (`token_end.rs`, WP-2150)
`token_end(sm, interner, loc, opts)` is the end (exclusive) of the
preprocessing token that starts at `loc`, for tooling clients that hold
a token's start and need its range. It lexes exactly one token
([lex.pptoken]/3, the longest one; phases 1 and 2 applied, so a token
continued over a `\`-newline ends after its last spliced character):
- **File location**: a lexer over the rest of the buffer, in
  `LexMode::Normal` (never a header-name) with comments skipped; the end
  is the token's end, in the same buffer range as `loc` (an inclusion
  range stays one). `None` when `loc` is the end of the buffer, is not
  on a character boundary, or the first token lexed from it starts later
  (whitespace or a comment is at `loc`). A `loc` inside a token gives the
  end of the token lexed from there.
- **Macro location**: the token is measured at `spelling_loc(loc)` (a
  file location: the `#define`, the argument as written, or a scratch
  buffer for a `#`, `##` or `_Pragma` result) and the end is that many
  bytes past `loc` in `loc`'s own expansion entry, so `spelling_loc` of
  the end is the end of the spelled token; `None` when the end would
  leave the entry. This is not clang's `Lexer::getLocForEndOfToken`,
  which gives a macro location an end only when its token ends every
  expansion it is in: that is
  `SourceManager::file_loc_at_macro_end(token_end(..))`.
- Invalid and unknown locations: `None`. Identifiers are interned into
  `interner`; lexer diagnostics are dropped.
- **A split `>`** (WP-2542): the lexer cannot know that the parser took
  the first `>` of a `>>`, `>=` or `>>=` as the end of a template
  argument list ([temp.names]/4). `token_end_split(.., split_greaters)`
  takes the set the parser recorded (`Ast::split_greaters`, spec/ast.md
  §21.2): a `loc` in it whose spelled character is `>` ends one byte
  later, in `loc`'s own entry; any other `loc` is `token_end`.
  `token_range_split` is `token_range` with that end.
Sema's own `token_end` (spec/sema.md §7.10.1) is a cheaper measure of the
tokens it holds and stays separate. Tests: `tests/token_end.rs`, and
`kiln_pp` `tests/editable_range.rs` (every token of preprocessed
sources, macro locations included).

### Token ranges (`token_range`, WP-2328)
`token_range(sm, interner, first, last, opts) -> Option<(FileId, u32,
u32)>` is the file text from the start of the token at `first` to the
end of the token at `last` (byte offsets in `text(file)`, end exclusive),
from the source manager alone, after the unit is built: `token_end` of
`last` (above), then `SourceManager::editable_file_range` of the span
(spec/source.md "Editable file ranges"), which is the one rule for every
client: the range is file text when both tokens are; when both lie in
one use of one macro argument, the argument as written; when the range
covers whole macro invocations (it starts at the start and ends at the
end of every expansion it is in), the invocations, from the macro name
through the closing `)` (the name alone for an object-like macro),
which wins when both apply (`ID(k + 1)` with `#define ID(x) x` is the
invocation, as in clang's `makeFileCharRange`);
anything else, `None` (a token of a replacement list that is not its
first or last, two different arguments, a range from the file into the
middle of an expansion, a pasted token, whose spelling is a scratch
buffer). An empty or reversed range is `None` too. The fix-its of
spec/sema.md §7.10.1 place their edits with the same
`editable_range`, so a fix-it and a tooling client never disagree. Tests:
`kiln_pp` `tests/editable_range.rs` (`token_range_from_token_starts`:
file text, one argument, a whole function-like and object-like
invocation, an end in a macro body, ends in different arguments, a
stringized and a pasted token).

### Allocation
`next()` does not allocate except: interning a new identifier spelling;
identifiers containing UCNs, `$` or splices (built in a reused scratch
buffer); the NFC check of an identifier with a non-ASCII character that is
not NFC_QC=Yes (full normalization); recording a diagnostic. `spelling()` borrows unless
`NEEDS_CLEANING`.

## Behavior
### Phases 1–2 ([lex.phases]/1.1–1.2)
- Input is UTF-8 (kiln_source guarantees it). A BOM at offset 0 is skipped.
- Invalid UTF-8 (WP-1267; clang 19 and 22 agree). kiln_source replaces
  each maximal invalid sequence with U+FFFD and lists it in
  `load_report(file).replacements`; the lexer and the literal decoders
  look a U+FFFD up there (a binary search, only on the cold path; a
  U+FFFD spelled in valid UTF-8 is an ordinary character). In a comment
  or a skipped group it is accepted silently. Elsewhere outside a literal
  it records `InvalidUtf8` (`lex_invalid_utf8`, "source file is not valid
  UTF-8", Error) and is dropped, as whitespace: it ends an identifier. In a
  directive it is an `Other` token with no diagnostic (clang: an unknown
  token). Inside a literal it is the decoders' job (Literals, below).
- Lines end in `\n`, `\r\n` or lone `\r` (kiln_source's rule).
- Trigraphs are translated only with `trigraphs: true` (pre-C++17 mode):
  `TrigraphConverted`. With them off, a trigraph inside a literal or a
  `??x` punctuator sequence records `TrigraphIgnored`. A trigraph is never
  formed across a splice (phase 1 precedes phase 2).
- Line splice: `\` (or `??/` with trigraphs), optional horizontal whitespace
  (`BackslashNewlineSpace`, still spliced, as clang), newline. Following
  clang (`Lexer::getEscapedNewLineSize`, under both `-fclang-compat=22` and
  `-fclang-compat=19`; WP-3802), both `\r\n` and `\n\r` after the backslash
  are consumed as one line splice (GCC 14/16 instead ends the splice at
  `\n` and leaves the `\r` as a separate line ending; unescaped `\n\r`
  remains two line endings for line numbering). Splices may occur anywhere,
  including inside tokens, string literals, `//` comments, block comment
  closers (`*/`), and `#error`/`#warning` text. A splice at end of file
  records `BackslashNewlineEof`. A splice is not whitespace.
- A token's span starts at the line splices directly before the token, so
  a caller that lexes text itself gets the token's first byte from
  `Token::span.lo` with `kiln_lex::skip_line_splices(text, lo, trigraphs)`,
  `trigraphs` being the unit's `LexOptions::trigraphs` (WP-6991). In
  `x \` newline `name` the span of `name` starts at offset 2 and has 6
  bytes, and the call gives 4, where the 4 bytes of `name` are.
  `PpRecord::written_range` does this step itself (spec/pp.md "Written
  ranges").
- Splicing is not applied inside a raw string body ([lex.pptoken]/3.1): the
  body is lexed from the raw bytes.
- Phase-2 work is not done during decoding of the common case: tokens are
  scanned after lexing and `NEEDS_CLEANING` is set iff a splice (or a
  translated trigraph) occurs in the token's bytes outside a raw body. The
  clean-run cursor (`clean_until`) scans from `max(start, clean_until)` up
  to `end` plus a bounded adaptive chunk (`0` on the first refill, growing
  `64 -> 256 -> 1024 -> 4096` bytes, clamped to the lexer's range end), so
  no byte is rescanned and a lexer over a range scans at most the bytes it
  lexes plus a constant (`<= 4 KiB`; `0` extra bytes for a single-token
  lexer; WP-3802).
- A file not ending in newline records `NoNewlineAtEof` (whole-file lexers
  only).
- A whole-file lexer's `Eof` is placed on the file's final newline (one `\n`
  or `\r`, or a `\r\n` / `\n\r` pair) when the file ends in one, else at its
  end: a diagnostic at the end of the file names its last line (clang
  `Preprocessor::getCurLexerEndPos`; WP-3846,
  `lex.phases/eof-diagnostic-on-last-line.cpp`).
- NUL is whitespace (`NullCharacter`). Non-ASCII whitespace (U+0085, U+00A0,
  U+1680, U+180E, U+2000–200A, U+2028/9, U+202F, U+205F, U+3000) is
  whitespace with `UnicodeWhitespace` (clang's compile-mode extension).

### Phase 3 ([lex.pptoken])
- Maximal munch, with the standard's exceptions:
  - `<::` not followed by `:` or `>` is `<` `::` (C++11+).
  - C++26: `[::` not followed by `:` is `[` `::`; `[:>` is `[` `:>`; `[:`
    and `:]` are splice brackets; `^^` is one token — only with
    `LexOptions::reflection` (`-freflection`, WP-267), as in clang and
    GCC 16. Before C++26, or without the option, these lex as their
    components.
  - `<=>` is one token from C++20; before, `<=` `>` with `SpaceshipCompat`.
  - Raw strings: prefix `R`, `LR`, `u8R`, `uR`, `UR` (C++11+); delimiter of
    ≤16 d-chars (C++26 adds `$ @ \``) — too long or invalid char: diagnose,
    skip to the next `"`, produce `Unknown`. No `)delim"` before end of input:
    `UnterminatedRawString`, `Unknown` to end of file.
- Literal prefixes: `L` always; `u`/`U`/`u8` strings and raw strings C++11+;
  `u8` characters C++17+. A prefix not available is an identifier.
- Quoted literals end at the matching quote; `\` skips the next character.
  A newline or end of file first: `Unterminated{String,Char}` and an `Unknown`
  token to end of line. `''`: `EmptyCharLiteral`, `Unknown`.
- ud-suffix (C++11+, [lex.ext]): an identifier immediately after a literal
  is part of it if it starts with `_`, or is a standard suffix (`s`, `sv`
  after strings; clang's rule); otherwise `ReservedUdSuffix` and the
  identifier is a separate token. Sets `UD_SUFFIX`.
- pp-number ([lex.ppnumber]): `digit` or `. digit`, then identifier-continue
  characters (incl. UCNs), `.`, `e±`/`E±`, `p±`/`P±` (C++17+; before, only
  when the number is a hexadecimal float, the clang extension), `'` followed
  by a digit or nondigit (C++14+).
- Identifiers ([lex.name]): `XID_Start`/`_` then `XID_Continue` (Unicode
  15.1 tables in `unicode_tables.rs`, generated by
  `scripts/gen-unicode-tables.py`), UCNs (`\uXXXX`, `\UXXXXXXXX`, `\u{…}`,
  `\N{…}`), and `$` (if enabled, `DollarInIdentifier`). C uses its own
  tables before C23 ("C mode"). Recovery follows clang 19
  (`LexUnicodeIdentifierStart`, `tryConsumeIdentifier{UCN,UTF8Char}`):
  a UTF-8 character that cannot start an identifier is dropped with an
  error (`CharNotAllowedInIdentifier { at_start: true }`, "not allowed at
  the start of an identifier", when it may continue one; else
  `InvalidChar`, "unexpected character"), and the next token loses its
  line-start and leading-space flags; in a directive or with
  `preprocessed_output` it is a silent `Other(c)`. A UCN that cannot start
  one is a silent `Unknown` (the parser diagnoses it). Inside an
  identifier, a disallowed non-ASCII character (UTF-8 or UCN) is kept with
  `CharNotAllowedInIdentifier { at_start: false }` (not recorded in a
  directive or `-E`); ASCII and whitespace end the identifier. Every
  accepted non-ASCII identifier character that C99 Annex D rejects (or
  rejects initially) records `C99CompatUnicodeId` (clang
  `warn_c99_compat_unicode_id`, `-Wc99-compat`, off by default; at the
  start only outside directives and `-E`). In C++ and C23, clang's
  mathematical notation profile (UAX #31: `∂ ∇ ∞` and their bold/italic
  forms anywhere, super- and subscript digits after the first character)
  is accepted with `MathematicalNotation` (clang `ext_mathematical_notation`,
  `-Wmathematical-notation-identifier-extension`), recorded where
  `C99CompatUnicodeId` is. Unicode whitespace (UTF-8 or
  UCN) is whitespace with `UnicodeWhitespace`, except with
  `preprocessed_output`, where it is a silent `Other`/`Unknown` token as in
  clang. An identifier that is not in NFC records
  `IdentifierNotNfc`: NFC_QC=Yes-only text is accepted without work,
  otherwise the identifier is normalized (UAX #15, tables generated from
  UCD 15.1) and compared.
- `\N{name}` ([lex.universal.char]/3): the name or any alias of
  NameAliases.txt (all five types), Hangul syllable names, and the NR2
  ranges (`CJK UNIFIED IDEOGRAPH-XXXX`, `TANGUT IDEOGRAPH-XXXX`, …),
  matched exactly.
  A name that matches only under UAX #44-LM2 loose matching (case,
  spaces, `_`, medial `-`) is the named character with the error
  `UcnNameLooseMatch` (clang's recovery); no match is `UcnUnknownName`.
- UCNs outside literals ([lex.universal.char]): surrogates and values above
  U+10FFFF → `UcnInvalidCodePoint`; basic or
  control characters other than `$ @ \`` → `UcnBasicOrControl`; delimited/named
  forms before C++23 record `Ucn{Delimited,Named}Extension`. An invalid UCN
  inside an identifier stays in it (diagnosed); at token start it is
  `Unknown`. A `\` that does not start a UCN is `Other('\\')`.
- Any other character is `Other(c)`; non-ASCII ones are dropped or kept as
  described under identifiers.

### Comments ([lex.comment])
`//` to end of line (splices continue it; `MultiLineLineComment` once
unless the next line also starts with `//`). `/* … */`: first `*/` ends it,
even when split by a splice (`EscapedNewlineBlockCommentEnd`); `/*/` does
not close; `/*` inside records `NestedBlockComment`; unterminated →
`UnterminatedBlockComment`, runs to end of file. A comment is whitespace
(sets `LEADING_SPACE`) unless `keep_comments`, which returns `Comment`
tokens with the usual flags.

`set_record_comments(true)` additionally records the span of every
comment lexed, whether or not it becomes a token; `take_comments` drains
them in source order (`has_comments` is the cheap check). The
preprocessor's comment handler is built on it (spec/pp.md "Comment
handler"). Recording is off by default and costs nothing then.

### Flags
- `START_OF_LINE`: first token of the buffer or after a newline that is not
  inside a comment or spliced. A multi-line block comment does not start a
  line.
- `LEADING_SPACE`: whitespace, NUL, Unicode whitespace or a comment precedes
  the token on its line.
- `NEEDS_CLEANING`, `DIGRAPH`, `HAS_UCN` (spelled with a UCN), `UD_SUFFIX`.
  These and the two above are exact; `-E` printing and `#`/`##` use them.

### C mode (WP-1275)
`LexOptions::c = Some(CStd)` lexes C (spec/driver.md "Language mode").
`std` is then the C++ standard whose rules C shares (c89/c99 → C++98,
c11/c17 → C++11, c23 → C++17), so pp-numbers (C99 6.4.8 hex floats
`0x1p+3` from C99 on), digit separators (C23 6.4.4.1) and `u8`
character constants (C23 6.4.4.5) follow it; the C++-only forms are off,
as `clang-19 -x c` lexes them:
- **Punctuators** (C23 6.4.6): `.*`, `->*` and `<=>` are not tokens
  (`a.*b` is `.` `*`); `::` is one in every C mode, as in clang.
- **`<::`** ([lex.pptoken]/3.2) is C++'s rule: in C `<:` is always the
  digraph (`a<::b` is `a` `<:` `:` `b`).
- **No digraphs in strict C89** (WP-1331; C95 6.4.6/3 added them with
  amendment 1): with `LexOptions::digraphs` false (the driver's
  `LangStd::digraphs`, false for `-std=c89` only) `<:` `:>` `<%` `%>`
  `%:` `%:%:` lex as their separate characters, as in clang 19/22;
  `gnu89` and `iso9899:199409` keep them.
- **No ud-suffixes** (C23 6.4.4, 6.4.5): `"s"_x` is a string and an
  identifier.
- **Raw strings** are a GNU extension of gnu99 and later (`gnu: true`);
  otherwise `R"(…)"` is `R` and a string.
- **Line comments** (C89 3.1.9 has none): gnu89 and C99 on always have
  them. Strict C89 has them when compiling, as clang's lexer does: `//`
  is a comment unless `*` follows it (after any splice) and no line
  comment has been seen yet in this lexer's file (`4 //**/ 2` is `4 / 2`
  until the first `//` comment, `4` after it; a comment in a skipped group
  counts). The first one is reported as `C89LineComment` (clang
  `ext_line_comment`, "// comments are not allowed in this language",
  `-Wcomment`, `-pedantic` only), once per file, not in skipped groups.
  In preprocessed output (`preprocessed_output: true`, set by the driver
  for `-E`) there are none, skipped groups included: `//` is two `/`
  tokens, so `a //**/ b` prints as `a / b` and macros expand on the rest
  of the line.
- **Identifier characters** (C99 6.4.2.1p3 and Annex D, C11 6.4.2.1p3 and
  D.1/D.2, C23 6.4.2.1): C89 and C99 use the C99 Annex D list (its
  "digits" may not start an identifier), C11 and C17 the C11 D.1 ranges
  minus the D.2 combining marks initially, C23 `XID_Start`/`XID_Continue`
  like C++ (`c_ident_tables.rs`, transcribed from the standards; clang 19
  `isAllowedIDChar`). The same tables apply to UTF-8 and UCN spellings and
  to pp-numbers.
- **No UCNs in C89** (and gnu89): `\u`/`\U` never form a UCN. At a token
  start the `\` is `Other('\\')` with `UcnNotValidInC89` (clang
  `warn_ucn_not_valid_in_c89`, "universal character names are only valid
  in C99 or C++; treating as '\\' followed by identifier", `-Wunicode`);
  inside an identifier it ends the identifier, silently (the `\` then
  starts the next token, with the warning). In a literal a UCN is decoded
  but records `UcnNotValidInC89Literal` (clang
  `warn_ucn_not_valid_in_c89_literal`, "universal character names are only
  valid in C99 or C++", `-Wunicode`) after the basic-character check.
- **UCNs naming basic characters** (C11 6.4.3p2): before C23 a UCN for a
  control or basic source character other than `$ @ \`` is
  `UcnBasicOrControl` in literals too (`LiteralOptions::c`), as in
  C++98; C23 allows it in literals, as C++11 does.
- Alternative tokens (`and`, `bitor`, …) are identifiers: the keyword
  tables are the parser's and the preprocessor's (spec/parse.md §1,
  spec/pp.md "C mode"); the lexer has no keywords.

Tests: `crates/kiln_lex/tests/c_mode.rs`, `tests/c/lex/`.

### Assembler-with-cpp (WP-1331)

`LexOptions::asm` (a `.S` input, spec/pp.md "Assembler-with-cpp"): an
unterminated character or string literal, and the empty `''`, are formed
as an unknown token as usual but without a diagnostic, as clang's lexer
under `AsmPreprocessor` (`'` is an ordinary character in assembly).

### Directive and header-name protocol
- `in_directive`: the next newline (not consumed) or end of input yields
  `Eod`; returning `Eod` clears `in_directive`. kiln_pp sets it after a
  `START_OF_LINE` `#`. Do not set it again after an `Eod` at end of input
  (that would yield `Eod` forever).
- `LexMode::HeaderName` applies to exactly the next token (`Comment` tokens
  do not count): `<…>` or `"…"` on one line becomes `HeaderName` (inside
  `"…"`, `\` is an ordinary character, [lex.header]); otherwise the token
  lexes normally. kiln_pp sets it after `include`, `embed`,
  `__has_include(`, `__has_embed(`, `import`. Module directives need nothing
  more from the lexer than exact `START_OF_LINE`.
- `skip_plain_line_rest` (for skipped groups, [cpp.cond]/13): when the
  lexer is in `LexMode::Normal` and not at the start of a line, and the
  logical line provably ends at the next `\n`/`\r`, it moves to that
  terminator and returns true; otherwise it changes nothing and returns
  false. Only a block comment, a raw string literal or a line splice can
  carry a logical line past a terminator, so the rest of the line (`R`)
  qualifies when it is non-empty and holds no `R"`, no `??/` (trigraphs
  on), no `\` as its last non-blank byte, no `//` when compiling strict
  C89 before the file's first line comment ("C mode"), and every `/*` in it is
  followed on the line by a `*/` whose preceding byte is not a `/` that
  could itself open a comment (`/*/`) -- rules that hold whether a given
  `/*` is a comment or sits inside a literal. Afterwards `next()` yields
  exactly the tokens (kinds, spans, flags, `Eod` placement) it would have
  yielded after lexing the skipped tokens (the next token is an `Eod`, a
  line-initial token or `Eof`; only `Eof`'s `LEADING_SPACE` may differ).
  No diagnostics or interning happen for the skipped bytes. kiln_pp uses
  it only where the skipped tokens are discarded unseen (excluded groups;
  the rest of a directive line in a skipped group).
- [lex.header]/2: each `'`, `\`, `//`, `/*` in a header name (and `"` in
  `<…>`) is conditionally-supported and accepted with
  `HeaderNameSpecialChars { seq }` (Extension) on that sequence.

### Spelling
`spelling` = source text with splices removed and (if enabled) trigraphs
translated, UCNs kept as written; the raw body of a raw string is verbatim.
`clean(spelling(t), t.kind, false) == spelling(t)`. Identifiers compare by
`Symbol`, which interns the UCN-resolved text.

### Diagnostics
`LexDiag { kind: LexDiagKind, span }` (`#[non_exhaustive]` enum; each
variant's doc names the clang diagnostic it mirrors).
`LexDiagKind::severity()` gives clang's default class (`Error`, `Warning`,
`Extension` = pedantic/off by default). Recovery never panics on any input;
every token consumes at least one byte except `Eod`/`Eof`.

### Dump format (`dump`, `dump_source`; used by the goldens)
One line per token: `kind 'spelling' [StartOfLine] [LeadingSpace] [UnClean]
[Digraph] [UCN] [UDSuffix]`, with `\n`, `\r`, `\t` escaped. Kind names
follow clang's `-dump-tokens` (`identifier` for keywords too) except the
kiln-only `raw_string_literal` (`wide_raw_string_literal`, …), `other`,
`unknown`, `header_name`, `comment`, `eod`, `eof`.

## Deviations from clang (intentional; all in error or extension territory)
- `p±` in a pp-number from C++17 regardless of hex prefix (standard; clang
  splits `1p+2`).
- C++26 reflection tokens (`^^`, `[:`, `:]`) — clang 19 lacks them.
- In a `"…"` header name `\` is literal (clang treats it as an escape);
  kiln diagnoses it with `HeaderNameSpecialChars` (clang has no such
  diagnostic; it is Extension, off by default).
- `\N{}` accepts all five alias types (clang 19: correction, control,
  alternate only); a loose-matched name of a basic or control character
  records only `UcnBasicOrControl` (clang reports both).
- Literal-module deviations are listed under "Literals".
- No `FormFeedInDirective`/`VerticalTabInDirective`.

## Performance obligations
- Zero allocation per token (see Allocation).
- Cost rule (WP-3802): a lexer over a range (`Lexer::new` or
  `Lexer::new_in_range`) scans at most the bytes it lexes plus a constant
  (never scanning to the end of the buffer for a single-token query), with
  no rescanning of bytes already known clean during a full-file lex.
- Lexing all libc++ headers in under 1.5× clang's raw lexer time; measured
  by the bench harness once it carries a lexer benchmark.

## Tests
- Per-rule tests: `crates/kiln_lex/tests/*.rs` (one file per area; each
  test names its standard section). Phase-2 clean-scan boundary and
  `\<LF><CR>` clang-parity tests (WP-3802): `tests/phases.rs`
  (`lex_phases_2_chunk_boundary_straddle`,
  `lex_phases_2_splice_immediately_after_chunk_boundary`,
  `lex_phases_2_trigraphs_question_and_splices_after_clean_run`,
  `lex_phases_2_splice_lf_cr_clang_parity`), `tests/token_end.rs`
  (`per_token_lexer_scaling_is_linear`, `token_end_client_repro_is_linear`,
  and `#[ignore]` timing harnesses
  `bench_per_token_lexer_and_token_end_scaling`,
  `bench_full_file_bits_stdc_lex`), and `kiln_pp` `tests/print.rs`
  (`preprocess_splice_lf_cr_clang_parity`).
- Goldens: in-crate (`src/golden_tests.rs`), `dump_source` output
  cross-checked against `clang-19 -cc1 -std=c++26 -dump-tokens` modulo the
  deviations above.
- Literals: `tests/literals_escapes.rs`, `literals_values.rs`,
  `literals_numbers.rs`, each test tagged with its section; values
  checked against clang-19 (`static_assert`/`#if`). In-crate goldens
  `golden_lex_literals_tokens` / `golden_lex_literals_values`.
- Unicode: every table name and alias round-trips (exact and loose), all
  11,172 Hangul syllables, NR2 ranges. The full UAX #15 conformance file
  runs with `KILN_UCD_NORMALIZATION_TEST=<path to NormalizationTest.txt>
  cargo test -p kiln_lex -- --ignored nfc`.
- Fuzz: `cargo test -p kiln_lex -- fuzz` — bounded random input (raw bytes
  and token-piece soup) under several option sets: no panic, progress,
  ordered spans, `spelling == clean(raw) == clean(spelling)`; every
  literal and pp-number token is also evaluated (diag ranges ordered and
  inside the spelling, `has_error` consistent, and an error-free unsuffixed
  string re-encoded with `encode_string` decodes to the same units).
  Longer runs: `KILN_LEX_FUZZ_ITERS`, `KILN_LEX_FUZZ_SEED`,
  `KILN_LEX_FUZZ_LEN`. Every fuzzed token also checks
  `NEEDS_CLEANING == (clean(raw) != raw)` (guards the clean-run cursor);
  `lex_phases_sparse_splices_fuzz` covers long clean runs with rare
  splices; `cpp_cond_skip_plain_line_rest_preserves_line_starts` checks
  that skipping never moves a line-initial token or an `Eod`.
- Later: `kiln++ -E -P` vs `clang -E -P` differential (tests/differential/pp/).

## Literals (`kiln_lex::literal`, [lex.ccon] [lex.string] [lex.icon] [lex.fcon] [lex.ext])
The lexer only finds where a literal ends (`\` skips the next character).
Its contents are evaluated on demand from the token's *spelling* by the
`literal` module, as clang's `LiteralSupport` does: a literal that is never
evaluated (skipped group, unused macro) is never diagnosed. kiln_pp
evaluates `#if` numbers and characters and `#line` operands; sema
evaluates the rest. Nothing panics on any string.

```rust
pub struct EncodingParams { pub char_signed: bool, pub wchar_bits: u8 /*16|32*/, pub wchar_signed: bool }
//   consts LINUX_X86_64 (Default), LINUX_AARCH64, WINDOWS
pub struct LiteralOptions { pub std: Std, pub params: EncodingParams, pub char8: Option<bool>, pub clang19_escapes: bool, pub c: Option<CStd> } // new(); Default = C++26 + default params
pub struct LitDiag { pub kind: LexDiagKind, pub range: Range<u32> /* into the spelling */ }
impl LitDiag { pub fn locate(&self, tok: &Token, text: &str, opts: &LexOptions) -> LexDiag; }
pub enum CodeUnits { U8(Vec<u8>), U16(Vec<u16>), U32(Vec<u32>) } // len, is_empty, get, unit_bits, iter
pub struct StringLiteral<'s> { encoding, raw, units: CodeUnits, ud_suffix: Option<&'s str>, diags, has_error, had_error }
pub enum CharType { Char, Int, WChar, Char8, Char16, Char32 }
pub struct CharLiteral<'s> { encoding, ty, chars: u32, value: i64, pp_value: i64, pp_unsigned: bool,
                             ud_suffix, diags, has_error }
pub fn decode_string(spelling: &str, LiteralOptions) -> StringLiteral;           // normal + raw
pub fn decode_unevaluated_string(spelling: &str, LiteralOptions) -> StringLiteral; // [lex.string.uneval]
pub fn decode_char(spelling: &str, LiteralOptions) -> CharLiteral;
pub struct InvalidUtf8<'a> { pub offset: u32 /* U+FFFD in the spelling */, pub bytes: &'a [u8] }
pub fn invalid_utf8<'s>(&'s SourceManager, &Token, spelling: &str, &LexOptions) -> Vec<InvalidUtf8<'s>>;
//   fast exit when the spelling has no 0xEF byte
pub struct SourceBytes<'a> { pub invalid: &'a [InvalidUtf8<'a>], pub concat_prefixed: bool } // Default
pub fn decode_string_from_source<'s>(spelling: &'s str, LiteralOptions, unevaluated: bool, SourceBytes) -> StringLiteral<'s>;
pub fn decode_char_from_source<'s>(spelling: &'s str, LiteralOptions, &[InvalidUtf8]) -> CharLiteral<'s>;
//   decode_string / decode_unevaluated_string / decode_char = these with no invalid bytes
pub fn encode_string(&CodeUnits, Encoding) -> String; // a literal spelling with that value (round-trip)
pub fn classify_number(spelling: &str, Std) -> Number;
pub struct Number<'s> { class: NumberClass<'s>, diags, has_error }
pub enum NumberClass<'s> { Integer(IntegerLiteral<'s>), Floating(FloatLiteral<'s>), Invalid }
pub struct IntegerLiteral<'s> { radix: Radix, digits: Cow<'s, str>, suffix: IntSuffix, ud_suffix, imaginary: bool }
//   value() -> Option<u128>  (the #if value; None = IntegerTooLarge)
pub struct FloatLiteral<'s> { radix, int_digits, frac_digits, exponent: i64, suffix: FloatSuffix, ud_suffix, imaginary: bool }
pub fn is_valid_ud_suffix(s: &str, Std) -> bool;  // clang NumericLiteralParser::isValidUDSuffix
//   parse_f64() / parse_f32(): correctly rounded (ties to even), inf on overflow
pub enum Radix { Binary, Octal, Decimal, Hex }  pub struct IntSuffix { unsigned, size: IntSize }
pub enum IntSize { None, Long, LongLong, Size, BitInt }  // BitInt: C's `wb` (WP-1331)
pub fn classify_number_in(spelling, Std, c: Option<CStd>) -> Number;  // classify_number = c None
pub enum FloatSuffix { None, F, L, F16, F32, F64, F128, BF16 }
```
All of this is additive to the WP-010 interface; the new `LexDiagKind`
variants are additions to a `#[non_exhaustive]` enum.

### Behavior
- Escapes ([lex.ccon]/3, [lex.string]): simple escapes; octal (1–3 digits)
  and `\o{…}`; hex `\x…` and `\x{…}` (delimited forms: C++23, earlier
  `DelimitedEscapeExtension`); `\u`/`\U`/`\u{}`/`\N{}` with
  [lex.universal.char] rules (inside literals any scalar value is allowed
  from C++11; before, basic and control characters are
  `UcnBasicOrControl`); `\e \E \( \{ \[ \%` (GNU, `NonstandardEscape`); anything else `UnknownEscape` (the character
  itself is the value). A numeric escape's value is truncated to the code
  unit width (`HexEscapeTooLarge`/`OctalEscapeTooLarge`).
- Encoding: ordinary and `u8` → UTF-8; `u` → UTF-16; `U` → UTF-32; `L`
  → UTF-16/32 per `wchar_bits`. Numeric escapes produce one code unit
  verbatim.
- Characters: one c-char that is one code unit → its value as `ty`. An
  ordinary literal with several c-chars is `int`, packs 8 bits per c-char
  (last in the low byte, low 32 bits kept; `MultiCharLiteral`,
  `FourCharLiteral` for exactly four, `CharConstantTooLong` beyond four);
  other encodings: `MultiCharNotAllowed`. A c-char needing several code
  units: `CharTooLarge`. `pp_value`/`pp_unsigned` give the `#if` value
  ([cpp.cond]/12) exactly as clang computes it, including x86's
  sign-extended `L` value.
- clang's per-literal `HadError` gating is mirrored exactly (some
  follow-up diagnostics are suppressed after certain errors, e.g. a second
  `\x100`; an empty `\x{}` in a character literal leaves its `}` as a
  c-char), so diagnostic counts match clang on the cross-check corpus.
- ud-suffix ([lex.ext]): split off and returned as spelled; numbers
  accept `_x` (not `__x`) and from C++14 the standard-library suffixes
  (`h min s ms us ns il i if`, C++20 `d y`) as clang's `isValidUDSuffix`.
- GNU imaginary constants (WP-211; clang `NumericLiteralParser`): one
  `i`/`I`/`j`/`J` among the standard suffixes sets `imaginary` (`2.0i`,
  `1.5fi`, `7ui`, `3LLJ`); a second one is an invalid suffix. When the
  whole suffix is also a valid ud-suffix (`1i`, `1il`, `1.0if`) it is
  kept in `ud_suffix` beside the flag and the standard suffix pieces
  stay set, so sema can fall back from a failed literal operator lookup.
  `#if` rejects imaginary literals (`pp_illegal_floating_literal`).
- pp-numbers: binary (C++14; earlier `BinaryLiteralExtension`), octal,
  decimal, hex; hex floats (C++17; `HexFloatExtension`); digit separators
  (C++14; `DigitSeparatorPosition`); integer suffixes `u`, `l`, `ll`, `z`
  (C++23; `SizeSuffixExtension`) in any legal order and case, and in C
  only (`classify_number_in` with `c` set; WP-1331) `wb` / `WB` (not
  `wB` / `Wb`; C23 6.4.4.1) with `u` / `U` before or after, never with
  `l`/`ll`/`z`: `IntSize::BitInt`, diagnosed at the literal's start with
  `BitIntSuffixExtension` before C23 (`lit_bit_int_suffix_ext`, "a C23
  extension" [-Wc23-extensions]) and `BitIntSuffixCompat` from C23 on
  (`lit_bit_int_suffix_compat`, off-by-default [-Wpre-c23-compat]); in
  C++ `1wb` stays an invalid suffix, as clang 19/22; float
  suffixes `f l f16 f32 f64 f128 bf16` (see "Extended floating
  suffixes"). Diagnostics follow clang's
  `NumericLiteralParser` (`InvalidDigit`, `InvalidSuffix`,
  `ExponentNoDigits`, `HexFloatNoExponent`, …).
- Invalid UTF-8 in the source (WP-1267, clang `CopyStringFragment` /
  `CharLiteralParser`): in an ordinary literal, not part of a concatenation
  with a prefixed piece, the source bytes are kept unchanged as code units
  (a character literal takes each byte as a c-char, so `'a<E9>'` is a
  multi-character constant) and `InvalidEncoding { error: false }` records
  the `-Winvalid-source-encoding` warning (`lit_bad_string_encoding_warn` /
  `lit_bad_char_encoding_warn`, ExtWarn, on by default, "illegal character
  encoding in string|character literal"). Otherwise (`u8`, `u`, `U`, `L`,
  or an ordinary piece of a prefixed concatenation) it is an error
  (`lit_bad_string_encoding` / `lit_bad_char_encoding`); the string keeps
  the code points before the first bad byte of the fragment, the character
  the c-chars before it. A string gets one diagnostic per fragment between
  escapes, at the first bad byte, with an `InvalidEncodingRange` range for
  each further bad sequence; a character literal gets one at its start.
  A raw string body is one fragment.
- Unevaluated strings: an encoding prefix, a ud-suffix, or a numeric /
  unknown escape is an error (`UnevaluatedString*`), except that before
  C++26 and in C an encoding prefix is only the warning
  `UnevaluatedStringPrefixIgnored` (clang `warn_unevaluated_string_prefix`,
  `-Winvalid-unevaluated-string`, "... has no effect[ and is
  incompatible with c++2c]", once per prefixed piece at its start;
  [diff.cpp23.lex]/1; WP-1805): the string is then ordinary. The escape error
  follows the escape's own diagnostics (`OctalEscapeTooLarge`, a missing
  `{` after `\o`, ...) and its range is the whole escape, backslash to
  end (`'\x01b'`, `'\o{101}'`; clang 22 `ProcessCharEscape`). `\x` with
  no hex digits is only `EscapeNoDigits`, with value 0, as in clang.
  `has_error` says any error was reported; `had_error` is clang's
  `StringLiteralParser::hadError`, which the soft errors (`\x` without
  digits, an octal escape out of range, an unterminated `\x{` or `\o{`)
  do not set (an unevaluated string still gets the hard escape error
  after the last two). The parser
  drops a construct whose unevaluated string `had_error`
  (spec/sema.md §4.6, "Unevaluated strings with errors").
- Escape diagnostic ranges (in every literal; clang 22 passes
  `EscapeBegin, ThisTokBuf` to each escape diagnostic): the whole escape
  from the backslash, except that an empty `\x{}`/`\o{}` stops before
  the `}` (`\u{}` includes it), an invalid delimited digit runs from the
  backslash up to the digit (`\x{4`), an unterminated `\N{` covers
  `\N{`, and an unknown `\N{name}` covers the name. The driver golden
  `unevaluated_string_escape_ranges_like_clang` pins them.
- Empty delimited escapes (`\x{}`, `\o{}`): `DelimitedEscapeEmpty`. By
  default (clang 22) the `}` is consumed, the escape has no value and,
  in an unevaluated string, is also an invalid escape `'\x{}'`. With
  `LiteralOptions::clang19_escapes` (the parser sets it under
  `-fclang-compat=19`) the error is soft and leaves the `}` unconsumed
  (value 0, then `}`; a character literal becomes multi-character), and
  no unevaluated-escape error follows, as in clang 19. Tests:
  `lex.string.uneval/empty-delimited-escape{,-19}.cpp`.
- `-fno-char8_t` (WP-808; clang `LangOptions::Char8`, GCC `-fno-char8_t`):
  `LiteralOptions::char8` (`None`: C++20 and later; the driver's
  `-f[no-]char8_t`, the last one winning) decides whether a `u8`
  character literal is a `char8_t` (else a `char`, with `char`'s
  signedness in `#if`: `PpOptions::char8`, `IfContext::char8`). The
  same flag drops `char8_t` from the parser's keyword table
  (`Keywords::remove`; clang `KEYCHAR8`, so C++17 has no `char8_t`
  keyword unless `-fchar8_t`) and gives a `u8` string literal `char`
  elements (`Sema::char8`, `string_literal_elem`), so overload
  resolution, deduction, mangling (`c`, not `Du`) and array
  initialization see `char`; the predefines drop `__cpp_char8_t` and
  the `CHAR8_T` lock-free macros (`-fchar8_t` adds them in C++17).
  Tests: `tests/conformance/lex.char8t/`.
- Raw strings: body verbatim; CR LF in the body becomes LF.

### Extended floating suffixes
[lex.fcon] (C++23, P1467R9; WP-361): `f16`/`F16`, `f32`/`F32`,
`f64`/`F64`, `f128`/`F128` and `bf16`/`BF16` (both letters in one case:
`Bf16` is an invalid suffix) name `_Float16`, `_Float32`, `_Float64`,
`_Float128` and `__bf16`. They are accepted in every C++ mode, as GCC 14
does, because libstdc++ spells them in every mode (`<limits>` pastes
`0.5F##N`, `<bits/c++config.h>` uses `__decltype(0.0bf16)`, and the
`__FLT32_*__` ... `__BFLT16_*__` macros expand to suffixed literals;
spec/pp.md). Before C++23, `f32`, `f64`, `f128` and `bf16` get
`FloatSuffixExtension` (`lit_float_suffix_ext`, Extension, group
`c++23-extensions`: "'{0}' suffix on a floating literal is a C++23
extension", at the suffix; off unless `-pedantic`); `f16` stays
undiagnosed (clang's extension in every mode). A ud-suffix is not
affected. The value is rounded once, to nearest-even, from the exact
decimal or hex value into the type's format (spec/sema-conv.md §8); GCC
14 instead evaluates a `bf16`/`f16` literal in `float` (its excess
precision) and rounds that, so `1.003906250931322574615478515625bf16` is
`0x1.02p0` in kiln and `1.0` in GCC (a double rounding;
`conformance/basic.extended.fp/p1467-literals.cpp`).

### Tables
`scripts/gen-unicode-tables.py [UCD_VERSION]` (default 15.1.0, SHA-256 of
each downloaded UCD file pinned) generates `unicode_tables.rs` (XID,
whitespace, NFC_QC, canonical decomposition/composition, CCC; ~138 KB of
source) and `unicode_names.rs` (33,421 names and aliases, front-coded in
blocks of 32 and sorted by loose-match key, plus 17 NR2 ranges and the
algorithmic Hangul syllables; ~468 KB of source). Name lookup is a binary
search over blocks with a fixed 128-byte key buffer: no allocation.

### Deviations from clang
- `f32 f64 f128 bf16` accepted (clang 19 and 22 reject them; an
  extension before C++23, above); `f16` in every mode (clang: targets
  with `_Float16`). GNU `q` (`__float128`) is accepted, as clang. `w`,
  MS `i64` and C's `wb` are invalid suffixes in C++, as in clang 22;
  clang's C++ `_BitInt` spelling `__wb` / `__uwb` is accepted, with
  clang's pedantic `-Wbit-int-extension` warning (WP-1797;
  `lex.icon/bit-int-suffix-cxx.cpp`).
<!-- kiln-gap: GAP-173 -->
- **Not supported:** the fixed-point suffixes (`k`, `r`, `hk`, `uk`, ...;
  ISO/IEC TR 18037, clang's off-by-default `-ffixed-point`): kiln has no
  `-ffixed-point` (`unknown argument`), and without it clang rejects them
  too (invalid suffix).
- `i`/`if`/`il` on a number are a ud-suffix (the standard library's
  `operator""i`), not the GNU imaginary suffix.
- `FourCharLiteral` is Extension (clang's `-Wfour-char-constants` is off by
  default), as is `HeaderNameSpecialChars`.
- `StringLiteral::units` excludes the terminating null; ud-suffixes are
  not UCN-expanded or NFC-checked.

### What remains (not WP-011)
- C literal semantics (`'a'` is `int`, …): kiln_sema in C mode (WP-1276).
- Did-you-mean notes for unknown/loose `\N{}` names.
- GNU `q`/`i`/`j` suffixes, MS `i64`, `_BitInt` `wb`/`uwb`.
- Types of literals, whether an integer fits its suffix's type, and exact
  floating values in every format: kiln_sema / kiln_oven (they get the
  digits and `parse_f64`).
- UCN expansion and NFC of ud-suffixes (clang does both).
- Open question from WP-010: an invalid UCN inside an identifier
  (`a\N{ABC}`) stays in the identifier; clang splits it into an `unknown`
  token (clang does keep an out-of-range `\U00110000`). Error territory
  either way.
- `#embed` resource lexing is kiln_pp's; HeaderName mode already serves it.
