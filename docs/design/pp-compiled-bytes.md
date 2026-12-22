# Compiled bytes: which bytes of a file a translation unit compiled

Design for one query on the preprocessing record (`kiln_pp`, `PpRecord`).
The contract in section 2 is the text for `spec/pp.md`.

## 1. Purpose

A tooling client changes source text and then has a verify step: it may
accept an edit on a translation unit's verdict (the unit parsed, before and
after) only if that unit actually compiled the edited bytes. A unit that
never entered the file, skipped the group, dropped the macro argument or
never expanded the replacement list has no verdict about that text.

```rust
impl PpRecord {
    pub fn compiled(&self, sm: &SourceManager, file: FileId, range: Range<u32>) -> Compiled;
    pub fn compiled_in(&self, sm: &SourceManager, instance: Instance, range: Range<u32>) -> Compiled;
}
pub enum Compiled {
    Yes,
    No { at: u32, why: NotCompiled },
    Unknown { at: u32, why: NotKnown },
}
pub enum Instance { Main, Inclusion(IncIx) }
```

The safety direction decides every rule below:

- **A wrong `Yes` must never be given.** `Yes` is what a caller acts on.
- **`Unknown` is always sound.** A caller treats it as "not compiled".
- **`No` must be true**: it is given only where the record shows every
  consumer of the text and none counts.

"Compiled" means: read by a consumer that interprets it (the unit's parser,
an executed directive, a live macro invocation). It does not mean that the
unit's result depends on the text: the body of a template that is never
instantiated is compiled.

## 2. The contract

### 2.1 Answer

`compiled(sm, file, range)` says whether this translation unit compiled
every byte of `range`, a range of byte offsets in `sm.text(file)`.

- `Yes`: every byte of the range is compiled.
- `No { at, why }`, `Unknown { at, why }`: `at` is the first byte of the
  range whose answer is not `Yes`; the answer is that byte's answer.
- An empty range is `Yes`, after the checks of 2.3.

`compiled_in(sm, instance, range)` answers for one entered instance of a
file: `Instance::Main` is the main file, `Instance::Inclusion(i)` an
inclusion whose outcome is `Entered`. `range` is in the text of that
instance's file. For an inclusion that is not `Entered` it answers
`Unknown { Buffer }`.

A **token is compiled** when one of these holds:

- the unit's client received it, as written or as part of a token made from
  it (`#` or `##`);
- a directive that was executed consumed it;
- it is the name or the punctuation (`(`, a separating `,`, `)`) of a live
  macro invocation (2.6).

Guarantees:

- **K1 (no wrong `Yes`).** If the answer is `Yes`, every token with a byte
  in the range is compiled in some entered instance of `file`, by evidence
  written while preprocessing: a delivered run, a directive's row, an
  expansion's row. Never by the absence of a row alone.
- **K2 (`No` is closed).** `No` is given only where the record shows every
  copy and every consumer of the token and none counts.
- **K3 (bytes of no token).** White space, comments, line splices and line
  terminators are attributed by the rules of 2.9. Their answer says nothing
  about a token that might be written there. A caller that decides about an
  edit asks about the bytes it removes, in the text before the edit, and
  about the bytes it writes, in the text after the edit; a side with no
  bytes asks nothing. Both answers must be `Yes`.
- **K4 (`-E`).** For the same input and options, a run that only
  preprocesses gives `Yes` only where the full front end gives `Yes`.
  Text-mode preprocessing (`-E`, `ModuleOptions::text` or no module driver)
  recognizes the start of a module or import directive left as text without
  parsing its `;` or attributes and sets `has_text_module_directive()`; a
  record with that bit answers whole-unit `Unknown { Record }` so `-E` never
  answers `Yes` where the full front end records skipped module-directive
  attributes.

### 2.2 Reasons

Both enums are **closed**. A caller may print the names verbatim and match
on them exhaustively. A new variant, a removed variant or a changed meaning
is a change of this contract.

| `NotCompiled` | Meaning |
|---|---|
| `NotEntered` | The unit has no entered instance of the file: the file was only probed (`__has_include`), only embedded, imported as a header unit, or skipped at every inclusion (`#pragma once`, include guard). |
| `Skipped` | The byte is in a group of a conditional that was not taken. |
| `NotEvaluated` | The byte is in the operand of an `#elif`, `#elifdef` or `#elifndef` whose condition was never evaluated because an earlier group was taken. |
| `NotExpanded` | The byte is in the replacement list of a definition that was never expanded. |
| `Dropped` | Every copy of the token was dropped: it went into a macro argument that no result uses, or it is a replacement-list token that no expansion put into a result that counts. |
| `Ignored` | The preprocessor itself discarded the text: tokens after `#else` or `#endif`, a pragma the preprocessor recognises and discards. |

| `NotKnown` | Meaning |
|---|---|
| `Record` | The record cannot answer for any range: its scope is not `Full`, it is `TRUNCATED` or `LOC_SPACE_EXHAUSTED`, the unit had a preprocessing error, the client stopped reading early, the client discarded delivered tokens without a bounded range, or preprocessing-only text mode recognized a module/import directive left as text (`has_text_module_directive()`). |
| `Buffer` | The range cannot be asked: `file` is not a source file's buffer, its load report is not clean (bytes were replaced when it was decoded), the range is not inside its text, or (`compiled_in`) the instance was not entered. |
| `Prefix` | The text was read when a restored prefix (a precompiled header) or an imported module was built, not in this run: an instance of a restored prefix, a file of a module's declaration image, or a file with no row in a record flagged `RESTORED` or `IMPORTED`. |
| `Discarded` | Running text of a file read for its macros only (`-imacros`), or of a file included from one. |
| `Unrecorded` | A fate list of the token is open (`Fate::Unrecorded`), following its copies passed the step budget, a directive line has a non-`Yes` rest whose head cannot be verified as `#` + spaces/tabs + its ASCII directive name (digraph, trigraph, comment or splice in the head, line marker, or null directive) and the rest would otherwise be `No`, or an unexpected combination is met. |
| `PassedOn` | The text is the operand of a pragma, or of `#ident`/`#sccs`, that the preprocessor gave to its client; the record does not hold what the client did with it. |
| `Operand` | The text is in a directive operand that was parsed and may not have been used: a condition in which an operand of `&&`, `||` or `?:` was not evaluated, a directive line that had tokens left over, an `#embed` with a parameter that was not used, or a pragma handler that reported no effect. |
| `ClientSkipped` | The byte lies in a bounded file byte range recorded in `PpRecord::client_skipped()` where the parser skipped delivered tokens unparsed on valid code (for example, the argument clause of an unknown or ignored attribute, or ignored attributes on an `asm`-declaration). |
| `NoToken` | Nothing recorded can answer for the position: an invocation inside a macro argument whose result holds no token, an argument with no token whose parameter is used, a parameter position in a replacement list whose first substituted token does not count. |

### 2.3 Record and buffer

Checked first, in this order, for every range including an empty one:

1. `Unknown { at: range.start, why: Record }` when the record's scope is not
   `Full`, or it is `TRUNCATED` or `LOC_SPACE_EXHAUSTED`, or
   `has_preprocessing_error()`, or `stopped_early()`, or
   `client_discarded()`, or `has_text_module_directive()`.
2. `Unknown { at: range.start, why: Buffer }` when `file` is not the buffer
   of a source file, `sm.load_report(file)` is not clean, or the range is
   not inside `sm.text(file)`.

### 2.4 Instances

The entered instances of `file` are the main file (when `file` is the main
file) and every inclusion of `file` whose outcome is `Entered`, `-include`
files included. Each instance has its own location range; every rule from
2.5 on is applied per instance.

For each byte:

- `Yes` if some instance answers `Yes`;
- else `Unknown` if some instance answers `Unknown`, with the reason of the
  first such instance;
- else `No`, with the reason of the first instance.

Instances are ordered main file first, then in inclusion order.

A file with no entered instance:

- `Unknown { Prefix }` when the record is flagged `RESTORED` or `IMPORTED`,
  or the file belongs to a module's declaration image;
- else `No { NotEntered }`.

An instance answers as a whole, for every byte:

- `Unknown { Prefix }` when it was read while a restored prefix was built;
- for its running text (everything outside directive lines),
  `Unknown { Discarded }` when the instance was entered by `-imacros` or is
  included, at any depth, from such an instance. Its directive lines follow
  2.5, steps 1 and 2.

A header unit imported from a module file has no entered instance: the unit
replays the module file's copy, which has a location range of its own.

### 2.5 Within an instance

The first rule that applies gives the byte's answer:

1. **Skipped group.** A byte of a group whose conditional directive has an
   outcome other than `Taken`: `No { Skipped }`. The group runs from the
   byte after the line terminator of the directive that opens it up to the
   `#` of the directive that ends it; directive lines nested in it are part
   of it.
2. **Directive line.** A byte from the `#` of a directive through the line
   terminator that ends the directive (or from the first token of a
   recorded module/import directive through its `;`): 2.7, and for the
   replacement list of a `#define`, 2.8. Where a directive line's part
   answers `Yes`, an invocation written on that line still answers by 2.6
   with A13 to A17 inside the invocation.
3. **Invocation.** A byte from the name of a macro invocation written in the
   file through its `)` (for an invocation whose name came from a result and
   whose arguments are in the file: from its `(`, or its first file token
   when `(` also came from a result): the tokens by 2.6, the other bytes by
   2.9. Step order is per byte: a directive line or skipped group inside an
   invocation's arguments still takes steps 1 and 2.
4. **Top level.** Every other byte: `Yes`.

Step 4 rests on **invariant T**: in a record that passes 2.3, in an instance
that is not discarded and not a prefix's, every token outside directive
lines, skipped groups and invocations is delivered to the client. A
conforming implementation has no consumer of file tokens that leaves no
row; the tests of section 6 check this against an independent lexer.

### 2.6 Tokens of an invocation

A token written in the file that is the name, punctuation or argument token
of an invocation, or the operand of `_Pragma`, has fates (`fates`), followed
to their ends (`fates_of_copy` for a copy, `fates_of_made` for a made
token). A fate **counts**, **does not count**, or is **open**:

| Fate | Result |
|---|---|
| `Delivered` | counts |
| `Stringized { made }`, `Pasted { made }` | as the fates of the made token |
| a copy (in an argument, in a result) | as the copy's own fates |
| `Invoked { exp }` | counts when `exp` is live; otherwise as given below |
| `Directive { exp }` on a directive line | as the part of the directive line it stands in (2.7): `Yes` counts, `No` does not count, `Unknown` is open with that reason |
| `Directive { exp }` for the operand of `_Pragma` | as the rest of a `#pragma` line with that pragma (2.7) |
| `Dropped` | does not count |
| `Unrecorded` | open, `Unrecorded` |

An invocation is **live**:

- when its name was read from the unit's token stream: the running text of
  an instance that is not discarded, or the rescan of a result there;
- when its name was read on a directive line (or the rescan of a result
  there) and that part of the line answers `Yes`. If the part answers
  `Unknown`, the fate is open with that reason; if `No`, it does not count;
- when its name was read during the pre-expansion of a macro argument (from
  the argument's tokens or the rescan of a result there) and at least one
  token of its result counts, followed as a copy in that pre-expansion. If
  the result holds no token, the fate is open with `NoToken`. If every token
  of the result does not count, the fate does not count;
- in discarded running text: open with `Discarded`.

The token's answer:

- `Yes` when some fate counts;
- else `Unknown` when some fate is open (the first open fate's reason), or
  when following the copies took more than the step budget
  (`Unrecorded`);
- else `No { Dropped }`.

### 2.7 Directive lines

A directive line runs from its `#` through the line terminator that ends
the directive, after line splices and after a block comment that spans
lines. Its parts:

- **head**: from the `#` through the end of the directive name (through the
  `#` for a null directive). For conditionals the end of the head is the
  recorded condition start (`Conditional::cond`, `#else` and `#endif`
  included). For `#define` everything up to the first replacement-list
  token is `Yes` (when the list is empty, the whole line is `Yes`). For
  every other `#`-directive kind, only when the rest does not answer `Yes`,
  the query verifies (without lexing) that the bytes at `#` are `#`, zero
  or more ASCII spaces or tabs, and the exact ASCII directive name (`pragma`,
  `include`, `include_next`, `import`, `embed`, `undef`, `line`, `error`,
  `warning`, `ident`, `sccs`) not followed by an identifier byte; then the
  head ends immediately after that name. For anything else (a digraph `%:`,
  trigraph, comment or line splice before or inside the name, a line
  marker, or a null directive), the head is the single byte at `#`, and
  `[hash + 1, end)` answers the rest's `Unknown` or `Unknown { Unrecorded }`
  when the rest would be `No` (never `No` on a directive name, K2);
- **rest**: from the end of the head up to the line terminator;
- **terminator**: the line terminator (absent at the end of the file).

Outside a skipped group the head and the terminator are `Yes`. On any
directive line whose part answers `Yes`, the name, punctuation and argument
tokens of a macro invocation written on that line answer by 2.6 (with
liveness by its second bullet) and A13 to A17 inside the invocation; every
other byte of the part keeps `Yes`. Where the part is `Unknown` or `No`,
that answer stands for every byte of the part without walking invocations.
Any combination not named in the table below (such as a `#pragma` with no
recorded disposition, an unrecognized directive, or an unknown flag bit)
fails closed with `Unknown { Unrecorded }`. The rest:

| Directive | Rest |
|---|---|
| `#if`, `#elif` with outcome `Taken` or `NotTaken` | `Yes`. `Unknown { Operand }` when the condition parsed an operand of `&&`, `\|\|` or `?:` without evaluating it, used the `,` operator, invoked `__has_embed(...)` with `prefix` / `suffix` / `if_empty` or an unknown parameter (with or without an argument clause), or had tokens left over. |
| `#ifdef`, `#ifndef`, `#elifdef`, `#elifndef` with outcome `Taken` or `NotTaken` | `Yes`. `Unknown { Operand }` when the line had tokens left over. |
| `#elif`, `#elifdef`, `#elifndef` with outcome `NotEvaluated` | `No { NotEvaluated }` |
| `#else`, `#endif` | `Yes`. `No { Ignored }` when the line had tokens left over. |
| `#define` | From the end of the head up to the first replacement-list token (name, parameter list, white space): `Yes`. From the first list token on: 2.8. |
| `#undef`, `#include`, `#include_next`, `#import`, `#line`, `#error`, `#warning`, the null directive | `Yes`. `Unknown { Operand }` when the line had tokens left over. |
| module or import directive (runs from its first token, including `export`, through its `;`; bytes after `;` on the same line are top level) | Under full compilation (and for header-unit imports under `-E`): `Yes`, or `Unknown { Operand }` when tokens between the module or header name and `;` (such as attributes) were skipped unparsed. For non-header module/import directives left as text under `-E`, `has_text_module_directive()` is set and the record answers whole-unit `Unknown { Record }` (K4). |
| `#embed` | `Yes`. `Unknown { Operand }` when a `prefix`, `suffix` or `if_empty` parameter was given and not used, an unknown/vendor parameter was present, or a `limit` / `offset` expression parsed an unevaluated operand. |
| `#pragma` that the preprocessor executed with an effect (`once` in a header, `push_macro`, matched `pop_macro`, `poison` with at least one identifier, `system_header` in an included file, valid `diagnostic`, valid `message`, `GCC warning`, `GCC error`) with no unused text on the rest of the line | `Yes` |
| `#pragma` executed by the preprocessor with unused text on the rest of the line (`once`, `system_header`, `diagnostic`, `push_macro`, `pop_macro` with left-over tokens, and `clang deprecated`, `final`, `restrict_expansion` unconditionally) or whose handler reported no effect (`PragmaDisposition::None`: malformed or unknown-option `diagnostic`, unmatched `diagnostic pop` or `pop_macro`, `once` or `system_header` in a main file, malformed `push_macro`/`pop_macro`/`message`/`GCC warning`/`GCC error`/`clang deprecated`, empty or malformed `poison`) | `Unknown { Operand }` |
| `#pragma` that the preprocessor recognises and discards (`mark`, `region`, `endregion`, `GCC` / `clang` `dependency`) | `No { Ignored }` |
| `#pragma` given to the client (every other pragma, including `omp`, `pack`, `STDC`, and unknown pragmas), `#ident`, `#sccs` | `Unknown { PassedOn }` |

A line whose directive is none of these does not occur in a record that
passes 2.3 (it is a preprocessing error).

Yes answers on directive lines that say less than they seem to, by design:
the name and parameter list of a definition that is never used; `#undef` of
a name that was not defined; the text of `#warning`; the header name of an
inclusion that was skipped. An executed directive consumed them.

### 2.8 Replacement lists

For a definition with no expansion, every byte from its first list token up
to the line terminator is `No { NotExpanded }`. A test of the name
(`#ifdef`, `defined`) and the comparison made by a later redefinition are
not expansions.

Otherwise each list token answers by its kind. "Counts" is 2.6; `e` ranges
over the expansions of this definition (each `#define` line is its own
definition, an identical redefinition included). An expansion `e` is
**active** for a list token when the token is outside `__VA_OPT__( )` or
`e` took that `__VA_OPT__` (and, for the `,` of `, ## __VA_ARGS__`, when
`e` did not elide that comma).

| List token | `Yes` when, for some `e` | `No { Dropped }` when | Otherwise |
|---|---|---|---|
| plain token | a fate of its copy in `e` counts | every fate list is closed and none counts | `Unknown` (the open fate's reason) |
| plain token that is an operand of `##` | the made token's fates count | the same | `Unknown` |
| parameter (plain use, the `x` of `#x`, an operand of `##`) | `carried_at(def, tok, e)` counts: `Delivered`; `Stringized`/`Pasted` by the made token; `Forwarded` by the fates of its `first` copy; `Invoked` when live; `Directive` by its line | in every `e` the position is inside a `__VA_OPT__` that was not taken | `Unknown { NoToken }` (`Empty`, `Dropped`, or a first token that does not count); `Unknown { Unrecorded }` for `Unrecorded` |
| `#` | the string it made in `e` counts | every active `e` made a string with closed fates and none counts (or no `e` is active) | `Unknown { NoToken }` (or the open fate's reason) |
| `##` | a token it made in `e` counts. The `##` of `, ## __VA_ARGS__` has the answer of that `,`. | every active `e` made at least one token with closed fates and none counts (or no `e` is active) | `Unknown { NoToken }` (some active `e` joined nothing) or the open fate's reason |
| `__VA_OPT__`, its `(` and `)` | `e` tested it (taken or not) and `e` is live | never | `Unknown { NoToken }` |
| a token inside `__VA_OPT__( )` | as its kind, among the active `e` | no `e` took it, or as its kind above | |

A parameter position is `Unknown`, not `No`, when its first substituted
token does not count: the record answers for the first token only, and a
later token of the same argument can be delivered (program C8).

### 2.9 Bytes of no token

White space, comments, line splices and line terminators. These rules are
attribution (K3). Every edge:

| # | Bytes | Answer | Example (`·` marks the bytes) |
|---|---|---|---|
| A1 | Between two tokens of the top level (2.5 step 4), in one instance | `Yes` | `int·/* c */·x;` |
| A2 | A comment or blank line in a taken group or outside any conditional | `Yes` | `#if 1` / `·// note·` / `·` / `int b;` / `#endif` |
| A3 | From the start of the file to the first token or first `#`, a byte-order mark included | `Yes` | `<BOM>·/* licence */·` then `int x;` |
| A4 | After the last token to the end of the file, with or without a final line terminator | `Yes` | `int x;·// end` with no newline |
| A5 | The line terminator of a line of running text | belongs to its own line: as A1 | `int a;·` before a line `#if 0`: `Yes` |
| A6 | On the line of a directive, the bytes before its `#` (indentation, a comment) | belong to what precedes the line: top level `Yes`; in or at the end of a skipped group `No { Skipped }` | `··#if 0` after running text: `Yes`. `··#endif` closing a skipped group: `No { Skipped }` |
| A7 | White space and comments inside a directive's head (between `#` and the name) | the head's answer | `#·/* c */·if 0`: `Yes` |
| A8 | White space, a comment or a line splice in a directive's rest; a splice that continues a directive; a block comment that carries the directive onto another line | the rest's answer | `#elif UNSEEN·// why`: `No { NotEvaluated }`. `#if A·\` / `·&& B`: as the rest |
| A9 | The line terminator that ends a directive | the head's answer | `#endif·`: `Yes`, also when its rest is `No { Ignored }` |
| A10 | After the terminator of a directive line up to the next token or `#` (also after `#endif`) | top level `Yes`; in a skipped group `No { Skipped }` | `#endif` / `·` / `·// c·` / `int x;` |
| A11 | In a `#define`, between the name or parameter list and the first list token | `Yes` (part of the definition's head: this white space decides between an object-like and a function-like definition) | `#define X·1`: the space is `Yes`, `1` may be `NotExpanded` |
| A12 | In a replacement list, after a list token | the answer of the list token before it | `#define F(x) a·/* c */·b`: as `a` |
| A13 | Between the name of an invocation and its `(` | the invocation's answer | `MIN·/* c */·(v, w)` |
| A14 | In an argument, before its first token (after the `(` or the `,` that opens it) | the answer of the argument's first token | `QUIET(·/* c */·v)`: as `v` |
| A15 | In an argument, after a token (also the name, `(`, `,` or `)` of a nested invocation) | the answer of that token | `LOUD(EMPTY·v)`: as `EMPTY`. `QUIET(v·/* c */·+ 1)`: as `v` |
| A16 | In an argument that holds no token | `No { Dropped }` when the definition's replacement list does not use the parameter; else `Unknown { NoToken }` | `QUIET(·/* c */·)` |
| A17 | After the `)` of an invocation | top level: `Yes`. In an argument: A15 | `QUIET(v)·;` |
| A18 | Any such byte in a skipped group, an unexpanded list, a not-evaluated operand, a file that was not entered, a discarded or prefix instance | the answer of that region | |

The governing principle is that a byte of no token goes to the less
compiled of its neighbours wherever the record holds the boundary: the end
of a directive name, the `#` of a directive, an invocation's punctuation,
a line terminator. There is one exception, A12 and A15: between two tokens
of one argument or one replacement list the bytes follow the token before
them, also when the token after them is less compiled. The record holds
where such a token starts and not where it ends, so the bytes cannot be
split from the token before them without reading the source again, which
this query does not do. Removing such bytes can only change the unit by
joining the two tokens, which changes the earlier, compiled one.

White space and comments between two compiled tokens of one instance are
`Yes` under every rule above.

### 2.10 Cost

- The query does not lex and builds no table per call. The fates index is
  built on the first query and shared.
- Per instance the query steps from one recorded boundary to the next
  inside the range; a delivered run is one step whatever its length. A step
  is a constant number of binary searches plus, for a token that is not
  delivered, one walk over its copies.
- Time: O(k · (s + 1) · (log n + w)), with k the entered instances of the
  file, s the recorded boundaries in the range, n the record's rows, w the
  walk. The walk stops at the first fate that counts and is bounded by a
  step budget per token (4096 steps); past it the answer is
  `Unknown { Unrecorded }`.
- Space per call: a fixed scratch. No allocation that grows with the range,
  the number of fates or the number of instances.

## 3. Design decisions

Each decision is forced by a program. Every program is complete; line 1 is
the file-name comment. "Lk" is line k with its line terminator; quoted text
names exactly those bytes. Answers are per byte range of the named file;
ranges not listed are `Yes`.

### D1. An invocation counts only when it is live

A rule that counted every `Invoked` fate would be wrong:

```cpp
// c1.cpp
#define QUIET(e)
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MY_ASSERT(c) QUIET(c)
void h(int v, int w) {
  MY_ASSERT(MIN(v, w) > 0);
}
```

`MIN` is expanded while the argument of `MY_ASSERT` is pre-expanded; its
whole result then goes into the argument of `QUIET`, which uses nothing.
The fates of `MIN`, `(`, `,`, `)` are `Invoked`; replacing `MIN(v, w)` by
`0` cannot change the unit. Therefore an invocation in an argument counts
only when a token of its result counts.

- L6 `MIN(v, w) > 0` (13 bytes): `No { at: the M of MIN, why: Dropped }`.
- L6 `  MY_ASSERT(` and `);`: `Yes`.
- L3 from the first `(` of the list to the end of the list: `No { at: that
  (, why: Dropped }`. Per token: every plain token `No { Dropped }`; each of
  the four parameter uses `a`, `b`, `a`, `b`: `Unknown { NoToken }`.
- L4 `QUIET(` and `)`: `Yes`; the `c` between them: `Unknown { NoToken }`.

When the result holds no token the record has nothing to follow:

```cpp
// c1b.cpp
#define QUIET(e)
#define MY_ASSERT(c) QUIET(c)
#define EMPTY
#define LOUD(e) (e)
void g(int v) {
  LOUD(EMPTY v);
  MY_ASSERT(EMPTY v);
}
```

- L7 `EMPTY ` (6 bytes, the name and the space, A15): `Unknown { at: the E,
  why: NoToken }`; `v`: `Yes`.
- L8 `EMPTY `: `Unknown { at: the E, why: NoToken }`; `v`: `No { Dropped }`.
- L3 `c`: `Unknown { NoToken }`. Everything else: `Yes`.

`Unknown` is the sound answer for `EMPTY` in L7. An exact answer would need
a recorded position for a result of no token; it is not worth a new fact.

### D2. An operand that was parsed and not evaluated is `Unknown`

A rule that took every evaluated condition's operand as compiled would be
wrong:

```cpp
// c2.cpp
#define LEVEL 3
#define ALWAYS
#if defined(ALWAYS) || LEVEL > 2
int x;
#endif
```

The whole line is lexed and `LEVEL` is expanded, but the value of
`LEVEL > 2` is not used; changing `2` to `5` cannot change the unit. The
same applies to the discarded left-hand side of `,` in `#if` and to
`__has_embed(...)` with `prefix`, `suffix`, `if_empty`, or an unknown
parameter (which short-circuits without resolving the resource and skips
any argument clause). The
record does not hold which operand was not evaluated, so the directive gets
one recorded bit (F4) and its whole rest answers `Unknown`.

- L4 ` defined(ALWAYS) || LEVEL > 2` (from the byte after `#if`):
  `Unknown { at: that byte, why: Operand }`. `#if` and the terminator: `Yes`.
- L2 `3`: `Unknown { Operand }` (its only copy was consumed on that line).

### D3. Text read for its macros only is `Unknown`

A file entered by `-imacros` is recorded as an entered inclusion like
`-include`, but its running text is lexed, expanded and thrown away. Its
top-level invocations still have `Invoked` fates.

```cpp
// im.h
#define LOUD(e) (e)
#define Z 1
LOUD(Z) int from_imacros;
```

```cpp
// c3.cpp   (compile with: -imacros im.h)
int y = LOUD(2);
```

- `im.h` L1 and L4: `Unknown { Discarded }`; `compiled(im.h, whole file)` is
  `Unknown { at: 0, why: Discarded }`.
- `im.h` L2: `Yes` (the list is used by `c3.cpp`).
- `im.h` L3 `1`: `Unknown { Unrecorded }` (its only copy is in discarded
  text); the rest of L3: `Yes`.
- `c3.cpp`: `Yes`.

It is `Unknown` and not `No`: an invocation there can still have an effect
(`__COUNTER__`, `_Pragma`).

### D4. A pragma given to the client is `Unknown`

The preprocessor knows what it did with a pragma, not what its client did.
A rule "every pragma the preprocessor does not execute is `Ignored`" gives a
false `No`:

```cpp
// c7.cpp
#pragma pack(push, 1)
struct S { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(S) == 5, "packed");
```

- L2 ` pack(push, 1)` and L4 ` pack(pop)` (from the byte after `#pragma`):
  `Unknown { at: that byte, why: PassedOn }`. `#pragma` and the terminators:
  `Yes`.

The same rule is what makes K4 hold. Which pragma operands are
macro-expanded depends on the client: a run that only preprocesses expands
the operands of `#pragma omp` (without OpenMP enabled) and not those of
`#pragma pack`; the full front end does the reverse.

```cpp
// c4.cpp   (no -fopenmp)
#define N 4
#define ALIGN 8
#pragma omp parallel num_threads(N)
#pragma pack(ALIGN)
struct S { char c; long l; };
```

If an expansion on a pragma line counted, `4` would be `Yes` under `-E` and
`No { NotExpanded }` in the full front end. Therefore an expansion on a
line whose rest is not `Yes` never counts.

- L4 ` omp parallel num_threads(N)`, L5 ` pack(ALIGN)`: `Unknown {
  PassedOn }` in both kinds of run.
- L2 `4`: `Unknown { PassedOn }` under `-E`; `No { NotExpanded }` in the
  full front end.
- L3 `8`: `No { NotExpanded }` under `-E`; `Unknown { PassedOn }` in the
  full front end.
- No byte is `Yes` in one run and not in the other.

### D5. Bytes of no token are attributed, and are no evidence

```cpp
// c5.cpp
#define QUIET(e)
#define APPLY(m, ...) m(__VA_ARGS__)
#define PICK(a, b, c) a + c
int k(int v, int w) {
  QUIET(v /* c1 */ + 1);
  QUIET(/* c2 */);
  return APPLY(PICK, v, /* c3 */, w);
}
```

- L6 `v /* c1 */ + 1`: `No { at: the v, why: Dropped }` (c1 by A15).
- L7 `/* c2 */`: `No { Dropped }` (A16: `QUIET` does not use `e`).
- L8: `Yes` for every byte, c3 included. The two commas around c3 are tokens
  of `APPLY`'s variadic argument whose copies become the commas of the
  `PICK` invocation, so they are compiled, and c3 lies between two compiled
  tokens (A15).
- L3, L4: `Yes`.

A token written at c3 would be the second argument of `PICK`, which `PICK`
does not use: it would be dropped. No rule over the record can see that:
the record does not hold the argument boundaries that a copy creates. This
is why K3 puts the decision on tokens: the text that holds the token (the
text after the edit) answers `No { Dropped }` for it.

The query does not lex. Token ends are not recorded; reading the source
again would be a second reader with its own modes (header names, raw
strings, language options) and would still not decide the c3 case.

### D6. Tokens left over on a directive line

```cpp
// c6.cpp
#define A
#ifdef A B
int x;
#endif GUARD_H
```

`B` and `GUARD_H` are diagnosed and discarded. One recorded bit per
directive line (F2) marks such a line.

- L5 ` GUARD_H` (from the byte after `#endif`): `No { at: that byte, why:
  Ignored }`. The rest of `#endif` holds nothing the directive uses, so the
  `No` is closed.
- L3 ` A B` (from the byte after `#ifdef`): `Unknown { at: that byte, why:
  Operand }`. The record cannot separate `A` from `B` without lexing.
- An `#endif // comment` is not marked: `Yes`.

### D7. Parameter positions and operators in a replacement list

"The parameter was substituted" and "the operator was applied" are not
enough:

```cpp
// c8.cpp
#define QUIET(e)
#define FWD(x) QUIET(x)
#define SECOND(a, b) b
#define VFWD(...) SECOND(__VA_ARGS__)
int m(int v) { FWD(v); return VFWD(v, 1); }
```

- L3 `x` (in the list): substituted in every expansion, and its text goes
  into an argument nothing uses. `Unknown { NoToken }`. `QUIET(` and `)` in
  L3: `Yes`.
- L5 `__VA_ARGS__`: its first token (`v`) is dropped and its last (`1`) is
  delivered. `Unknown { NoToken }`: a `No` here would be false, and the
  record answers for the first token only. This is why a parameter position
  is `No` only inside a `__VA_OPT__` that was never taken.
- L4: `Yes`.
- L6 `v` in `FWD(v)`: `No { Dropped }`. `v` in `VFWD(v, 1)`: `No { Dropped
  }`; the `,` after it: `Yes` (its copy is the comma of the `SECOND`
  invocation); ` 1`: `Yes`.

`__VA_OPT__` and its parentheses are `Yes` when an expansion tested them,
taken or not: removing the markup would put its content into that result.

### D8. `#embed` parameters

```cpp
// c10.cpp   (data.bin holds the three bytes "abc")
const char d[] = {
#embed "data.bin" if_empty(0)
};
```

`if_empty` is parsed and not used. The directive is marked (F4):

- L3 ` "data.bin" if_empty(0)` (from the byte after `#embed`): `Unknown {
  at: that byte, why: Operand }`.
- `compiled(data.bin, ..)`: `No { NotEntered }`.

### D9. Several instances: the union, per byte

A byte is compiled when some instance compiles it (pinned program P9). The
stricter reading, that one instance must compile the whole range, is not
needed for soundness. All instances of a file are read into the one token
stream of the one unit. If every token with a byte in the range is compiled
in some instance, every change to a token of the range changes what the
unit's parser, an executed directive or a live invocation consumed. That
the tokens were consumed "together" is a statement about the parse, which
this query makes for no single instance either: two tokens of one instance
can be delivered into two unrelated expansions. Cases checked:

- two tokens, each compiled only in the other instance (a file included
  twice between a redefinition of the macro that selects one of them): an
  edit to either is seen by the instance that compiles it;
- a token compiled in one instance and skipped in the other;
- a definition entered twice: each instance has its own definition and its
  own expansions; a list token is compiled when an expansion of either
  used it;
- an instance that is discarded or belongs to a prefix answers `Unknown`
  and cannot lend a `Yes`.

`compiled_in` gives the per-instance answer for a caller that wants the
stricter reading, and for the tiling test.

### D10. Record-wide `Unknown`; `NotEntered` only on a complete record

- A preprocessing error, an early stop, a truncated or exhausted record: the
  whole query answers `Unknown { Record }`. Error recovery is where tokens
  are consumed without a row (an invocation cut off by the end of the file,
  a malformed directive), and invariant T is not claimed there. Per-file
  rules ("the gap touches this file", "after the stop point") are not
  decidable from the record.
- `No { NotEntered }` says that no inclusion entered the file. A record
  flagged `RESTORED` or `IMPORTED` did not see every inclusion, so a file
  without a row is `Unknown { Prefix }`.
- A restored prefix whose record was carried has the prefix's rows and
  delivered runs, written when the prefix was built. They were not received
  in this run, and whether an edit to the prefix reaches this unit depends
  on the snapshot being rebuilt, which the record cannot know. Its
  instances answer `Unknown { Prefix }`. This can be relaxed later without
  changing any other rule.
- A buffer whose load report is not clean has offsets that are not the
  file's: `Unknown { Buffer }`.

### D11. `Unknown` carries a reason

`Unknown { at, why }` costs nothing and lets a caller's report, and kiln's
tests, tell a pragma from a truncated record.

### D12. The converse test replaces tokens, not bytes

"A `No` range can be replaced by any bytes that keep the line structure
without changing the unit" is false for correct `No` ranges:

```cpp
// c9.cpp
#define QUIET(e)
#define STR(e) #e
#define DROP_STR(e) QUIET(STR(e))
int n(int v) {
  QUIET(v + 1);
  DROP_STR(v + 4);
  return __COUNTER__ + v;
}
#if 0
x
#endif
```

- L6 `v + 1`: `No { Dropped }`. Replaced by `v , 1` the invocation has two
  arguments: an error.
- L7 `v + 4`: `No { Dropped }`. Replaced by `__COUNTER__` the argument is
  pre-expanded before it is dropped, and L8 returns a different value.
- L11: `No { Skipped }`. Replaced by `/*` the comment swallows `#endif`.

The test therefore replaces each token of a `No` range by one fresh
identifier that is not a macro name (section 6, test 3).

## 4. Recorded facts to add

The record today has no kind for a directive line that is not a
conditional, an inclusion, a `#define`, an `#undef` or a `#line`, and no
row for what became of a pragma.

| Fact | Known in | Kept in | Cost | Format |
|---|---|---|---|---|
| F1. Kind of each `#`-directive line read (24 kinds: `Null`, `LineMarker`, `If`, `Ifdef`, `Ifndef`, `Elif`, `Elifdef`, `Elifndef`, `Else`, `Endif`, `Include`, `IncludeNext`, `Import`, `Embed`, `Define`, `Undef`, `Line`, `Error`, `Warning`, `Pragma`, `Ident`, `Sccs`, `IncludeMacros`, `Invalid`); and module/import directives whose tokens are not in `runs` (all of them under the parse; header-unit imports under `-E`) | `handle_directive`, `skip_excluded` (active boundaries only), `module_directive` | one byte per row of `FateLog::dirs` in a parallel `dir_info: Vec<u8>` (bits 0 to 4); separate `FateLog::mod_dirs: Vec<(Loc, Loc, u8)>` (`lo` = first token incl. `export`, `end` = byte past `;`, bit 0 = skipped attributes/tokens before `;`) | 1 byte per `#`-directive line; 9 bytes per non-`runs` module directive | part of the record carried by a PCH snapshot: snapshot `FORMAT_VERSION` 354 |
| F2. The rest of the line holds text that was parsed and not used (left-over tokens from `check_eod`, `pragma_eod`, `pragma_diagnostic`, `finish_directive` / `_Pragma` trailing-token discard, and `ifeval` trailing tokens; and unconditionally on `#pragma clang deprecated`, `final`, `restrict_expansion`) | directive and pragma end checks | bit 5 of `dir_info`; bit 29 of `FateLog::pragma_ops` for `_Pragma` | none | as F1 |
| F3. A pragma's disposition: executed with an effect, discarded by the preprocessor (`mark`, `region`, `endregion`, `GCC` / `clang` `dependency`), passed on to the client, or `None` when a builtin handler reported no effect | pragma dispatch | bits 6 and 7 of `dir_info` on a `#pragma` line; bits 30 and 31 of `FateLog::pragma_ops` for `_Pragma` | none | as F1 |
| F4. A directive parsed an operand it did not use: a condition with a short-circuited `&&` / `\|\|` / `?:` operand, a `,` operator, or `__has_embed` with `prefix` / `suffix` / `if_empty` or an unknown parameter (with or without argument); an `#embed` with an unused `prefix`, `suffix`, or `if_empty`, an unknown parameter, or a short-circuited `limit`/`offset` | the condition evaluator (`live` flag and `,`), `eval_has_embed`, `lex_embed_params`, `do_embed` | bit 6 of `dir_info` on `If`, `Elif`, and `Embed` lines | none | as F1 |
| F5. This inclusion's running text is discarded | the `-imacros` include | `DirLineKind::IncludeMacros` on the predefines line (F1); the query marks the instance and those included from it | none | as F1 |
| F6. Which inclusion rows were read when a restored prefix was built | snapshot restore (`snap_restore_record`) | `FateLog::carried_incs: usize` beside `FateLog::carried_runs` | 8 bytes | none (not encoded) |
| F7. The client discarded delivered tokens (whole-unit error recovery vs bounded valid-code skips) | the parser (`skip_until`/`skip_to_semi`/`skip_function_body`/error-recovery bump loops set `client_discarded`; bounded valid-code attribute skips record ranges in `client_skipped`) | `CLIENT_DISCARDED_BIT` (`1 << 7`) in `SharedFlags` (`AtomicU16`), plus sorted `FateLog::client_skipped: Vec<(Loc, Loc)>` (`Preprocessor::note_client_skipped` / `PpRecord::client_skipped`) | 8 bytes per skipped valid-code clause | as F1 |
| F8. Text-mode module directive (K4 guard) | `maybe_module_directive` when `Marker::Module { directive: None }` is queued | `TEXT_MODULE_DIR_BIT` (`1 << 8`) in `SharedFlags` (`PpRecord::has_text_module_directive`) | none | as F1 |

### Record facts the query relies on

- `PpRecord::group` starts at the line-terminator byte of the opening directive (1 byte for LF or CR, 2 bytes for CRLF) and ends at the `#` of the closing directive, so the query steps past that terminator (A9) and attributes indentation before the closing `#` per A6.
- `PpRecord::carried_at` speaks only of a position's first token: a position that puts several comma-separated tokens into the stream (such as `__VA_ARGS__` forwarded to a multi-parameter macro whose first parameter is unused and whose second parameter is delivered) can answer `Carried::Dropped` even though a later token is delivered. Therefore `compiled` / `compiled_in` never derives `No` for a parameter position from `carried_at` (only an untaken `__VA_OPT__` in every expansion gives `No { Dropped }`).
- `FateLog::va_opt` records both taken and untaken `__VA_OPT__` tests per expansion.
- Pragma dispositions are identical under `-E` and the full parse:
  - **Executed:** `once` (in a header / with `main_is_header`), `push_macro` (valid), `pop_macro` (valid and matched), `message` (valid), `GCC` / `clang` `poison` (at least one identifier), `system_header` (in an included file), `diagnostic` (valid, even when it also forwards tokens for `-E`), `GCC` `warning` / `error` (valid), and `clang` `deprecated` / `final` / `restrict_expansion` (valid syntax and defined macro, with bit 5 set unconditionally).
  - **None:** any builtin pragma handler above when it reports no effect (malformed or unknown-option `diagnostic`, unmatched `diagnostic pop` or `pop_macro`, `once` or `system_header` in a main file, malformed `push_macro`/`pop_macro`/`message`/`GCC warning`/`GCC error`/`clang deprecated`, or empty/non-identifier `poison`).
  - **Discarded:** `mark`, `region`, `endregion`, and `GCC` / `clang` `dependency`.
  - **PassedOn:** every other pragma (including `omp`, `pack`, `STDC`, and unknown pragmas).
- Header units built from source in the same run are entered instances of the same `PpRecord`.
- `FateLog::dirs` holds `#`-directive lines only (dead directives inside skipped groups produce no row; active closing `#elif*` / `#else` / `#endif` lines carry their own `#`, and `#else` with trailing tokens reached while skipping after an earlier arm was taken sets bit 5 without adding a diagnostic). Module and import directives whose tokens are not delivered in `runs` live in `FateLog::mod_dirs` and end at the byte past `;`, leaving anything after `;` on the same line as top-level text. When text-mode preprocessing (`-E`) leaves a non-header module/import directive as text (`Marker::Module { directive: None }`), no `mod_dirs` row is written and `has_text_module_directive()` is set so the query answers whole-unit `Unknown { Record }` (preserving K4).
- Parser token discards are fail-closed by construction: `Parser::skip_until`, `skip_to_semi`, `skip_function_body`, and all error-recovery skip loops set whole-unit `client_discarded()`. Bounded valid-code skips (unknown C++11 attribute arguments, known-and-ignored attribute arguments including the 26 thread-safety attributes regardless of whether `records_written_refs` is enabled, and ignored attribute arguments on `asm`-declarations) record their file byte range(s) in `FateLog::client_skipped` (mapping any macro-expanded skipped token to its outermost invocation's file span, and falling back to `client_discarded()` if unclosed or unmappable). Bytes in `client_skipped` answer `Unknown { ClientSkipped }`; the rest of the unit keeps its answer.
- The lexer ends a file only at its last byte; there is no early end-of-file sentinel character.

Must not change with these facts: any token, diagnostic, `Loc` or `Symbol`;
the answer of any existing query (`fates`, `fates_of_copy`, `fates_of_made`,
`carried`, `check_fates`, `written_range`, `conds`, `incs`); a `Structure`
record (it records none of this); a run that does not record (no cost).
`PpRecord::bytes()` counts the new table. Module declaration images do not
carry the record and are not touched.

An exact answer inside a condition with an operand that was not evaluated
would need that operand's range (8 bytes per such operand). It is left out:
the bit is sound, and the range can be added later without changing the
contract (an `Unknown { Operand }` would become `Yes` or `No`).

## 5. Pinned programs

P1 to P11 are tests with exact expected answers. Line 1 of every file is
its name comment. "Lk" includes the line terminator. Ranges not listed are
`Yes`. `at` is given for the listed range; for a whole-file query it is the
first listed non-`Yes` byte.

**P1: a file that is only probed.**

```cpp
// p1.cpp
#if __has_include("only.h")
#endif
```

```cpp
// only.h
int only;
```

- `only.h`, every non-empty range: `No { at: range.start, why: NotEntered }`.
- `p1.cpp`, whole file: `Yes`.

**P2: `__has_include_next`** (compile with `-Iinc1 -Iinc2`).

```cpp
// inc1/only.h
#if __has_include_next(<only.h>)
#endif
```

```cpp
// inc2/only.h
int next;
```

```cpp
// p2.cpp
#include <only.h>
```

- `inc2/only.h`, whole file: `No { at: 0, why: NotEntered }`.
- `inc1/only.h`, whole file: `Yes`. `p2.cpp`: `Yes`.

**P3: a file that is only embedded.**

```cpp
// p3.cpp
const char d[] = {
#embed "data.h"
};
```

```cpp
// data.h
```

- `data.h`, whole file: `No { at: 0, why: NotEntered }`.
- `p3.cpp`, whole file: `Yes`.

**P4: a guard that is already defined.**

```cpp
// only.h
#ifndef ONLY_H
#define ONLY_H
int body;
#endif
```

```cpp
// p4.cpp
#define ONLY_H
#include "only.h"
```

- `only.h` L1, L2: `Yes`. L3 and L4: `No { at: first byte of L3, why:
  Skipped }`. L5: `Yes`.
- `p4.cpp`: `Yes`.

**P5: the second inclusion is skipped, the first entered.**

```cpp
// only.h
#pragma once
int body;
```

```cpp
// p5.cpp
#include "only.h"
#include "only.h"
```

- `only.h`, whole file: `Yes` (L2 by the executed `once`, L3 delivered in
  the one entered instance).
- `p5.cpp`, whole file: `Yes`.

**P6: groups and conditions.**

```cpp
// p6.cpp
#if 0
int a;
#endif
#if 1
int b;
#elif UNSEEN
int c;
#else
int d;
#endif
```

- L3: `No { at: first byte of L3, why: Skipped }`.
- L7 `#elif`: `Yes`. L7 ` UNSEEN` (7 bytes from the end of `elif`):
  `No { at: the space, why: NotEvaluated }`. L7 terminator: `Yes`.
- L8: `No { Skipped }`. L10: `No { Skipped }`.
- L1, L2, L4, L5, L6, L9, L11: `Yes`.
- Whole file: `No { at: first byte of L3, why: Skipped }`.

**P7: replacement lists.**

```cpp
// p7.cpp
#define NEVER(x) helper(x)
#define USED(x) (x)
#define TESTED 1
#ifdef TESTED
#endif
#define OPT(x, ...) x __VA_OPT__(+ __VA_ARGS__)
int v = USED(1) + OPT(2);
```

- L2 `#define NEVER(x) ` (with the space): `Yes`. L2 `helper(x)`:
  `No { at: the h, why: NotExpanded }`. L2 terminator: `Yes`.
- L3: `Yes`.
- L4 `1`: `No { NotExpanded }`; the rest of L4: `Yes`.
- L5, L6: `Yes`.
- L7 `#define OPT(x, ...) x __VA_OPT__(`: `Yes`. L7 `+ __VA_ARGS__` (13
  bytes): `No { at: the +, why: Dropped }`. L7 `)` and terminator: `Yes`.
- L8: `Yes`.
- Whole file: `No { at: the h of helper in L2, why: NotExpanded }`.

**P8: arguments.**

```cpp
// p8.cpp
#define QUIET(e)
#define LOUD(e) (e)
#define STR(e) #e
#define DROP_STR(e) QUIET(STR(e))
void h(int v) {
  QUIET(v + 1);
  LOUD(v + 2);
  (void)STR(v + 3);
  DROP_STR(v + 4);
}
```

- L7 `v + 1`: `No { at: the v, why: Dropped }`; `  QUIET(` and `);`: `Yes`.
- L8: `Yes`.
- L9: `Yes` (`v + 3` is stringized into a delivered token).
- L10 `v + 4`: `No { at: the v, why: Dropped }`; `  DROP_STR(` and `);`:
  `Yes`.
- L5 `#define DROP_STR(e) QUIET(`: `Yes`. L5 `STR(`: `No { at: the S, why:
  Dropped }`. L5 `e` (in the list): `Unknown { NoToken }`. L5 the `)` after
  it: `No { Dropped }`. L5 the last `)` and terminator: `Yes`.
- L2, L3, L4, L6, L11: `Yes`.
- Whole file: `No { at: the S of STR in L5, why: Dropped }`.

**P9: the same file entered twice.**

```cpp
// part.def
#ifdef WANT_A
int a;
#endif
#ifdef WANT_B
int b;
#endif
#ifdef WANT_C
int c;
#endif
```

```cpp
// p9.cpp
#define WANT_A
#include "part.def"
#undef WANT_A
#define WANT_B
#include "part.def"
```

- `part.def` L3: `Yes` (first instance). L6: `Yes` (second instance). The
  range from the start of L3 to the end of L6: `Yes`.
- `part.def` L9: `No { at: first byte of L9, why: Skipped }`. Whole file:
  the same answer.
- `compiled_in(first inclusion, L6)`: `No { at: first byte of L6, why:
  Skipped }`. `compiled_in(second inclusion, L3)`: `No { at: first byte of
  L3, why: Skipped }`.
- `p9.cpp`: `Yes`.

**P10: pragmas.**

```cpp
// p10.h
#pragma once
#pragma some_unknown_tool name
```

```cpp
// p10.cpp
#include "p10.h"
```

- `p10.h` L2: `Yes`.
- `p10.h` L3 `#pragma`: `Yes`. L3 ` some_unknown_tool name` (from the byte
  after `#pragma`): `Unknown { at: that byte, why: PassedOn }`. The pragma
  is given to the client; the record does not hold what the client did with
  it, so the answer is `Unknown`, not `No { Ignored }`. L3 terminator: `Yes`.
- `p10.cpp`: `Yes`.

**P11: text the parser received and did not instantiate.**

```cpp
// p11.cpp
template <class T> int t(T v) { return v.member; }
```

- Whole file: `Yes`.

**P12: dropped arguments of invocations on an evaluated `#if` line.**

```cpp
// p12.cpp
#define FIRST(a, b) a
#define QUIET(e)
#define PREREQ(maj, min) 0
#if FIRST(1, junk) && !PREREQ(4, old_name) QUIET(gone)
int x;
#endif
```

- L5 `#if FIRST(1,` and `) && !PREREQ(` and `,` and `) QUIET(` and `)` and
  terminator: `Yes`.
- L5 ` junk` (leading space by A14 + `junk`): `No { at: the space, why:
  Dropped }`.
- L5 `4`: `No { at: the 4, why: Dropped }`.
- L5 ` old_name` (leading space by A14 + `old_name`): `No { at: the space,
  why: Dropped }`.
- L5 `gone`: `No { at: the g, why: Dropped }`.
- L2 `a`: `Yes`; L4 `0`: `Yes`. L1, L2, L3, L4, L6, L7: `Yes`.

## 6. Required tests

1. **Closed world for `Yes`.** Run the unit and keep every location the
   client received. For every entered instance, lex the file in the test
   with `kiln_lex` (an independent reader; test code only). For every token
   whose bytes answer `Yes`, one of these must hold: it is in a delivered
   run; a received token is spelled from it or made from it; it lies on a
   directive line whose row shows the directive executed and is not an
   argument token whose fates are all dropped; it is the name or
   punctuation of an expansion that is live by the same check applied to
   its result. A `Yes` with none of these fails.
2. **Invariant T.** With the same lexer: every token outside directive
   lines, skipped groups and invocations is in a delivered run. On the
   pinned programs and on the large units the fates tests use.
3. **Converse, for `No`.** For each maximal `No` range, replace each token
   in it by one fresh identifier (not a macro name; no comma, parenthesis,
   quote, `#`, comment opener or line terminator added or removed), run
   again, and require the same client token stream and the same outcome of
   every directive and inclusion.
4. **Tiling.** Every byte of every entered instance has exactly one answer.
   `compiled(range)` equals the first non-`Yes` answer of the per-byte
   answers. The answer for a file equals the per-byte combination of
   `compiled_in` over its instances (2.4).
5. **Pins.** P1 to P11 and C1 to C10 with the exact answers given here,
   `at` and `why` included. Every row of table 2.9 (A1 to A18) with its
   example. Every `NotCompiled` and every `NotKnown` variant at least once.
6. **`-E` against the full front end (K4).** For every pinned program and
   the large units: wherever the preprocess-only run answers `Yes`, the
   full run answers `Yes` (with the K4 exception for module/import
   directive tokens delivered as running text under `-E`, which are pinned
   explicitly in both modes). C4 pinned in both. This needs a driver dump
   of the answers (a `compiled` mode of `-fkiln-dump-pp-record`, printing
   maximal ranges per file with answer and reason).
7. **Carried and restored.** A prefix restored with its record (prefix
   instances `Unknown { Prefix }`; the main file as without the prefix); a
   prefix restored without its record (prefix files `Unknown { Prefix }`,
   never `NotEntered`); an imported header unit (`No { NotEntered }`); a
   header unit built from source; a named module from a declaration image
   (`Unknown { Prefix }`). A record encoded and decoded gives the same
   answers.
8. **Record states.** `Structure` scope, a preprocessing error, an early
   stop, a truncated record: each `Unknown { Record }`. A file with invalid
   UTF-8: `Unknown { Buffer }`.
9. **Existing answers unchanged.** `fates`, `fates_of_made`,
   `fates_of_copy`, `carried`, `check_fates`, `written_range` and every
   existing dump give what they gave, on the existing suites.
10. **Cost.** With step counters (test only): a range over a delivered run
    of 100,000 tokens takes a constant number of steps; doubling macros
    nested past the budget answer `Unknown { Unrecorded }` within the
    budget; no allocation per call once the index exists.

## 7. Packages

Two packages. B depends on A and may be built on A's branch.

**Package A: recorded facts** (F1 to F7). About 300 to 400 lines of code,
250 of tests. `preprocessor.rs` (the hook where a directive line is
finished), `directive.rs` (left-over tokens, `-imacros`, `#embed`), the
pragma dispatch, the condition evaluator (reports that an operand was not
evaluated), `record/fates.rs` (the byte table and its check on restore: one
byte per row, kinds in range), `record.rs` (`bytes()`, the status bit), the
snapshot format version, `spec/pp.md`, `spec/pch.md`. A dump line for the
new byte, so that it is testable from the driver.

Must not change: any token, diagnostic, `Loc` or `Symbol`; any existing
query's answer; a `Structure` record; the cost of a run that does not
record.

**Package B: the query.** About 700 to 900 lines of code, 1,000 to 1,300 of
tests. A new `record/compiled.rs`; `record/fates.rs` (the walk reports to a
sink that can stop it; a step budget; a per-file index of instances beside
the fates index); exports; the driver's dump mode; `spec/pp.md` (section 2
of this document); the tests of section 6. It reuses the fates index and
walk, `carried_at`, `made`, `cond_at`, `group`, `inclusion_of`, the
definition and expansion lookups, and the parameter-use classification of
replacement lists.

Must not change: what `fates` and every other existing query answer (the
walk through a sink yields the same lists); the record's encoding (package
B stores nothing); the cost of a unit that never asks.

## 8. Determine first

Each by a program, before coding:

1. **Module directives.** Whether the tokens of `export module m;` and
   `import <h>;` reach the client in delivered runs. Their lines are ended
   without a row in `FateLog::dirs`. If they are not in runs, they need a
   row (F1) or they break invariant T.
2. **Group and directive-line boundaries.** That `group()` and the
   directive rows give the boundaries of 2.5 and 2.7: a group starts after
   the opening directive's line terminator; a directive that continues over
   a line splice or a multi-line block comment ends at the terminator after
   it; the bytes before a `#` on its line are found without lexing.
3. **Prefix instances.** How the rows of a restored prefix are told from
   this run's (F6), and that a snapshot older than its sources is always
   refused.
4. **Pragma dispositions.** For each pragma kiln knows: executed with an
   effect, discarded, or given to the client, in the full front end and
   under `-E`; in particular `#pragma omp` without OpenMP in the full front
   end (given to the client, or discarded by the preprocessor), and that
   `pack` operands are expanded only for the parser (program C4).
5. **Left-over tokens.** That `#ifdef A B` and `#endif X` are warnings, not
   errors, in the default mode (program C6); as errors they would make the
   record `Unknown { Record }`.
6. **Header units built from source in the same run:** that their text is
   an entered instance of this record.
7. **`__VA_OPT__` tokens.** That a replacement list's `__VA_OPT__`, `(` and
   `)` are told apart from its content by the existing classification, and
   that a test that was not taken is recorded (program P7, L7).
8. **Parameter positions.** What `carried_at` answers for a position whose
   tokens go into an argument that nothing uses (`Forwarded` with a dropped
   copy, or `Dropped`); both are `Unknown { NoToken }` here (programs C1,
   C8, P8 L5).
9. **Pre-expansion.** That an argument is pre-expanded only when the
   parameter has a plain use, or always; the answers above hold either way,
   but C9's `__COUNTER__` replacement needs it to happen for `DROP_STR`.
10. **No silent consumer.** That no parser mode discards delivered tokens
    unparsed, and that the lexer has no end-of-file character other than
    the end of the buffer.
