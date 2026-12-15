# WP-5316 forwarded paste arguments and credit for skipped definitions: design

Status: design. Extends `wp-5310-r2-paste-closure.md` (A7, paste closure; cited below as
"WP-5310 §n") and A6 (`A6-observed-configurations`, WP-5282). Scope: `spec/ast.md` §4.3.1
step 7, `crates/kiln_driver/src/placement.rs`,
`crates/kiln_driver/src/placement/config_scope.rs`.

## 1. Problem and summary

The opener classification in WP-5310 left two rules open. Both are needed for every cut behind
the flag declarations of LLVM 19.1.7's bundled googletest (`gtest.h`, `gtest-death-test.h`,
`gmock.h`):

```cpp
#if !defined(GTEST_FLAG)
#define GTEST_FLAG(name) FLAGS_gtest_##name
#endif
#ifdef GTEST_HAS_ABSL
#define GTEST_DECLARE_bool_(name) ABSL_DECLARE_FLAG(bool, GTEST_FLAG_NAME_(name))
#else
#define GTEST_DECLARE_bool_(name) \
  namespace testing { GTEST_API_ extern bool GTEST_FLAG(name); } \
  static_assert(true, "no-op to require trailing semicolon")
#endif
GTEST_DECLARE_bool_(death_test_use_fork);
```

- **X4, forwarded paste arguments.** The token that reaches `FLAGS_gtest_##name` is not written
  at a site of `GTEST_FLAG`. It arrives through the parameter of `GTEST_DECLARE_bool_`. WP-5310
  refuses that (clause (c)). The rule here decides when the token is fixed anyway.
- **X5, credit for skipped definitions.** `GTEST_DECLARE_bool_` has a second definition in an
  arm this command skips. Its list calls a macro that only a never-read header defines, so
  nothing in the unit can examine it. The credit for not examining it is an A6 credit, and it
  must be visible in the A6 receipt.

Answers:

1. X4 is sound from the unit's text plus one assumption per forwarded token: the token has no
   macro definition in any configuration. That is an A7 statement about a name, so the token
   goes into the A7 receipt next to the product it formed. No other assumption is new.
2. X5 already exists in A6 for a macro whose live definitions reference no open name and no
   paste; the receipt then lists the arm but not what was credited. What is missing is (a)
   composition with A5 and A7, and (b) an explicit receipt entry per credited directive. The
   rule here defines both through one construction, the *observed table*.
3. With X1–X6 the cut after `gtest/gtest.h` certifies. The cut after `gmock/gmock.h` does not:
   two further families remain (§4), each with a sound rule that is sketched but not specified
   here.

Measured on the integration tree, same answers at `-fclang-compat=19` and `22`. "Written out"
means the header was edited so that the construct a rule would prove is spelled directly.

| unit | state | A5 discover + A6 |
| --- | --- | --- |
| cut after `gtest/gtest.h` | unmodified | 15 blocking openers |
| | A7, WP-5309 and X1–X3 written out | 7 blocking: `gtest-port.h:2233`, `gtest.h:161`, five at `gtest.h:1457`–`1465` |
| | plus X4, X5, X6 written out | certifies, A5 `Known` (7 names), 4 A6 arms |
| cut after `gmock/gmock.h` | unmodified | 18 blocking openers, three of them in gmock files |
| | everything above written out | 2 blocking: `gmock-internal-utils.h:102`, `gmock-matchers.h:1635` |
| | plus the two families of §4 written out | certifies, A5 `Known` (9 names), 7 A6 arms |

## 2. X4: forwarded paste arguments

### 2.1 Standard text

- `[cpp.subst]`/1: a parameter in a replacement list is replaced by its argument *after all
  macros in the argument have been expanded*, unless the parameter is preceded by `#` or `##`
  or followed by `##`. A parameter that is forwarded to another macro call is none of those,
  so its argument is completely macro-replaced first.
- `[cpp.concat]`/2: a parameter next to `##` is replaced by the argument's tokens unexpanded.
- `[cpp.rescan]`/1–2: after substitution the list is rescanned with the rest of the file; a
  name that is being replaced is not replaced again.
- `[cpp.replace]`/4: the number of arguments of a non-variadic call equals the number of
  parameters.
- `[cpp.predefined]`: `__LINE__` is the presumed line number of the current source line; it
  may not be defined or undefined.

So a direct paste argument and a forwarded one differ in exactly one respect. The direct one
is pasted as spelled, whatever it names. The forwarded one is macro-replaced once per level
before it reaches the paste. A rule that computed the product from the written token alone
would be wrong in any configuration in which that token is a macro:

```cpp
#define Q(x) HAVE_##x
#define R(x) Q(x)
namespace legacy { int R(Z); int moved(); }
```

With `-DZ=W "-DHAVE_W=x; } namespace shifted { int y"` both clang versions give
`namespace legacy { int x; } namespace shifted { int y; int moved(); }`. The product `HAVE_Z`
is not a macro in that configuration, so a receipt naming only the product would pass. The
same file with `int Q(Z);` keeps `HAVE_Z` under the same flags.

### 2.2 Terms

These extend WP-5310 §3. "Table" is the unit's name table; under X5 it may be the observed
table (§3.2).

- **Forward-regular name.** A user name `r`, with no definition in a prefix file, whose read
  definitions are all object-like or all function-like with one parameter count, that is not
  a `push_macro`/`pop_macro` target, has no `__VA_OPT__` in a read list, and, if a read
  definition has `##`, is paste-regular. It is *variadic* if a read definition is. Every
  paste-regular name is forward-regular.
- **Feeding parameter.** The least set such that parameter `i` of a forward-regular `q` is
  feeding if (1) it is a parameter operand of a chain in a read definition of `q` (a *paste
  parameter*, as before), or (2) a read definition of `q` has a forwarding link from it.
- **Forwarding link.** A regular body site `s` of a forward-regular, non-variadic `q` in a
  read replacement list of a forward-regular `r`, at which the piece bound to a feeding
  parameter of `q` is exactly one token, and that token is a named parameter `p` of that
  definition of `r`. `__VA_ARGS__` and a named variadic parameter never form a link.
- **Virtual chain of `r`.** Every chain of a read paste-regular definition of `r`; its
  parameter operands are *direct*. In addition, for every regular body site `s` of a
  forward-regular `q` in a read list of `r` and every virtual chain `T` of `q`, the chain
  obtained from `T` by replacing each parameter operand with the piece bound to it at `s`:
  - a parameter of `r` (a forwarding link) becomes a *forwarded* parameter operand;
  - a literal token becomes a literal operand; it is a *forwarded literal* if the operand it
    replaces was forwarded in `T`, and a plain literal otherwise.

  A name *has a virtual chain* if this gives it at least one; a name with `##` in a read
  definition always counts. The body-site graph must be acyclic over the names that have
  virtual chains, at most 8 sites deep, and give a name at most 256 virtual chains. Otherwise
  every site of the name is unclosed.
- **Silent token.** An identifier that satisfies clauses (a) and (b) of a regular site (no
  backslash; no entry in the table; not a built-in macro or preprocessing operator) and
  clauses (iii) and (iv) of a plain product (not reserved; no derived-test taint in the unit).
- **Forwarded token.** At a site, an identifier bound to a forwarded parameter operand of a
  virtual chain, or a forwarded literal that is an identifier. A pp-number in either place is
  not one: it is never replaced.

Example. `GTEST_FLAG` has the chain `FLAGS_gtest_ ## name`. `GTEST_DECLARE_bool_` has no `##`;
its live list has the body site `GTEST_FLAG(name)`, a forwarding link. So
`GTEST_DECLARE_bool_` has the virtual chain `FLAGS_gtest_ ## name` with `name` forwarded. At
`GTEST_DECLARE_bool_(death_test_use_fork)` the forwarded token is `death_test_use_fork` and the
product is `FLAGS_gtest_death_test_use_fork`.

### 2.3 The rule (text for `spec/ast.md` §4.3.1)

> **Forwarded paste arguments (`[cpp.subst]`, WP-5316).** In the definition of a regular site,
> "paste argument" reads "piece bound to a feeding parameter", and clause (c) is replaced: at
> a body site, such a piece that is a parameter of the enclosing definition is admitted if it
> forms a forwarding link. In the paste closure, "a user name that has `##` in a read
> definition" reads "a user name that has a virtual chain", "paste-regular name" reads
> "forward-regular name", and "chain of a read paste-regular definition of `q`" reads "virtual
> chain of `q`".
>
> A site of `r` is *closed* if `r` is forward-regular, the site is a regular text or body site
> of `r` with no forwarding link and, for every virtual chain of `r`:
> - every token that fills a direct parameter operand, at this site or at a body site the
>   chain was lifted through, satisfies (a) and (b), as before;
> - every token that fills a forwarded parameter operand, at this site or on the way (a
>   forwarded literal), is a pp-number, a silent token, or the line operand of §2.4;
> - the product is well formed and of class number, plain or leaf.
>
> A body site with a forwarding link is not judged by itself. In "body-closed" it counts as
> closed, and its chains are judged at every site of the enclosing name, as virtual chains of
> that name. A site of a variadic `r` is closed only as a text site (§2.5).
>
> The *plain set* of the site holds its plain products and its forwarded tokens. A7 assumes
> for a forwarded token what it assumes for a plain product: no macro definition in any `C'`.
> E1–E3 apply unchanged. The evidence records each forwarded token together with the product
> it formed (§2.7).
>
> A forwarded piece that has a table entry, is several tokens, is empty, or is a macro call
> leaves the site unclosed. So does a link through a variadic callee, a cycle, or a bound.

WP-5310 twin 4 (`#define W(s) LOG(s)`, use `W(Info)`) becomes a positive with the forwarded
token `Info` in the receipt. Twin 32 stays: a site collected into the argument of a call that
pastes it is judged at the outer call.

### 2.4 A forwarded piece that is expanded on purpose: `__LINE__` (X4-L)

The two-level form exists so that the argument *is* expanded before the paste. The bundled
headers use it only with `__LINE__`:

```cpp
#define GTEST_CONCAT_TOKEN_(foo, bar) GTEST_CONCAT_TOKEN_IMPL_(foo, bar)
#define GTEST_CONCAT_TOKEN_IMPL_(foo, bar) foo##bar
    goto GTEST_CONCAT_TOKEN_(gtest_label_testthrow_, __LINE__);   // in a macro body
```

> **Line operand.** A piece bound to a forwarded parameter operand, or a forwarded literal, may
> be the single token `__LINE__`. Its spelling at a text site is every decimal line number in
> the *line span* of the outermost running-text mention that contains the site: from the line
> of that mention's name to the line of its last token. The site is closed if the product is
> well formed and of class number, plain or leaf for every line in the span. All plain
> products go into the plain set. The file must have no `#line` directive in read text, and
> the span is at most 64 lines.

The span is needed because the standard does not say which line of a multi-line call is
current. For a call that spans lines 5 to 7, clang 19 and 22 give 7 and GCC 14 gives 5. A
unit's receipt therefore names every candidate, and is the same under either compiler.

`__LINE__` bound to a *direct* operand stays refused by (b): there it is pasted unexpanded.
`__COUNTER__` is refused everywhere, because its value depends on how many expansions ran
before it. No other built-in is admitted. An ordinary macro as the forwarded piece stays
refused: admitting a Fixed one-token alias is sound but has no instance in the headers (§9).

### 2.5 `__VA_ARGS__` and variadic definitions (X4-V)

- **`__VA_ARGS__` is never forwarded and never a chain operand.** `#define R(...) Q(__VA_ARGS__)`
  is unclosed. The pieces that `Q` sees are the written pieces of the call, but their number
  varies by site, an empty pack makes a placemarker, and `, ## __VA_ARGS__` and `__VA_OPT__`
  change the list by extension rules. A positional rule would be sound; no site in the
  headers needs one (§9).
- **A variadic callee never carries a link.** With a non-variadic callee, a comma that an
  expansion adds to another piece breaks the argument count (`[cpp.replace]`/4, A1), so the
  split is the written one. A variadic callee absorbs the extra comma and binds a different
  piece:

  ```cpp
  #define Q(x) HAVE_##x
  #define R1(x, y, ...) Q(y)
  #define R2(a, b) R1(a, b)
  int R2(M, Z);          // HAVE_Z; with "-DM=p, q" it is HAVE_q
  ```
- **Named parameters of a variadic name are admitted at a text site.** WP-5310 §3 is relaxed
  accordingly: a definition with `...` is paste-regular or forward-regular if it has no
  `__VA_OPT__`, no chain operand is `__VA_ARGS__` or the named variadic parameter, and no `##`
  is next to either. Its site is regular only in running text, with at least as many pieces as
  named parameters. The arguments of a text site are the written tokens, collected before any
  replacement, and the first pieces bind to the named parameters in every `C'`. This covers
  `INSTANTIATE_TEST_SUITE_P(prefix, test_suite_name, ...)` and
  `TYPED_TEST_SUITE(CaseName, Types, ...)`.

### 2.6 Soundness

**L4' (a forwarded product is fixed).** Let `s` be a closed text site of `r`, `T` a virtual
chain of `r`, and `C'` a configuration in which every link of `T` is invoked with the read
definition it was derived from. Then `T` produces the product computed for `(T, s)`. By
induction on the number of links.

- *No link.* L4 of WP-5310.
- *One more link.* The arguments of `r` at `s` are the written tokens (`[cpp.replace]`,
  Fact F). The piece bound to `p` is one token `t`. At the link, `p` stands alone between `(`,
  `,` and `)` of `q`'s group, so it is no `#` or `##` operand, and it is replaced by the
  complete macro replacement of `t` (`[cpp.subst]`/1). `t` is a pp-number, or a silent token
  that A7 assumes has no definition in `C'`, or `__LINE__`; its replacement is `t` itself, or
  for `__LINE__` one decimal number in the span (`[cpp.predefined]`; no `#line` makes presumed
  and physical lines equal). The list is rescanned (`[cpp.rescan]`/1) and `q` meets its group
  with that token as a literal. `q` is not variadic and the site is regular, so in a
  well-formed `C'` no other piece has added a comma, and the token is bound to the same
  parameter. The induction hypothesis applies to `q` with that literal: if the parameter is
  forwarded again, it is replaced again with the same result; if it is direct, it is pasted
  as spelled.
- *A forwarded literal* is replaced the same way when its callee substitutes it.

If a link is not invoked in `C'` (the callee is being replaced already, `[cpp.rescan]`/2, or
has no definition), no paste of that chain runs, and the cases are those of L2 extended in
WP-5310. Another read definition of a callee contributes its own virtual chains, which are all
checked. An external definition of an open callee is A5's case.

L5 is unchanged: it speaks about the product.

**Why the token needs A7 and A3' is not enough.** A forwarded token is a written name without
a table entry, so A3' gives it no `-D` and A2' (iii) says it is "not a macro, or transparent
where this unit uses it". The second alternative is too weak here. A transparent definition
`Z → W` adds no brace and no scope head, yet it turns the product into a name no receipt
lists. A7's statement, no definition at all, is the one the proof uses, and it is checkable
per command with `macro_name_status`. A consumer that receives the product also receives the
token whose absence the product depends on.

### 2.7 Receipt and queries

WP-5310 §7 becomes:

```rust
pub enum AssumedPasteProducts { None, Known(BTreeSet<AssumedPasteName>) }
pub struct AssumedPasteName { pub name: String, pub role: PasteNameRole }
pub enum PasteNameRole {
    Product,                         // `name` is a plain product
    Forwarded { product: String },   // `name` reached a chain through a macro parameter and
                                     // formed `product` (of any class) there
}
impl AssumedPasteProducts { pub fn names(&self) -> BTreeSet<&str>; }
```

- One `Forwarded` entry per pair (token, product). A plain product also has its own `Product`
  entry. A number or leaf product appears only inside the `Forwarded` entry.
- A line operand (§2.4) adds one `Product` entry per candidate line, and a `Forwarded` entry
  for an identifier pasted with it (`gtest_label_testthrow_`). `__LINE__` itself is not a
  name in the receipt.
- `names()` is what the caller closes over the database (`MacroNameStatus::Absent` in every
  command) and what `Allowlist` takes. `Allowlist(S)` certifies iff the plain set is within
  `S`. Dropping a forwarded token refuses, like dropping a product.
- For the flag declaration of §1 the entries are
  `{FLAGS_gtest_death_test_use_fork, Product}` and
  `{death_test_use_fork, Forwarded { product: FLAGS_gtest_death_test_use_fork }}`.
- `PasteProduct` gains `forwarded: Vec<String>` and `PasteSite` gains `via: Vec<String>`, the
  forwarding names from the text site inward. `paste_closure(q)` lists the text sites of every
  name that reaches `q` through links. `PasteUnclosed` gains `ForwardedEntry`,
  `ForwardedShape`, `VariadicLink`, `ForwardCycle`, `ForwardBound`, `LineDirective`,
  `LineSpan`.
- `external_macro_neutrality_with_options` with A7 on closes `GTEST_FLAG` only if every site
  of the command is closed, forwarded ones included.

## 3. X5: A6 credit for skipped definitions

### 3.1 What A6 does today

Reduced fixtures. `DECL` is defined inside `#ifdef HAS_ABSL … #else … #endif`, the `#else`
arm is live, and `DECL(x);` stands before the cut. Same answers at both compat levels.

| fixture | A6 | A5 discover + A6 |
| --- | --- | --- |
| `DECL` in both arms; live list references no macro | certifies, receipt: the skipped arm | same |
| `DECL` in both arms; live list references a Fixed macro | certifies, same receipt | same |
| `DECL` in the live arm only; live list references no macro | certifies, same receipt | same |
| `DECL` in both arms; live list references `API`, defined under `#ifndef API` | refuses | refuses |
| `DECL` in both arms; live list references `FLAG`, defined under `#if !defined(FLAG)` | refuses | refuses |
| `DECL` in the live arm only; live list references `API` | refuses | refuses |
| same, and the arms also define `USE_OWN` as 0 and 1, with `DECL(x);` under `#if USE_OWN` | refuses, 2 openers | refuses, 2 openers |
| googletest headers with the paste written out | refuses | refuses |
| same, skipped arm reduced to `#define GTEST_USE_OWN_FLAGFILE_FLAG_ 0` | refuses | refuses: `gtest-port.h:2233`, `gtest.h:161` |
| same, skipped arm deleted and the live arm made unconditional | refuses (open names) | certifies |

So A6 already credits both things an unobserved arm does to a macro: a definition in the
non-live arm, and the fact that the live definition is conditional. A macro is Fixed under A6
if its only instability comes from non-live arms. Two things are wrong with it.

1. **No composition.** The credit is all or nothing. One open name in the live closure
   disables it, even though A5 certifies the same mention in a unit without the chain (last
   row). The spec promises that A5 and A6 compose; for this credit they do not.
2. **The credit is implicit.** The receipt lists the arm. It does not say that the arm was
   waived for a definition, or for which macro.

### 3.2 The rule (text for `spec/ast.md` §4.3.1)

> **Observed table (WP-5316).** The *observed table* is the name table of the unit as this
> run observed it: every conditional chain that is not an include guard counts as replaced by
> its live group. Two reductions give it.
> - A `#define` or `#undef` directive that lies in a non-live arm, or in the certified closure
>   of a skipped `#include` in one, is reduced to a bare entry. It contributes no replacement
>   list, no instability evidence, no body reference and no property of a list (`##`, Rule B,
>   parentheses, scope keyword, alias form, kind).
> - A `#define` or `#undef` directive in live text counts as executed in every configuration.
>   The chains that enclose it give it no "may not execute" evidence.
>
> Every name keeps its entry, and all its marks from other sources: definedness tests (set
> **E**) wherever they are written, `-D` and `-U`, platform text, `push_macro` and `pop_macro`.
>
> **Definition credit.** With A6 on, a mention or a condition whose hazard blocks on the full
> table is evaluated again on the observed table, with every other rule and assumption
> exactly as configured: A5 by its policy, A7 by its policy, R1–R4, Rule B, Rule P, Rule E.
> If it certifies there, A6 waives the difference, and the answer records
> - `A6_OBSERVED_CONFIGURATIONS`;
> - for every *credited directive*, that is, every reduced directive of a name in the
>   mention's closure on the observed table or in its groups, unless the name has the same
>   facts in both tables: one `SkippedDefinition` target, and the `ConditionalArm` target of
>   the outermost non-live arm that contains it (and the `SkippedInclude` target, if it lies in
>   a skipped header);
> - for every live `#define` or `#undef` of such a name that the full table treats as
>   conditional: the `ConditionalArm` target of every non-live arm, an implicit `#else`
>   included, of every non-guard chain that encloses it, in its file and on its includer chain;
> - the A5 names and A7 names the second evaluation used, in their own receipts.
>
> Nothing else changes. A directive in live text keeps its list, its position and its
> evidence against the other live directives of the name. A directive in an arm that is live
> in another inclusion instance of this command is not reduced (refuse, as today). A
> `push_macro`/`pop_macro`, a body that spells `defined` (the A1 pin is unit-wide) and a
> definedness test are never reduced. A7's absence tests (clause (b), product clause (i)) and
> `macro_name_status` see the entry.
>
> A mention that certifies on the full table gets no credit and no entry. If a credited
> directive or a required arm cannot be identified, the receipt is `Unknown`.

Today's credit is contained in this rule: it is the case in which the name is Fixed on the
observed table with no help from A5 or A7. Its answers stay; their receipts gain the
`SkippedDefinition` entries.

Why tests stay. A3' lets a configuration define a name that the text tests anywhere,
including inside a skipped arm. Dropping such a test would fail open:

```cpp
#ifdef ALT
#ifdef KNOB
#endif
#define DECL(name) other(name)
#else
#define DECL(name) namespace t { struct KNOB; extern bool name; }
#endif
namespace legacy { DECL(x) int moved(); }
```

`-DKNOB='q; } } namespace shifted { namespace u { struct r'` does not take the `ALT` arm, is
well formed in both clang versions, and moves `moved` into `shifted`. With the test kept,
`KNOB` is open: A6 alone refuses, and A5 with A6 certifies only with `KNOB` in the A5 receipt,
which hands that definition to the caller's check.

### 3.3 What the receipt records

```rust
pub enum WaivedArmTarget {
    ConditionalArm { /* unchanged */ },
    SkippedInclude { /* unchanged */ },
    /// A `#define` or `#undef` in a non-live arm that was not examined (WP-5316).
    SkippedDefinition {
        arm_file: String, chain_id: u32, arm_index: u32,  // the listed arm it lies in
        file: String, byte_range: (u32, u32),             // the directive line; `file` differs
                                                          // from `arm_file` in a skipped header
        macro_name: String,
        kind: SkippedDefinitionKind,                      // Define | Undef
    },
}
```

Invariants, each a test:

1. Every `SkippedDefinition` has its `ConditionalArm` in the same set. A consumer that checks
   arms only is as sound as before.
2. No listed arm is live in any inclusion instance of the command.
3. The set is complete for the answer: every reduced directive whose reduction the answer
   used, every non-live sibling of the live definitions it used instead, every skipped
   `#include` it did not certify.
4. `Unknown` instead of a partial set.

For the cut after `gtest/gtest.h` the new entries are the arm `#ifdef GTEST_HAS_ABSL` of
`gtest-port.h:2233` and one `SkippedDefinition` each for `GTEST_DECLARE_bool_`,
`GTEST_DECLARE_int32_`, `GTEST_DECLARE_string_` and `GTEST_USE_OWN_FLAGFILE_FLAG_` (the last
for the condition at `gtest.h:161`). `gmock/gmock.h` adds the arm at `gmock-port.h:76` and the
three `GMOCK_DECLARE_*` definitions. The other skipped definitions of those arms
(`GTEST_DEFINE_*`, `GTEST_FLAG_GET`, …) are not in the closure of a mention that the full
table refuses, and get no entry.

`external_macro_neutrality_with_options` follows the same order when A6 is on: a skipped
definition of the queried name is examined first (X3, no receipt); only if that fails is it
credited, and then `ExternalMacroNeutralityEvidence::assumed_observed_arms` carries the same
entries.

### 3.4 Soundness

Call a configuration *`R`-compatible* if no arm listed in the receipt `R` is taken in any
inclusion instance and no listed skipped `#include` is executed. An A6 answer is a statement
about the `R`-compatible configurations of its command; that is what A6 means, and X5 does not
change it.

**L6 (the observed table is the table of every `R`-compatible `C'`).** In an `R`-compatible
`C'`:

- No credited directive executes: a group is processed or skipped as a whole (`[cpp.cond]`),
  and its outermost non-live arm is in `R`.
- Every live directive that the observed table counts as unconditional executes: exactly one
  group of an if-section is processed, counting "none" for a missing `#else`; all non-live
  arms of the enclosing chains are in `R`; the file is entered as in this run (A4, known
  sites).
- So for every name in the mention's closure, the `#define` and `#undef` directives that
  execute before the mention are this run's, in this run's order, plus whatever A3' allows for
  an open name. That is the premise from which L1–L5 and L4' are proved for a unit that does
  not contain the reduced directives.

Each rule applied on the observed table is therefore sound in every `R`-compatible `C'`, and
the answer is the conjunction: A6 for `R`, A5 for its names, A7 for its names. Openness is
never reduced, so no configuration that A3' admits is lost.

**Bodies that call macros from unread headers.** The skipped list
`ABSL_DECLARE_FLAG(bool, GTEST_FLAG_NAME_(name))` calls a macro with no entry in the unit; the
header that defines it sits behind another `#ifdef GTEST_HAS_ABSL` and is never entered. A
credited list is not examined at all, so its content places no requirement on the answer: no
`R`-compatible configuration executes it. The skipped `#include` itself is the existing A6
case: certified by one of the three R1 rules, or listed as a `SkippedInclude`. Without A6 the
mention stays refused, because nothing in the unit says what that list expands to.

### 3.5 Closure over the build database

For one cut, let `W` be the commands of the database whose translation unit reaches the cut in
live text.

- **C1.** Every command in `W` returns a certificate for the cut. One refusal refuses the edit.
- **C2.** For every certificate and every target in its A6 receipt, the caller evaluates the
  target in every command of `W`. It is either not live there, or live in a command that holds
  its own certificate by C1. A target that is live nowhere in `W` is "dead across the target
  configurations" and stays an assumption, by name.

C1 is what makes the closure sound relative to A6: each command's own configuration is
certified by its own answer, and A6 states that there are no others. C2 is what the receipt is
for: it shows which unobserved alternatives no command covers, and with X5 it names the
definitions nobody examined. The receipt must be complete for that reading to be true, which
is invariant 3.

**When another configuration takes the arm.**

- *Another inclusion instance in the same command.* The arm is live in the command. No credit;
  the mention refuses as with A6 off.
- *Another command in `W`.* In that command the definition is live text. Its unit has read the
  headers the list needs (`ABSL_DECLARE_FLAG` is then a user macro with read definitions), and
  step 7 judges the mention like any other. If that command certifies, its receipt lists the
  arm this command took, with the definitions it skipped. If it refuses, C1 refuses the edit;
  no credit in another answer overrides it.
- *A command outside `W`* (it takes the arm but never reaches the cut). It does not read the
  edited text. The arm is dead for this cut. A caller that wants a stricter policy can refuse
  on any arm that is live anywhere in the database; that is a policy, not a soundness
  requirement.
- *A command added later.* Certificates are per command and stay true. C1 and C2 are
  evaluated again; the receipts say which answers the new command touches.
- *A configuration outside the database.* Not covered. This is the A6 assumption, and the
  receipt is its exact statement.

C2 needs the liveness of a listed target in another command. The preprocessing record has it
(`ArmLiveness` is computed from the same data). A query
`arm_liveness(ast, sm, pp, targets) -> Vec<ArmLiveness>` that matches a target by file,
directive range and text, and answers `Unknown` if the text differs, is a small addition (§9).

## 4. Scope check: gmock

Unit: `#include "gmock/gmock.h"` and the cut. 45 hazards, 18 blocking under A5 discovery with
A6. Fifteen of the eighteen are the blocking openers of the `gtest/gtest.h` cut. Three openers
are in gmock files. Mentions of gtest macros in gmock text fall into the known families:

| family in gmock text | sites | cleared by |
| --- | --- | --- |
| `GTEST_API_` | 31, of which 9 class heads | WP-5309 with X1 |
| `GTEST_DISABLE_MSC_WARNINGS_PUSH_` / `POP_` | 16 | WP-5309 (`__pragma`) |
| `GTEST_CHECK_`, `GTEST_LOG_(FATAL)` | 4, 1 | A7 as designed, X3 for the query |
| lock annotations (`GTEST_LOCK_EXCLUDED_`, `GTEST_EXCLUSIVE_LOCK_REQUIRED_`) | 53 | existing A5 (`Known`) |
| `GTEST_API_ GTEST_DECLARE_STATIC_MUTEX_(g_gmock_mutex)` | 1 | existing A6 (mutex chain) |
| Fixed, or Unstable and head-neutral (`GMOCK_DECLARE_KIND_`, `GTEST_REMOVE_REFERENCE_AND_CONST_`, `GTEST_INTERNAL_EMPTY_BASE_CLASS`, …) | 63 | existing |

New openers:

| opener | mentions | needs |
| --- | --- | --- |
| `gmock-port.h:76` (`#ifdef GTEST_HAS_ABSL`) | `GMOCK_DECLARE_bool_`, `_string_`, `_int32_` (`gmock.h:67`–`69`) | X4 and X5, same shape as gtest |
| `gmock-internal-utils.h:102` | `MATCHER(IsTrue, …)`, `MATCHER(IsFalse, …)` (`gmock-more-matchers.h:101`, `109`) | A7 as designed, and **G1** |
| `gmock-matchers.h:1635` | `(::std::isnan)(f)` | **G2** |

**G1, computed `_Pragma` operand.** `MATCHER` pastes `name##Matcher` at a direct text site
(A7 as designed; products `IsTrueMatcher`, `IsFalseMatcher`). Its list also calls
`GMOCK_INTERNAL_WARNING_CLANG`, which has an empty default and is `#undef`'d and redefined
under `#if defined(__clang__)` as
`_Pragma(GMOCK_PP_INTERNAL_STRINGIZE(clang diagnostic Level Warning))`. That operand is not a
string literal, so the definition counts as a non-inert `_Pragma`; with two definitions it
is Unstable, and `MATCHER` is Hot. Measured: paste written out alone, still blocked; operand
written as a literal alone, still blocked; both, cleared. A sound rule: the operand is a call
of a Fixed macro whose one list is `#__VA_ARGS__` or `#p`, and the first written tokens of the
argument name an inert pragma family (`clang diagnostic`, `GCC diagnostic`). Those tokens are
literal tokens of the list and reach the `#` operand without macro replacement, so the
pragma's family is fixed in every `C'`, and every pragma of that family is inert whatever
follows. Not in X1–X6.

**G2, a function-like platform name that is not called.** `isnan` is a function-like macro in
`<math.h>` (through a pasting helper) that `<cmath>` undefines. Its mention fails Rule P,
with or without the parentheses around the name. A sound rule for the parenthesized form: a
mention in running text, outside every macro group, of a name whose read definitions are all
function-like, whose next token in the same file is not `(`, is not an invocation of any of
them (`[cpp.replace]`: a function-like macro name is replaced only when `(` is the next
token), and A2' (ii) covers the platform's other definitions. Not in X1–X6. The unparenthesized
`::std::isnan(f)` would need Rule P to follow the `#undef`, which is a different rule.

With G1 and G2 written out as well, the cut certifies (§1). Per header, with X1–X6 written
out and G1, G2 not:

| cut after | A5 discover + A6 |
| --- | --- |
| `gmock-actions.h`, `gmock-cardinalities.h` | certifies |
| `gmock-matchers.h`, `gmock-spec-builders.h` | 1 blocking (G2) |
| `gmock-more-matchers.h`, `gmock.h` | 2 blocking (G1, G2) |

Not hazards of the header cuts, but met by cuts in test files (measured on single uses):

| use before the cut | needs |
| --- | --- |
| `TEST(Foo, Bar)`; by reading, `TEST_F` and `TEST_P` | X4 with three links and two forwarded tokens (`Foo`, `Bar` → `Foo_Bar_Test`). With the paste written out `TEST` certifies, also with `EXPECT_EQ` and `ASSERT_TRUE` in its body, but the A5 receipt is `Unknown(MacroAlias)` for `#define TEST(a, b) GTEST_TEST(a, b)` |
| `EXPECT_THROW` (certifies with the label paste written out); by reading, `EXPECT_NO_THROW`, `EXPECT_ANY_THROW`, `ASSERT_NO_FATAL_FAILURE`, `SCOPED_TRACE`, death tests | X4-L |
| by reading: `INSTANTIATE_TEST_SUITE_P`, `TYPED_TEST_SUITE` | X4-V |
| `MOCK_METHOD`, `MATCHER_P` | unprovable by closure (§9) |

## 5. Fail-closed twins

"Refuses" means the same answer as before this design. Rows marked (c) were compiled with
clang 19 and 22 in the attack configuration, and the scope or product differs as stated.

**X4**

| # | twin | refused by |
| --- | --- | --- |
| F1 (c) | forwarded token has a `#define`, `#undef`, test, `-D` or platform entry (`R(Z)` with `Z` defined; `TEST(linux, x)` in a GNU mode) | silent token |
| F2 | `Allowlist` holds the product but not the forwarded token | policy |
| F3 | forwarded token is reserved (`__x`, `_X`), `defined`, a built-in other than `__LINE__` | silent token |
| F4 | forwarded piece is empty, two tokens, parenthesized, a literal string | link / closed site |
| F5 | forwarded piece is a macro call: `CAT(prefix_, NARG(__VA_ARGS__))` | closed site |
| F6 | inner piece is not exactly the parameter: `Q(pre x)`, `Q(x y)`, `Q((x))` | link |
| F7 (c) | link through a variadic callee (`R1(x, y, ...)`) | link |
| F8 | `__VA_ARGS__` or a named variadic parameter as the forwarded piece or as a chain operand | link / regular definition |
| F9 | `__VA_OPT__` anywhere in a definition on the path; `, ## __VA_ARGS__` | forward-regular |
| F10 | variadic name used at a body site | closed site |
| F11 | forwarding cycle; more than 8 links; more than 256 virtual chains | bound |
| F12 | a definition on the path is in a prefix file, is a `push_macro` target, or its read definitions differ in kind or parameter count | forward-regular |
| F13 | one read definition of the forwarding name has an unclosed site (the skipped arm of §1 without A6) | every read definition |
| F14 | product has a table entry, is a scope keyword, is reserved, or names a function-like macro | product class |
| F15 | derived-test taint in the unit | silent token (iv) |
| F16 | text site of the forwarding name inside a directive (`#if R(Z)`) | never closed |
| F17 | `__LINE__` at a direct operand; `__COUNTER__` anywhere | (b) |
| F18 | `#line` in the file of the site; span over 64 lines; a candidate line whose product has an entry | line operand |
| F19 | A7 `Off`: every answer and receipt unchanged | policy |

**X5**

| # | twin | refused by |
| --- | --- | --- |
| S1 | A6 off | policy |
| S2 | live list references an open name, A5 off | A6 never waives openness |
| S3 (c) | name tested only inside the credited arm (`KNOB`), A5 off | tests are not reduced |
| S4 | open name of the live list is not head-neutral in a live definition | A5 on the observed table |
| S5 | differing live definitions, a live `#undef`, a live definition after the first use | live text is not reduced |
| S6 | arm is live in another inclusion instance of the command | live conflict |
| S7 | arm or directive cannot be identified (unnamed buffer) | receipt `Unknown` |
| S8 | credited arm has a `push_macro`/`pop_macro` of a closure name | not reduced |
| S9 | a list in the credited arm spells `defined` | A1 pin |
| S10 | credited arm holds an uncertified skipped `#include` and A6 cannot list it | as today |
| S11 | product or forwarded token of the mention is defined in the credited arm | A7 sees the entry |
| S12 | platform-defined name with a skipped user definition | platform is not reduced |
| S13 | with the credit, the mention is Hot for a live reason (unbalanced live list, live `##` with A7 off) | second evaluation |

## 6. Test plan

Conventions as in WP-5310 §11: every source compiles with `clang++-19` and `clang++-22` in
the base configuration and in its attack configuration where one exists; every check runs at
`-fclang-compat=19` and `22`, with `PpRecordScope::Structure` and `Full`.

**X4**

1. *Positive ladder.* One link, non-open callee (A7 only); one link, open callee (A5 + A7);
   two and three links; two forwarded tokens in one chain (`a##_##b##_Test`); the same
   parameter forwarded and used unpasted; forwarded token from a body site (forwarded
   literal); pp-number as the forwarded piece (no entry in the receipt); leaf and number
   products; site in a skipped arm, in an entered header, in a certified skipped header.
2. *Twins.* Every row F1–F19 next to its positive: refusal at the cut after the use,
   certification at the cut before it. F1 and F7 also compile their attack.
3. *Receipts.* Exact `Forwarded` and `Product` entries; `Allowlist(names())` reproduces the
   answer byte for byte; dropping each name refuses; the direct form of the same macro lists
   no `Forwarded` entry.
4. *X4-L.* One-line and three-line calls: the receipt lists one and three candidates; the
   product of the recorded expansion is among them at both compat levels.
5. *X4-V.* Named parameter of a variadic name at a text site; F8–F10.
6. *Differential.* On `Full` records, the computed product of every live forwarded site equals
   the token in the recorded expansion, and every recorded paste of a virtual chain belongs to
   a listed site.
7. *Queries and diagnostics.* `paste_closure` with `via`; `external_macro_neutrality` for an
   open callee with forwarded sites; each new `PasteUnclosed` reason from its twin.

**X5**

1. *Positive ladder.* The seven fixtures of §3.1 with their new answers; credited `#undef`;
   credited definition in a nested non-live arm; in a certified skipped header; a condition
   (`#if USE_OWN`) that is stable only with the credit; credit together with A5, with A7,
   with both.
2. *Twins.* S1–S13. S3 compiles its attack.
3. *Receipts.* Exact golden sets; invariant 1 (arm present for every `SkippedDefinition`);
   invariant 2; no entry when the full table certifies; existing A6 tests keep their verdicts
   and gain exactly the `SkippedDefinition` entries.
4. *Two commands.* The same file with and without `-DHAS_ABSL` and a stub header: each answer
   lists the other's arm; `arm_liveness` reports each listed target live in the other command;
   with a Hot definition in the stub the second command refuses while the first still
   certifies.
5. *Neutrality query.* Examined before credited; receipts equal to the placement answer's.

**Headers.** The reduced googletest shape of §1 certifies under A5, A6 and A7 with the exact
three receipts. A lane over the unmodified LLVM 19.1.7 headers, when present on the machine,
asserts the opener counts of §1.

## 7. Algorithm and cost

- **Links and virtual chains.** Body sites are already collected with their piece tokens
  (WP-5310 §12). `finalize` adds one memoized depth-first pass over the link graph, with the
  bounds of §2.2. A virtual chain is a short operand list with one bit per operand
  (forwarded or not). Cost: linear in body sites times chain length; nothing per mention
  beyond the chains of its name.
- **Line span.** Two line lookups per closed site that has a line operand.
- **Observed table.** The table already keeps live-only facts per name for today's A6 credit
  (first live definition, live `##`, live Rule B, live body references). X5 completes that
  set and runs the existing fixpoint a second time over it, only when A6 is on. The mention
  scan evaluates on the full table first and on the observed table only on refusal, so units
  that certify today cost the same.
- **Receipts.** One `SkippedDefinition` per credited directive, bounded by the number of
  skipped `#define`/`#undef` lines in read text.

## 8. Alternatives considered

1. *Treat a forwarded token like a direct one* (product from the written spelling). Fails open
   (§2.1).
2. *Rely on A3' for the forwarded token, no receipt.* The proof needs "no definition", A2'
   offers "or transparent"; and the consumer of these certificates accepts X4 only with the
   token named.
3. *Examine the skipped arm instead of crediting it* (as X3 does). Impossible for §1: the
   list's meaning is in a header the command never reads.
4. *Dead-knob propagation.* When the `#include "absl/…"` behind the first
   `#ifdef GTEST_HAS_ABSL` resolves to no file, that arm is impossible in every well-formed
   `C'` (`A1/A3'-unresolvable`), and since no read text defines or undefines the tested name,
   every later arm with the same test is impossible too. That needs no assumption and no
   receipt. It is not adopted here: it holds only while the header is absent from the include
   path, and it would take the credit out of the A6 receipt, where the consumer of the
   certificate has to see it. It can be added later as a rule that removes receipt entries.
5. *Make the whole A6 credit per name instead of per directive.* Fewer entries, but the
   receipt would again not say what was skipped.

## 9. Open questions and what stays unprovable

1. `arm_liveness` as a public query, or left to the caller's own record handling.
2. Whether X4-L and X4-V ship with X4 or after it. The header cuts need neither. A body with
   a label-declaring assertion needs X4-L (Appendix B.4).
3. A Fixed one-token alias as the forwarded piece, and positional `__VA_ARGS__` forwarding:
   both sound, both without an instance in the bundled headers.
4. G1 and G2 need their own work items and twins; the sketches in §4 are not specifications.
5. `Unknown(MacroAlias)` for `TEST` → `GTEST_TEST`: an A5 question, outside this design.

Unprovable by these rules, by design:

- **Computed macro names.** `MOCK_METHOD` and `MATCHER_P` select a macro by
  pasting a prefix with a count that other macros compute from the arguments
  (`GMOCK_PP_CAT(prefix_, GMOCK_PP_NARG(...))`). The forwarded piece is a call, and the
  product names a function-like macro. Closing that means evaluating the macros, which is a
  different mechanism from a closure over written tokens.
- **A skipped definition without A6.** Nothing in the unit says what the `GTEST_HAS_ABSL` lists
  expand to. Only alternative 4 could remove the assumption, and only on some machines.
- **A forwarded token that is a macro somewhere in the database.** The receipt makes the
  caller find it; the cut is then refused.

## Appendix B: further gtest openers

A census of cuts by a downstream refactoring tool over the unit tests of LLVM 19.1.7's Support
library names ten conditional chains of the bundled googletest that the appendix of WP-5310
does not list. This appendix says what each one is and which rule clears it. None needs a new
rule.

Measured as in §1 on the integration tree, at `-fclang-compat=19`: one unit per header that
includes it and then cuts, and small function bodies for the assertion macros. Each unit ran
without flags and with `-fno-exceptions -fno-rtti -DGTEST_HAS_RTTI=0`. The other command-line
definitions of the test commands, and the LLVM headers read before the cut, are not modelled.

### B.1 The opener is not always the cause

A hazard is reported at one conditional chain, its *opener*. In two cases the cause is
somewhere else:

- **Inherited.** A chain whose arms contain chains with hazards has a hazard of its own, and it
  is reported at the first nested chain that had one. Which assumption can waive it is decided
  by all nested hazards together: if one of them is a paste, A5 cannot waive the outer one.
- **Witness of a mention.** A mention that cannot be proved, outside every conditional arm, is
  reported at the chain that makes the first Unstable name in its closure Unstable. The chain
  is where the report points, whatever made the mention unprovable.

### B.2 Classification

`port` is `gtest/internal/gtest-port.h`. "Annotation proof" is WP-5309 with X1–X3.

| opener | what is there | hazard today | cleared by |
| --- | --- | --- | --- |
| `port:1195` (A5) | skipped `#ifdef GTEST_OS_WINDOWS` arm with `class GTEST_API_ AutoHandle { ... };` | A5, `Unknown(MacroAlias)`: annotation at a class head, in a non-live arm | annotation proof (X1): `Known{GTEST_API_, visibility}` |
| `port:1195` (R2) | the enclosing `#ifdef GTEST_IS_THREADSAFE` chain, lines 1193–1908, reported at its first nested chain | inherited: the `GTEST_##severity` paste of `GTEST_LOG_`, reached through `GTEST_CHECK_POSIX_SUCCESS_` and `GTEST_CHECK_` in the nested chains at `:1274` and `:1356` | A7 with the product set of WP-5310, and the annotation proof for the class heads in its arms; see B.3 |
| `port:773` | `#if GTEST_HAVE_ATTRIBUTE_(warn_unused_result)` around two definitions of `GTEST_MUST_USE_RESULT_`, first mentioned in `gtest.h` | A5, `Known{warn_unused_result}`: the attribute name is an ordinary identifier in the `#if` operand and in the list | A5 as it is. Not an alias |
| `port:2303` | `#if !defined(GTEST_EXCLUSIVE_LOCK_REQUIRED_)` around two empty function-like annotations, first mentioned in `gmock-spec-builders.h` | A5, `Known{GTEST_EXCLUSIVE_LOCK_REQUIRED_}` | A5 as it is. Not an alias; reached only through gmock |
| `gtest-death-test.h:54` | `GTEST_API_ bool InDeathTestChild();`, `class GTEST_API_ ExitedWithCode` | A5, `Unknown(MacroAlias)` | annotation proof (X1): `Known{GTEST_API_, visibility}` |
| `gtest-death-test.h:206` | `class GTEST_API_ KilledBySignal` | same | same |
| `gtest-death-test-internal.h:60` | `class GTEST_API_ DeathTest`, `GTEST_API_ bool ExitedUnsuccessfully(int)` | same | same |
| `gtest-matchers.h:539` | `class GTEST_API_ Matcher<const internal::StringView&>` | same | same |
| `gtest.h:1546` | `GTEST_API_ AssertionResult IsSubstring(...)`, declaration position only | same | annotation proof, no extension |
| `port:2233` (R2) | `#ifdef GTEST_HAS_ABSL` around the `GTEST_DECLARE_*` and `GTEST_DEFINE_*` families | forwarded paste and skipped definitions, the case of §1 | X4 and X5 |
| `port:708` | `#ifdef __INTEL_COMPILER` around two definitions of `GTEST_AMBIGUOUS_ELSE_BLOCKER_`: empty, and `switch (0) case 0: default:` | witness of a mention; see B.4 | X4-L with A7 |

### B.3 `gtest-port.h:1195`

The chain at line 1195 carries two hazards. The first is its own: the annotation at the class
head in the skipped arm. The second belongs to the chain that encloses it and is reported here
only because this is the first nested chain with a hazard. Measured on a unit that includes
`gtest-port.h` and cuts:

| state of the header | chain at `:1195` | enclosing chain |
| --- | --- | --- |
| unmodified | A5 `Unknown(MacroAlias)` | R2, blocking, reported at `:1195` |
| `GTEST_API_` deleted from the `AutoHandle` head | no hazard | R2, blocking, reported at `:1227` |
| attribute spelled at the `AutoHandle` head | A5 `Known{visibility}` | R2, blocking, reported at `:1195` |
| annotation proof written out | A5 `Known{GTEST_API_, visibility}` | R2, blocking, reported at `:1195` |
| A7 written out | A5 `Unknown(MacroAlias)` | A5 `Unknown(MacroAlias)` |
| both written out | A5 `Known{GTEST_API_, visibility}` | A5 `Known{GTEST_API_, GTEST_CHECK_, GTEST_LOG_, visibility}` |

So deleting the annotation does not remove the R2. It moves the report to the next nested chain
(`class GTEST_API_ Notification` at `:1227`, an opener of WP-5310 A.2). X1 alone gives the
nested hazard a `Known` set and leaves the R2 in place. The R2 goes when A7 closes the
`GTEST_##severity` paste, and the hazard that remains is then an A5 hazard whose set is `Known`
once the annotation proof covers every class head in the region. Both rules are needed, and
neither is new: the paste is the one behind the openers at `:1274` and `:1356`.

### B.4 `gtest-port.h:708`

`GTEST_AMBIGUOUS_ELSE_BLOCKER_` is Unstable, with two lists that have no brace, no scope
keyword and no paste. It is head-neutral, and a mention of an assertion macro that reads it
raises nothing: `EXPECT_EQ`, `EXPECT_TRUE`, `ASSERT_*`, `EXPECT_PRED*`, `FAIL`, with a message,
with a lambda as argument, under `if`/`else`, and inside a conditional arm of the test file
all certify once the header openers are cleared. An argument with a comma inside braces
(`EXPECT_EQ(x, (P{1, 2}))`, Rule B2) is reported at line 708 too; A6 waives that today, with the
`#ifdef __INTEL_COMPILER` arm in the receipt.

The chain is reported for the assertion macros that also declare a label:

```cpp
#define GTEST_TEST_NO_FATAL_FAILURE_(statement, fail)               \
  GTEST_AMBIGUOUS_ELSE_BLOCKER_                                     \
  if (::testing::internal::AlwaysTrue()) {                          \
    ...                                                             \
      goto GTEST_CONCAT_TOKEN_(gtest_label_testnofatal_, __LINE__); \
  } else                                                            \
    GTEST_CONCAT_TOKEN_(gtest_label_testnofatal_, __LINE__) : fail(...)
```

The open paste makes the mention unprovable, and the report lands on line 708 because the
blocker is the first Unstable name in the closure. The same holds for `EXPECT_THROW`,
`EXPECT_NO_THROW` and `EXPECT_ANY_THROW`. The other users of the label paste are reported
elsewhere: `EXPECT_DEATH` and `EXPECT_EXIT` at `gtest-death-test.h:54`, the chain that makes
them Unstable (`EXPECT_DEBUG_DEATH` at `:262`, the `_IF_SUPPORTED` forms at `:331`), and
`SCOPED_TRACE` at the mention itself.

With the paste written out (`GTEST_CONCAT_TOKEN_IMPL_(foo, bar)` giving `foo`), every one of
these certifies and no hazard at line 708 is left, waived or not. So the rule is X4-L (§2.4),
with the label in the A7 receipt, one product per line of the mention. A rule about the blocker
itself would clear nothing. `EXPECT_DEBUG_DEATH` and the `_IF_SUPPORTED` forms certify with an
`Unknown(MacroAlias)` A5 set, because one of their definitions is an alias of another assertion
macro; that is open question 5 of §9, not a paste question.

### B.5 What a cut needs

| the unit has read, before the cut | rules | measured with them written out |
| --- | --- | --- |
| `gtest.h` up to the custom printers header that `gtest-printers.h` includes at its end | A7, annotation proof | certifies, A5 `Known{GTEST_API_, GTEST_CHECK_, GTEST_INTERNAL_DEPRECATED, GTEST_LOG_, visibility}`, no A6 receipt; same with the flags above and at `-fclang-compat=22` |
| all of `gtest.h` | plus X4, X5, X6 | certifies, as in §1 |
| a body with a label-declaring assertion | plus X4-L | certifies |
| `gmock.h` | plus the families of §4 | certifies, as in §1 |

The first row is the text a header sees that the bundled googletest itself includes: `gtest.h`,
`gtest-death-test.h`, `gtest-death-test-internal.h` and `gtest-matchers.h` each up to its next
include, and all of `gtest-internal.h`, `gtest-port.h` and `gtest-printers.h`. Of the ten
openers, only the two at `port:1195` are raised by that text, and the rules of that row clear
both. The others are raised later: by an arm or a mention in the rest of `gtest.h` and its
headers, in gmock, or in a test body.
