# The literal table and the masks: token classes (WP-6897)

Head read: `ext/wp-6897` at 3095b856b1f2, by reading only. Nothing was built or
run: every verdict below that is not quoted from an `expect` file is
**predicted**.

## 0. The ruling in short

The three false verdicts found so far are one missing invariant, and it is not the one the
fixes aimed at. The fixes asked "which tokens are whole?". The invariant is:

> **A token goes to `position` only if every byte of it is a function of one
> place value, and the core holds which function.** Then two rows with equal
> cores apply the same function, and a difference in `position` can only be
> a difference of the place.

The head breaks it in two ways. (a) `whole` is computed from a count of
operands that each caller chooses (`ops.len() == 1`,
`preprocessor.rs:1465`), so a caller that leaves an operand out (the prefix
skip, `expand.rs:1082`) makes a mixed token whole: the pasted-prefix case. (b) The core marker
holds the builtin only (`Site::Macro(b)`, `masks.rs:85`), not how the token
was derived from it, so two different derivations of one place have equal
cores. (b) is open on the head beyond the pasted-prefix case (all predicted, table mode):
`__FILE__` -> `S(__FILE__)`, `S(__LINE__)` -> `S(S(__LINE__))`,
`S(__FILE__)` -> `S(W(__FILE__))` and the adjacent-places case's `__FILE__` -> `__FILE__ __FILE__`
each read `equal in core: position`. A local fix for the pasted-prefix case (ask
for a string result before skipping the prefix) closes none of these four.

The rule (section 2): the preprocessor gives every token it makes a
**class** through three total functions; `position` needs class `Place`,
which four listed arms make and no arm makes from two inputs; the class has
a **shape** that goes into the core marker; and in table mode a token
without a record is core (no fallback to "spelled in the scratch space").

## 1. The model as it is

- **Data:** `kiln_pp::BuiltinToken { first, whole, all: u16 }`
  (`builtin.rs:57`) in `Preprocessor::builtin_lits`, a map keyed by the macro
  location of a made token. The parser copies it per literal token into
  `Ast::builtin_literals` (`TokenBuiltins { all, whole }`, `parser.rs:941`).
- **Set** in `expand_builtin` (`expand.rs:1820`, `whole = true`), `paste`
  (`:1171`) and `stringify` (`:1261`), the last two through
  `inherit_builtin_literal(made, ops)`: an entry only when an operand has
  one; `whole` = one operand listed and it is whole.
- **Propagated** by lookup: `builtin_token_of` (`preprocessor.rs:1429`) walks
  `immediate_spelling_loc` to the first entry, so an argument relocated for a
  parameter finds the entry of the token it is. **Dropped** nowhere: a token
  whose chain passes no entry has none.
- **Read** (`masks.rs:202-226`): a counter/clock/target bit -> core; `whole`
  with a place -> `position`; any other entry -> `spelled_text`; no entry but
  spelled in the scratch space -> `spelled_text` (plain mode's rule, also the
  fallback in table mode); else core. Strings: a run per token, adjacent runs
  of one site merged (`:261`), the pieces decoded again and compared with the
  stored string (`:266`, fails to core).

Table. Columns: what the head records / where the head routes it (table
mode) / what the rule of section 2 says. "none" = no entry. `P(b,shape)`,
`Text`, `Core` are the classes of section 2.

| # | operation, operand | head: record | head: route | rule: record -> route |
|---|---|---|---|---|
| 1 | `__LINE__` `__FILE__` `__FILE_NAME__` `__BASE_FILE__` `__INCLUDE_LEVEL__` | b, whole | position | `P(b,Raw)` -> position |
| 2 | `__COUNTER__` `__DATE__` `__TIME__` `__TIMESTAMP__` `__FLT_EVAL_METHOD__` | b, whole | core | `Core` -> core |
| 3 | a feature query used as a literal (`__has_include(...)`, ...) | none | spelled_text (scratch) | none -> core |
| 4 | tokens lexed from `_Pragma("...")` | none | spelled_text if a literal node of a row | none -> core |
| 5 | replacement-list token of an object-like or function-like macro | none | core | same |
| 6 | argument substituted for a parameter (pre-expanded or raw) | found through the chain | as the token it is | same; the chain follows argument relocations only |
| 7 | `#` of one token that is row 1 | b, whole | position, **same marker as row 1** | `P(b,Str)` -> position, shape in the marker |
| 8 | `#` of one token that is row 7 | b, whole | position, same marker | `Text` -> spelled_text |
| 9 | `#` of one token that is row 16 | b, whole | position, same marker | `Text` -> spelled_text |
| 10 | `#` of one pasted identifier that holds a place (the pasted-prefix case: `L100`) | b, whole if the left operand was spelled like a prefix | position | `Text` -> spelled_text |
| 11 | `#` of written tokens only | none | spelled_text (scratch) | `Text` -> spelled_text |
| 12 | `#` of several tokens, a place among them | b, not whole | spelled_text | `Text` -> spelled_text |
| 13 | `#` of tokens with a row 2 result among them, at any depth | bits | core | `Core` -> core |
| 14 | `#__VA_OPT__(...)` | as rows 7 to 13, after the inner pastes | same | same (it calls the same two functions) |
| 15 | `##`: identifier + identifier, punctuator + punctuator, written | none | not a literal | same |
| 16 | `##`: prefix `L` `u` `U` `u8` + string/char literal that is row 1 or 7 | rhs entry, whole kept | position | `P(b,PrefixRaw)` / `P(b,PrefixStr)` -> position; the prefix is in the core (2.4) |
| 17 | `##`: prefix + `#`-made string (`L ## #x`) | none or bits | spelled_text | `Text` -> spelled_text |
| 18 | `##`: prefix + written string (`C(u8, "abc")`) | none | spelled_text (scratch) | none -> core |
| 19 | `##`: identifier spelled like a prefix + pp-number that is row 1 (`L ## 100`) | b, **whole** | identifier; whole reaches `#` (row 10) | `Core` with the bits; an identifier is never a site |
| 20 | `##`: any identifier + place number (`x ## 100`) | b, not whole | identifier | `Core` with the bits |
| 21 | `##`: number + number, written (`4 ## 2`) | none | spelled_text (pinned by `x-mask-detail`) | none -> core |
| 22 | `##`: number + place, place + number, place + place, `0x` + place | b, not whole | spelled_text | `Core` -> core |
| 23 | `##`: place or string + suffix (`100 ## u`, `100 ## _km`, `"f" ## _s`) | b, not whole | spelled_text, or the unit's answer for a user-defined literal | `Core` -> core |
| 24 | `##` with an empty operand (placemarker); `, ## __VA_ARGS__` | no paste happens | the other operand as it is | same |
| 25 | `##` that makes a builtin's name (`__LI ## NE__`) | row 1 when rescanned | position | same |
| 26 | invalid `##` (the left token survives at a new location) | bits, not whole | spelled_text | `Core` or none; unit has an error |
| 27 | `__VA_OPT__(...)` not stringized | tokens pass | as they are | same |
| 28 | `#line` | changes what rows 1 give | position | same: it is how the place is defined |
| 29 | `#if`, `#include` of a macro-made header name | no literal node | which code exists: core | same |
| 30 | adjacent string literal tokens ([lex.string]) | per token | per token; **same-site runs merge, places too** (the adjacent-places case) | per token; a `Place` token is always a run of its own |
| 31 | raw string, written | none | core | same |
| 32 | `__func__`-likes; `__builtin_FILE()` and the like | not the table (`PredefinedExpr`, `StringMaker`, `SourceLocExpr`) | name_text / position | unchanged, not this unit's subject |
| 33 | a literal from a precompiled header or a module image | none (the table is not carried) | spelled_text if scratch | none -> core |

`#@` (a character from an argument) is not reachable: `VaOpt::charify` is
never set (`expand.rs:836`), so no character literal is ever made from a
place except by row 16 on a written character.

## 2. The rule

### 2.1 Classes and the three constructors

A record exists only for a token the preprocessor made, only in table mode.

```
enum TokenClass { Place(CoordinateBuiltinKind, Shape), Text, Core }
enum Shape { Raw, Str, PrefixRaw, PrefixStr }
struct BuiltinToken { all: u16, first: Option<Builtin>, class: TokenClass }   // fields private
```

`all` and `first` stay what they are (spec/ast.md 22, `literal_builtin`).
`class` replaces `whole`. Exactly three functions build a `BuiltinToken`,
all in `kiln_pp/src/builtin.rs`, all total, none with a `_` arm over
classes:

```
fn of_builtin(b: Builtin) -> Option<Self>
    match b.position_class() {              // the existing exhaustive match, no second list
        Coordinate(k) => Place(k, Raw),
        Stateful(_)   => Core,
        Constant      => if b == FltEvalMethod { Core } else { return None },
    }

fn stringized(ops: &[Option<Self>]) -> Self        // ALWAYS a record
    if any op holds a counter/clock/target bit      => Core
    else match ops { [Some(Place(k, Raw))] => Place(k, Str), _ => Text }

fn pasted(lhs: Option<Self>, rhs: Option<Self>, prefix_on_literal: bool) -> Option<Self>
    match (prefix_on_literal, lhs, rhs) {
        (true, None, Some(Place(k, Raw))) => Place(k, PrefixRaw),
        (true, None, Some(Place(k, Str))) => Place(k, PrefixStr),
        (true, None, Some(Text))          => Text,
        (_, None, None)                   => return None,
        (_, l, r)                         => Core,          // bits = l | r
    }
```

`prefix_on_literal` is computed by `paste` from all three tokens of one
step: the left one is an identifier spelled `L`/`u`/`U`/`u8`, the right one
is `StringLit(Ordinary)` or `CharLit(Ordinary)` without a ud-suffix, and the
result lexed as a string or character literal of another encoding. `paste`
folds `pasted` over its loop (one accumulator, one call per `##`), so a
chain `L ## s ## _x` is `Core`.

`Core` as a class means "as a literal this token is core"; a later `#` looks
at the bits, so `#` of `x100` is `Text` and `#` of `x ## __COUNTER__` is
`Core`.

### 2.2 Why it fails closed

- `Place` is on the right side of four arms: from a coordinate builtin
  alone, from exactly one `Place(_, Raw)` under `#`, and two that keep it
  under a written prefix. No arm makes `Place` from two inputs.
- A path that is not one of the three calls leaves no record, and no record
  is core (2.3): a new or forgotten path costs a `different`, never a
  `position` and never a `spelled_text`.
- The lookup hands no record to a token it was not made for:
  `builtin_token_of` follows a hop only when the entry is
  `ExpansionKind::MacroArg` (today any macro entry; the one other entry over
  a macro spelling is the survivor of an invalid paste, row 26).
- `shape` is closed and the core marker holds `(k, shape)`: section 0.

### 2.3 What the digest does (table mode)

```
fn token(&self, loc, kind_of_node) -> Option<Site>
    let Some(t) = self.ast.builtin_literals.token(loc) else { return None };   // no in_scratch here
    match t.class() {
        Place(k, shape) if fits(kind_of_node, k, shape) => Some(Site::Place(k, shape)),
        Place(..) | Core => None,
        Text if string or character token => Some(Site::Spelled),
        Text => None,
    }
```

`fits`: `Raw` of `Line`/`IncludeLevel` only on an `IntegerLiteral`; every
other shape only on a string token. Plain mode keeps `in_scratch ->
Spelled`, untouched. `Site::marker` for `Place`: kind 6, detail = builtin
and shape. In `Sites::runs` a `Place` token never joins the run before it;
written and `Core` tokens merge as text (how written text is split stays
spelling); `Text` tokens may merge as today.

### 2.4 The decisions asked for

- **The stringized form of a pure place is `position`.** `"100"` from
  `S(__LINE__)` is a function of the line alone, and `__FILE__ ":"
  S(__LINE__)` is the commonest use of both macros; as `spelled_text` every
  moved assertion would be listed. It is safe only with the shape in the
  marker (rows 7 to 9). A second `#` is `Text`.
- **A token `#` made from anything else is `spelled_text`**, also with a
  place among several operands (`"at 17"`). That is what the component
  means: the characters `#` spelled. A changed operand is a `spelled_text`
  difference by definition, and the client lists it.
- **A token `##` made is core**, with the one prefix exception. New against
  the head (rows 18, 21 to 23) and against 8d's "`117` ... is
  `spelled_text`". `spelled_text` is accepted in one step, and a pasted
  token is a number, a suffix or a name the program computes with: `4 ## 2`
  -> `4 ## 3` is a changed value, not printed text. The cost is a
  `different` for a moved `1 ## __LINE__`, rare as a literal.
- **An identifier or punctuator made by `##` is never a site.** Its record
  only carries the bits to a later `#`; what it names is core by its key.
- **The prefix** is never content of a record. It is in the core three
  times: the encoding byte and the element type that `Walker::runs` writes
  for every masked string (`masks.rs:532-535`), the node's type for a
  character literal, and the shape. `L"..."` -> `u"..."` differs in the core
  whatever the content. Toward a later `#` a prefixed token is not pure.

### 2.5 Plain mode

Unchanged by this ruling. Outside this unit: plain
mode reads `spelled_text` for `4 ## 2` -> `4 ## 3` and (predicted) for
`C(u8, "abc")` -> `C(u8, "abd")`, because it cannot tell `#` from `##`; a
client without the table accepts those in its listed step.

## 3. Where it is enforced: both, with different jobs

The preprocessor computes the class: only there the operand kinds and their
number are known when a token is made. The digest cannot repair a wrong
class; its job is to refuse (exhaustive match, no fallback, `fits`).

Change:
- `kiln_pp/src/builtin.rs`: `BuiltinToken` as in 2.1; `result` becomes
  `of_builtin`; add `stringized`, `pasted`.
- `kiln_pp/src/expand.rs`: `paste` folds `pasted` per step and decides
  `prefix_on_literal`; `stringify` records always (when the token got a
  scratch location).
- `kiln_pp/src/preprocessor.rs`: `builtin_token_of` stops at a hop that is
  not `MacroArg`; one `record_made(loc, Option<BuiltinToken>)`.
- `kiln_ast/src/builtin_literals.rs`: `TokenBuiltins { all, class }`, with
  `TokenClass`/`Shape` mirrored; `parser.rs::note_builtin_literal` maps them
  by an exhaustive match and enters the old `map` only when `first` is some.
- `kiln_sema/src/outcome/masks.rs`: `Site::Macro(b)` -> `Site::Place(k,
  shape)`; `Sites::token` and `Sites::runs` as 2.3; `Walker::literal` passes
  the node kind.

Deleted: `BuiltinToken::whole`, `BuiltinToken::with`,
`TokenBuiltins::is_whole`, `inherit_builtin_literal` and its
`ops.len() == 1`, the `marks` vector of `paste` with the prefix skip at
`expand.rs:1082`, `is_encoding_prefix` as a test of the left operand alone,
the scratch fallback of `Sites::token` in table mode, the merge of adjacent
place runs. (Not taken: the class in the token's flags. It costs every token
in the mode without the table, and "no record is core" already fails safe.)

## 4. Consumers beyond strings

- **Numbers.** A number is `position` only as an `IntegerLiteral` whose one
  token is `P(Line|IncludeLevel, Raw)`; its type is in the header. What is
  *computed* from it is written from the computed value, never through the
  literal: an array bound and a template argument are in the type or the
  key, a `case` label and any other `ConstantExpr` write their value
  (`expr.rs:315`, predicted), a `constexpr` variable holds a plain integer
  (`x-line-constant`). So `int a[__LINE__]`, `X<__LINE__>`, `case __LINE__:`
  read `different` when the line moves: a cost, and correct, the type or
  value changed. `#if __LINE__ > n` chooses code and makes no literal.
- **`__LINE__ ## u`, `1 ## __LINE__`, `0x ## __LINE__`, `__COUNTER__` in
  any paste**: `Core`. **Character literals:** none is made from a place;
  `L ## 'a'` on a written character has no record: core.
- **User-defined literals.** Their token is always pasted: `Core`. Whatever
  location the nodes for the operator's arguments carry (section 8), with
  `Core` and `fits` they cannot be a site.
- **the element-type case, the element type.** `Walker::runs` stays the one closed place that
  writes the encoding and the element type of every masked string, from the
  literal node's own type. It is right as written; missing is the pair that
  kills the mutant (pair 36). Do not move this to the initialized entity:
  the list of initializer contexts is open.
- **the bound case, the bound.** Rule: *the bound is left out only where the literal
  decays to a pointer (or is the pointee of a stored pointer); everywhere
  else it is written, always.* Under the conversion the bound is the
  string's own length by construction. This removes the test "differs from
  the own length" (`masks.rs:537`), whose answer flips when the place text
  changes length (pair 38: `different` for a mere rename), and a context
  nobody thought of writes the bound. Sketch: `Walker::wrapper`, on an
  array-to-pointer `ImplicitCastExpr` whose operand (through parentheses,
  `__extension__`) is a string literal or a `PredefinedExpr`, notes that
  operand's `ExprId`; `masked_string` leaves the bound out only for a noted
  one; `pointee_string` keeps today's test. The other direction (pair 37,
  predicted on the head): a member `char a[9]` initialized by `__FILE__`
  that becomes `char a[10]` with a file name one longer reads `equal in
  core: position` for the constructor.

## 5. Attack pairs

Prelude of every pair, `-std=c++20`, identity map, each function after its
own `#line 100 "unit.cpp"` unless "moved" (then `#line 9` before):

```
#define S2(x) #x
#define S(x) S2(x)
#define C2(a, b) a##b
#define C(a, b) C2(a, b)
#define ID(x) x
#define W2(x) L##x
#define W(x) W2(x)
#define V2(...) #__VA_OPT__(L ## __VA_ARGS__)
#define V(...) V2(__VA_ARGS__)
#define Q(...) #__VA_OPT__(__VA_ARGS__)
```

T = verdict with the table under the rule; "head:" = the head's table
verdict where it differs (predicted); **P=** = the plain verdict must stay
what the head gives (named where I can predict it).

| # | before -> after (the returned expression) | T | notes |
|---|---|---|---|
| 1 | `S(C(L, __LINE__))` -> `S(C(U, __LINE__))` | spelled_text | the pasted-prefix case; head: position. **P=** spelled_text |
| 2 | `S(__LINE__)` -> `S(C(L, __LINE__))` | different | the pasted-prefix case; head: position. **P=** spelled_text |
| 3 | `S(C(u8, __INCLUDE_LEVEL__))` -> `S(C(u, __INCLUDE_LEVEL__))` | spelled_text | head: position |
| 4 | `V(__LINE__)` -> the same with `U ##` in `V2` | spelled_text | the pasted-prefix case through `#__VA_OPT__`; head: position |
| 5 | `__FILE__` -> `S(__FILE__)` | different | row 7; head: position. **P=** spelled_text |
| 6 | `S(__LINE__)` -> `S(S(__LINE__))` | different | row 8; head: position |
| 7 | `S(__FILE__)` -> `S(W(__FILE__))` | different | row 9; head: position; survives the local fix of row 10 |
| 8 | `__FILE__` -> `__FILE__ __FILE__` | different | the adjacent-places case; head: position. **P=** spelled_text |
| 9 | `S(__LINE__) S(__LINE__)` -> `S(__LINE__)` | different | row 30 |
| 10 | `S(S(__LINE__))`, moved | spelled_text | `text_twice`: its `table` line changes from position |
| 11 | `W(__FILE__)`, the file renamed | position | `wide`. **P=** spelled_text |
| 12 | `W(__FILE__)` -> `C(u, __FILE__)` | different | the prefix is core. **P=** different |
| 13 | `W(S(__LINE__))`, moved | position | `PrefixStr` |
| 14 | `C(L, S2(alpha))` -> `C(L, S2(beta))` | spelled_text | row 17. **P=** |
| 15 | `C(u8, "abc")` -> `C(u8, "abd")` | different | row 18; head: spelled_text. **P=** spelled_text |
| 16 | `C(4, 2)` -> `C(4, 3)` | different | row 21; `x-mask-detail` `value`: its line splits into `plain equal-in-core ... spelled_text`, `table different` |
| 17 | `C(1, __LINE__)` -> `C(2, __LINE__)` | different | row 22; `pasted`: `table different`. **P=** spelled_text |
| 18 | `C(1, __LINE__)`, moved | different | the cost of "pasted is core" |
| 19 | `C(__LINE__, __LINE__)`, moved; `C(0x, __LINE__)`, moved | different | no `Place` from two inputs |
| 20 | `C(__LINE__, u)` -> `C(__LINE__, ul)` | different | **P=** different (type in the header) |
| 21 | `C(, __LINE__)`, moved | position | `pasted_alone`. **P=** spelled_text |
| 22 | `C(__LI, NE__)`, moved | position | row 25 |
| 23 | `int x100 = 1, y100 = 2; return C(x, __LINE__);` -> `C(y, __LINE__)` (the names fitted to the line) | different | an identifier is an entity. **P=** |
| 24 | `C(__LINE__, _km)` with `operator""_km(unsigned long long)`, moved | different or unknown | never position |
| 25 | `C(__FILE__, _s)` with `operator""_s(const char*, unsigned long)`, file renamed | different or unknown | never position; the length argument too |
| 26 | `S(alpha __LINE__)` -> `S(beta __LINE__)`; and moved only | spelled_text | `beside`. **P=** |
| 27 | `S(__LINE__ __COUNTER__)`, counter shifted | different | `with_counter` |
| 28 | `S(alpha __TIMESTAMP__)` -> `S(beta __TIMESTAMP__)`; same with `__FLT_EVAL_METHOD__` | different | the clock-and-target case; treating either as a place gives spelled_text. **P=** spelled_text |
| 29 | `int f() { return __FLT_EVAL_METHOD__; }` -> `return 0;` | equal | the clock-and-target case, the whole form; a place gives different. Needs the value 0 on the test hosts: measure. P: different |
| 30 | `__FILE__ ": " S2(c)` -> `S2(d)`; file renamed; both | spelled_text; position; both | `note`, `moved` |
| 31 | `ID(__FILE__ ":" S(__LINE__))` -> the same without `ID`; `#define HERE __FILE__` `HERE` -> `ID(ID(__FILE__))` | equal | two paths, one token. **P=** equal |
| 32 | `#define D(x) x x` `D(__FILE__)` -> `__FILE__ __FILE__`; -> `__FILE__` | equal; different | an argument used twice |
| 33 | `#define PRE "at " __FILE__` `return PRE ":" S(__LINE__);`, `"at "` -> `"in "` | different | concatenation across a macro. **P=** different |
| 34 | `R"(at )" __FILE__` -> `R"(in )" __FILE__`; `L"" __FILE__` -> `u"" __FILE__` | different | **P=** different |
| 35 | `Q(__LINE__)`, moved; `Q(__LINE__, a)` -> `Q(__LINE__, b)`; `#define G(f, ...) v(f, ## __VA_ARGS__)` `G("x", __LINE__)`, moved | position; spelled_text; position | `#__VA_OPT__` of one place, of more; row 24 |
| 36 | `struct A { unsigned char a[16]; A(); }; A::A() : a(__FILE__) {}` -> `signed char` | different (`A::A`) | the element-type case |
| 37 | `struct A { char a[9]; A(); }; A::A() : a(__FILE__) {}` -> `char a[10]` and `"unit2.cpp"` | different | the bound case's rule; head: position (predicted) |
| 38 | `char a[9] = __FILE__; return a[0];`, the file renamed from `unit.cpp` to `u.cpp` | position | the bound case; head: different (the bound appears on one side only, predicted) |
| 39 | `int a[__LINE__]; return sizeof a;`, moved; `switch (v) { case __LINE__: return 1; }`, moved | different | section 4; the second predicted |
| 40 | `return __has_include(<cstddef>);` -> a header that does not exist; `#line 100 "a.cpp"` -> `"b.cpp"` before `return __FILE__;` | different; position | row 3 (head: spelled_text, predicted; drop it if the form is refused outside `#if`); row 28 |

Open on a head with only the local fix of the pasted-prefix case: 5, 6, 7,
8, then 37 and 15.

## 6. Tests and mutants

1. **The class functions, in `kiln_pp`** (unit test beside them): every
   `Builtin` for `of_builtin` (kills "a clock or the target as a place",
   the clock-and-target case, at the source), every pair of `Option<class>` x `prefix_on_literal`
   for `pasted`, operand lists of length 0, 1, 2 for `stringized`. The
   assertion is the closure: *`Place` only for the four listed inputs.*
2. **The generated pair, in `outcome_pairs.rs`** (pins the rule, not the
   repros). Every expression of depth <= 3 over the atoms `__LINE__ __FILE__
   __INCLUDE_LEVEL__ __COUNTER__ a 1 "x" L u8` and the empty argument, with
   `S S2 C C2 ID W Q` and juxtaposition, in a `return` or a call `v(...)`;
   one function each, all in one unit, each after the same `#line 100
   "unit.cpp"`. "After" changes every written atom (`a`->`b`, `1`->`2`,
   `"x"`->`"y"`, `L`->`U`, `u8`->`u`); what does not compile on both sides
   is dropped. **The place is the same on both sides, so no row may name
   `position`**, in either mode, and a row whose written atom survives into
   the tokens is not `equal`. A second "after" changes only the `#line`:
   there no row whose tokens changed is `equal`. Two front-end runs a mode.
3. **Named pairs** of section 5 into `x-table-token` / `x-table-pieces` or
   a new `x-table-shape`: at least 1, 2, 4 to 8, 12, 15 to 17, 28, 29, 36.
4. **Mutants that must be shown killed** (by the pair named): `stringized`
   accepts `Place(_, Str)` (6) or a list of two (26); `pasted`'s prefix arm
   without the result-kind test (1) or returning `Raw` for `PrefixRaw` (7);
   the marker without the shape (5); place runs merged (8); the scratch
   fallback back in table mode (15, 16); `Timestamp` / `FltEvalMethod` /
   `Counter` as `Place` (28, 29, `x-counter`); the element type not written
   (36); the bound left out outside a decay (37). No known program reaches
   three guards: the `MacroArg`-only chain, `fits`, and `lhs == None` in the
   prefix arm. The PR text says so; the unit test of 1 covers the last.

## 7. Steps from 3095b856b1f2

**Push 1 (the rule).** Section 3's changes (class, shape in the marker, no
fallback, no place merge, `fits`); the unit test of 6.1; the named pairs of
6.3 (the clock-and-target case's and the element-type case's among them); the three changed `expect` lines
(`text_twice`, `pasted`, `x-mask-detail` `value`); the texts below.
`TokenBuiltins` changes what the pinned tables print: re-take BOTH
`crates/kiln_driver/tests/front_end_cut_rows.digests`
(`KILN_CUT_ROWS_BLESS=1`) and `bench/entry-cost/Inputs/digests.txt`
(`KILN_ENTRY_COST_BLESS=1 cargo test -p kiln_entry_cost
the_tables_of_the_digest_inputs_are_unchanged`), and name the bytes.

**Push 2.** The generated pair of 6.2; the bound case's bound rule with pairs 37 and
38; the mutant runs of 6.4; changelog.

**Reverted** (fd96e494ef, d2fe9849e5): the `whole` flag in
both crates with its assertions, the prefix skip, the sentences "An encoding
prefix pasted to a string is no other text" (8d, spec/ast.md 22.1,
spec/pp.md) and "`117` ... is `spelled_text` as a whole". **Kept:** the
per-token table, one run per token, the bound out of the component.

**What 8d says** (kiln's rule and measured programs, no complete lists):
- With the table a token is `position` when the table records it as a
  place: the result of a place builtin itself, that result as the only
  operand of one `#`, or either with an encoding prefix pasted on. The core
  holds which builtin and which of these forms.
- A token `#` made otherwise is `spelled_text`, unless it holds a result of
  a builtin that stays in the core.
- Every other token is in the core: one `##` made, and any made token the
  table has no record of. Each place token of a string literal is a site of
  its own. `#line` sets the place.
- the bound case's bound sentence; the element type and encoding as now.
- "Measured:" the programs of section 5 that were run, with their verdicts
  in both modes, as examples.
- spec/ast.md 22.1, spec/pp.md: the class and its three constructors in
  place of "whole"; the lookup follows argument relocations only. Design
  page 4.1, 4.4: the invariant of section 0 in one sentence.

## 8. What I could not decide by reading

1. Do pairs 5, 6, 7, 8 and 37 read `equal in core: position` on the head?
   (Predicted yes. If one does not, my reading of `masked_string`'s core
   bytes is wrong somewhere; the rule stands either way.)
2. How many entries does "every `#` result has a record" add on a large
   unit (`-fkiln-memory-report`, row `builtin_literals`)? If too many:
   record a `#` result only when the parser asks; never the scratch test.
3. Which nodes and locations does sema make for the arguments of a
   user-defined literal operator (pairs 24, 25); is such a row `unknown`?
4. Does a literal lexed from `_Pragma("...")`, or a feature query in an
   expression (pair 40), reach `Walker::literal` in a function row?
5. At `-std=c++17`, is `u8"x"` stored as `StringEncoding::Utf8` with
   element `char`, so that the encoding byte alone tells it from `"x"`?
6. Is a decaying string literal always directly under the array-to-pointer
   conversion (through parentheses, `__extension__`), and has the literal
   the array's type in a member initializer, an aggregate, `new[]` and a
   compound literal alike (pairs 36 to 38)?
7. Does `case __LINE__:` read `different` when moved (pair 39)?
8. Can an invalid paste be reached in a unit without an error (a mode that
   only warns)? If yes, row 26 needs a pair. And does any valid token reach
   its record only through a hop that is not `MacroArg` (pairs 21, 31, 32
   and 35 would lose `position` or `equal`)?
9. Is `__FLT_EVAL_METHOD__` 0 on both test hosts (pair 29)?
10. Which bytes of the two pinned digest files change when `class` replaces
    `whole` (expected: per marked token, on the units that have one)?
