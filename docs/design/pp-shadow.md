# Design: shadow preprocess with divergence bits (WP-3906, 3907, 3908, 3909, 3910, 3911)

Status: design, not implemented. Base: kiln `origin/main` 06efadd70. Requested by a
refactoring-tool client (request KR-180r2). Scope of this document: K1 (WP-3906), K3
(WP-3908), K5 (WP-3910), K6 (WP-3911) in full; K2 (WP-3907) and K4 (WP-3909) far
enough that the representation does not change when they land.

Contents: 1 problem and contract; 2 the variant family as kiln defines it; 3 what the
client's sketch misses (findings); 4 representation; 5 control; 6 transfer rules;
7 mentions, havoc, the taint window; 8 K3; 9 K5 and the builtin list; 10 K2; 11 K4;
12 divergence on reads and the public API; 13 completeness (K6 flag), PCH, header
units, modules; 14 soundness argument; 15 repro walk; 16 the fuzzer (K6); 17 cost;
18 relation to PR #1035; 19 spec changes; 20 work breakdown; 21 open questions.

---------------------------------------------------------------------------------------

## 1. Problem and contract

A client edits some files (*volatile*) and treats the rest (*stable*) as read-only. For
every conditional and inclusion decision in stable text it must know whether the outcome
could differ in a build in which the volatile files' directives do not exist. Kiln
answers per read, with `Read::divergence() ∈ {None, Direct, Indirect}`.

The binding contract:

> **None ⇒ in every variant (section 2), this read finds the same binding or value.**

- `Direct`: the name's current binding (or non-binding) was made by a volatile
  `#define`/`#undef`, and kiln knows what the name is bound to under V1 (the *shadow
  binding*).
- `Indirect`: every other case in which kiln cannot prove sameness.

A wrong `None` is a correctness bug; an unnecessary `Indirect` costs precision only.
Every rule below fails closed: where sameness is not proved, the answer is `Indirect`.

The decision-level consequence the client relies on (proved in section 14): if every
read of a decision row is `None` and the row is not partial, the row has the same
outcome in every variant that evaluates it.

---------------------------------------------------------------------------------------

## 2. The variant family, as kiln defines it

The client's V1–V4 are a sketch. The proof needs a definition; this is it. Deviations
from the sketch are marked **(refined)** and collected in section 21.

A *variant* is a preprocessing run of the same main file with the same options and the
same file system for stable files, in which:

- **V1 (no volatile event).** No state-changing event whose *outermost location* lies
  in a volatile file takes effect. The outermost location of an event is the expansion
  location (`sm.expansion_loc`) of the `#` of its directive or of the token that ran it.
  "Event" covers every directive, every `_Pragma`, and every `__COUNTER__` increment.
  **(refined: the sketch says "directive"; a stable macro expanded in volatile text that
  runs `_Pragma("push_macro…")` or `__COUNTER__` is the same thing and is included. The
  client's `__COUNTER__` rule already assumes this.)** Volatile text contributes nothing
  else to preprocessor state.
- **V2″ (roots are entered).** Every stable instance that is entered *from a volatile
  file* here is also entered in the variant, in the same order relative to the other
  stable text, as an instance of the same file found by the same lookup (same `FileId`,
  same search-list index, same directory for includer-relative lookup). Its include
  *depth*, and the spelling of its path, may differ. **(refined, weaker than the
  sketch's V2: kiln does not assume that an instance entered from a *stable* file is
  entered in the variant; that follows, or not, from that inclusion's own reads.)**
- **V3 (arbitrary rebinding).** At any mention in stable text of a name whose binding
  here differs from its V1 binding, the name may be bound to anything, subject to:
  - **B (closed bindings).** The replacement list is properly nested in parentheses. It
    may end in a function-like macro name (so it can consume the parenthesized group
    that follows the mention, section 7.3), but it does not open a `(` that it does not
    close. **(refined: new restriction, see finding F2.)**
- **V4 (params only).** Each `-D`/`-U` may be absent or different.
- **W (no fatal shape).** A variant in which a V3 binding makes the preprocessor report
  `unterminated function-like macro invocation` is outside the family.
- **S (Stacked only).** With `havoc: Stacked`, a variant in which a `pop_macro` run by a
  *may-run site* undoes a `push_macro` run by an *earlier, different* may-run site is
  outside the family. A may-run site is a V3 binding's expansion, or stable text that
  runs in the variant but not here (section 8, section 7.3) and reaches the stack
  through a macro rather than a literal pragma. With `havoc: All` there is no S.
  Section 7.5 states what the client accepts with Stacked.

Not varied: the command line (without V4), the search path, the target, the clock.

---------------------------------------------------------------------------------------

## 3. Findings against the reference semantics

These are the places where the sketch, implemented literally, gives a wrong `None`.
Each is closed by a rule below and has a repro in section 15.2.

- **F1 (swallowed text, repro r1; checked with clang 19 and 22).** A V3 binding can be
  function-like, or end in a function-like name (`-DOWN_HOOK=IGNORE`). The
  parenthesized group after the mention is then consumed as arguments. A stack event
  in that group that happens here does not happen in the variant:

  ```
  #define IGNORE(x)
  #define PUSH _Pragma("push_macro(\"M\")")
  #define M 0
  #pragma push_macro("M")
  #undef M
  #define M 1
  OWN_HOOK (PUSH)            // here: pushes M=1.  -DOWN_HOOK=IGNORE: no push
  #undef M
  #define M 2
  #pragma pop_macro("M")
  #if M == 1                 // here 1; variant 0
  ```

  The sketch treats the push as a clean stable event. Rule: the *taint window*
  (section 7.3).
- **F2 (open bindings).** `-DOWN_HOOK='IGNORE('` swallows stable text up to the next
  unmatched `)`. In file-scope text there is usually none, and clang reports
  `unterminated function-like macro invocation`. Kiln excludes this by B and W rather
  than model it; closing it would mean a paren-depth index over every file with a
  diverged mention. The client must accept B (section 21, Q2).
- **F3 (`#elif` is conditional evaluation).** An `#elif` condition evaluated here is not
  evaluated in a variant where an earlier condition of the same conditional comes out
  true. A `__COUNTER__` or `_Pragma` in its operand is then an event under influenced
  control (repro r2). And a `NotEvaluated` `#elif` of a diverged conditional *is*
  evaluated in some variant: its operand is may-run text (section 8.3).
- **F4 (identifiers left in an include operand).** `#include OWN_HDR` where `OWN_HDR` is
  a macro only in the shadow is `Malformed` here and has no read today (inclusion rows
  record only `Expanded`). Rule: section 10 adds `Left` reads for hot identifiers.
- **F5 (diverging `Entered`).** An inclusion entered here whose guard or once state
  diverges may be skipped in the variant. With V2″ that makes the instance's own
  directives conditional: its base control is influenced (section 5.2, repro r4).
- **F6 (once and guard *marks* are state).** The once mark set by a volatile `#import`
  of a stable file, by a `#pragma once` under influenced control, or by a
  `_Pragma("once")` in a taint window, and the guard mark registered by a diverging
  `#ifndef`, are not bindings and need their own divergence (section 10.2).
- **F7 (pragma operands lexed from the file).** `_Pragma ( S )` at file scope lexes `S`
  with expansion and then runs. The mention of a diverged `S` precedes the event but is
  not in an enclosing expansion; it needs its own bracket (section 7.4). This is i14b.
- **F8 (directives dropped inside macro arguments).** `#pragma` and `#include` inside
  the arguments of a function-like macro are dropped with an error (clang and kiln).
  If the macro's function-likeness can differ, the directive runs in the variant
  (section 7.3, last rule).

---------------------------------------------------------------------------------------

## 4. Representation

### 4.1 Where it lives

`Preprocessor::shadow: Option<Box<ShadowState>>`, `None` unless `PpOptions::shadow` is
set. A new module `crates/kiln_pp/src/shadow.rs` holds the state and every transfer
function; the hooks in `preprocessor.rs`, `expand.rs`, `directive.rs`, `pragma.rs` are
one-line calls guarded by `if let Some(sh) = …` (or the flag test of 4.2).

The option implies the full record: `Preprocessor::new` sets `pp_record = true`,
`pp_record_scope = Full` when `shadow` is `Some`.

### 4.2 The symbol flag table (the fast path)

Kiln has no identifier table with per-identifier flags: `Symbol` is a dense `u32`
(`Symbol::index()`), and "is a macro" is a `SymMap` probe. The design adds a flat table

```rust
pub(crate) sh_flags: Vec<u8>,   // on Preprocessor; empty when shadow is off
pub(crate) sh_on: bool,         // shadow.is_some()
```

indexed by `Symbol::index()`, one byte per symbol:

| bit | name | meaning |
|---|---|---|
| 0 | `HOT` | the name's shadow binding is not known to equal its real binding |
| 1 | `EVER_MACRO` | the name is, or ever was, a macro here, or is defined in a may-run `#define` (K3) |
| 2 | `EVENTED` | the name has had a stack event: real (stable or volatile), influenced, or K3-literal |
| 3 | `STACK_UNKNOWN` | the name's shadow stack is Unknown |
| 4 | `HAVOCKED` | its binding became Unknown by havoc (K4 root accounting only) |

The fast-path test, `sh_hot(s)`:

```rust
#[inline] fn sh_hot(&self, s: Symbol) -> bool {
    self.sh_on && match self.sh_flags.get(s.index() as usize) {
        Some(f) => f & HOT != 0,
        None => self.sh_world,          // symbols interned after a world-unknown
    }
}
```

Off: one never-taken branch on `sh_on` per identifier site. On, nothing diverged: that
branch plus one byte load and mask. `HOT` is the only bit the fast path reads.

**HOT without a `Known` entry in 4.3 means the shadow binding is Unknown.** So Unknown
needs no map entry, and "every shadow binding Unknown" is a `fill`.

### 4.3 Per-name shadow state

```rust
struct ShadowState {
    opt: Shadow,                               // classifier, havoc mode, params
    names: SymMap<NameShadow>,                 // only names with Known-different state
    world: bool,                               // a world-unknown event happened
    stacks_unknown: bool,                      // every shadow stack is Unknown (after any havoc)
    first_havoc: bool,
    evented_dirty: Vec<Symbol>,                // EVENTED names whose binding is not Unknown
    changed: Vec<Symbol>,                      // All: names cleanly re-bound since the first havoc
    counter_div: bool,                         // __COUNTER__ diverged (sticky)
    once_div: FxHashSet<FileId>,               // files whose once mark diverges
    guard_div: FxHashSet<FileId>,              // files whose guard mark diverges
    entered_before_world: FxHashSet<FileId>,   // snapshot of `entered` at the first world-unknown
    volatile: FxHashMap<FileId, bool>,         // classifier cache
    mention_seq: u32,                          // counts mentions (brackets, 7.4)
    dir_taint: bool, pragma_taint: bool,       // 7.2, 7.4
    pending: Option<(Symbol, Loc, u8)>,        // divergence of the mention being read (12.2)
    exp_div: Vec<(u32, u8)>,                   // (ExpIx, divergence), drained by flush
    stats: ShadowStats,
    // K4: roots: u64 fields, section 11
}

struct NameShadow {
    bind: Option<Option<Rc<MacroDef>>>,   // Some(x): shadow binding known and != real (x: None = undefined)
                                          // None: no known-different binding (equal if !HOT, Unknown if HOT)
    stack: Option<Vec<Option<Rc<MacroDef>>>>, // Some(v): shadow stack known and != real stack
    direct: bool,                         // the real binding was made by a volatile #define/#undef
    roots: u64,                           // K4; 0 until then
}
```

Shadow binding of name `N`, derived:

| `HOT(N)` | `names[N].bind` | shadow binding |
|---|---|---|
| clear | — (must be `None`) | same as real |
| set | `Some(x)` | known: `x`, and `x` is not `Rc::ptr_eq` to the real binding |
| set | `None` or no entry | Unknown |

Shadow stack of `N`, derived: Unknown if `stacks_unknown` or `STACK_UNKNOWN(N)`; else
`names[N].stack` if `Some`; else the real stack `pushed[N]`.

Equality of bindings is `Rc::ptr_eq` (both `None` counts as equal). Two token-identical
definitions are different bindings; that is conservative.

**Normalization**, after every operation on `N`: if `bind == Some(x)` and `x` equals the
real binding, set `bind = None` and clear `HOT`; if `stack == Some(v)` and `v` equals
`pushed[N]` element-wise, set `stack = None`; if the entry is then empty, remove it.
This is what makes a balanced volatile `push_macro` / redefine / `pop_macro` leave no
divergence behind (repro r6).

"Both kept only where they differ from the real state" (the sketch) holds: `names` has
an entry only for a known difference, and the flag table carries Unknown.

### 4.4 Per-instance and per-conditional state

On `FileFrame` (boxed, so free when off):

```rust
sh_volatile: bool,       // classifier's answer for this file
sh_base_infl: bool,      // base control is influenced (5.2)
sh_chain_vol: bool,      // a volatile file is on the include chain (itself included)
sh_line_div: bool,       // this instance's line state diverged (K5)
sh_taint_until: Loc,     // taint window end in this instance (INVALID: none) (7.3)
sh_roots: u64,           // K4
```

On `Cond` (the open-conditional stack entry):

```rust
sh_div: bool,            // this conditional has a diverging read in some row so far
sh_infl: bool,           // sh_div || control was influenced where it was opened
sh_roots: u64,           // K4
```

### 4.5 On the record

- `Read.bits` bit 29 (today "reserved") = diverges; bit 28 (free: `IX_MASK` is 28 bits)
  = direct. Both 0 when shadow is off, so the record's bytes do not change.
- `READ_KIND` value 3 (today rejected by `Stage3::check`) = `ReadKind::Once` (10.2).
- Side tables in `Stage3`, empty unless used: `read_shadow: Vec<(u32, u32)>` (read
  index, shadow `DefIx` or `NONE`) for `Direct` reads; `read_roots: Vec<(u32, u64)>`
  for K4. Both sorted by read index, both carried by the snapshot.
- `RecordFlags::SHADOW_INCOMPLETE = 16`.
- `PpRecord::shadow_info: Option<ShadowInfo>` (havoc mode, params, stats), set when on.

Memory: `sh_flags` is one byte per interned symbol; `names` is about 64 B per
known-different name plus its shadow stack; the sets are per file. Bound in section 17.

---------------------------------------------------------------------------------------

## 5. Control

### 5.1 Definition

At any point in a stable instance, control is **influenced** iff any of:

1. `frame.sh_base_infl`;
2. the innermost open conditional has `sh_infl`;
3. the directive being handled is tainted: `dir_taint` (7.2), or it is an `#elif*`
   condition of a conditional whose `sh_div` is already set (F3);
4. `pragma_taint` (7.4);
5. the event's outermost location is at or before `frame.sh_taint_until` (7.3).

Otherwise it is **clean**. In a volatile instance control is not consulted: every event
there is a volatile event.

`ctl(at: Loc) -> bool` computes this. Item 5 costs one `sm.expansion_loc` and is
evaluated only when `sh_taint_until` is valid. `ctl` is called at events, never per
token.

### 5.2 Instances

When a file is entered (`push_file`), with `p` the includer frame:

- the classifier is asked once per `FileId` (cached in `volatile`);
  `<built-in>` (the predefines buffer) is stable without asking;
- `sh_chain_vol = sh_volatile || p.sh_chain_vol`;
- `sh_base_infl`:
  - the main file and the predefines buffer: `false`;
  - a stable instance entered from a **volatile** includer: `false` (the sketch's
    reset; justified by V2″);
  - a stable instance entered from a **stable** includer: `ctl(hash)` at the
    directive, or the inclusion decision diverged (10.3). (F5)
  - a volatile instance: irrelevant.

A header unit's own preprocessing and a module's are section 13.

### 5.3 Conditionals

- Opening `#if`/`#ifdef`/`#ifndef` in a stable instance: `sh_div` = the row has a
  diverging read (12.2); `sh_infl = sh_div || ctl(hash)` evaluated *before* the row's
  own reads count (that is, the enclosing control).
- `#elif*` that is evaluated: evaluated under item 3; afterwards
  `sh_div |= row diverges`, `sh_infl |= sh_div`.
- A group is influenced from the first diverging row on, not before ("in any branch so
  far"): a group taken because an earlier, non-diverging condition was true is clean.
- The skipped groups of a conditional with `sh_div` are K3 groups (section 8): every
  group skipped *after* `sh_div` became set, and every `NotEvaluated` `#elif` line of
  it. A group skipped before the first diverging row is dead in every variant and is
  skipped the fast way.
- A conditional nested in an influenced group but with no diverging read of its own
  has `sh_infl` (inherited) and not `sh_div`: its skipped groups are **not** K3 groups.
  (In a variant that reaches it, it reads the same bindings and skips the same groups.)

---------------------------------------------------------------------------------------

## 6. Transfer rules for directives and events

`N` is the target name. "Clean"/"influenced" is `ctl` at the event. After each rule,
normalize `N` (4.3). `sync(N)` means: `names[N].bind = None`, clear `HOT`, clear
`HAVOCKED`, `direct = false`; if `EVENTED(N)` push `N` on `evented_dirty`; if
`first_havoc` and mode is All push `N` on `changed`.
`unknown(N)` means: `names[N].bind = None`, set `HOT`.

Every real `#define` (any file, predefines and builtins included) sets `EVER_MACRO(N)`.
Every stack event sets `EVENTED(N)`.

### 6.1 `#define N` / `#undef N` (hook: after the macro table changed)

| where | real | shadow |
|---|---|---|
| volatile | changes | unchanged: if `!HOT(N)`, `bind = Some(old real)`, set `HOT`. If `bind` is `Some`, keep it. If Unknown, stays Unknown. `direct = bind.is_some()` |
| stable, clean | changes | `sync(N)` |
| stable, influenced | changes | `unknown(N)`; `direct = false` |

A volatile `#undef` of a name whose shadow is known-undefined normalizes back to equal
(a volatile file defining and then undefining its own macro leaves nothing).

### 6.2 `push_macro("N")` (hook: in `pragma_push_pop`, before `pushed` changes)

| where | real stack | shadow stack |
|---|---|---|
| volatile | push real binding | unchanged: if stack was "same", `stack = Some(copy of real stack before the push)` |
| stable, clean | push real binding | push the *shadow* binding: stack "same" and `!HOT(N)`: stays same. Shadow binding known (`x`): `stack = Some(shadow stack + [x])`. Shadow binding Unknown: `STACK_UNKNOWN(N)` |
| stable, influenced | push real binding | `STACK_UNKNOWN(N)` (binding untouched) |

### 6.3 `pop_macro("N")` (hook: before `pushed` and the table change; `PopUnmatched` too)

| where | real | shadow |
|---|---|---|
| volatile | pops its own stack | binding unchanged (as 6.1 volatile, but `direct = false`); stack: if "same", `Some(copy before the pop)` |
| stable, clean | pops its own stack | pops its own: shadow stack Unknown → `unknown(N)`. Shadow stack known `v`: non-empty → shadow binding = `v.pop()`; empty → shadow binding unchanged (an unmatched pop). Then compare with the new real binding: equal → `sync(N)` without the `changed`/`dirty` exemption (it *is* a re-binding: push on `evented_dirty`, and on `changed` under All); different → `bind = Some(x)`, set `HOT`, `direct = false` |
| stable, influenced | pops its own stack | `STACK_UNKNOWN(N)`, `unknown(N)` |

"Real and shadow each pop by their own stack" is the clean row.

### 6.4 Other events

| event | volatile | stable, clean | stable, influenced |
|---|---|---|---|
| `__COUNTER__` expansion | `counter_div = true` | — | `counter_div = true` |
| `#line`, line marker | (its own instance only) | — unless `dir_taint` | `frame.sh_line_div = true` |
| `#pragma once`, `_Pragma("once")` | `once_div.insert(file)` | — | `once_div.insert(file)` |
| `#import` of file `F` (marks `F` once) | `once_div.insert(F)` | — | `once_div.insert(F)` |
| guard mark registered for the file at its end (`MiOpt::controlling_macro`) | — | — | see below |
| header-unit import, module import with macros | 13.3 | 13.3 | 13.3 |
| `poison`, `diagnostic`, `system_header`, `dependency`, `message`, `deprecated`/`final`/`restrict_expansion`, pragmas passed to the parser | none | none | none |

Guard mark: when an instance ends and registers controlling macro `X` for file `F`,
`guard_div.insert(F)` if the opener's row had a diverging read, or control at the
opener was influenced (`frame.sh_base_infl` or a taint). Otherwise `guard_div.remove(F)`.

### 6.5 Which pragmas carry state (decided from `pragma.rs`)

Kiln's core handles: `once`, `mark`/`region`/`endregion`, `push_macro`, `pop_macro`,
`message`, `GCC|clang poison`, `GCC|clang system_header`, `GCC|clang dependency`,
`clang deprecated|final|restrict_expansion`, `GCC|clang diagnostic`, `GCC warning|error`.
Everything else is passed through as a marker. There is no `include_alias`.

| pragma | state a later *read* can see? | shadow |
|---|---|---|
| `push_macro`, `pop_macro` | yes: stacks, and bindings through pop | 6.2, 6.3 |
| `once` | yes: the inclusion decision (`once_files`) | 6.4, 10.2 |
| `diagnostic push/pop/ignored/…` | no. It changes severities by location in the diagnostic engine. No conditional, `defined`, builtin or lookup reads a severity (`__has_warning` asks whether the group exists; an erroneous `#if` is false whatever the severity) | none |
| `poison` | no: it makes a use an error; no value depends on it | none |
| `system_header` | no: `FileFrame::system` feeds diagnostics and `-M` only; header search takes the includer's path and index, not its characteristic, as input to *which file* is found | none |
| `dependency`, `message`, `GCC warning`, `mark`, `region` | no | none |
| `GCC error` | a failed build; not a state | none |
| `clang deprecated/final/restrict_expansion` | no (effects not implemented, spec deviation 3) | none |
| passed-through pragmas (`pack`, `omp`, `clang loop`, `STDC …`, `clang fp`) | not preprocessor state. `fp_eval_pragma` is set by the parser and only adds an error to `__FLT_EVAL_METHOD__`, whose value is the target's | none |

But **every** pragma is a mention site: `push_macro(`…`)`, `message`, `omp`, the
parser loop hints and `clang deprecated(` lex operands with expansion (7.1).

The implementer adds a unit test that lists the pragma names `do_pragma` dispatches on
and fails when one is added without a row here (a `match` with no wildcard arm over an
enum of handled pragmas is the simplest way).

---------------------------------------------------------------------------------------

## 7. Mentions, havoc and the taint window

### 7.1 Mention

A **mention** is a macro lookup, with expansion enabled, of a `HOT` name, while the
innermost file frame is stable. It covers stable text, a stable outermost expansion and
any stable directive or pragma operand. It does not cover a lookup in raw mode
(`disable_expand`): macro names of `#define`/`#undef`/`#ifdef`, `defined X`, argument
collection, feature-builtin operands lexed unexpanded, skipped text.

So `#ifdef N` and `defined(N)` of a hot `N` are diverging *reads* but not mentions and
cause no havoc. That is the answer for "`defined()` and the identifier-is-macro check":
a definedness test consults the binding and runs nothing.

Mention sites (exactly the lookups whose answer selects behaviour):

| # | site | function |
|---|---|---|
| M1 | a real macro about to be handled | `handle_identifier`, first statement after `get_rc` succeeds and before the `NO_EXPAND`/`enabled`/`peek_lparen` tests |
| M2 | a non-macro identifier from a macro frame | `lex`, `Frame::Macro` arm, the `else` of `is_defined(s)` (when `!disable_expand && !no_expand && !NO_EXPAND`) |
| M3 | a non-macro identifier from a file | `lex`, `Frame::File` arm, the `else` of `is_defined(s)` (when `!disable_expand`) |
| M4 | the identifier a trivial expansion returns | `expand_macro`, trivial path, when it is not a macro |
| M5 | identifiers of an argument substituted without pre-expansion | `expand_args`, the `!use_pre` path (`needs_preexpansion` said no macro) |

M2–M5 are the sites PR #1035 instruments for `Left` reads (section 18). M1 also covers
"a function-like name not followed by `(`" (the test is before `peek_lparen`), and a
disabled (painted) macro.

The other consults of `is_defined` are not sites: `needs_preexpansion` and `is_trivial`
are optimizations with the same token result (M4/M5 catch their fall-through);
`read_args`' `NO_EXPAND` marking concerns a macro already being expanded, whose mention
came first; `pragma_poison`, `pragma_macro_annotation`, the redefinition check and
`#undef` only pick a diagnostic; the guard test in `do_include` is a K2 read.

### 7.2 What a mention does

`sh_mention(name, tok)`, in this order:

1. If the innermost file frame is volatile: return.
2. Compute the read divergence of `name` now (12.2) and store it in `pending` for the
   read logger. (Before havoc, so that a name with a known shadow reads `Direct` even
   if the havoc then makes it Unknown.)
3. `mention_seq += 1`.
4. `havoc()` (7.5).
5. Taint: if `in_directive`, `dir_taint = true` (cleared in `handle_directive` after
   `finish_directive`; 7.3 does not apply, a group cannot pass the end of the line).
   Otherwise set the window (7.3).

Directive-specific consequences of `dir_taint`, applied when the directive finishes:

| directive | consequence |
|---|---|
| `#if`, `#elif` | the row diverges (it has a diverging read) → 5.3 |
| `#include`, `#include_next`, `#import`, header-unit `import` | **world-unknown** (7.6), whatever the outcome (j5). An entered stable instance has `sh_base_infl` |
| `#line`, line marker | `frame.sh_line_div = true` (i07b) |
| `#pragma push_macro(…)`/`pop_macro(…)` | the event runs under influenced control (item 3 of 5.1): 6.2/6.3 influenced row. With the havoc of step 4 this is "a stack event whose operand diverged is a havoc, not an event of the name it named here" (i14) |
| `#embed` | nothing more (no state) |
| any other pragma, `#ident`, `#error` | nothing more |

### 7.3 The taint window (F1)

Purpose: bound the stable tokens a V3 binding can swallow, duplicate or expose, and
treat every event among them as influenced.

After a mention outside a directive, with `f` the innermost file frame:

- `t0` = `sm.expansion_loc(tok.span.lo)` (the mention's outermost location: the
  mention itself in file text, the outermost invocation's name otherwise).
- `p` = the read position of `f`: the `lo` of the token `f.back` would yield next, else
  `f.base + f.lx.offset()`.
- **Chain scan** from `p` with a fresh raw lexer over `f`'s buffer (as
  `lex_pragma_string` builds one; comments skipped): while the next raw token is `(`,
  scan to its matching `)` counting raw parentheses; let `c` be the `lo` of the last
  matched `)`. The scan **gives up** if it meets a `#` that starts a line, the end of
  the buffer, or more than `SCAN_LIMIT = 4096` tokens.
- `f.sh_taint_until = max(f.sh_taint_until, t0, c)`; on give-up,
  `f.sh_taint_until = Loc::MAX_IN_INSTANCE` (the rest of the instance is influenced).
- If `t0 <= f.sh_taint_until` already held before this mention and the mention is at
  file level inside the window, skip the scan: its group is nested in the window.

Control item 5 of 5.1 then reads: an event is in the window iff
`sm.expansion_loc(event.at) <= f.sh_taint_until`, for the frame `f` it happens in.

Why this is the bound (given B):

- Everything after the mention in the same outermost expansion has outermost location
  `t0`. In the variant the rest of that expansion can be anything, because the
  binding's tokens are rescanned with what follows.
- Past the end of the outermost expansion (or past a file-level mention), the variant
  can consume file tokens only as the arguments of a function-like macro: the name
  itself rebound function-like, or a trailing function-like name. That takes exactly
  one parenthesized group that starts at the next raw token; the result may again end
  in a function-like name and take the next group. Hence the chain of consecutive
  groups from `p`. An event of a macro that itself consumed part of the chain has an
  outermost location before the last `)`.
- Conversely, when the real binding is function-like and consumed the first group, the
  variant may leave that group as text: its tokens then run as stable text. They are in
  the chain (the scan starts right after the name), so real events from them are
  influenced, and events they would cause only in the variant are covered by the havoc
  of 7.2 step 4 (no state changes in the window except through influenced events).
- Events *before* the mention in the same outermost expansion are definite: expansion
  is deterministic until the first lookup whose answer differs, and that lookup is the
  mention.

A directive inside the arguments of a macro that kiln drops (`pp_embedded_directive`:
`#include`, `#import`, `#include_next`, `#embed`, `#pragma` inside macro arguments,
F8): under shadow, in a stable instance, this is **world-unknown** (7.6). It is an
error path here, and the directive runs in a variant where the enclosing name is not
function-like.

### 7.4 Brackets for operands lexed outside an expansion (F7)

Two places lex an operand with expansion from the file and then act:

- `handle_pragma_op` (`_Pragma ( string )`): record `m0 = mention_seq` on entry; if
  `mention_seq != m0` after the `)`, set `pragma_taint = true` around `do_pragma`.
- `expand_builtin` for `__has_include`, `__has_include_next`, `__has_embed` and the
  feature builtins that expand their operand: if a mention occurred while the operand
  was lexed, the builtin's own `Expanded` read is `Indirect` (12.2). No state changes.

`pragma_push_pop` needs no bracket of its own: as a `#pragma` it is under `dir_taint`,
as a `_Pragma` under `pragma_taint`, or the mention is earlier in the same outermost
expansion (window).

### 7.5 Havoc

Havoc is what an arbitrary closed replacement, expanded at a mention, can do to
preprocessor state. In kiln an expansion can run exactly two state-changing things:
`_Pragma` and `__COUNTER__`. (It cannot produce a directive. `import` must be the
line's first token and is not macro-replaced there.) Through `_Pragma` it reaches the
pragmas of 6.5, of which only `push_macro`, `pop_macro` and `once` carry state.

**How far havoc reaches.** Kiln, like clang, runs `_Pragma` wherever tokens are
expanded: in text, in `#if`/`#elif` operands, in `#include` and `#line` operands, in
pragma operands, in `#embed` parameters, in `__has_include` operands. So every mention
site of 7.1 is a havoc site, with the same reach:

| state | reached? | how |
|---|---|---|
| the stack of **any** name | yes | `_Pragma("push_macro(\"X\")")`, any `X` |
| the binding of a name | only through a pop: it becomes whatever is on top of that name's variant stack | |
| `__COUNTER__` | yes | |
| the tokens that follow | yes | 7.3 |
| the once mark of the current file | yes, but only *adds* a mark; a mark added only in the variant turns an `Entered` here into a skip there, which V2″ and 10.3 handle. No rule needed in havoc |
| bindings by `#define`/`#undef` | **no** | |
| line state | no (only when the mention is a `#line` operand, 7.2) |
| which file an inclusion finds | no (only when the mention is the operand, 7.2) |
| diagnostics state, poison, system-header | reached, but not readable (6.5) |

`havoc()`:

```
if quiescent { return }                       // nothing changed since the last havoc
stacks_unknown = true
counter_div = true
for N in evented_dirty.drain(..) { unknown(N); set HAVOCKED(N) }
if mode == All {
    for N in changed.drain(..) { unknown(N); set HAVOCKED(N) }
}
first_havoc = true
quiescent = true
```

`quiescent` is cleared whenever a name is pushed on `evented_dirty` or `changed`, or
`EVENTED` is newly set. A repeated havoc is then one flag test.

Why these sets:

- *All stacks Unknown.* A havoc push of `X` puts an entry on `X`'s variant stack that
  the real stack lacks. So after any havoc, every later **stable pop** makes its
  binding Unknown (6.3, shadow stack Unknown). This is "every binding popped later".
- *Evented names' bindings Unknown now.* A havoc pop of `X` changes `X` now if `X`'s
  variant stack is non-empty. It is non-empty if `X` had a definite push (a real
  stable event), an influenced push, a K3-literal push (8.2), or a push by an earlier
  may-run site. `EVENTED` covers the first three (and volatile pushes, a harmless
  superset).
- *All adds: names cleanly re-bound since the first havoc.* The fourth case: a pop
  that undoes a push made by an earlier may-run site restores the binding the name had
  at that site, no earlier than the first havoc. If the name was not cleanly re-bound
  since, that is its current shadow binding, and nothing changes. If it was, it is on
  `changed`.

**Stacked is not sound for the contract over the whole family.** It omits the fourth
case. It is sound exactly for the family restricted by S. j1 is the minimal
counterexample and stays `None` under Stacked by the client's choice.

What the client accepts with `havoc: Stacked`:

1. A push made by a V3 binding at one mention and undone by a V3 binding at a later
   mention, for a name that has no stack event kiln can see, restores an older binding
   that kiln reports as `None` (j1).
2. The same with either end replaced by *stable text that runs only in the variant*
   and reaches the stack through a macro: a text line or condition in a K3 group
   (`PUSH_M` where `#define PUSH_M _Pragma(…)`), or text in a taint window. Kiln does
   see such text but cannot expand it (it does not run here). A literal
   `#pragma push_macro("M")` or literal `_Pragma("push_macro(\"M\")")` in such text
   *is* seen (it sets `EVENTED`), so the residual is macro-mediated pairs only.
3. Nothing else: a may-run push followed by a *stable* pop is covered; a stable push
   followed by a may-run pop is covered; a push and pop inside one binding is a no-op.

With `havoc: All` there is no residual, at this cost: after the first havoc, every
later havoc makes Unknown every name cleanly defined in between. In a library that
mentions a diverged name often, most later reads become `Indirect`. Recommendation in
section 21 (Q3).

### 7.6 World-unknown

"Every shadow binding becomes Unknown": some file kiln has not read may be included in
the variant. Triggers: a diverging include operand (7.2); a skip decision that
diverges (10.3); an inclusion directive or a module/import line in a K3 group (8.2); a
dropped embedded directive (7.3); the fail-closed starts of section 13.

`world_unknown()`:

```
if !world { entered_before_world = entered.clone() }   // first time only
world = true
sh_flags: set HOT on every entry; resize to interner.len() first
names.clear()
stacks_unknown = true; counter_div = true; first_havoc = true
evented_dirty.clear(); changed.clear(); quiescent = true
```

Afterwards a name is known again only through `sync` (a clean stable `#define`,
`#undef`, or a pop with a known stack, which cannot happen any more). Symbols interned
later are hot through `sh_world` in `sh_hot`.

A consequence worth stating: after a world-unknown, every identifier in stable text is
a mention (anything may be a macro in the variant). Each costs the fast-path test, a
quiescent havoc, and one window scan per file-level parenthesized group (7.3's
nested-skip makes that one pass over the group's tokens). Under Stacked, clean
definitions made afterwards are still known and read `None`; under All they are lost
at the next identifier. Section 17 gives the cost.

---------------------------------------------------------------------------------------

## 8. K3: the skipped groups of a diverged conditional

### 8.1 When

`skip_excluded` takes a flag `k3`, true iff shadow is on, the file frame is stable, and
the conditional being skipped has `sh_div`. It is re-read after each `#elif` evaluated
inside the loop (an `#elif` can set `sh_div`). With `k3` false the loop is today's
code, byte for byte (one test per call).

With `k3` true the loop differs in two ways only:

- text lines are lexed token by token (`lex_raw_from`) instead of
  `skip_plain_line_rest`; the loop already does this when `back` is non-empty, so no
  new lexer mode is needed and `quiet_lex` keeps it silent;
- directive lines are passed to `sh_k3_directive` before `finish_directive`.

Nothing is expanded, looked up in header search, or diagnosed. Tokens, `Loc`s,
diagnostics and the record's existing rows are unchanged.

### 8.2 Rules ("may run in a variant")

Every line is treated as live, **whatever its nesting**: nested dead conditionals are
flat text. A nested `#if`/`#elif` line is itself may-run text (its operand would be
evaluated); `#ifdef`/`#ifndef`/`#elifdef`/`#elifndef`/`#else`/`#endif` lines are
ignored.

`maymention(tokens)`: for each identifier token `s`: if `HOT(s)` or `EVER_MACRO(s)`,
`havoc()`. (Builtins are macros: `__COUNTER__`, `_Pragma`, `__LINE__` are
`EVER_MACRO`.) In an `#if`/`#elif` line, the identifier after `defined` or
`defined (` is skipped: it is not expanded in any variant.

| line | rule |
|---|---|
| `#define N …` | `unknown(N)`, set `EVER_MACRO(N)` (a later live mention of `N` must be hot). Parameters and body are not scanned: nothing is expanded at a `#define` |
| `#undef N` | `unknown(N)` |
| `#pragma push_macro("N")`, exactly `( string-literal )` then end of line | set `EVENTED(N)`, `STACK_UNKNOWN(N)` |
| `#pragma pop_macro("N")`, same shape | set `EVENTED(N)`, `STACK_UNKNOWN(N)`, `unknown(N)` |
| `#pragma push_macro`/`pop_macro` with any other operand | `havoc()` |
| `#pragma once` | `once_div.insert(file)` |
| any other `#pragma` | `maymention(rest of line)` (operands may be expanded: `message`, `omp`, `clang deprecated(`, loop hints) |
| `#line …`, `# <number> …` | `frame.sh_line_div = true`; `maymention(rest)` |
| `#include`, `#include_next`, `#import`, `#__include_macros` | `world_unknown()` |
| `#embed` | `maymention(rest)` (no state; parameters are expanded) |
| `#if`, `#elif` (nested or not) | `maymention(rest)` with the `defined` exception |
| `#ident`, `#sccs`, unknown directive names | `maymention(rest)` |
| `#error`, `#warning` | nothing (their text is not expanded; an `#error` variant is a failed build) |
| text line starting, at the start of a line, with `import`, `export` or `module` (C++20 and later, not C) | `world_unknown()` (a header-unit import brings macros) |
| any other text line | `maymention(line)`; and for each literal `_Pragma ( string-literal )` in it whose destringized text is `push_macro("N")`, `pop_macro("N")` or `once`: the matching row above |

`#define` inside a K3 group followed by a text mention of the same name in the same
group is handled by order: the define sets `EVER_MACRO` and `HOT`, the mention is then
a havoc.

Under Stacked, a havoc here has the residual of 7.5 item 2.

### 8.3 `NotEvaluated` `#elif` of a diverged conditional

`skipped_elif_eval` returns early when `c.found_non_skip` (the row is `NotEvaluated`).
If the conditional has `sh_div`, the line is first passed through `maymention` with
the `defined` exception (for `#elif`; nothing for `#elifdef`/`#elifndef`). In a variant
where the earlier diverging condition is false, this condition is evaluated and its
operand expanded. (F3)

### 8.4 What K3 does not do

- It does not read the files a skipped `#include` names (world-unknown instead). A
  refinement (scan a literally named stable header as a K3 group) is possible later
  and changes no representation.
- It does not expand macros in skipped text. That would need a second preprocessor
  state; `maymention` → havoc is the fail-closed stand-in.

---------------------------------------------------------------------------------------

## 9. K5: line state and the builtins whose value is state

### 9.1 Line state

Per instance: `frame.sh_line_div`, sticky until the instance ends. Set by a stable
`#line` or GNU line marker that is influenced (5.1, including the window), has a
tainted operand (7.2), or sits in a K3 group (8.2). A line directive affects only its
own instance (`add_line_note` is per file range), so a volatile file's `#line` does
not touch a stable instance.

### 9.2 The list (kiln owns it)

`Builtin::value_state()` in `builtin.rs`, a `match` with no wildcard arm, so a new
builtin cannot be added without classifying it:

| builtin | value depends on | read is `Indirect` when |
|---|---|---|
| `__COUNTER__` | the counter | `counter_div` |
| `__LINE__` | the instance's line table | `frame.sh_line_div` |
| `__FILE__` | presumed file name: the line table's file, else the path as found | `frame.sh_line_div \|\| frame.sh_chain_vol` |
| `__FILE_NAME__` | last component of the same | same as `__FILE__` |
| `__INCLUDE_LEVEL__` | `include_depth` | `frame.sh_chain_vol` (the client's rule) |
| `__BASE_FILE__` | the main file's name | the main file is volatile |
| `__has_include`, `__has_include_next`, `__has_embed` | header search | a mention in its operand (7.4). Otherwise `None`: see 9.3 |
| `__has_feature`, `__has_extension`, `__has_builtin`, `__has_constexpr_builtin`, `__has_attribute`, `__has_cpp_attribute`, `__has_c_attribute`, `__has_declspec_attribute`, `__has_warning`, `__is_identifier`, `__is_target_*`, `__building_module`, `__FLT_EVAL_METHOD__` | the target and language tables | a mention in an expanded operand (7.4); else `None` |
| `__DATE__`, `__TIME__`, `__TIMESTAMP__` | the clock, the file's mtime | never (not a function of the variant) |
| `_Pragma` | — (an event, not a value) | its read is `Indirect` when `pragma_taint` |

`__FILE__` and `__FILE_NAME__` with a volatile file on the chain are `Indirect`
because V2″ lets the path spelling differ; they are almost never read by a decision, so
this costs nothing.

`__LINE__` needs no rule for the window: a decision's reads are on a directive line,
which is never inside an expansion.

### 9.3 `__has_include` and `__has_embed`: can the result diverge?

Checked in `resolver.rs`/`search.rs`: a lookup's inputs are the header name, its
form (quoted, angled, next), the includer's path (for the includer-relative step) and
the includer's search-list index (for `_next`), the search list and the file system.
No pragma and no macro state enters it; the caches (`cache`, `dirs`, `lookups`,
`listings`) are transparent. Kiln has no `#pragma include_alias`. So volatile files
can affect a lookup only by (a) a macro in the operand, which is a read, or (b)
changing which instance does the asking, which V2″ fixes for roots and the stable
chain fixes below them. `__has_embed` adds the working directory and `--embed-dir`,
both fixed. Result: `None` unless the operand had a mention.

This rests on V2″'s "found by the same lookup". If the client's variants may enter a
root by a different lookup (or as the main file), see Q1.

---------------------------------------------------------------------------------------

## 10. K2: inclusion decisions are reads (how it slots in)

### 10.1 State effects are K1; rows are K2

The *state* consequences of an inclusion decision (world-unknown on a diverging skip,
influenced base control on a diverging entry) are needed for K1's soundness and are
built in K1 (step 2 of section 20). K2 adds the reads to the rows so that the client
can see them. Nothing in the representation changes: the reads use the existing
per-directive table with `ReadOwner::Inc`.

### 10.2 The reads of an inclusion row, under shadow

In order, for a row in a stable instance whose lookup found a file `F`:

1. the existing `Expanded` reads of the operand, now with divergence;
2. **new** a `Left` read for each `HOT` identifier left in the operand (M2/M3 inside
   the directive; F4). Non-hot leftovers are still not reads;
3. **new** if `guards[F]` is `X`: a `Tested` read of `X`, `at` = the header name's
   location, `def` = `X`'s binding at the directive. Divergence: `X`'s (12.2), raised
   to at least `Indirect` if `guard_div` contains `F`. Present for every outcome that
   reached the skip test (`SkippedGuard`, and `Entered` when the guard was undefined);
4. **new** a `Once` read (`ReadKind::Once`, `name` = the interned `once`, `at` = the
   header name's location, `def` = `None`): present on every `SkippedOnce` and
   `Imported` row, and on any other row when its divergence is not `None`. Divergence:
   - `Direct` if `F` is volatile and the mark is its own `#pragma once`;
   - `Indirect` if `once_div` contains `F`;
   - `Indirect` if the outcome is not a once-skip, `world` is set, and `F` is not in
     `entered_before_world` (the unread file of 7.6 may have included `F`, whose
     `#pragma once` then already ran in the variant);
   - else `None`.

i08b's second skip gets read 3 with `Indirect`.

`DepthLimit` and `AfterDepthLimit` under shadow set `SHADOW_INCOMPLETE` (the depth and
the limit flag depend on the whole chain).

### 10.3 Consequences of a diverging decision

`decision_div` = any read of the row is not `None`, or `dir_taint`.

| outcome here | `decision_div` | effect |
|---|---|---|
| any | operand tainted (`dir_taint`) | `world_unknown()` (7.2) |
| `SkippedGuard`, `SkippedOnce`, `Imported` | yes | `world_unknown()`: the file may be entered in the variant |
| `Entered`, stable includer | yes | the instance has `sh_base_infl` (5.2) |
| `Entered`, volatile includer | — | clean (V2″) |
| `NotFound`, `Malformed` | no | nothing |

---------------------------------------------------------------------------------------

## 11. K4: param roots (how it slots in)

V4 treats each `-D`/`-U` as a directive that may be absent or different. With
`Shadow::params = true`:

- Each `-D`/`-U` line of the `<command line>` part of the predefines buffer
  (`DefSource::CommandLine`) is a **root**, numbered in command-line order.
  `PpRecord::param_roots()` lists them (`ParamRoot { name, def: Option<DefIx>, undef:
  bool }`).
- A root's directive is handled as a **volatile** directive (6.1), with
  `names[N].roots = 1 << r`. So with params on, `divergence()` also reports
  divergence caused by a root, and the root's own name reads `Direct`.
- Every place a cause flows carries a root mask (`u64`; roots 63 and above share bit
  63, an over-approximation): `NameShadow::roots`, `Cond::sh_roots`,
  `FileFrame::sh_roots`, the window, and four global accumulators
  `havoc_roots`, `world_roots`, `counter_roots`, and per-file line/once/guard roots.
  Rules: an influenced event ORs the control's mask into its target; a mention ORs the
  mentioned name's mask into `havoc_roots` (and into the window and `dir_taint` mask);
  a world-unknown ORs its cause into `world_roots`.
- A read's roots = `names[N].roots`, OR `havoc_roots` if `HAVOCKED(N)` or the name's
  stack is Unknown, OR `world_roots` if the name is Unknown by `world`; for a builtin,
  the accumulator of its state. Stored in `Stage3::read_roots` only when non-zero.
- `read_params(owner, k) -> ParamRoots` (an iterator over root indices, with
  `mask()`). The request says `&[root]`; a mask avoids a per-read allocation. If the
  client needs a slice, `param_root_list(owner, k) -> Vec<u32>` is a one-liner.

The accumulators are global and monotone, so the answer is plain taint and
over-approximates, as allowed.

K1 builds all the `roots`/`sh_roots` fields and passes them through every transfer
function as zero. K4 turns on the root numbering, the OR at the four rule sites, the
side table and the query. No structure changes.

k1 and k4 are walked in section 15.

---------------------------------------------------------------------------------------

## 12. Divergence on reads and the public API

### 12.1 API

```rust
// options.rs
pub struct Shadow {
    pub volatile: VolatileFn,      // asked once per file entered
    pub havoc: Havoc,              // default Stacked
    pub params: bool,              // K4
}
#[derive(Clone)]
pub struct VolatileFn(pub Arc<dyn Fn(&ShadowFile<'_>) -> bool + Send + Sync>);
pub struct ShadowFile<'a> { pub file: FileId, pub name: &'a str, pub system: bool }
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Havoc { #[default] Stacked, All }
// PpOptions
pub shadow: Option<Shadow>,        // default None; implies pp_record, Full

// record
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Divergence { None, Direct, Indirect }
impl Read { pub fn divergence(&self) -> Divergence }
pub enum ReadKind { Tested, Expanded(ExpIx), Left, Once }          // Once is new (K2)
impl PpRecord {
    pub fn shadow(&self) -> Option<&ShadowInfo>;                   // None: shadow was off
    pub fn read_shadow(&self, owner: impl Into<ReadOwner>, k: usize) -> Option<Option<DefIx>>;
        // Some(x) for a Direct read: the shadow binding (None inside: undefined)
    pub fn param_roots(&self) -> &[ParamRoot];                     // K4
    pub fn read_params(&self, owner: impl Into<ReadOwner>, k: usize) -> ParamRoots<'_>; // K4
}
pub struct ShadowInfo { pub havoc: Havoc, pub params: bool, pub stats: ShadowStats }
pub struct ShadowStats { pub mentions: u64, pub havocs: u64, pub world_unknowns: u32,
    pub windows: u64, pub window_giveups: u32, pub scan_tokens: u64, pub k3_groups: u64,
    pub k3_tokens: u64, pub hot_names_peak: u32 }
impl RecordFlags { pub const SHADOW_INCOMPLETE: RecordFlags = RecordFlags(16); }
```

`VolatileFn` has a manual `Debug` (as `MetaProbe`). `name` is `sm.file_name(file)`, the
path as found.

Driver (for tests, the dump and command-line use; the client uses the API):
`-fkiln-pp-shadow-volatile=<prefix>` (repeatable; a file is volatile when its name,
after dropping a leading `./`, starts with the prefix at a path-component boundary),
`-fkiln-pp-shadow-havoc=stacked|all`, `-fkiln-pp-shadow-params`. Any of them implies
`-fkiln-pp-record=full`. `FrontEndOptions` gets the three fields.

### 12.2 Divergence of a read

For a read of name `N` (`Tested`, `Left`, or `Expanded` of a non-builtin):

| state of `N` at the read | divergence |
|---|---|
| `!HOT(N)` | `None` |
| `HOT(N)`, `names[N].bind` is `Some`, and `names[N].direct` | `Direct` |
| otherwise | `Indirect` |

For an `Expanded` read of a builtin: the table of 9.2 (never `Direct`). For a `Once`
read: 10.2.

When: `Tested` reads are computed where they are logged (`rec_tested`, `IfCx`'s
`defined`). `Expanded` and `Left` reads of a mention take the value `sh_mention`
stored in `pending` *before* its havoc: `rec_expansion` / `rec_builtin_expansion`
moves it to `exp_div` as `(ExpIx, div)` when the expansion's row is made;
`PpRecord::read(left = true, …)` takes it when `(name, at)` match. `flush_expanded`
and `attach_exp_reads` walk `exp_div` (sorted by `ExpIx`) with a cursor and OR the
bits in; entries below `read.next_exp` are dropped when no evaluation is active.
A read with no `pending`/`exp_div` entry is `None` (the name was not hot).

A row **diverges** iff one of its reads is not `None`. `sh_div` (5.3) and
`decision_div` (10.3) are computed from that at attach time.

Rows in a **volatile** instance: the same function is applied, but the value has no
meaning (such a row does not exist in the family). The spec says so.

### 12.3 Dump

`-fkiln-dump-pp-record` with shadow on:

- each `read` line gains, after `[exp <exp>]` and before `in i<n>`:
  `div=direct|indirect` (nothing for `None`), then `shadow=<def-key>|undefined` for a
  `Direct` read, then `params=<name>[,<name>…]` when K4 roots are non-empty;
- the kind word may be `once` (`read <inc> once once undefined at <loc> div=…`);
- one line `shadow havoc=stacked|all [params]` before the last line;
- with K4, `param <n> -D|-U <name>` lines after it;
- the last line's flags may include ` shadow-incomplete`.

With shadow off the dump is unchanged, byte for byte.

---------------------------------------------------------------------------------------

## 13. Completeness: `SHADOW_INCOMPLETE`, PCH, header units, modules

`gaps()` gets `SHADOW_INCOMPLETE` when some read's bits may be missing or may not
mean what the contract says. It is set only with shadow on. A client must not trust a
`None` of a record that has it, for the rows the cause covers (stated per cause).

### 13.1 Restored prefix (PCH snapshot, installed state record)

The snapshot carries the record; the reads' divergence bits ride in `Read.bits`, but
the shadow *state* at the end of the prefix is not carried, and the producer's
classifier cannot be compared with the consumer's. So at `snap_restore_record` (and
at `StateHooks` install), with shadow on:

1. Clear bits 28–29 of every restored read; drop restored `read_shadow`/`read_roots`.
2. Classify every prefix file: the `FileId`s of the restored record's instances, or,
   when the snapshot has no record (`RESTORED`), the `entered` set.
3. **All stable, and `params` off:** the prefix ran under clean control with no
   volatile event, so shadow equals real at its end and its reads are correctly
   `None`. Initialise `sh_flags` from the restored macro table (`EVER_MACRO`), set
   `EVENTED` for every name in `pushed` and in the restored stack events. No flag.
4. **Otherwise** (a volatile prefix file, or `params` on, or a state-record install):
   set `SHADOW_INCOMPLETE`, call `world_unknown()`, put every file of `once_files`
   into `once_div` and every key of `guards` into `guard_div`. The prefix's rows
   carry no bits; rows after the prefix are sound (they start from all-Unknown).

Case 3 is the common one: a PCH of library headers only.

A PCH **producer** run with shadow on writes the bits like any other; a consumer
ignores them by rule 1. No format field is added: `FORMAT_VERSION` is bumped once
(new read kind 3, new use of bits 28–29, new side tables), the schema hash changes
with the two `Stage3` vectors.

### 13.2 Record overflow

`TRUNCATED` or `LOC_SPACE_EXHAUSTED` with shadow on also sets `SHADOW_INCOMPLETE`
(reads were dropped, or the window's location comparison is unreliable); on
`LOC_SPACE_EXHAUSTED`, also `world_unknown()`. The window scan's `SCAN_LIMIT` is not
an overflow: it fails closed (7.3) and sets no flag.

### 13.3 Header units and modules

- A header unit preprocessed here runs in its own state (`UnitSave`); its exports are
  installed through the state record as new `MacroDef`s. A unit read from its module
  file is replayed or installed. In all cases, v1: shadow tracking is **suspended**
  inside the unit, and at the import, in a stable instance: each installed macro name
  gets `unknown(N)`, `counter_div = true`, and `SHADOW_INCOMPLETE` is set (the unit's
  own rows have no bits). In a volatile instance the import is a volatile event per
  name (6.1 volatile row) and the flag is still set.
- A named module's import installs no macros: no shadow effect. An import built from
  its declaration image is not preprocessed here; nothing to mark beyond `IMPORTED`.
- Assembler-with-cpp (`PpOptions::asm`) with shadow on: `SHADOW_INCOMPLETE` (the
  reinjection path is not instrumented).

Making header units precise (a unit of stable files imported under clean control is a
clean batch of definitions) is a later row; it changes no representation.

---------------------------------------------------------------------------------------

## 14. Why the rules satisfy the contract

### 14.1 Invariant

Let a variant `W` be in the family. Call a point of stable text *reached* by `W` if
`W` executes it. **INV**: at every point of a stable instance that `W` reaches, with
kiln's shadow state as of that point:

- (b) for every name `N` with a known shadow binding (`!HOT`, or `bind = Some`), `W`'s
  binding of `N` is that binding;
- (s) for every name with a known shadow stack, `W`'s stack is that stack;
- (c) if `!counter_div`, `W`'s counter equals the real counter;
- (l) if `!sh_line_div`, `W`'s line table of this instance equals the real one;
- (o) if the once and guard marks of a file are not in `once_div`/`guard_div` (and,
  for a file first entered after a world-unknown, per 10.2), `W` has the same marks;
- (k) if control is clean at the point, **every** variant reaches it.

Contract from INV: a read with divergence `None` is of a name with `!HOT` (b), or of a
builtin whose state flag is clear (c, l, 9.2, 9.3). In every variant that evaluates
the read, it finds the same binding or value. A variant that does not reach the read
has nothing to find.

### 14.2 Induction, case by case

Base: at the start, shadow equals real; the predefines buffer is stable and clean.

- **Volatile event** (6.1–6.4 volatile rows). By V1 `W` does not execute it. Real
  changes, `W` does not: the rules keep the previous shadow value (recording it if it
  was implicit), or keep Unknown. (b)(s) hold. A volatile `__COUNTER__` sets
  `counter_div`; a volatile once/import sets `once_div`.
- **Stable event, clean control.** By (k) every variant executes it. `#define`/
  `#undef` set the same binding in both: `sync`. Push: `W` pushes its own binding;
  by (b) that is the shadow binding if known, else the stack becomes Unknown. Pop:
  `W` pops its own stack; by (s) that is the shadow stack if known, else the binding
  becomes Unknown. Counter, line, once: same in both.
- **Stable event, influenced control.** `W` may or may not execute it, and (for a
  window or tainted directive) may execute a different one. Its target becomes
  Unknown (binding, stack, or the state flag). INV holds vacuously for the target and
  is untouched elsewhere, *provided the different event `W` might run instead is
  covered*: that is the havoc of the mention that created the taint (below).
- **Opening a conditional.** If no read of the row diverges, by (b)(c)(l) and 9.3 the
  evaluation consults the same bindings and values in every variant that reaches it,
  so it has the same outcome: (k) is preserved into the taken group, and the skipped
  groups are skipped in every such variant. If a read diverges, the taken group is
  influenced (no (k) claim) and the skipped groups are K3 groups.
- **`#elif`.** Evaluated only if all earlier conditions were false here. If none of
  them diverged, the same holds in every variant; otherwise the evaluation is
  influenced (5.1 item 3), which covers its counter and `_Pragma` events (F3).
- **K3 group** (section 8). Some variants execute some of its lines. For each line the
  rule makes Unknown everything executing it could change: the define/undef target; a
  literal push/pop's name; line state; once; everything, for an inclusion. A text or
  condition line can only expand macros: if no identifier on it is or ever was a macro
  (or hot), it expands nothing in any variant (a name that is a macro in `W` but not
  here is hot by (b)); otherwise havoc.
- **Mention → havoc** (7.5). `W` may expand an arbitrary closed replacement. By the
  reach table it can change stacks (all → `stacks_unknown`), bindings through pops
  (evented names; with All, names re-bound since the first havoc; the remaining case
  is excluded by S under Stacked), the counter, and consume the chain (7.3, by B and
  W). Real events in the window are influenced. Nothing else is reachable.
- **Mention in an include operand.** `W` may include any file: world-unknown makes
  every binding and stack Unknown; (o) is kept by the `entered_before_world` rule.
- **Entering a stable instance from a volatile file.** By V2″ every variant enters
  it: clean. From a stable file: if the directive is under clean control and its
  decision reads are all `None`, every variant makes the same decision (lookup inputs
  are the same, 9.3; guard binding by (b); once mark by (o)): clean. Otherwise
  influenced.
- **Skip decision that diverges.** `W` may enter the file: world-unknown.
- **Leaving an instance.** The window and line state are per instance and end with it.
  Conditionals are per file.
- **Guard mark.** Registered at the end of an instance from its structure and its
  opener's outcome; same in `W` if the opener's read did not diverge and control was
  clean, else `guard_div`.

### 14.3 Decision-level statement

If every read of a conditional row is `None` and the row is not partial, the row's
outcome is a function of the directive's tokens (stable), the bindings and builtin
values it consulted (each a read, all the same), and nothing else: same outcome in
every variant that evaluates it. For an inclusion row (after K2): the operand's reads,
the lookup (9.3), the guard read and the once read are all the inputs of `do_include`'s
decision. `DepthLimit` is flagged incomplete.

### 14.4 What the argument assumes

V1, V2″, V3 with B, W, and S under Stacked. Each is in section 21 for the client.

---------------------------------------------------------------------------------------

## 15. Repro walk

Layout for all: `main.cpp` (volatile) includes the own headers and then `dep/dep.h`;
`own/` is volatile, `dep/` stable. `dep.h` is entered from a volatile file: clean.
"Hot" means `HOT` set. The expected answer is on the read(s) of the final `#if`.

### 15.1 The client's repros

- **i01.** `#define PROLOGUE …` clean. `#define M 0`; push: stack `[0]`, `EVENTED(M)`,
  `M` on `evented_dirty`. `#define M 1`; push: `[0,1]`. `kill.h` (volatile)
  `#undef PROLOGUE`, `#define PROLOGUE`: `PROLOGUE` hot, `bind = Some(P0)`, direct.
  Text `PROLOGUE`: M1 → mention → havoc: `stacks_unknown`, `unknown(M)`,
  `counter_div`. Two pops (clean; the window ended at `PROLOGUE`): shadow stack
  Unknown → `unknown(M)`. `#if M`: `Expanded(M)`, `M` hot, no known binding →
  **Indirect**. ✔ (Here `M` is 0; the variant pushes a third time and ends with 1.)
- **i03.** `own/hooks.h` defines `OWN_PROLOGUE`: hot, `bind = Some(undefined)`,
  direct. The text mention in `dep.h` is a havoc; the rest is i01. **Indirect** ✔
- **i14.** `S` hot (volatile `#define S "X"`). push `M` (evented), `#define M 2`.
  `#pragma push_macro(S)`: `pragma_push_pop` lexes the operand with expansion → M1 on
  `S` → havoc (`unknown(M)`, `stacks_unknown`) and `dir_taint`. The real push of `X`
  is influenced: `STACK_UNKNOWN(X)`. `#define M 3` clean: `sync(M)`. pop `M`: shadow
  stack Unknown → `unknown(M)`. `#if M == 2`: **Indirect** ✔ (here 1; variant 2).
- **i14b.** `_Pragma(S)` at file scope: `handle_pragma_op` lexes `S` with expansion →
  mention → havoc; `mention_seq` changed → `pragma_taint` around `do_pragma` (7.4):
  the real push of `X` is influenced. Then as i14. **Indirect** ✔
- **i02.** `ID` cleanly defined as `__COUNTER__`; `kill.h` redefines it: hot,
  `bind = Some(ID0)`. `enum { e = ID };`: mention → havoc → `counter_div`.
  `#if __COUNTER__ != 0`: `Expanded(__COUNTER__)`, 9.2 → **Indirect** ✔
- **i06.** After line 5 the real stack of `ID` is `[0, C]` (`C`: the `__COUNTER__`
  definition), shadow same. `shift.h` (volatile) pushes: real `[0,C,C]`, shadow stack
  recorded `Some([0,C])`. First stable pop (clean): real → `C`; shadow pops its own →
  `C`: equal. Stacks: real `[0,C]`, shadow `[0]`. Second pop: real → `C`; shadow →
  the `0` definition: `bind = Some(ID0)`, hot, not direct. `enum { e = ID };`:
  mention → havoc → `counter_div`. `#if __COUNTER__ == 0` → **Indirect** ✔
- **i07.** `#if OWN_X`: `Expanded(OWN_X)` is `Direct`; the row diverges; the taken
  group is influenced. `#line 100` influenced → `sh_line_div`. `#if __LINE__ < 50`:
  `Expanded(__LINE__)` → **Indirect** ✔
- **i07b.** `#line OWN_LN`: mention in the operand → `dir_taint` → `sh_line_div`
  (7.2). `#if __LINE__ < 50` → **Indirect** ✔
- **i08b.** First `g.h`: entered, guard `DEP_G` registered under clean control.
  `#undef DEP_G`; push: `[undef]`; `#define DEP_G` (`D2`); push: `[undef, D2]`.
  `shift.h` pushes: real `[undef,D2,D2]`, shadow `Some([undef,D2])`. Pop: both `D2`.
  Pop: real `D2`, shadow undefined: `DEP_G` hot, `bind = Some(undefined)`.
  `#include "g.h"`: guard defined here → `SkippedGuard`. K2 read 3: `Tested(DEP_G)`,
  hot, not direct → **Indirect** on the second skip ✔. Diverging skip →
  world-unknown (the variant enters `g.h`, where `PASS == 2`).
- **i10.** push `M` (evented); `#define M 1`. `#if !OWN_X`: mention → havoc
  (`unknown(M)`); the row diverges and is `NotTaken`: K3 group. Its
  `#pragma push_macro("M")` is literal: `EVENTED(M)`, `STACK_UNKNOWN(M)`. pop `M`:
  shadow stack Unknown → `unknown(M)`. `#if M` → **Indirect** ✔. (The havoc alone
  would do here; r3 isolates K3.)
- **k1** (`params` on). Root 0 = `-DPROLOGUE=`: `PROLOGUE` hot,
  `roots = {PROLOGUE}`. The text mention: havoc with `havoc_roots = {PROLOGUE}`;
  `M` evented → Unknown, `HAVOCKED`. `#if M`: **Indirect**, roots **[PROLOGUE]** ✔
- **k4** (`params` on). Root 0 = `-DA=0`. `XCAT(PUSH_IF_, A)`: `XCAT`'s arguments are
  pre-expanded; the lookup of `A` is M1 → mention, `havoc_roots = {A}`; `M` (two
  stack events) → Unknown, `HAVOCKED`. Pops: Unknown. `#if M`: **Indirect**, roots
  **[A]** ✔
- **j2** (the owned `#undef` in `own/kill.h`). After it `PROLOGUE` is undefined here
  and `bind = Some(P0)`: a macro only in the shadow. The text `PROLOGUE` is a
  non-macro identifier from the file: M3 → mention → havoc → `unknown(M)`.
  `#if M` → **Indirect** ✔
- **j3** (`OWN_F` from a volatile header, or a root with `params`). `#if OWN_F`:
  mention in an `#if` operand → havoc (`M` evented → Unknown, stacks Unknown). Pops:
  Unknown. `#if M` → **Indirect** ✔. This is the "`_Pragma` inside an `#if` operand"
  case: the havoc at an `#if` mention has the full reach of 7.5.
- **j5.** `#include OWN_HDR`: mention in an include operand → havoc and world-unknown.
  `#if M` → **Indirect** ✔
- **j1.** `OWN_PUSH`: mention → havoc: no evented names; `stacks_unknown`,
  `first_havoc`. `#undef M`, `#define M 1` clean: `sync(M)`; under All, `M` goes on
  `changed`. `OWN_POP`: mention → havoc. **Stacked:** nothing to do → `#if M` is
  **None** ✔ (the named residual, excluded by S). **All:** `changed` is drained →
  `unknown(M)` → **Indirect** ✔

### 15.2 Added repros (each a test)

- **r1** (F1, the listing in section 3): `OWN_HOOK (PUSH)`. Mention at file level;
  the next raw token is `(`: the window runs to the `)`. The real push of `M` has
  outermost location inside it: influenced → `STACK_UNKNOWN(M)`. pop → `unknown(M)`.
  `#if M == 1` → **Indirect**. (clang 19/22: 1 here, 0 with `-DOWN_HOOK=IGNORE`.)
- **r2** (F3): `#if OWN_X` / `#elif __COUNTER__ >= 0` / `#endif` / `#if __COUNTER__ == 1`
  with `OWN_X` volatile-defined as 0 here. The `#elif` is evaluated here under
  item 3 → `counter_div`. Final read **Indirect** even without the havoc (use
  `#ifdef OWN_X`/`#elif` so that no mention occurs: `OWN_X` undefined here, defined by
  V3 in the variant).
- **r3** (K3 alone): i10 with `#ifndef OWN_X` in place of `#if !OWN_X` (a `Tested`
  read, no mention, no havoc). Only the K3 literal push makes `M`'s stack Unknown.
  `#if M` → **Indirect**. With the group's line replaced by `#define M 5`: Indirect by
  `unknown(M)`; by `#line 7` and a final `#if __LINE__ < 50`: Indirect; by
  `#include "x.h"`: Indirect (world).
- **r4** (F5): `g.h` guarded by `G`; a volatile header `#undef G` between two stable
  `#include "g.h"`. The second is `Entered` here with `Tested(G)` `Direct`; `g.h`'s
  instance is influenced; a macro it defines reads **Indirect** afterwards.
- **r5** (F6): a volatile `#import "dep/o.h"`, then a stable `#include "o.h"`:
  `SkippedOnce` with a `Once` read **Indirect**, and world-unknown.
- **r6** (precision): a volatile header does `push_macro("M")`, `#undef M`,
  `#define M 9`, `pop_macro("M")`. A later stable `#if M` is **None**, and `names` is
  empty afterwards.
- **r7** (F4): stable `#define H "dep/x.h"`, volatile `#undef H`, stable `#include H`:
  `Malformed` here, with a `Left(H)` read `Direct`, and world-unknown.
- **r8** (nested dead in K3): `#ifdef OWN_X` (undefined here) / `#if 0` /
  `#pragma pop_macro("M")` / `#endif` / `#endif`: the pop is flat text of the K3
  group → `unknown(M)`; a later `#if M` is **Indirect**.
- **r9** (`NotEvaluated` elif, F3): `#ifndef OWN_X` (taken here, diverging) /
  `#elif PUSH_M_AND_1` / `#endif`: the `#elif` line is may-run text → havoc.
- **r10** (`__INCLUDE_LEVEL__`, `__FILE__`, `__BASE_FILE__`): each read in `dep.h`
  entered from volatile `main.cpp` is **Indirect**; with a stable main file and no
  volatile file on the chain, **None**.
- **r11** (`defined` is not a mention): `#if defined(OWN_X)` then `#if M` with `M`
  stack-evented: the first read is `Direct`, `M` stays **None** (no havoc); but the
  group between is influenced.

---------------------------------------------------------------------------------------

## 16. K6: the differential fuzzer

Location: `crates/kiln_pp/tests/pp_shadow_fuzz.rs` (integration test, in process, on
`MemoryResolver`), generator and reducer in `crates/kiln_pp/tests/shadow_fuzz/`.
No new dependency: a SplitMix64 PRNG in the test.

### 16.1 Generator

A *case* is a set of in-memory files. Fixed skeleton:

- `main.cpp` (volatile, or stable with probability 1/8): includes of `own/a.h`,
  `own/b.h`, `dep/d.h`, in random order, some repeated.
- `own/a.h`, `own/b.h` (volatile); `dep/d.h`, `dep/e.h`, `dep/g.h` (stable; `g.h`
  guarded, `e.h` with `#pragma once` half the time); `dep/pre.h` (stable prelude,
  included first by every stable file's generator-chosen root):
  `#define IGNORE(...)`, `#define TWICE(x) x x`, `#define ID_(x) x`,
  `#define CAT(a,b) a##b`, `#define XCAT(a,b) CAT(a,b)`.

Name pools: stable object macros `M N P Q`; stable function macros `F G`; hooks
`OWN_X OWN_Y OWN_F OWN_S OWN_H` (meant to be defined by volatile files); guard names.

Stable file grammar (each item is one logical line, or a conditional block):

```
item   := define | undef | push | pop | cond | include | line | text | once
define := "#define" NAME body | "#define" FN "(" params ")" body
body   := { INT | NAME | HOOK | "__COUNTER__" | "__LINE__" | "__INCLUDE_LEVEL__"
          | "_Pragma(\"push_macro(\\\"" NAME "\\\")\")" | "_Pragma(\"pop_macro(…)\")"
          | FN "(" body ")" | "(" body ")" | param | "#" param | param "##" NAME }
undef  := "#undef" NAME
push   := "#pragma push_macro(\"" NAME "\")" | "#pragma push_macro(" HOOK ")"
pop    := "#pragma pop_macro(\"" NAME "\")"  | "_Pragma(" HOOK ")"
cond   := ("#if" expr | "#ifdef" N | "#ifndef" N) items
          { ("#elif" expr | "#elifdef" N) items } [ "#else" items ] "#endif"     (depth ≤ 3)
expr   := atom { ("&&" | "||" | "==" | "<" | "+") atom }
atom   := INT | NAME | HOOK | FN "(" expr ")" | "defined(" N ")" | "!" atom
          | "__COUNTER__" | "__LINE__" | "__INCLUDE_LEVEL__"
          | "__has_include(\"dep/e.h\")" | "__has_include(" HOOK ")" | "(" expr ")"
include:= "#include \"g.h\"" | "#include \"e.h\"" | "#include \"../own/a.h\""
          | "#include " HOOK | "#import \"e.h\""
line   := "#line" INT | "#line" HOOK
text   := { NAME | HOOK | HOOK "(" text ")" | FN "(" text ")" | "x" | ";" }
once   := "#pragma once"
```

Every `cond` group also gets a probe text line `PROBE_<id>` (for the clang oracle).

Volatile file grammar: every line padded with spaces to a fixed width (120), so that a
replacement never moves a byte offset:

```
vitem  := vdef | vpush | vpop | vinc | vtext | vline | vonce | vimport
vdef   := "#undef" N "\n" "#define" N body            (always the pair, two padded lines)
        | "#undef" N "\n" (blank)
vpush  := "#pragma push_macro(\"" N "\")"    vpop := "#pragma pop_macro(\"" N "\")"
vinc   := "#include \"../dep/…\"" | "#include \"b.h\""   (never inside a conditional)
vtext  := { NAME | "__COUNTER__" | FN "(" … ")" }
```

`N` ranges over hooks and stable names. Include cycles are cut by a generator depth
cap, not by guards.

Weights are tuned so that, on the CI seed set, at least 30% of stable decisions have
all-`None` reads and at least 40% of cases have a divergence; the test fails if the
measured rates fall below these (a fuzzer that asserts nothing must not pass).

### 16.2 Variant construction

From a case and a variant seed. Stable files are unchanged. For each volatile file,
line by line (same byte length):

| original line | variant |
|---|---|
| `vinc` | kept (V2″ carrier) |
| `vpush`, `vpop`, `vline`, `vonce`, `vimport`, `vtext` | blanked (V1) |
| `vdef` pair for `N` | one of the **rebindings** below, chosen by `(variant seed, site label)` |

Rebindings (V3), all closed (B):

1. blank both lines (pure V1);
2. `#undef N` only;
3. `#define N` (empty);
4. `#define N <int>`;
5. `#define N _Pragma("push_macro(\"X\")")` or `pop_macro`, `X` any pool name;
6. `#define N __COUNTER__`;
7. `#define N "alt.h"`, with a variant-only `dep/alt.h` of random define/undef/push/pop
   lines;
8. `#define N "M"` / `#define N "push_macro(\"M\")"` (pragma operands);
9. `#define N IGNORE` / `TWICE` / `ID_` / `F` (ends in a function-like name: F1);
10. `#define N(...)` / `#define N(x) x x` / `#define N(x) #x` (function-like);
11. `#define N M` (alias);
12. `#define N 1 _Pragma("push_macro(\"X\")")` (value and effect: j3);
13. `#define N __LINE__` / `__INCLUDE_LEVEL__`.

With `params` (K4): `-D`/`-U` of the case are, per variant, kept, dropped, or replaced
by a rebinding from the same list.

Variants per case: the pure-V1 variant, then `n` random ones.

### 16.3 Oracle and assertion

Real run: kiln, shadow on (the mode under test), full record. Variant run: **kiln's
real preprocessing** of the variant files, full record, shadow off. Both to the end of
the main file.

Filters (a filtered variant is counted, not checked):

- V2″: a stable instance entered from a volatile file here has no row with the same
  key in the variant.
- W: the variant reported `unterminated function-like macro invocation`.
- S, only for `havoc: Stacked`: the variant has a `Pop` event and its `push_of` push,
  both *extra* (no stack event with the same key in the real record), with different
  outermost locations.
- The real record has `SHADOW_INCOMPLETE`.

Keys: a decision's key is (its include context key, that is the chain of inclusion
keys from the root, `context(i)`; its `#` as `file:offset`). Unique in a translation
unit, and equal across the two runs for the same directive in the same instance
because volatile lines keep their offsets.

For each conditional or inclusion row `D` of the real record that lies in a stable
instance, with reads `R` and `p` = the index of the first read whose divergence is not
`None` (`len` if none): if the variant has a row `D'` with the same key and `D'` was
evaluated (not `Dead`/`NotEvaluated`; for an inclusion, any outcome):

- **A1 (per read).** `reads(D')[..p]` equals `R[..p]` in kind, name, and definition
  key (or both undefined).
- **A2 (per decision).** If `p == len` and `D` is not partial: same outcome. For a
  conditional: `Taken`/`NotTaken`. For an inclusion (once K2 has landed; gated by a
  generator flag before): same outcome kind and same file.

And for the real run alone:

- **A3.** `-E` tokens and diagnostics with shadow on equal those with shadow off; the
  record dump with shadow on, with `div=`/`shadow=`/`params=` fields, `once` reads,
  K2's added reads and the `shadow` line removed, equals the dump with shadow off.
- **A4.** Under Stacked ⊆ All: every read that is not `None` under Stacked is not
  `None` under All.

Optional second oracle (long run only, when `clang++-19` is on `PATH`, 1% sample): the
variant's `clang++-19 -E -P` output and kiln's `-E -P` output have the same `PROBE_`
tokens in the same order. A mismatch is reported as a preprocessor differential, not
as a shadow failure.

### 16.4 Teeth

`ShadowState` has a test-only field `fault: Option<ShadowFault>` (`#[cfg(test)]` or
feature `shadow-fault`), each value disabling one rule: `NoHavoc`, `NoLaterPops`,
`NoWindow`, `NoElifCtl`, `NoK3Define`, `NoK3Push`, `NoK3Include`, `NoK3Text`,
`NoCounter`, `NoLine`, `NoDivergingEntry`, `NoSkipWorld`, `NoPragmaBracket`,
`NoVolatilePush`. A CI test asserts that the fuzzer, on the CI seed set, finds an A1 or
A2 failure for **each** fault. A fault it cannot find means a generator gap and fails
the test.

### 16.5 Budget

| run | seeds | variants per case | modes | time |
|---|---|---|---|---|
| CI (`cargo xtask ci`, `--step unit`) | cases 0..3000, fixed | 6 | Stacked and All | ≤ 20 s in the harness build |
| teeth | cases 0..3000 until first hit, per fault | 6 | Stacked | ≤ 10 s |
| long (`KILN_SHADOW_FUZZ_ITERS`, `KILN_SHADOW_FUZZ_SEED`; before a tag, and on demand) | default 2,000,000 from a time-derived seed that is printed | 16 | both | about 30 min; clang oracle 1% |

A failing long-run seed is added to a checked-in list `shadow_fuzz/regress.txt` that
the CI run replays.

### 16.6 Minimizing a failure

Built in; runs when a case fails (and by `KILN_SHADOW_FUZZ_REDUCE=<case>:<variant>`):

1. Rebindings are keyed by site *label* (each `vdef` carries an id in a trailing
   comment inside the padding), so deleting lines does not reshuffle them.
2. ddmin over items: remove whole files' items in halves, then single items; a
   conditional is tried as (remove block), (replace by its taken body), (drop one
   group). Volatile lines are blanked, not deleted.
3. Simplify each rebinding toward the head of the list in 16.2; replace bodies by
   `1`; drop unused prelude macros.
4. The predicate is "the same assertion (A1 or A2) fails on some decision", so the
   reducer cannot slide to a different bug of the other kind.
5. Output: the files, the two dumps, the failing decision's key and reads, and a
   ready test directory under `$KILN_SHADOW_FUZZ_OUT` (default: printed to stderr)
   in the layout of `tests/pp/shadow/`.

---------------------------------------------------------------------------------------

## 17. Cost

Not measured: this is a design. Estimates, with the measurement each step must make.

**Off.** One never-taken branch on `sh_on` at each of M1–M5 (at most one per
identifier token) and one per directive hook. No allocation; `sh_flags` is empty; the
record and its snapshot are byte-identical (bits 28–29 stay 0, no `Once` read, no side
table rows, no flag). Acceptance: `bench/oven` and `bench/frontend` counters
identical; `-E` and `-fsyntax-only` of `<bits/stdc++.h>` within noise (the standard
the record's own switch is held to).

**On, nothing diverges** (the fast path): per identifier token, the `sh_on` branch
plus one byte load and mask; per `#define`, one byte OR (`EVER_MACRO`); per stack
event, one byte OR; per conditional row, an OR over its reads' bits (zero work when
`exp_div` is empty); per file entered, one classifier call for a new `FileId` and a
map probe otherwise (about 2,000 inclusion rows on `<bits/stdc++.h>`). Expected on
`<bits/stdc++.h>` `-E` (145.7 ms recording on today): **under 1%**, about 1 ms,
assuming on the order of a million identifier tokens at 1 ns each; `-fsyntax-only`
within noise. Acceptance bound for step 1: **≤ 2% on `-E`**, measured as the record's
steps were (harness build, median of 5), with `raw_tokens` and `macro_lookup`
reported so the estimate can be checked.

**Memory bound, on.** `sh_flags`: 1 byte per interned symbol (`S`). `names`: about
64 bytes per name whose shadow is known and different, plus 8 bytes per element of a
differing shadow stack. `evented_dirty`/`changed`: 4 bytes per entry, drained at each
havoc, bounded by the number of clean re-bindings since the last one.
`once_div`/`guard_div`/`volatile`/`entered_before_world`: 8–16 bytes per file.
`exp_div`: 8 bytes per diverging expansion in the directive being read. Record:
0 bytes per read (bits), 8 per `Direct` read (`read_shadow`), 12 per read with roots
(K4), 16 per added K2 read. Total bound: `S + 64·D + 16·F + 8·R_direct` bytes
(`D` diverged-known names, `F` files). On `<bits/stdc++.h>` with nothing diverging:
`S` bytes, expected well under 128 KiB; acceptance: peak RSS within noise.

**On, with divergence.**

- A mention: one `expansion_loc`, one havoc (O(1) when quiescent, else linear in the
  drained lists, amortized against the events that filled them), and, outside a
  directive and outside an existing window, a chain scan: zero tokens when the next
  token is not `(`, else the group's tokens once, capped at 4,096.
- K3: the skipped text of diverged conditionals is lexed token by token instead of
  line-skipped. Bounded by the size of that text; the slow path already exists
  (`back` non-empty). To be measured on `bench/pp/headers.cpp` with a classifier that
  makes one widely tested name volatile; expected within 15% of `-E` there.
- After a world-unknown: every identifier of stable text is a mention. Per identifier:
  fast path, quiescent havoc, and for a file-level `ident (` one pass over the group.
  Expected at most 2× the lexing cost of the remaining stable text. `ShadowStats`
  reports `world_unknowns`, `mentions` and `scan_tokens` so that the client can see
  when a run was in this regime.

---------------------------------------------------------------------------------------

## 18. Relation to PR #1035 (WP-3893/3894, head fbe753d6d, reviewed, not landed)

#1035 adds: stored `push_of` (O(1)), `LineDirective` rows with `ReadOwner::Line`, and
`ReadOwner::Stack` reads collected in a per-outermost-expansion scratch buffer.

**This design does not depend on any of its tables**, which matches the client's
statement that the shadow supersedes WP-3894 and WP-3893b and no longer needs
WP-3893a: the questions those tables let a client derive ("did a diverged name reach
this stack event", "did a diverged `#line` precede this `__LINE__`") are answered
inside kiln by the mention, the taint and the line state.

**It reuses #1035's instrumentation points**, which the review already checked:

- The five places where an identifier that is not expanded passes by
  (`rec_scratch_left` in `lex`'s macro arm and file arm, the trivial-expansion result,
  the non-pre-expanded argument loop in `expand_args`, the function-like name without
  `(` in `handle_identifier`) are exactly mention sites M2–M5 and part of M1. The
  shadow puts `sh_hot` there.
- The `pragma_push_pop` wrapper and the `#line` bracket (`rec_line_exp0` /
  `rec_line_end`) are where 7.2's directive consequences go; `dir_taint` replaces the
  need for them, but the same lines are touched.

Consequences for either decision on #1035:

- **If it lands:** K1 adds `sh_hot` beside each `rec_scratch_left`; the `Stack` and
  `Line` reads carry `divergence()` for free (their `Read`s are built from the same
  `pending`/`exp_div`; `scratch_left` must copy the pending bits). `ReadOwner` already
  has four kinds; K2 adds no owner kind. Nothing in #1035 conflicts.
- **If it is closed:** K1 adds the same five sites itself (a smaller diff than #1035:
  no scratch buffer, no depth counter, no `MacroFrame::rec_scratch`). `ReadOwner`
  stays `Cond | Inc`.

The design does **not** use #1035's `rec_scratch_depth` scope counter: the window is
decided by outermost location (7.3), which needs no enter/leave pairing on the frame
stack.

Recommendation: the land-or-close decision can be made on #1035's own merits. If the
client no longer wants `Stack`/`Line` reads, closing it removes 8,192-read scratch
state and a per-expansion counter that the shadow does not need.

---------------------------------------------------------------------------------------

## 19. Spec changes (`spec/pp.md`)

Add under "Preprocessing record", after "Record scope":

- **Shadow preprocess (WP-3906 … WP-3911).** Subsections, each normative:
  1. *Switch*: `PpOptions::shadow`, the three driver flags, implies `Full`.
  2. *Variant family*: section 2 of this document verbatim (V1, V2″, V3 + B, V4, W, S).
  3. *Shadow state*: 4.2–4.4 (the flag table, the derived-state tables,
     normalization).
  4. *Control*: section 5.
  5. *Directive and event rules*: the tables of 6.1–6.4, and the pragma table of 6.5.
  6. *Mentions, havoc, window, world-unknown*: 7.1–7.6, including the reach table and
     the Stacked residual list.
  7. *Skipped groups of a diverged conditional*: section 8.
  8. *Builtins whose value is state*: the table of 9.2 and the lookup argument of 9.3.
  9. *Inclusion decisions*: section 10.
  10. *Param roots*: section 11.
  11. *Divergence*: 12.2; `Read::divergence`, `read_shadow`, `read_params`.
  12. *Completeness and carriage*: section 13.
  13. *Soundness argument*: section 14 (kept in the spec: it is the re-implementation
      contract).
  14. *Tests*: the repro list of section 15 by file name, and the fuzzer of section 16.

Edit in place:

- "Condition and inclusion reads": "one bit per read is reserved" becomes "bits 28–29
  hold the divergence (0 with shadow off)"; add `Once`; add the `Left` and guard
  `Tested` reads of inclusion rows under shadow.
- "Dump": the `div=`, `shadow=`, `params=` fields, the `once` kind, the `shadow` and
  `param` lines, the `shadow-incomplete` flag.
- "Coverage": `SHADOW_INCOMPLETE` in the gaps list.
- "Record scope" table: shadow is unavailable in `Structure` (the option forces
  `Full`).
- "Carriage": 13.1's restore rules; `FORMAT_VERSION` bump.
- Cost paragraph: the measured numbers of each step.
- "Tests": `crates/kiln_pp/tests/pp_shadow.rs`, `pp_shadow_fuzz.rs`.

`spec/harness.md`: nothing new (`pp-record:` goldens with the flags in the test's
arguments).

---------------------------------------------------------------------------------------

## 20. Work breakdown

Order as the client asked: K1 + K5 + K6, then K2 + K3, then K4. Each step is one PR,
updates `spec/pp.md` for what it builds, and keeps `cargo xtask ci` and the
`KILN_ORACLE=19 --oracle-only` lane green.

**Step 1 — WP-3906a: plumbing, shadow bindings and stacks, control, the bits.**
- `PpOptions::shadow`, `Shadow`, `Havoc`, `VolatileFn`; driver flags; `shadow.rs`;
  `sh_flags`/`sh_on`; frame and `Cond` fields; classifier cache; `Divergence`,
  bits 28–29, `read_shadow`; dump fields; `RecordFlags::SHADOW_INCOMPLETE` (defined,
  set by 13.2 only); `ShadowStats`; all `roots` fields present and zero.
- Rules: 5 (control, without window), 6.1–6.3, `Tested`/`Expanded`/`Left` divergence
  for names (12.2) with M1–M5 computing `pending` but **no havoc yet**.
- Fail-closed stand-ins so that this step alone is sound: a mention → world-unknown
  (replaced by step 2); a diverged conditional with any skipped group or
  `NotEvaluated` `#elif` → world-unknown, `sh_line_div`, `once_div` at the directive
  that starts the skip (replaced by step 6).
- Tests: unit tests of each row of 6.1–6.3 and of normalization (r6); goldens under
  `tests/pp/shadow/`: direct read, influenced define, elif control (r2 without
  counter), r11; off-identity: dump and snapshot bytes of the `pp_record` acceptance
  set equal with the option absent before and after the PR; `-E` and `Loc` identity
  on/off on the acceptance set and `<bits/stdc++.h>`; the cost measurement of
  section 17 (off and on-nothing-diverges), numbers into the spec.

**Step 2 — WP-3906b: mentions, havoc, the window, world-unknown, `__COUNTER__`.**
- 7.2–7.6 in full (Stacked and All), 6.4's counter row, 7.4's brackets, the dropped
  embedded directive, the state effects of section 10.3 (without the K2 reads), the
  guard and once marks of 6.4.
- Tests: goldens for i01, i03, i14, i14b, i02, i06, j1 (both modes), j2, j3, j5, r1,
  r4 (state effect visible on a later read), r6; a unit test for the chain scan
  (give-up on `#`, on the limit, nested skip); the pragma table test of 6.5; clang
  19 `-E` proofs of r1 and r2 as `clang-check` notes in the test files.

**Step 3 — WP-3910 (K5): line state and the builtin list.**
- 9.1, `Builtin::value_state()`, the `__FILE__`/`__INCLUDE_LEVEL__`/`__BASE_FILE__`
  rules, 9.3's bracket.
- Tests: i07, i07b, r10; a line marker (`# 5 "x"`) variant of i07; a unit test that
  every `Builtin` is classified.

**Step 4 — WP-3911 (K6): the flag, the fuzzer, the dump field.**
- 13.1 and 13.3 (restore rules, header units, asm); the `shadow` dump line; the fuzzer
  of section 16 with K2's inclusion assertion gated off and `params` off; the teeth
  test for the faults of the rules that exist; the CI wiring and the long-run entry
  (`cargo xtask shadow-fuzz`).
- Tests: `crates/kiln_driver/tests/pp_record_carry.rs`: an all-stable PCH restores
  without the flag and with correct `None`s; a PCH with a volatile prefix file sets
  the flag and makes a post-prefix read `Indirect`; a header-unit import sets the
  flag; the fuzzer itself (CI seeds, both modes) and A3/A4.
- Exit for the first delivery: the fuzzer's CI set and a 2,000,000-iteration long run
  pass in both modes.

**Step 5 — WP-3907 (K2): inclusion decisions are reads.**
- 10.2 (hot `Left`, guard `Tested`, `ReadKind::Once`), `Stage3::check` accepting kind
  3, `FORMAT_VERSION`; the fuzzer's inclusion A2 and `NoDivergingEntry`/`NoSkipWorld`
  faults on.
- Tests: i08b, r4, r5, r7 goldens; snapshot round trip of a record with `Once` reads.

**Step 6 — WP-3908 (K3): skipped groups.**
- Section 8 replacing step 1's stand-in; `maymention`; the literal `_Pragma` scan;
  8.3.
- Tests: i10, r3 (four forms), r8, r9; a precision test that step 1's stand-in would
  fail (a diverged `#ifdef` whose skipped group has only text without macros leaves a
  later read `None`); tokens/diagnostics/`Loc` identity on/off on `bench/pp/headers.cpp`
  with a volatile name that many conditionals test; its cost into the spec; the K3
  faults in the teeth test.

**Step 7 — WP-3909 (K4): params.**
- Section 11; `param_roots`, `read_params`, the dump's `params=` and `param` lines;
  the fuzzer's V4 mode.
- Tests: k1, k4 goldens (expected roots `[PROLOGUE]`, `[A]`); a read with two roots;
  more than 64 roots (bit 63 shared); `params` on with a PCH sets the flag.

K1–K3 (steps 1, 2, 5, 6) are needed before a run with a standard library as the
read-only dependency; steps 1–4 are already sound for it (the stand-ins fail closed)
but too imprecise to be useful until step 6.

---------------------------------------------------------------------------------------

## 21. Open questions for the client

- **Q1 (V2″, lookups of roots).** Kiln assumes a stable instance entered from a
  volatile file is entered in the variant by the same lookup: same file, same
  search-list index, same directory, and not as the main file. The repro layout says
  "the dependency's build is `dep/dep.h` on its own". If that can mean `dep.h` *is the
  main file*, then in such an instance: `#pragma once` is ignored, no guard is
  registered, `#include_next` is a plain `#include`. The fail-closed rule would be:
  in an instance entered from a volatile file, `#include_next`,
  `__has_include_next`, the instance's own once mark and its guard mark all diverge.
  That makes every later inclusion of a directly included wrapper header (`<stdlib.h>`
  of libc++, which does `#include_next`) a diverging include, hence world-unknown.
  Kiln does not do this unless asked. Is V2″ acceptable as written?
- **Q2 (B and W).** A V3 binding that opens a parenthesis it does not close
  (`-DX='IGNORE('`) is outside the family. Acceptable?
- **Q3 (Stacked).** Stacked is unsound outside S; 7.5 lists exactly what is missed,
  and it includes macro-mediated push/pop in *stable* text that runs only in the
  variant, not just the client's own rebindings. Does the client want (a) Stacked as
  specified, (b) All for acceptance runs and Stacked for interactive ones, or (c) a
  third mode that is All only for may-run *stable* text and Stacked for V3 bindings?
  (c) is a one-flag change to `havoc()`'s caller in section 8 and 7.3 and needs no new
  state.
- **Q4 (`Direct` payload).** `read_shadow` returns the shadow definition of a `Direct`
  read at 8 bytes per such read. Wanted, or is the bit enough?
- **Q5 (`read_params` shape).** A mask-backed iterator instead of `&[root]`; roots 63
  and above share one bit. Acceptable?
- **Q6 (rows the client must combine).** `NotEvaluated` and `Dead` rows have no reads.
  Whether they could be live in a variant follows from the reads of the earlier rows
  of their conditional and of the enclosing conditionals. Kiln could expose its
  control bit per row (`PpRecord::influenced(c)`), which is that combination already
  computed. Wanted?
- **Q7 (header units).** v1 sets `SHADOW_INCOMPLETE` on any header-unit import. Is a
  precise treatment needed for the first deliveries?
- **Q8 (#1035).** Land or close: section 18. The shadow needs neither.
