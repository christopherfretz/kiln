# WP-5310 R2 token-paste closure: design

Status: design. Scope: `spec/ast.md` §4.3.1 step 7 (configuration-invariant enclosing scope),
`crates/kiln_driver/src/placement.rs`, `crates/kiln_driver/src/placement/config_scope.rs`.

## 1. Problem

Step 7 certifies a cut only if the open braces and namespace, linkage and export openings at the
cut are the same in every configuration `C'`. A `##` in a user macro defeats that today: the
pasted token is formed during expansion, so nothing in the text shows what it is. `hot(n)` and
`unstable(n)` both hold for a non-platform name with `##`, head-neutrality fails on `##`, A5
requires read definitions to be paste-free, and the per-command neutrality query answers
`Unknown(TokenPaste)`.

One exception exists, the *static paste closure*: a mention of a Fixed, non-variadic user macro
whose arguments are single tokens is Identical when every chain statically evaluates to a
pp-number or to an identifier that is absent from the unit's name table.

The case this design is for is reduced from LLVM 19.1.7's bundled googletest (`gtest-port.h`):

```cpp
enum GTestLogSeverity { GTEST_INFO, GTEST_WARNING, GTEST_ERROR, GTEST_FATAL };
#if !defined(GTEST_LOG_)
#define GTEST_LOG_(severity) \
  ::testing::internal::GTestLog(::testing::internal::GTEST_##severity, __FILE__, __LINE__).GetStream()
#endif
#if !defined(GTEST_CHECK_)
#define GTEST_CHECK_(condition) GTEST_AMBIGUOUS_ELSE_BLOCKER_ \
  if (::testing::internal::IsTrue(condition)) ; else GTEST_LOG_(FATAL) << "Condition " #condition " failed. "
#endif
```

Facts about it:

- `GTEST_INFO` … `GTEST_FATAL` are enumerators. The header has no `#define`, `#undef` or
  conditional test of any of those spellings.
- The static paste closure does not apply, for three independent reasons: `GTEST_LOG_` is *open*
  (tested by `!defined`), it is defined under a non-guard conditional, and the paste is reached
  through the body of another macro (`GTEST_CHECK_`), whose own body site `GTEST_LOG_(FATAL)` is
  not a running-text mention.
- Every cut behind a `GTEST_CHECK_(...)` or `GTEST_LOG_(...)` use therefore refuses under R2, in
  every mode. A5 cannot help because the read definition has `##`; A6 cannot help because the
  paste is live.

Behaviour of today's rules on reduced fixtures (same answers at `-fclang-compat=19` and `22`):

| fixture | strict | A5 discover + A6 | neutrality query |
| --- | --- | --- | --- |
| paste macro under `#if !defined(LOG)`, direct use | refuse | refuse | `LOG`: `Unknown(TokenPaste)` |
| unconditional paste macro, direct use `LOG(Info)` | certify | certify | `LOG`: `Unknown(TokenPaste)` |
| unconditional paste macro used from another macro's body | refuse | refuse | wrapper: `Unknown(MacroAlias)` |
| googletest shape with the paste replaced by its written product | refuse | certify, A5 `{CHECK, LOG}` | see §9 |
| googletest shape with the paste | refuse | refuse | `LOG`: `Unknown(TokenPaste)` |

Row four shows that in this shape the paste is the only obstacle for placement: with the product
written out, A5 already certifies. The refusal today is correct, because nothing proves what the
paste makes. The question is whether a sound rule can prove it.

## 2. Summary of the answer

Yes. A chain `GTEST_##severity` is as harmless as a written identifier when three things are
known: the chain's operands are fixed spellings at every place the macro is used, the product is
one ordinary token, and no configuration makes that product a macro.

The first two are proved from one unit's text. Operands of `##` are never macro-expanded
(`[cpp.concat]`), so the product at a use is a function of the written tokens alone. The third
is a statement about other configurations. For a written identifier kiln takes it from A3'. For
a pasted name nothing in the source spells the product, so this design does not take it on
trust: the product names go into a receipt that the caller closes over its build database,
exactly like A5 names. That is a new caller opt-in, **A7 (`A7-paste-products`)**, off by
default.

The rule is per use site, not per macro. A cut's certificate needs only the sites that the
step 7 scan of that unit already covers, so a single unit can produce a complete receipt for its
own answer. Sites in other units belong to those units' answers.

## 3. Terms

All of these are over *read text*: the text classes of step 7 (main file, entered user
inclusions, certified skipped inclusions, prefix files, live and skipped alike).

- **Chain.** A maximal run `o1 ## o2 ## … ## ok` (`k ≥ 2`) in a replacement list. `%:%:` is `##`.
- **Operand.** *Literal*: an identifier that is not a parameter of its definition, or a
  pp-number. *Parameter operand*: a parameter of its definition.
- **Paste-regular definition.** A user definition, not in a prefix file, that is not variadic
  (no `...`, no named variadic, no `__VA_ARGS__`, no `__VA_OPT__`) and whose every `##` belongs
  to a chain of literal and parameter operands only. A `##` next to a punctuator, a string or
  character literal, a `#` operand, or the start or end of the list is not regular. A literal
  operand written with a backslash (universal-character-name or line splice) is not regular.
- **Paste-regular name.** A name with `##` in a read definition, all of whose read definitions
  with `##` are paste-regular, whose read definitions are all object-like or all function-like
  with one parameter count, and which is not a `push_macro`/`pop_macro` target.
- **Site of `q`.** An occurrence of the identifier `q`, other than as a chain operand, together
  with the paren groups directly after it. A *text site* is in running text, a *body site* is in
  a read replacement list, a *directive site* is on any other directive line.
- **Regular site.** For a function-like `q`: exactly one paren group follows, it is closed in
  the same file (text site) or the same replacement list (body site), and it splits at its
  top-level commas into as many pieces as `q` has parameters. For an object-like `q`: no group
  follows. In addition every piece bound to a parameter that is a parameter operand in some read
  definition (a *paste argument*) is exactly one preprocessing token, ignoring white space and
  comments, and that token
  - (a) is an identifier or a pp-number, spelled without a backslash;
  - (b) if an identifier, has no entry in the unit's name table (no read `#define` or `#undef`,
    live or skipped; no platform definition; not named by `-D`/`-U`; not in **E**; no
    `push_macro`/`pop_macro` target) and is not a built-in macro or preprocessing operator;
  - (c) at a body site, is not a parameter of the enclosing definition.
- **Product.** For a chain `T` of a paste-regular definition and a regular site `s`: the
  concatenation of the operand spellings, each parameter operand replaced by its argument's
  spelling. It is *well formed* if every contiguous run of two or more operands concatenates,
  under the unit's `LexOptions`, to a single identifier or a single pp-number.
- **Product class.**
  - *number*: a pp-number.
  - *plain*: an identifier that (i) has no entry in the name table, as in (b); (ii) is not a
    scope or head keyword (`namespace`, `extern`, `inline`, `using`, `export`, `module`,
    `import`, `class`, `struct`, `union`, `enum`, `template`), not `defined`, `_Pragma`,
    `__VA_OPT__`, `__VA_ARGS__`, and not a built-in macro or feature-test operator; (iii) does
    not begin with `__` or with `_` and an uppercase letter; and (iv) the unit has no derived-test
    taint (§4.3).
  - *leaf*: an identifier naming a Fixed, object-like user macro whose one replacement list has
    no `#` or `##`, no `{` or `}`, balanced `()` and `[]`, no `,` outside parentheses, no
    keyword or operator from (ii), and no identifier with a name-table entry.
  - Any other product is *unclosed*.

## 4. The rule (text for `spec/ast.md` §4.3.1)

### 4.1 A7

> **A7 (`A7-paste-products`, caller opt-in by name, OFF by default; WP-5310).** Controlled by
> `PlacementOptions::a7: A7PasteProductPolicy` (`Off`, `Allowlist(BTreeSet<String>)`,
> `DiscoverAll`). When `Off`, step 7 and its evidence are unchanged. A7 assumes that a *plain*
> paste product of this run has no macro definition in any `C'`: no external definition (as A3'
> gives for a written name) and no platform definition (A2' iii without its "or is transparent"
> alternative). The caller's obligation is that every compile command in its closed world
> reports the name absent (`macro_name_status`, §7). A7 never waives openness of the pasting
> macro (only A5 can), never waives an unclosed chain, and gives no credit for a product that
> has an entry in the name table.

### 4.2 Paste closure

> **Paste closure (`[cpp.concat]`, WP-5310).** A site of a paste-regular name `q` is *closed* if
> it is a regular text or body site and, for every read paste-regular definition of `q` and
> every chain in it, the product at that site is well formed and of class number, plain or
> leaf. Its *plain set* is the set of its plain products.
>
> A name `n` is *body-closed* if every occurrence, in a read replacement list of `n` or of a
> name in `n`'s body-identifier closure, of a user name that has `##` in a read definition is
> a closed body site. A bare occurrence (no group after a function-like name), an occurrence of
> a name that is not paste-regular, and an occurrence whose paste argument is a parameter are
> not closed. The *plain set of `n`* is the union of the plain sets of those body sites; it is
> a property of the definitions and is computed once.
>
> A mention `m` of `n` is *paste-closed*, with plain set `P(m)`, if (1) `n` is body-closed;
> (2) if `n` has `##` in a read definition, `n` is paste-regular and `m` is a closed text site;
> (3) inside `m`'s groups, every user name with `##` in a read definition occurs as a closed
> text site and every other `paste*` user name is body-closed; and (4) every reference to a
> platform `paste*` name in `n`'s closure or `m`'s groups is closed by Rule P. `P(m)` is the
> union of the plain sets in (1)–(3).
>
> Paste closure applies to `m` when the unit has no unread skipped `#include` (`Opaque` or
> over the lexing budget) and A7 is `DiscoverAll`, or `Allowlist(S)` with `P(m) ⊆ S`. Then:
>
> - **(E1) not Hot for the paste.** In `hot`, in head-neutrality, in A5's premise that read
>   definitions are paste-free, and in Rule P's "unclosed reference", a `##` of a paste-regular
>   name in `m`'s closure or groups is disregarded. `m` is Hot only if it is Hot for another
>   reason.
> - **(E2) not Unstable for the paste.** In `unstable`, "a non-platform `##`" is disregarded for
>   those names. `m` is Unstable only if it is Unstable for another reason.
> - **(E3) evidence.** The answer records `A7-paste-products` and adds `P(m)` to
>   `assumed_paste_products`. The set is complete: it holds every plain product of every site
>   the answer relied on, in live text, in the arms R1 examined, in entered and certified
>   skipped headers, on the includer chain and in prefixes.
>
> A site inside a directive line is never closed. An unclosed site keeps today's treatment
> under every policy.

The existing static paste closure is the special case "`q` Fixed, text site, product absent
from the table". It is kept as it is in every mode (§14, question 1).

### 4.3 Derived tests

> **Derived tests (every mode; WP-5310).** For every occurrence of a `paste*` name in a
> non-guard `#if` or `#elif` expression of user text, live or skipped: if every chain it can
> reach is evaluable (the occurrence and every body site in its name's closure are regular
> sites, clause (b) aside, and every product is well formed; platform definitions are held to
> the same shape test), every identifier product that has no read definition joins **E**,
> exactly as a written identifier at that place would. Otherwise the unit has *derived-test
> taint*: no product in the unit is plain, and the static paste closure fails for an identifier
> product.

This closes a gap in today's closure. In

```cpp
#define MKA(x) HA##x
#define MK(x) HAVE_##x
#if MKA(VE_Z)
#endif
namespace legacy { int MK(Z); int moved(); }
```

the conditional tests `HAVE_Z`, yet only the written identifiers `MKA` and `VE_Z` are seen, so
`HAVE_Z` is not open and the cut before `int moved();` certifies today with no assumption. The
same unit with `#if HAVE_Z` written out refuses. With `-DHAVE_Z='x; } namespace shifted { int y'`
the unit is well formed and the cut is in another namespace. `#ifdef` and `defined` take their
operand unexpanded, and A1 already refuses `defined` in a macro body, so `#if`/`#elif`
expressions are the only place a derived name can be tested.

### 4.4 What each requirement becomes

1. **Closure.** The product set comes from sites, never from the space of spellings. The sites
   that count for a cut are those the step 7 scan covers in this unit: live mentions before the
   cut, mentions in every arm (live or skipped) of the chains R1 examines, mentions in entered
   and certified skipped headers, and, order-free, the body sites in the closure of every
   mentioned name. Text sites after the cut, text in headers this unit does not read, and other
   units do not count for this answer. They are covered by the answers of the units that read
   them.
2. **Arguments.** Regular-site clauses (a)–(c): one token; identifier or pp-number; not a macro
   name of any kind; not a forwarded parameter. A bare or aliased reference to `q` is not a
   site at all.
3. **Produced names.** *plain* (no macro evidence anywhere in the unit's record, and A7) or
   *leaf* (one unconditional definition, no `#undef`, no other definition). §6 says how A3'
   sees each.
4. **Both sides.** The prefix `GTEST_` is a literal operand and the operand `severity` is a
   parameter operand. Neither is expanded before the paste (`[cpp.concat]`/2–3), so the product
   depends on spellings only. The literal side needs no condition of its own. The argument side
   carries clause (b). The product carries the class test, which also covers a product that
   equals one of its operands.

## 5. Soundness

Standard text: `[cpp.replace]` (redefinition, argument collection), `[cpp.subst]`,
`[cpp.concat]`, `[cpp.rescan]`, `[cpp.predefined]`.

**L4 (the product is fixed).** Let `s` be a closed site of `q`, `d` a read paste-regular
definition of `q`, and `C'` a configuration in which `q` is invoked at `s` with `d` in effect.
Then every chain `T` of `d` produces exactly the product computed for `(T, s)`.

- *Argument collection.* At a text site the arguments are the tokens between the matching
  parentheses that follow the name, collected before any replacement (`[cpp.replace]`; Fact F
  fixes which `(` it is). At a body site in `r`, the site's tokens are literal tokens of `r`'s
  replacement list. Substitution changes only parameters and `#`/`##` operands (`[cpp.subst]`,
  `[cpp.concat]`); clause (c) and the definition of a site exclude both. The list is then
  rescanned (`[cpp.rescan]`/1), so `q` meets the same group. If an enclosing call collects the
  site as part of its own argument, that argument is either fully replaced first
  (`[cpp.subst]`/1: `q` is invoked on the same tokens), stringized (no paste runs), or pasted at
  its edges (then `q` is no longer followed by its group, and no paste of `q` runs). So the
  chain runs with the site's written arguments, or does not run.
- *Operands.* A parameter that is preceded or followed by `##` is replaced by the argument's
  tokens without macro replacement (`[cpp.concat]`/2). The argument is one token, so the operand
  is that token's spelling. A literal operand is its own spelling.
- *Concatenation.* Each `##` is deleted and its neighbours concatenated (`[cpp.concat]`/3).
  The order of several `##` is unspecified; well-formedness requires every contiguous run to be
  one token, so every order gives the same valid result.

**L5 (the product is inert).** The product is "available for further macro replacement"
(`[cpp.concat]`/3) and is rescanned with the rest of the list (`[cpp.rescan]`/1).

- *number*: not an identifier, never replaced.
- *plain*: by A7 it has no definition in `C'`, so it stays an identifier. By class clause (ii)
  it is not a token that opens, closes or heads a scope. It cannot become a directive
  (`[cpp.rescan]`/3). By §4.3 no `#if` in `C'` tests it through a derived spelling without it
  being open, and any written test, definition or `#undef` would be a name-table entry.
- *leaf*: the name is Fixed. In every `C'` it has its one definition from the same point on and
  none before: a differing earlier definition would make the read `#define` an ill-formed
  redefinition (`[cpp.replace]`/2–3, A1), and A3' gives no external definition to a name that is
  not open. Its replacement list holds no brace, no scope keyword and no identifier that is a
  macro in `C'` (its identifiers are written names without entries: A3', A2' iii), its last
  token cannot be a function-like macro name, and it brings no comma into a counted group (B3).
  It contributes the same inert tokens everywhere.

**L2 extended (Neutral).** L2's last sentence becomes: every paste that runs either has
platform and literal operands only (P), or is a closed chain, which by L4 and L5 forms no
brace, no scope keyword and no macro name. In a `C'` where `q` has another definition in
effect, the cases are the existing ones: another read definition (checked like any definition),
no definition (`q` is an identifier before a balanced group), or an external definition of an
open `q` (A5).

**L3 extended (Identical).** If `m` is paste-closed and not Unstable for another reason, every
definition in its closure is Fixed, and each paste that runs yields the same token in every `C'`
(L4), replaced the same way or not at all (L5). The tokens are identical.

**Why clause (b) is stricter than the standard needs.** For a parameter that occurs only as a
`##` operand, the argument's spelling is pasted even if it names a macro. Clause (b) refuses
that anyway: the same parameter may also occur unpasted, where the argument is expanded; the
site table stays independent of which parameter is pasted in which definition; and the
downstream refactoring tool that consumes these certificates requires it. The existing
always-on closure admits a Fixed macro as the argument and keeps doing so.

**Class clause (iii).** `[cpp.predefined]` reserves `__x` and `_X` spellings for
implementation-predefined macros. Those are the names another target or platform may predefine
with no trace in this unit's text, so a product of that form is refused outright. A non-reserved
platform macro of this run (`linux` in a GNU mode, `assert`, `errno`) is a name-table entry.

## 6. A3' and names nobody wrote

Step 7 sorts a name into one of three kinds.

- **Closed**: no configuration may change it. A Fixed name (one unconditional definition, no
  `#undef`; a differing `-D` is an ill-formed redefinition under A1), and a predefined or
  built-in macro (`[cpp.predefined]`: neither `#define` nor `#undef` may name it).
- **Open**: named by `-D`/`-U` or in **E**. Any `C'` may define it. It is Hot and Unstable
  unless A5 waives it by name.
- **Silent**: neither. A3' says no `C'` gives it an external definition; A2' iii covers
  platform text. This is an accepted boundary of the model ("a `-D` of a name this run does not
  define and user text never tests is outside A3'"), and every certificate already relies on it
  for every written identifier.

A plain product is a silent name, so by the letter of A3' it is already excluded: `GTEST_FATAL`
is not `-D`'d in any `C'`. This design still does not certify on that alone, for two reasons.

1. A3' rests on what the text shows: a configuration knob is a name the text tests. A pasted
   name is never visible to that evidence, and pasting is a common way to *derive* knob names
   (`CONFIG_##x`, `HAVE_##x`, `PREFIX##_ENABLED`). The assumption is weakest exactly here.
2. A consumer that predates this rule must not receive a certificate that depends on a name it
   cannot see. With an opt-in and a receipt, it never does.

So: a *leaf* product needs no receipt (closed name). An *open* product, or one with any other
entry, refuses. A *plain* product is covered by A7, and the receipt names it. Reusing A5 for
products is rejected in §13.

## 7. Records and receipts

```rust
pub enum A7PasteProductPolicy { Off, Allowlist(BTreeSet<String>), DiscoverAll }   // default Off
pub struct PlacementOptions { pub a5: …, pub a6_observed_configurations: bool,
                              pub a7: A7PasteProductPolicy }
impl PlacementOptions { pub fn with_a7_allowlist<I, S>(self, names: I) -> Self;
                        pub fn with_a7_discover_all(self) -> Self; }

pub enum AssumedPasteProducts { None, Known(BTreeSet<String>) }
pub struct PlacementEvidence { …, pub assumed_paste_products: AssumedPasteProducts }
impl PlacementAssumptions { pub const A7_PASTE_PRODUCTS: Self = /* next free bit */; }
// tag "A7-paste-products"; set iff paste closure was relied on (the set may be None when
// every product was a number or a leaf)
```

There is no `Unknown` variant: a chain whose products cannot be listed is not closed, so the
hazard stands and nothing is assumed. Completeness and replay are as for A5: a `DiscoverAll`
answer reporting `Known(S)` is reproduced exactly by `Allowlist(S)`, and dropping any member of
`S` refuses. `RequalSession` exposes the set next to its A5 and A6 accessors.

Per-command queries (both need a `Full` record, both use the unit's cached index):

```rust
pub enum MacroNameStatus {
    Absent,                              // no entry in the name table, record complete
    Present(MacroNamePresence),          // Defined | Undefined | Tested | CommandLine | Platform
                                         // | Builtin | PushPop, with file, line, loc, live/skipped
    Unknown(UnknownNeutralityReason),    // incomplete record, never-entered header, or the new
                                         // reason DerivedTest (derived-test taint, §4.3)
}
pub fn macro_name_status(ast, sm, pp, names: &[&str], options: &PlacementOptions)
    -> Vec<MacroNameStatusEvidence>;     // A6 may waive never-entered skipped includes, as it
                                         // does for external_macro_neutrality, with the same receipt

pub struct PasteSite { pub file: String, pub byte_range: (u32, u32), pub kind: PasteSiteKind,
                       pub live: bool, pub outcome: Result<Vec<PasteProduct>, PasteUnclosed> }
pub enum PasteSiteKind { Text, Body { of: String }, Directive }
pub struct PasteProduct { pub spelling: String, pub class: PasteProductClass }  // Number | Plain | Leaf
pub struct PasteClosure { pub regular: bool, pub sites: Vec<PasteSite>,
                          pub products: Option<BTreeSet<String>> }   // None if any site is unclosed
pub fn paste_closure(ast, sm, pp, name: &str) -> PasteClosure;       // every site in the command
```

`external_macro_neutrality_with_options` gains the A7 policy: with A7 on, a definition whose
chains are closed at every site of the command no longer answers `Unknown(TokenPaste)`, and
`ExternalMacroNeutralityEvidence` gains `assumed_paste_products`. With A7 off the verdict is
unchanged.

**What one unit certifies, and what the database closes.**

- One unit, alone: that the macro is paste-regular, which sites exist in its read text, what
  each produces, and that each product has no entry in its own record. That makes its receipt
  exact and complete for its own answer. With A7 `Off` it certifies nothing new.
- The caller, over the database: for every name in the union of the receipts of the answers it
  uses, every compile command reports `MacroNameStatus::Absent`. The minimum is every command
  that observes the cut; the closed-world obligation of A7 is every command in the database,
  since a knob set in any command is evidence that the name is a knob. A name that fails is
  left out of the allowlist, and the replay refuses.
- Protocol: `DiscoverAll` per cut; union the names; `macro_name_status` per command (one hash
  lookup per name); replay with `Allowlist`. This is the A5 name protocol with a different
  per-command check, and both receipts travel in the same answer.

## 8. Interactions

- **R2.** A mention is a hazard if Hot and Unstable. A paste-closed mention of a conditionally
  defined, non-open macro is Unstable but no longer Hot for the paste, and certifies as a
  head-neutral unstable macro: `R2-head-neutral-macro` and `A7-paste-products` are both
  recorded, and every other head-neutrality condition (Rule B, brackets, scope keywords,
  `_Pragma`, argument checks) still applies to the definition and to the mention.
- **R4 (H3).** Unchanged. H3 needs `!Unstable(m)`. E2 removes only the paste as a cause, so a
  mention in a head gap is admitted only when everything in its closure is otherwise Fixed. A
  conditionally defined or open paste macro in a head gap still refuses.
- **R1.** Mentions in arms, live or skipped, are evaluated the same way; evaluation is lexical
  and does not need the arm to have run. Their products are in the receipt.
- **A5.** An open paste macro needs both: A5 names the macro (its unread definitions are
  assumed head-neutral), A7 names what its read definition produces. `a5_deps` of an open
  paste-regular name is the single name, as for any open head-neutral macro. A5 with A7 `Off`
  behaves as today (`AssumedExternalMacros::Unknown` under `DiscoverAll`, refusal under
  `Allowlist`).
- **A6.** No credit in this version. A product with a definition, `#undef` or test in a
  non-live arm refuses with A6 on; a non-live paste definition of `q` is evaluated like a live
  one. An unclosed site in a non-live arm remains an ordinary A6-waivable arm hazard. Closure is
  tried first: a closed site raises no hazard, so there is nothing for A6 to list.
- **Split-cut paired-macro exemption, conditional last member, paired chains.** Unchanged. Each
  names `##`-bearing macros as ineligible, and stays that way.
- **Rule P.** Unchanged for platform pastes (`INT64_C(1)`).
- **Diagnostic mode (WP-5294).** `PlacementHazard` gains `paste_products:
  AssumedPasteProducts` (what A7 would need, reported also when A7 is `Off`) and
  `paste_unclosed: Option<PasteUnclosed>` with the failing site. A hazard that only the policy
  blocks is reported under a new rule `A7PasteProduct`, as `A5ExternalMacro` is for A5; an
  unclosed chain stays `R2UnstableMacro`. `waived_by` carries `A7-paste-products` when closure
  applied. The verdict-equality contract is unchanged.

```rust
pub enum PasteUnclosed { IrregularDefinition, IrregularSite, ArgumentNotOneToken, ArgumentIsMacro,
    ArgumentForwarded, ProductNotOneToken, ProductScopeToken, ProductReserved,
    ProductHasEntry(MacroNamePresence), DerivedTestTaint, PlatformPaste }
```

## 9. The googletest case

With `A5 ⊇ {GTEST_LOG_, GTEST_CHECK_}` and `A7 ⊇ {GTEST_FATAL}`:

- `GTEST_LOG_` is paste-regular: one definition, one chain `GTEST_ ## severity`.
- The body site `GTEST_LOG_(FATAL)` in `GTEST_CHECK_` is regular (`FATAL` is one identifier
  with no entry) and its product `GTEST_FATAL` is plain. `GTEST_CHECK_` is body-closed with
  plain set `{GTEST_FATAL}`. The same holds for `GTEST_CHECK_POSIX_SUCCESS_`.
- A mention `GTEST_CHECK_(cond)` is paste-closed. With the paste disregarded it is row four of
  §1, which certifies on the reduced fixture: open, head-neutral, waived by A5. The R2 hazard
  clears. The answer records
  `A5-external-defs-neutral` with `{GTEST_CHECK_, GTEST_LOG_}` and `A7-paste-products` with
  `{GTEST_FATAL}`.
- Direct uses `GTEST_LOG_(INFO|WARNING|ERROR)` are closed text sites; their products join the
  receipt of the cuts behind them.
- Strict mode, A5 alone, and A7 alone all still refuse.

What this does not clear, so that the numbers are read correctly:

- The per-command neutrality query for `GTEST_CHECK_` stays `Unknown(MacroAlias)` for a reason
  unrelated to the paste: `GTEST_AMBIGUOUS_ELSE_BLOCKER_` has a `#define` in a skipped
  `#ifdef __INTEL_COMPILER` arm, and a skipped `#define` carries no replacement list in the
  record (`Unknown(SkippedDefine)`). A caller that admits an A5 name only on a `HeadNeutral`
  verdict needs that addressed separately (§14, question 6).
- `GTEST_FLAG(name)` (`FLAGS_gtest_##name`) is reached from `GTEST_DECLARE_bool_(name)` and its
  siblings with a forwarded parameter, inside conditionally defined bodies that spell
  `namespace` and `extern`. Clause (c) refuses the forwarding, and the scope keywords refuse
  independently. Cuts behind the `GTEST_DECLARE_*` uses at the top of `gtest.h` keep that
  hazard.

## 10. Refused twins

Each is a test (§11). "Refuses" means the same answer as with A7 `Off`.

| # | twin | refused by |
| --- | --- | --- |
| 1 | argument is an object-like or function-like macro, Fixed or not | (b) |
| 2 | argument is open (`#ifdef FATAL` elsewhere) or named by `-D`/`-U` | (b) |
| 3 | argument is a platform macro (`LOG(ERROR)` with a system `ERROR`) | (b) |
| 4 | argument is forwarded: `#define W(s) LOG(s)`, use `W(Info)` | (c) |
| 5 | argument is several tokens, empty, a literal, or a punctuator | regular site |
| 6 | argument contains a line splice or a universal-character-name | (a) |
| 7 | bare or aliased callee: `#define L LOG`, `APPLY(LOG, Info)`, `LOG` then `(Info)` from another file | not a site / body-closed |
| 8 | product has a `#define` in a skipped arm, before or after the use | plain (i) |
| 9 | product has a `#define` in a certified skipped header | plain (i) |
| 10 | product is `#undef`'d, live or skipped | plain (i) |
| 11 | product is tested: `#ifdef GTEST_Info`, `#if GTEST_Info` | plain (i) |
| 12 | product is named by `-D` or `-U` | plain (i) |
| 13 | product is a `push_macro`/`pop_macro` target, in `#pragma` or `_Pragma` | plain (i) |
| 14 | product is defined twice, conditionally, or function-like | not leaf |
| 15 | product is a Fixed macro whose list has a brace, a keyword or a defined name | not leaf |
| 16 | product is a scope or head token: `name##space`, `ex##tern`, `in##line`, `us##ing`, `ex##port`, `str##uct` | plain (ii) |
| 17 | product is `defined`, `_Pragma`, `__VA_OPT__`, `__LINE__`, `__has_include` | plain (ii) |
| 18 | product is reserved: `__AVX__`, `_WIN32`, `__builtin_##x` | plain (iii) |
| 19 | chain makes a punctuator: `<##:`, `%##>`, `:##:`, `-##>` | regular definition |
| 20 | chain with `#x`, a string or a character literal as operand | regular definition |
| 21 | variadic definition, `__VA_OPT__`, `, ##__VA_ARGS__` | regular definition |
| 22 | three operands of which a run is not one token (`1.`, `x`, `.5`) | well formed |
| 23 | one of two read definitions of the macro is irregular; mixed object/function-like | regular name |
| 24 | pasting macro is a `push_macro`/`pop_macro` target or defined in a prefix file | regular name |
| 25 | paste used in a condition: `#if MK(Z)` and a later `MK(Z)` in text | §4.3: product is open |
| 26 | paste used in a condition through a spelling that cannot be evaluated | §4.3: taint |
| 27 | macro-form `#include MK(x)` | directive site |
| 28 | closed but conditionally defined macro in a namespace head gap | R4 (H3) |
| 29 | open pasting macro with A7 but without A5; with A5 but without A7 | policy |
| 30 | `Allowlist` missing one product of the cut | policy |
| 31 | unread skipped `#include` in the unit (it could define the product) | as A5: fail closed |
| 32 | site inside an argument of a macro that pastes or forwards it into a paste | regular site of the outer call |

Twins 8–13, 25 and 26 have a matching attack configuration (a `-D` or the other arm) in which
the unit is well formed and the scope at the cut differs; the test compiles both.

## 11. Test plan

All in `crates/kiln_driver/tests/placement.rs` conventions: each source is first compiled with
`clang++-19` and `clang++-22` in the base configuration and, where one exists, the attack
configuration; each check runs at `-fclang-compat=19` and `-fclang-compat=22`, with
`PpRecordScope::Structure` and `Full`.

1. **Positive ladder.** Conditionally defined non-open paste macro, direct use (A7 only);
   open paste macro, direct use (A5 + A7); paste reached through a body site; the googletest
   shape of §1 with stringizing, `__FILE__`/`__LINE__` and the conditional blocker macro;
   pp-number product; leaf product; two-definition macro whose definitions both close; uses in
   a live arm and in a skipped arm; use in an entered header; use in a certified skipped
   header.
2. **Twins.** Every row of §10, each next to the positive it is derived from, asserting refusal
   at the cut after the use and certification at the cut before it.
3. **Receipts.** `DiscoverAll` returns the exact set; `Allowlist(S)` reproduces the answer
   byte for byte; dropping each member refuses; a superset certifies with the same receipt; the
   set covers products from skipped arms and headers. With A7 `Off`, every existing test in the
   file is unchanged, and the positives refuse exactly as on the parent commit.
4. **Derived tests.** The §4.3 fixture refuses in every mode; its control without the `#if`
   keeps certifying; a pp-number paste in a condition (`#if INT64_C(1) > 0`) taints nothing.
5. **Queries.** `macro_name_status` for absent, defined (live, skipped), undefined, tested,
   command-line, platform and built-in names, and `Unknown` on a `Structure` record;
   `paste_closure` site lists; `external_macro_neutrality_with_options` with A7 on and off.
6. **Diagnostic mode.** Verdict equality with A7 in all three policies; `A7PasteProduct` rows
   carry the needed names with A7 `Off`; each `PasteUnclosed` reason is produced by its twin.
7. **Differential check.** On `Full` records, for every positive, the static product of each
   live site equals the token the preprocessor made at the recorded expansion
   (`PpRecord::expansions_of`), and every recorded expansion of a paste-regular definition
   corresponds to a live site in the site table.
8. **Split and requal sessions.** One `RequalSession` case per constructor family showing the
   policy and the receipt pass through.

## 12. Algorithm and cost

Everything is built in the passes step 7 already runs, once per unit, and cached in the
existing index.

- **Templates.** While a `#define` body is parsed, each chain is stored as a short operand
  list (`Lit(Symbol)` or `Param(u8)`), or the definition is marked irregular. Cost: linear in
  body tokens, a few words per chain. Platform definitions get templates too, for §4.3.
- **Body sites.** Collected in the same parse (they are today's `PasteRef`s with the argument
  token kept). Resolved in `finalize` in one pass over the reference graph, next to the
  existing `paste*` fixpoint: per name `body_closed` and an interned product list.
- **Flags.** One more variant of the existing closures (`hot`, `hot_a5`, `unstable`) computed
  with closed pastes disregarded; the fixpoint visits the same edges.
- **Per mention.** Only for a mention whose name is itself paste-regular: split the one group,
  concatenate at most a few spellings into a reusable buffer, classify by scanning the bytes,
  intern, one hash lookup. No scratch `SourceManager` or lexer per evaluation (the existing
  closure creates one per product; it should move to the same classifier). Results are memoized
  by `(definition, argument symbols)`. A mention of a body-closed wrapper such as
  `GTEST_CHECK_` costs one flag test.
- **Receipts.** Products are interned to small ids. Each file instance keeps an append-only
  list of `(offset, product id)` at first reliance; an answer takes the union of prefixes along
  the same walk that gathers A5 names and converts to strings once.
- **Database side.** `macro_name_status` is one lookup per name on the cached index; the union
  of names over a project is small (tens), so the check is linear in the number of commands.

Memory: templates and site lists are proportional to the number of `##` definitions and their
uses, which is small next to the name table. Nothing is added to PCH or BMI images.

## 13. Alternatives considered

1. **Trust A3' silently (always on, receipt as information only).** Consistent with the
   existing closure and needs no policy. Rejected: a consumer that ignores the new field would
   accept certificates resting on names it never saw, and derived names are where A3' is
   weakest (§6).
2. **Treat the product as an open name under A5.** A5 would then assume "if defined, then
   head-neutral". That is weaker than what L5 needs: a head-neutral function-like or
   comma-capable definition of the product would reopen L1 and B3 inside the pasting body. The
   absence check is also the cheaper proof for the caller.
3. **Macro-level closure over every use in the database.** "`GTEST_LOG_` is paste-stable"
   would need all sites in all units before any cut certifies, and one irregular use anywhere
   would hold every cut. Per-site closure gives each unit a complete answer for its own text;
   `paste_closure` still offers the macro-level view.
4. **Use only the pastes the preprocessor performed.** Exact for the live configuration, but
   silent about skipped arms, unavailable on `Structure` records, and it describes one
   configuration rather than all. Kept as the differential test (§11.7).
5. **Admit any single-token argument** (what `[cpp.subst]` allows for a pure paste operand).
   Rejected for now (§5); see question 4.
6. **Admit any non-hot macro as the product.** Reduces to the body of the product being
   written at the paste, with rescan reaching past the pasting body when the product is
   function-like. The leaf class is the part of this that needs no new argument.
7. **Follow forwarded parameters now.** Sound when the outer argument is one plain token (it
   is fully expanded to itself before substitution), and the template form supports it
   (`Param` operands survive a body site). Left out to keep the first rule small; question 2.

## 14. Open questions

1. **The existing always-on closure** relies on A3' for its products without a receipt. Should
   it move under A7 at a version boundary (some cuts that certify in strict mode today would
   then need the opt-in), or stay as the documented exception?
2. **Forwarded parameters** (alternative 7): needed before the `GTEST_FLAG(name)` family can
   close, together with a rule for balanced `namespace … { … }` bodies in unstable macros.
3. **A6 composition:** treating a product whose only entries are in non-live arms as plain with
   those arms listed, and evaluating only the live paste definitions of `q`.
4. **Argument relaxation:** admit a macro name as the argument when the parameter occurs only
   as `#`/`##` operands in every read definition.
5. **Derived tests in `Off` mode** change today's answer for the §4.3 fixture from certify to
   refuse. This is intended; confirm it may land as a correction rather than behind A7.
6. **Skipped `#define` in the neutrality query** (§9): reading the replacement list of a
   skipped definition from source, as step 7 does, would remove `Unknown(SkippedDefine)` for
   macros like `GTEST_AMBIGUOUS_ELSE_BLOCKER_`.
7. **Reserved products** (class clause (iii)) refuse `__builtin_##name` and similar. Is a
   narrower list worth its upkeep?
8. **Differential check in production:** run §11.7 as a fail-closed guard on `Full` records, or
   keep it to the test suite?
