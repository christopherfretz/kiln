# spec: kiln_parse

Status: **implemented for M2** (WP-048). Normative for `kiln_parse`.
Everything outside the M2 subset (§1.2) is diagnosed as
`"{what} is not supported yet"` and recovered from; §9 lists what is
still to be implemented.

Standard: [lex.key], [gram] (the grammar summary), [dcl], [expr], [stmt],
[namespace], [class.mem], [dcl.attr].
Reference: `clang++-19 --target=x86_64-linux-gnu -std=c++26
-fsyntax-only` for diagnostics (wording, location, notes), and
`cargo xtask clang-ast` (spec/ast-dump.md) for the AST.

## 1. Scope and entry points

### 1.1 The Parser/Sema split
The parser owns the grammar and the token stream; `kiln_sema::Sema`
(spec/sema.md) owns scopes, name lookup, declarations, types and the
typed AST. This is clang's split. The parser never builds an AST node
directly. It calls `Sema::act_on_*` and keeps only the returned ids.

The one thing the parser asks Sema during parsing is how a name
classifies. `Sema::classify_name` returns a type, namespace, value or
undeclared, which resolves the C++ declaration/expression ambiguities.

### 1.2 The M2 subset
- **Types:** fundamental types, cv, pointers, lvalue and rvalue
  references (as declarations), arrays, functions (including
  variadic), enumerations (scoped, unscoped, fixed), structs and unions
  with bit-fields, anonymous unions and structs, typedef and `using`
  aliases.
- **Declarations:**
  - functions (declarations and definitions)
  - variables (global, local, `static`, `extern`, `constexpr`, `const`)
  - `extern "C"`/`"C++"` blocks and declarations
  - namespaces (named, unnamed, `inline`, nested `A::B`)
  - qualified declarator-ids
  - exception specifications: `noexcept`, `noexcept(e)`, `throw()`
    (and `throw(type-ids)`, diagnosed)
  - `using namespace`, using-declarations, `using enum`, namespace
    aliases (WP-062)
  - `static_assert`
  - default arguments, trailing return types, `decltype(e)` and
    `decltype(auto)`, `auto` with pointer/reference declarators and
    deduced return types (WP-064)
- **Attributes:** standard and GNU attributes (§6.2).
- **Statements:** every C control-flow statement, with C++
  init-statements and condition declarations; `if constexpr`,
  `if consteval` and `if !consteval`.
- **Expressions:**
  - every built-in operator, with clang's precedence
  - calls, subscripts, `.`, `->`
  - `sizeof`, `alignof`, and `sizeof...` (diagnosed: M2 has no packs)
  - the `noexcept(e)` operator
  - C-style, functional (`T(e)`, `T()`, `T{...}`), `static_cast`,
    `reinterpret_cast`, `const_cast` and `dynamic_cast` (parsed; Sema
    reports it unsupported)
  - `throw`, `typeid`
  - braced-init-list call arguments, return values and assignment
    operands
  - GNU extensions: `x ?: y`, statement expressions `({ ... })`,
    `__builtin_offsetof`, scalar compound literals `(T){...}`
    (spec/sema.md §6.10)
  - `nullptr`, `true`, `false`, GNU `__null` (spec/sema.md §5.8)
  - string-literal concatenation
  - literals; user-defined literals are diagnosed because M2 has no
    literal operators

### 1.3 Entry points
| fn | grammar |
|---|---|
| `parse_file(sm, interner, file, diags, target, opts) -> Ast` | a whole translation unit, preprocessed with default `PpOptions` (no include paths), default `ConstexprLimits` |
| `parse_tu(sm, interner, file, diags, target, opts, limits) -> ParsedTu` | the same, with explicit constant-evaluation limits; also returns the Oven |
| `parse_preprocessed(pp, interner, diags, target, opts, limits) -> (ParsedTu, Preprocessor)` | a whole translation unit read from a configured preprocessor (the driver's path) |
| `Parser::parse_translation_unit` | translation-unit ([basic.link]/1) |
| `Parser::parse_external_declaration` | declaration ([dcl.pre]) |
| `Parser::parse_declarator` (crate) | declarator ([dcl.decl]) |
| `Parser::parse_expression` / `parse_assignment_expr` / `parse_constant_expr` / `parse_expr_prec(min)` | expression / assignment-expression / constant-expression / binary operators at precedence ≥ `min` |
| `Parser::parse_statement` | statement ([stmt.pre]) |

**Interface change (WP-055).** All three entry points take the
`Arc<Interner>` the preprocessor and the AST share. The caller creates
it before the `DiagEngine`, because the engine's lifetime is invariant
and the preprocessor borrows both. `parse_preprocessed` asserts that
`interner` is the preprocessor's interner, and returns the preprocessor
so the caller can read its state afterwards (dependencies, `#pragma
once` files).

`ParseOptions { std, keep_tokens }`:
- `std` is the lexer standard, `Cxx26` by default. The driver passes
  `-std=`.
- `keep_tokens` keeps the whole token stream in memory instead of the
  lookahead window (§2.1). It exists for measurement and tests; the
  parse is identical.
- `token_table` records the token table, `ParsedTu::token_table`
  (§2.6, WP-2825). Off by default; the parse is identical.

`ConstexprLimits { budget, backtrace_limit }` are the driver's
`-fconstexpr-*` limits (WP-054; spec/oven.md "Integration"), applied to
Sema's Oven. The default is clang's step, depth and backtrace limits and
kiln's 256 MiB memory budget.

`parse_preprocessed` builds a `Sema::for_target` with the limits, wraps
the preprocessor in a `TokenSource` (§2), parses, and returns a
`ParsedTu { ast, oven }` with the preprocessor. The Oven's statistics
feed `-fconstexpr-report`. The driver configures the preprocessor
exactly as `-E` does, calls `parse_preprocessed`, and writes the report
(§7). `parse_tu` builds a `Preprocessor` for `file` with
`PpOptions::new(opts.std)` and calls `parse_preprocessed`. `parse_file`
is `parse_tu` with the default limits, keeping only the AST; unit tests
use it. All three live in `kiln_parse`, so tests and the driver share
one path.

### 1.4 C mode (WP-1275)
`ParseOptions::c: Option<CStd>` (from the driver, spec/driver.md
"Language mode") parses a C translation unit with the C++ parser: the
grammar C shares with C++ (declarations, structs, unions, enums,
functions, statements, expressions) is parsed as C++ and checked by
`Sema` in C mode (spec/sema.md §1.0). The parser copies `c` to
`Sema::c`. What differs is the keyword table (`Keywords::for_c`, built
after the C++ table in `Parser::new`), which is clang `-x c`'s (C89
3.1.1, C99/C11/C17 6.4.1, C23 6.4.1):
- the `keywords::CXX_ONLY_KEYWORDS` (`class`, `template`, `namespace`,
  `new`, `this`, the alternative tokens `and` … `xor_eq`, the casts, …)
  are identifiers in every C mode;
- `_Bool` is a keyword (C++ has none); `restrict` from C99; `inline`
  from C99 and in gnu89; `asm` only in gnu modes;
- the `keywords::C23_KEYWORDS` (`bool`, `true`, `false`, `nullptr`,
  `alignas`, `alignof`, `constexpr`, `static_assert`, `thread_local`)
  and `typeof`/`typeof_unqual` are keywords from C23 only (`typeof` in
  every gnu mode).

`crates/kiln_parse/tests/c_keywords.rs` checks the table against the
preprocessor's `__is_identifier` answers in every C standard, which
`kiln_pp`'s `features_c` test checks against `clang-19 -x c` (spec/pp.md
"Feature queries in C").

WP-1290 completes the table:
- `_Imaginary` and `_Decimal32/64/128` are type specifiers in every
  language mode, as in clang. `_Imaginary` folds into the complex slot
  and Sema reports "imaginary types are not supported" (the type stays
  real); `_DecimalN` is "GNU decimal type extension not supported" (the
  declarator is invalid), after any complex error.
- Before the standard that has them, `_Bool`/`_Imaginary` are "is a C99
  extension", and `_Static_assert`, `_Alignas`, `_Alignof`, `_Atomic`,
  `_Thread_local`, `_Noreturn` and `_Generic` are "is a C11 extension"
  (`-pedantic`; in C++ as before).
- Only clang's `KEYALL` traits (`__is_destructible`,
  `__is_nothrow_destructible`, `__is_bitwise_cloneable`; `keywords::C_TYPE_TRAITS`)
  stay keywords in C, plus the C-only `__builtin_types_compatible_p` (an
  identifier in C++; spec/sema-templates.md §9.1). The other traits and
  the type transforms are identifiers.

**Trait keywords** (C++; WP-1505, per name exactly clang 22). A builtin
trait name followed by `(` is always the trait. Otherwise
(`keywords::TraitKw`):
- the 56 `keywords::REVERTIBLE_TRAITS` (`__is_void`, `__is_same`,
  `__is_signed`, ...) are keywords until `struct name` (clang
  `ParseClassSpecifier`; `class`/`union` do not) or, for `__is_signed`
  only, `static const bool __is_signed` (clang `ParseDeclarationSpecifiers`)
  reverts the name to an identifier for the rest of the translation unit,
  with clang's warning "keyword '__is_void' will be made available as an
  identifier for the remainder of the translation unit"
  [-Wkeyword-compat]. Library headers name class templates after the
  traits this way; `int __is_convertible;` before any such use is
  "expected member name or ';'" / "expected unqualified-id";
- every other trait (`__has_trivial_copy`, `__is_trivially_destructible`,
  `__is_layout_compatible`, `__builtin_is_implicit_lifetime`, ... ) is a
  keyword everywhere;
- `__builtin_is_structural`, `__is_invocable`, `__is_nothrow_invocable`
  and `__is_nullptr` (`keywords::NON_KEYWORD_TRAITS`), and the type transforms
  (`__remove_cv`, ...), stay identifiers unless followed by `(`.
`Parser::ident_of` is the one check (`Keywords::is_ident`). A revert is
also recorded in `Sema::reverted_traits`, which a snapshot writes, so a
translation unit continued from a PCH snapshot keeps the prefix's reverts
(`Parser::new` re-applies them), as clang keeps
`hasRevertedTokenIDToIdentifier` per identifier in its AST file (WP-1721).
clang 22's module files keep them too: after `import m;` of an interface
with `export struct __is_void {};`, `__is_void v;` declares a variable
(except as the very first token after the import, which clang lexes
before it loads the module). kiln parses an imported unit with the
importer's parser (spec/modules.md §1, §11.2), so a replayed unit's
reverts reach the importer; a unit that reverted one writes no
declaration image (spec/modules.md §11.11 "Part 2a"), so it is always
replayed. Tests:
`lex.key/trait-keywords.cpp`, `lex.key/trait-keywords-pch.cpp`.

Tests: `tests/c/lex/`, `tests/c/parse/`, `tests/c/expr/builtin-types-compatible*.c`.

### Snapshots
A translation unit can be split at a *snapshot point* (spec/sema.md §8b;
WP-1382): the end of a prefix's main file, at top level, before the
end-of-translation-unit work.

- `new_sema(interner, diags, target, opts, limits)` builds and configures
  the `Sema` every translation unit starts from; `parse_preprocessed`
  uses it, and a snapshot is restored into one.
- Entry (a), `parse_prefix(pp, interner, diags, target, opts, limits)`:
  parses to the end of the main file (`parse_top_level_declarations`),
  handles the events after the last token and the file-scope FP pragmas
  queued there, and returns `ParsedPrefix { sema, pp, ready }` without
  pending instantiations or end-of-TU checks. `ready` is `Sema`'s
  `snapshot_ready`, then the parser's: no bracket open (a prefix ending
  inside a namespace, `extern "C" {` or a class is refused: the parser
  closes the declaration context at end of file with an error, but its
  bracket depth stays open), no token replay, late-parsed members,
  pending FP pragmas or attributes, no module unit. Recording a module
  image or carried constants is refused.
- Entry (b), `continue_preprocessed(sema, pp, target, opts)`: a new
  parser over `pp` (its main file entered) continues `sema` to the end,
  end-of-TU work included, and finishes as `parse_preprocessed` does.
- No field of `Parser` is state (the table at `Parser::snapshot_ready`):
  the consumer builds a new parser over its own token source. The one
  piece of parser configuration a prefix changes, the trait keywords it
  reverted, has its written copy in `Sema::reverted_traits` ("Trait
  keywords" above; WP-1721).
- Nothing in the driver calls either entry point yet (WP-1383).

Tests: `crates/kiln_parse/tests/snap.rs`.

## 2. Token source (`tokens.rs`, `pragma.rs`)

The parser reads phase-4 tokens ([lex.phases]/1.4: macro-expanded, with
directives executed) from `kiln_pp::Preprocessor::next_item`. This is
clang's `Parser` over `Preprocessor::Lex`.

### 2.1 The lookahead window
- `TokenSource` holds the tokens from a little behind the parser's
  position to the furthest token looked at. Lookahead is by absolute
  index (`tok_at(i)`), so arbitrary-distance scans such as
  `condition_has_init_statement` and `at_constructor_declaration` work unchanged; the window grows to
  cover them.
- `bump` releases consumed tokens. The source keeps `KEEP_BEHIND` = 8
  tokens behind the position (the parser reads back at most one, for
  `prev_end`), and drops consumed tokens in batches of 256 so the cost
  is amortized.
- `ParseOptions::keep_tokens` disables release. Measured with
  `-fsyntax-only -ferror-limit=0` (release build, median of 5): the
  window and the whole buffer take the same time (`headers`: 2.40 s vs
  2.37 s; `xmacro`: 3.84 s vs 3.87 s), and the window uses 21% less
  (`headers`, 99 MB vs 125 MB) and 11% less (`xmacro`, 336 MB vs
  378 MB) peak RSS. The window is the default.
- Parsing adds no measurable time over preprocessing: `-fsyntax-only`
  runs in 2.10 s on `headers` (`-E -o /dev/null`: 2.21 s) and 3.69 s on
  `xmacro` (`-E`: 3.81 s), because `-E` spends more time formatting its
  output than the parser spends. Until templates are parsed, much of
  `headers` is skipped as unsupported, so re-measure when M3 lands.
- After a fatal error (`'x' file not found`, `-ferror-limit` reached),
  the source returns `Eof`, so parsing stops, as in clang.
- **Tentative parsing** (`tentative.rs`, WP-064) never rewinds: it is a
  side-effect-free scanner over absolute token indices (clang's
  `ParseTentative.cpp` without `TentativeParsingAction`). It classifies
  names through Sema lookup but consumes, diagnoses and declares
  nothing; identifiers its own declarators would declare are tracked
  locally (clang's `TentativelyDeclaredIdentifiers`). A scan grows the
  window to the furthest token it reads, which `KEEP_BEHIND` does not
  bound because nothing behind the position is read. Entry points:
  - `is_cxx_declaration_statement(allow_for_range)` ([stmt.ambig]),
  - `is_cxx_condition_declaration()` (conditions),
  - `is_cxx_type_id(ctx)` / `is_cxx_type_id_at(i, ctx) -> (bool, bool)`
    ([dcl.ambig.res]/2; the second flag says the decision was
    ambiguous), with `TypeIdContext` as clang's
    `TentativeCXXTypeIdContext`,
  - `is_cxx_function_declarator(name) -> (bool, bool)`
    ([dcl.ambig.res]/1; the ambiguity flag feeds `-Wvexing-parse`).
  Inside the parentheses of an abstract declarator, `(` followed by a
  decl-specifier keyword or a type name starts a parameter list, not a
  grouping paren ([dcl.ambig.res]/3; clang's `isDeclarationSpecifier`).
  Both the scanner (`is_decl_specifier_start`) and the declarator parser
  (`is_param_list_start`) ask `Parser::names_type_at`. That counts a class
  template's injected-class-name used in its own scope without `<` as a
  type name ([temp.local]/1), so `void(CT)`, `void(CT, const CT &)` and
  `void (*)(CT)` are function types in a template argument, parameter,
  alias, `sizeof` or `decltype`. In a template argument the type-id
  reading then wins ([temp.arg.general]/2). `int(x)`, with `x` a variable,
  stays a functional cast (WP-554;
  `tests/conformance/temp.arg/type-id-injected-class-name-*.cpp`).
  The injected-class-name of a base class template specialization, found
  through a derived class (`B`, `D::B`, `typename D::B` for
  `struct D : B<int>`), names `B<int>` in a decl-specifier or a qualified
  type when no `<` follows ([temp.local]/1-2, [class.qual]/2;
  `Sema::inherited_injected_class`, WP-686). As a nested-name-specifier
  component (`D::B::m`, also `W::Base::m` through a dependent base)
  it names the base, so `D::B::m` is the base's member (WP-714;
  `temp.local/p2-base-injected-name-nested-name-specifier-run.cpp`). An
  unqualified lookup that finds the injected-class-names of several
  specializations of one class template through different bases names
  that template when `<` follows, and is ambiguous otherwise (clang's
  "found in multiple base classes of different types"; [temp.local]/4,
  `Sema::ambiguous_injected_class`, WP-726;
  `temp.local/p4-injected-names-same-template.cpp`).
  Dependent qualified names follow clang's `isCXXDeclarationSpecifier`
  (WP-291). A dependent `N::m` that the scan cannot classify is a
  decl-specifier when an identifier or another decl-specifier follows it
  (`T::m const a`, `T::m b, c`: a declaration with a missing
  `typename`). Otherwise, inside `is_cxx_function_declarator`'s
  parameter clause only, it is ambiguous with clang's `InvalidAsDeclSpec`
  flag set (`param_decl_specifier`). A `)` then ends the function
  declarator only if `&`, `&&`, `[`, `{`, `=`, `->`, a cv-qualifier,
  `restrict`, `throw`, `noexcept`, `try` or a virt-specifier follows.
  Otherwise the declarator is a variable with a parenthesized
  initializer, so `void g(X<T>::m);` and `int g(X<T>::m);` are variables.
  A qualifier `X<args>::` is a dependent template-id (`template_args_dependent`,
  scanned in `scan_name_qual_at`) when `X` is a class template, an
  argument names a template parameter or a dependent entity, and `X` cannot
  name the current instantiation. Then `X<T>::m` is never classified as the
  primary template's member type. At statement or condition start such a
  name (`dependent_template_id_name`) begins an expression whatever
  follows, as in clang, so `X<T>::m d, e;` is an expression statement.
  `tests/conformance/dcl.ambig.res/dependent-qualified-param-or-init.cpp`
  covers this.
  An undeclared unqualified name in that parameter clause, not followed
  by `(`, `::` or `<` and not declared earlier in the scanned
  declaration, is ambiguous without the flag (clang's `ANK_Unresolved`),
  so `void a(u1);` and `int e(u4 *p);` are function declarations (WP-300).
  The parameter's decl-specifier parse then reports "unknown type name
  'u1'" (`unknown_type_follows`, clang `ParseImplicitInt`), the
  declaration is invalid and the function is still declared; once a
  parameter is invalid, `merge_default_args` skips "missing default
  argument" (`tests/conformance/dcl.ambig.res/undeclared-parameter-type.cpp`).
  Any decl-specifier that names no type, unqualified (`u1`) or qualified
  (`S::c`, `N::t`: "no type named 'c' in 'S'"), recovers to `int` with
  the decl-spec invalid (clang `ParseImplicitInt` / `TST_error`, WP-308),
  so the declarator keeps its shape: `S::c &r;` is an invalid `int &`
  that still reports a missing initializer (spec/sema.md "Invalid
  declarations"), and a parameter `S::c &p` takes part in overload
  resolution as `int &` ("expects an lvalue for 1st argument")
  (`tests/conformance/dcl.type.simple/unknown-type-recovers-to-int.cpp`).
  At block scope (and in a condition or for-init-statement) an
  undeclared unqualified name followed by a ptr-operator (`u5 &r;`,
  `u5 *p;`, `u5 &&r;`) is ambiguous (`undeclared_before_ptr_operator`,
  clang's `ANK_Unresolved` in `isCXXSimpleDeclaration`); the declarator
  decides, so `u5 & r + 1;` and `u5 & i;` with a declared `i` stay
  expressions, and a declaration reports "unknown type name 'u5'" and
  recovers to `int` (`unknown_type_follows` accepts a ptr-operator in
  those contexts). An undeclared template-id before a ptr-operator or a
  cv-qualifier (`w<int> *p;`, `w<int> const *q;`) is ambiguous the same
  way (`undeclared_template_id_before_ptr_operator`; the scan's
  `consume_decl_specifier` skips its argument list) and a declaration
  reports "no template named 'w'" (spec/sema.md §5.22, WP-372).
  `const u7 &c;` is likewise "unknown type name 'u7'"
  plus the `int &` consequence, not "a type specifier is required".
  An undeclared name followed by a type-specifier keyword
  (`restrict int f();`, `foo const v = 1;`; `restrict` is no keyword in
  C++) is "unknown type name" in a namespace, class or block-scope
  declaration (clang's `ParseImplicitInt` default case; at block scope
  `undeclared_before_type_keyword` makes the statement a declaration),
  and the type, width and sign specifiers after a `type_error` are
  dropped silently (clang's `TST_error`; `DeclSpec::set_base`,
  `set_width`, `set_sign`; WP-371,
  `class.friend/restrict-atomic-decl-specifiers.cpp`).
  An undeclared name followed by `:` with no decl-specifier before it
  (`y : 3;`) is "unknown type name 'y'" in a class or namespace
  (clang's `ParseImplicitInt`); the class member is then an invalid
  anonymous bit-field of type `int` (`y : 3 = 1;` adds "anonymous
  bit-field cannot have a default member initializer"), and at namespace
  scope the `:` is "expected unqualified-id". At block scope `y : 3;` is
  a label (WP-379, `class.bit/untyped-bit-field.cpp`).
  In a type-id (`DeclaratorContext::TypeName`: a new-type-id, a named or
  C-style cast's type, an alias-declaration, a trailing return type, a
  default template argument) an undeclared unqualified name is always
  "unknown type name" (clang's `ParseImplicitInt` in a type-specifier
  context), whatever follows it; the type-id is then the error type
  (`QualType::ERROR`, clang's invalid type), so the cast or trait of it
  reports nothing more. Where the grammar also allows an expression
  (`sizeof(Zork *)`, `V<Zork>`, `decltype(Zork)`) the disambiguation
  picks the expression and the name is "use of undeclared identifier"
  (WP-186, `dcl.spec/unknown-type-name-type-id.cpp`,
  `basic.lookup/undeclared-identifier-not-type.cpp`). Not done: clang's
  typo correction ("did you mean 'unsigned'?") and clang 22's
  `int c = Zork{};` recovery.
  At namespace scope a declaration that starts with a qualified name for
  which lookup finds a non-type or nothing (`R::f` with `R::f` a
  function) follows clang's `ParseImplicitInt` (WP-411): before a `(`
  that can start a declarator (`R::f(v);`, `R::f(*p)[2];`, `R::f(X);`
  with `X` a type; `declarator_may_start_at`, clang's
  `TryParseDeclarator`) the name was meant as a type, "no type named 'f'
  in namespace 'R'", recovering to `int`; before `;` `=` `,` `[` `{`
  `asm` or a `(` that cannot start a declarator (`R::f(1);`, `R::f;`,
  `R::f(int);`) it is the declarator-id of a declaration with no type
  (`at_qualified_implicit_int_declarator`): "a type specifier is
  required for all declarations", and the declaration is invalid and
  redeclares nothing (no "functions that differ only in their return
  type", "out-of-line declaration … does not match" or redefinition; an
  unqualified `f(int);` likewise), while a variable whose namespace has
  no such member still reports "no member named 'h' in namespace 'R'"
  ([dcl.meaning.general]/2.2; `int R::h;` too). A later declarator of a
  group whose type named no type is parsed but takes no initializer
  (`ParseDeclGroup`), so `R::f(v), g(v);` reports "expected ';' after
  top level declarator" at the end of the `(` (clang's tentative
  `isCXXFunctionDeclarator` left `PrevTokLocation` there), else after
  the previous token. The missing `;` of a declaration carries the
  insertion fix-it `;` (clang `ExpectAndConsume`)
  (`tests/conformance/dcl.dcl/qualified-name-no-type.cpp`).
  A qualified name one of whose qualifier components names no scope
  (`Und::x y;` with `Und` undeclared, `N::Und::x`, `X::type` with `X` a
  class template) is clang's invalid CXXScopeSpec (WP-430,
  `not_a_scope_name`): the component's own error ("use of undeclared
  identifier 'Und'", "no member named 'Und' in namespace 'N'", "use of
  class template 'X' requires template arguments") and nothing more. In a
  namespace or class, when a declarator follows the name
  (`qualified_unknown_type_follows`) it was the type and the declaration
  goes on with an invalid type (`y` is declared, later uses are quiet);
  before what `implicit_int_follows` accepts (`Und::f();`, `Und::j;`) it
  is the declarator-id and the declaration declares nothing (no "a type
  specifier is required", no "expected unqualified-id"). An incomplete
  class qualifier (`F::a();`, `F::c d;`) likewise reports only "incomplete
  type 'F' named in nested name specifier"
  (`basic.lookup.qual/undeclared-qualifier-declaration.cpp`,
  `basic.lookup.qual/incomplete-qualifier-declarator-id.cpp`).
  A member declaration recovers the same way (WP-421): `R::f(v);` and
  `R::f<int> a;` in a class are "no type named" / "no template named
  'f' in namespace 'R'", and `R::h(int);` is a qualified declarator-id
  with no type ("non-friend class member 'h' cannot have a qualified
  name" plus "a type specifier is required"; kiln reports the two in the
  opposite order and without the qualifier range). `R::g;` (an access
  declaration, clang's `ext_access_declaration` plus "using declaration
  in class refers into 'R', which is not a class") gets clang's two
  diagnostics (`tests/conformance/class.mem/access-declaration-not-a-class.cpp`;
  the other forms: `class.mem/qualified-member-no-type.cpp`).
  A constructor name `C::C(...)` ([class.qual]/2) with no
  decl-specifiers whose parameter had an error (`X<T>::X(nosuch) {}`,
  which the constructor lookahead could not take for one) is typed as a
  constructor (`group_base_type`, `ctor_name_with_invalid_param`), so the
  invalid declaration adds nothing to "unknown type name" (GCC's one
  error; WP-1507, `class.qual/ctor-name-invalid-param-one-error.cpp`).
  A qualified name followed by `<` that names no template
  (`Q::f<int> z;` with `Q::f` a variable, `Q::g<int>` undeclared) is
  "no template named 'f' in namespace 'Q'" (clang
  `err_no_member_template`), not "no type named"; that error and "no
  type named 'x' in namespace 'R'" underline the nested-name-specifier
  (`parse_qualified_type_rest`;
  `tests/conformance/temp.names/qualified-not-a-template.cpp`).
  An unqualified typename-specifier (`typename T`, `typename Ts...[0]`;
  [temp.res.general]/3) is "expected a qualified name after 'typename'"
  and recovers as clang does, by context (`parse_typename_specifier_in`,
  WP-371): a block declaration or a type-id consumes the name and its
  pack-index-specifier as an erroneous type; a namespace-scope or member
  declaration with a pack index ends there ("expected unqualified-id" /
  "expected member name or ';' after declaration specifiers" at the name,
  skipped to the `;`); an alias-declaration whose type-id ends with the
  pack index is "expected ';' after alias declaration" at its end
  (`typename_pack_index`); in a parameter with a pack index, or in the
  first parameter of a namespace- or block-scope declarator (which clang
  parses tentatively first, so it reports the name twice), the
  parameter list ends at the name (`param_abort`: "expected ')'", the
  declarator invalid). A type-requirement `typename Ts...[0];` is not a
  type-name and takes the same diagnostic
  (`temp.res.general/typename-unqualified-pack-index.cpp`).
  A `typename` that fails before an unqualified name (`template<static
  typename U>`, `typename Q q;`) does not consume the name, as clang: the
  next diagnostic is at it and no "expected ';'" follows; at block scope
  an unknown name is then "unknown type name 'Q'" (recovered as `int`)
  and anything else "a type specifier is required for all declarations";
  the declaration is invalid and redeclares nothing (WP-409,
  `temp.param/typename-failed-recovery{,-non-type}.cpp`,
  `temp.res/typename-failed-recovery.cpp`). A template-parameter-list
  slot that is neither a parameter nor `,`/`>` is "expected ',' or '>' in
  template-parameter-list" at the offending token.
  Once a decl-specifier names no type (`DeclSpec::type_error`), the
  later declarators of the group are skipped up to the `;`, as clang's
  `ParseDeclGroup`, so `u5 &x1, &x2;` and `S::c &x3, &x4;` report once
  (WP-318, `tests/conformance/stmt.ambig/unknown-type-before-ptr-operator.cpp`);
  `X<int>::t f, &g;` with `X` undefined reports the undefined template
  once for the declaration, not per declarator (clang's second print is
  the per-declaration repeat of spec/diag.md §7.4.1, WP-330).
  A qualified name that its non-dependent scope does not declare,
  followed by an identifier (`S::nom x`), is not a type in a type-id or
  a declaration-specifier scan (clang returns `False` for an
  `ANK_Unresolved` `annot_cxxscope` unless `InvalidAsDeclSpec` is
  tracked), so `(S::nom x)` is a parenthesized expression, not a cast;
  a statement or a parameter still weighs it as ambiguous (above).
  A member-pointer ptr-operator (`member_pointer_end`) is scanned as
  `::`? (`template`? name (`<args>`)? `::`)+ `*`: each component is
  classified in the context of the previous one; template arguments
  are skipped (`skip_template_args`) only after `template` or a name
  that classifies as a class template, so `x<1>::y` with a variable `x`
  stays an expression; dependent components keep the scan going.

### 2.2 Tokens
- **Keywords** are classified by the parser (`keywords.rs`, one indexed
  load: the table is dense in the symbol index, since the keywords are
  interned when it is built; WP-919). The preprocessor delivers them as
  identifiers.
- **Alternative tokens** ([lex.digraph]/2: `and`, `bitor`, `not_eq`,
  ...) become their punctuators in the token source, including when
  they come from a macro expansion. `#` still sees them as identifiers
  (`#and` is `"and"`), because stringizing happens in the preprocessor.
- **Spelling** comes from the source manager (`kiln_lex::spelling` of
  the token's span). Spans of macro-expanded tokens are expansion
  locations, so diagnostics carry "expanded from macro" notes.
- **Literal diagnostics** (invalid escapes, out-of-range characters,
  unevaluated-string prefixes, ...) are mapped by
  `kiln_pp::literal_diags`, the mapping `-E` and `#if` use. The parser
  reports them when it converts a literal (§5). (WP-055 deleted the
  `lexdiag.rs` stopgap.)
- Diagnostics in included files, and everything else the preprocessor
  reports, go through the shared `DiagEngine`.

### 2.3 Pragmas and module directives
The preprocessor handles `#pragma once`, `push_macro`/`pop_macro`,
`poison`, `system_header`, `GCC warning`/`error`, `message` and
`_Pragma` (spec/pp.md). It passes every other pragma to the parser as a
`Marker::Pragma` with its tokens.

The token source classifies each pragma as soon as it reads the marker
(`pragma::classify`), so syntax warnings are reported in the place of
clang's pragma handlers. Pragmas with a semantic effect become an
`Event`, keyed by the index of the next token. The parser acts on events
when it reaches that token (`handle_events`, as for clang's
`annot_pragma_*` tokens).

| Pragma | Handling |
|---|---|
| unknown (also unknown `GCC x` / `clang x`, empty `#pragma`) | `unknown pragma ignored` [-Wunknown-pragmas], at the first unrecognized token |
| `STDC FP_CONTRACT`, `FENV_ACCESS`, `CX_LIMITED_RANGE`, `FENV_ROUND`, `clang fp`, `float_control` | FP pragmas, below (WP-806) |
| `STDC <other>` | `unknown pragma in STDC namespace` [-Wunknown-pragmas] |
| `GCC visibility push(v)` / `pop` | syntax warnings [-Wignored-pragmas] (missing `(`/`)`, `expected identifier`, extra tokens); `Event::Visibility`. An unknown `v` gets `unknown visibility 'v'` [-Wignored-attributes] and is not pushed; an unmatched `pop` is an error. Sema applies the pushed visibility to later declarations (crates/kiln_sema/src/visibility.rs). For replayed PCHs (`-fno-kiln-pch-snapshot`, WP-4099), `TokenSource` watches `Marker::FileChange` against `PpOptions::pch_replay_end_offsets` and queues `Event::EndPchPrefix` at each PCH boundary (calling `Sema::clear_pragma_visibility`) so single and chained PCHs drop pushed visibilities without clearing pushes from consumer `-include`s. |
| `pack ...` | missing `(` gets `missing '(' after '#pragma pack' - ignoring`. Otherwise `Event::PragmaPack`; Sema applies the forms clang accepts silently (`Sema::act_on_pragma_pack`, spec/sema-class.md §6) and reports `'#pragma pack' is not supported yet` for the forms clang diagnoses. |
| `GCC diagnostic ...`, `clang diagnostic ...` | validated by the preprocessor and applied: `push` / `pop` and severity changes are recorded at the pragma's location in the diagnostic engine. |
| `clang optimize off\|on` | macro-expanded under `parser_pragmas` (unexpanded under `-E`); missing/invalid/extra argument errors (`missing argument to '#pragma clang optimize'; expected 'on' or 'off'`, `unexpected argument 'X' to '#pragma clang optimize'; expected 'on' or 'off'`, `unexpected extra argument 'X' to '#pragma clang optimize'`). Otherwise eager `Event::PragmaClangOptimize` (executes during lexing/capture in complete-class contexts, matching Clang 19/22): toggles `Sema::ambient().optimize_off` (carried in PCH snapshots). While off, function definitions (free, member, defaulted, lambda call operators, and template patterns at point of definition — copied to specializations on instantiation) get an implicit `AttrKind::OPTNONE` (producing LLVM `noinline optnone` at every `-O` level) unless the function already has `optnone`, `always_inline`, or `minsize` (WP-4111, WP-4162). |
| `clang max_tokens_*`, `clang __debug` | accepted, ignored (docs/status/silent-drops.md lists the owners) |
| `comment(kind[, "arg"])` | macro-expanded under `parser_pragmas` (`(` and kind expanded; rest expanded only for `lib`, matching clang on ELF; unexpanded under `-E`). `lib` is eager `Event::PragmaCommentLib` (executes during lexing/capture in complete-class contexts to preserve strict lexical `!llvm.dependent-libraries` order, matching Clang 19/22), records an ordinary string literal (empty if omitted) in `Ast::dependent_libraries` (carried in PCH snapshots) and emits `!llvm.dependent-libraries`; `linker`/`compiler`/`user`/`exestr` warn `'#pragma comment <kind>' ignored` [-Wignored-pragmas]; unknown kind or malformed syntax is an error (WP-4111, WP-4162). |
| `unused(id, ...)` | macro-expanded under `parser_pragmas` (unexpanded under `-E`); syntax warnings [-Wignored-pragmas] (`missing '('`, `expected '#pragma unused' argument to be a variable name`, `expected ')' or ','`, extra tokens) are emitted via `Event::PragmaUnusedDiag` in Clang's source order (eager during complete-class token capture, ordered behind earlier `PragmaUnused` at the same token otherwise). Otherwise queued as deferred `Event::PragmaUnused`, accepted only at translation-unit scope and compound-statement item level (including delayed member function bodies) and rejected in class/struct/union bodies (`this pragma cannot appear in <tag> declaration`), namespace/linkage/export bodies (`expected unqualified-id`), enum bodies (`expected identifier` / `expected '= constant-expression' or end of enumerator definition`), and non-compound sub-statements (`expected expression`). Looks up each identifier in order and attaches an implicit `AttrKind::UNUSED` to `Var`/`ParmVar` declarations (suppressing `-Wunused-variable`/`-Wunused-but-set-*`), warning on undeclared or non-variable names [-Wignored-pragmas] and on already-used variables (or later references to `AttrKind::UNUSED` entities, excluding C++17 `[[maybe_unused]]`) under default-off `-Wused-but-marked-unused` (WP-4111, WP-4162). |
| `omp` | macro-expanded under `-E` only (matching clang's `-E` printer), not expanded during compilation without `-fopenmp`; accepted, ignored (WP-4111; docs/status/silent-drops.md). |
| `GCC ivdep` | unknown to clang: `unknown pragma ignored` [-Wunknown-pragmas] |
| `unroll [N\|(N)]`, `nounroll`, `unroll_and_jam [N\|(N)]`, `nounroll_and_jam`, `GCC unroll [N\|(N)]`, `GCC nounroll`, `clang loop <option>(<arg>)...` | loop hints, below |
| `weak name`, `weak alias = target` | missing identifier gets `expected identifier in '#pragma weak' - ignored`, tokens after it `extra tokens at end of '#pragma weak' - ignored` [-Wignored-pragmas]; otherwise `Event::PragmaWeak` with the target of the alias form (spec/sema.md §4.5; WP-803, WP-1399). |
| `redefine_extname old new` | a missing identifier gets `expected identifier in '#pragma redefine_extname' - ignored`, tokens after them `extra tokens at end of ...` [-Wignored-pragmas]; otherwise `Event::RedefineExtname` (WP-1399). |
| `clang attribute` | macro-expanded; `[NS.]push`, `[NS.]pop`, `push (...)`, `(...)` read by `attr_pragma::classify` with clang's errors (`expected '.' after pragma attribute namespace`, `expected 'push', 'pop', or '('`, `namespace can only apply to 'push' or 'pop' directives`, `expected an attribute after '('`, `unexpected argument`), tokens after it `extra tokens at end of '#pragma clang attribute' - ignored`; otherwise `Event::PragmaAttribute`, whose parenthesized tokens the parser re-parses when it reaches the next token (`Parser::act_on_attr_pragma`, clang `HandlePragmaAttribute`): one `__attribute__((...))` or `[[...]]` specifier (another syntax: `expected an attribute that is specified using the GNU, C++11 or '__declspec' syntax`), each attribute supported by the pragma (`attr_rules`, else `attribute 'X' is not supported by '#pragma clang attribute'` at the pragma), then `, apply_to = rules` with `any(...)`, sub-rules and `unless(...)` (clang `ParsePragmaAttributeSubjectMatchRuleSet` and its errors, without fix-its). WP-1399. |
| `align`, `options`, `clang section` | `Event::UnsupportedPragma`: `'#pragma <name>' is not supported yet` |

**FP pragmas** (WP-806; `fp_pragma.rs`; clang `PragmaFPContractHandler`,
`PragmaFPHandler`, `PragmaFloatControlHandler`, the `PragmaSTDC_*`
handlers). `pragma::classify` checks the syntax with clang's wording and
queues an `Event::FpPragma` (its actions) keyed by the next token:
- `STDC FP_CONTRACT|FENV_ACCESS|CX_LIMITED_RANGE ON|OFF|DEFAULT` (C23
  7.12.2, 7.6.1, 7.3.4): another word is `expected 'ON' or 'OFF' or
  'DEFAULT' in pragma`, extra tokens `expected end of directive in
  pragma` (both ExtWarn [-Wunknown-pragmas], the pragma kept for the
  latter).
- `STDC FENV_ROUND <mode>` (C23 7.6.2): a valid `FE_*` mode gets clang's
  `pragma STDC FENV_ROUND is not supported` [-Wunknown-pragmas] at the
  end of the directive; an unknown mode `invalid or unsupported rounding
  mode in '#pragma STDC FENV_ROUND' - ignored` [-Wignored-pragmas]; a
  non-identifier (or a macro name, which clang sees expanded) `expected
  identifier`; extra tokens are reported. All but the first drop it.
- `clang fp <option>(<value>) ...` with `contract(on|off|fast)`,
  `reassociate(on|off)`, `reciprocal(on|off)`,
  `exceptions(ignore|maytrap|strict)`, `eval_method(source|double|extended)`:
  `missing option` / `invalid option 'x'`, `unexpected argument 'v' to
  '#pragma clang fp <option>'; expected ...`, `expected '('` / `')'`,
  extra tokens; any error drops the whole pragma.
- `float_control(precise|except, on|off[, push])`, `(push)`, `(pop)`:
  `pragma float_control is malformed; use ...` (error), `expected '('`
  at the `float_control` token, extra tokens.

The parser takes the queued pragmas where clang consumes the annotation
tokens: at namespace scope (file, namespace, linkage specification) and
at the start of a compound statement they change sema's FP state
(`Sema::fp_pragma_state`, an `FpOverride`; push/pop a stack) and every
compound statement records the state after its leading pragmas
(`act_on_compound_fp`); the enclosing state returns at its `}`. Before
any other statement, or before a `}` after statements: `'#pragma <name>'
can only appear at file scope or at the start of a compound statement`;
in a class: `this pragma cannot appear in <tag> declaration`;
`float_control` push/pop in a function: `'#pragma float_control
push/pop' can only appear at file or namespace scope or within a
language linkage specification`; a `pop` of an empty stack warns
`#pragma float_control(pop, ...) failed: stack empty`. `FENV_ACCESS`,
`clang fp exceptions(...)`, `float_control(except, ...)` and every
`FENV_ROUND` mode set the environment fields of the state, and `clang fp
eval_method(source|double|extended)` its evaluation method (WP-1744,
spec/codegen.md §3.2, spec/sema.md "Excess precision"), with clang's checks against the
command line's options (`ParseOptions::fp`, `Sema::fp`) and the pragmas:
`'#pragma STDC FENV_ACCESS ON' is illegal when precise is disabled`,
`'#pragma float_control(except, on)' is illegal when precise is
disabled`, `'#pragma float_control(precise, off)' is illegal when except
is enabled` (strict exceptions) / `... when fenv_access is enabled`, at
the pragma's name. The parser marks a function body `strictfp`
(`Parser::fn_body_fp`, `Stmts::mark_strict_fn`) when the state is
constrained at its start or at the end of a compound statement in it;
lambda and consteval-block bodies are marked on their own. A directed
`FENV_ROUND` mode is also Sema's *rounding scope*
(`ExprArena::round_scope`, kept in step by `Sema::set_fp_pragma_state`
and initialized from `opts.fp` and on PCH restore by
`Sema::sync_round_scope`): the builder records it on each expression that
can round (`ExprKind::may_round`: arithmetic, compound assignment,
`++`/`--`, casts; `ExprArena::fp_round`), and floating literals round in
it (clang `BuildFloatingLiteral`), so constant evaluation and code
generation read the mode per expression, as clang reads `FPOptions` per
node. Likewise, an environment-dependent FP state
(`FpOptions::env_dependent`: dynamic rounding under `FENV_ACCESS ON` or
`-frounding-math`, or non-ignore exceptions) sets
`ExprArena::fp_env_scope`, recorded in `ColdExprData::fp_env` on every
`ExprKind::may_fp_env` node (`may_round` plus `CallExpr` and
`ConvertVectorExpr`, carried across template instantiation and PCH
snapshots, WP-3742) so non-manifest Oven folds (`try_fold`,
`fold_rvalue`, warning checks, `__builtin_constant_p`) decline
env-dependent FP operations per clang's `checkFloatingPointResult`
(spec/oven.md "Dynamic FP environment in non-manifest folds").
Tests: `crates/kiln_driver/tests/fp_env_fold.rs`,
`tests/conformance/cpp.pragma/fenv-access-fold-warnings.cpp`,
`tests/conformance/cfenv.syn/rounding-math-fold-warnings.cpp`,
`tests/conformance/cfenv.syn/fp-except-strict-fold-warnings.cpp`.
`eval_method`: under `-ffast-math`'s `-fapprox-func`, reassociation or
reciprocals the pragma is an error for each (`'#pragma clang fp
eval_method' cannot be used with option 'fapprox-func'|'mreassociate'|
'freciprocal'`), and `reassociate(on)`/`reciprocal(on)` in its scope are
errors (`... cannot be used with '#pragma clang fp reassociate'`; with
no pragma but `-ffp-eval-method=` on the command line, `option
'ffp-eval-method' cannot be used with ...`), at the pragma's `fp`. The
pragma's location is also the preprocessor's `fp_eval_pragma`, saved and
restored around each compound statement as clang's
`CurrentFPEvalMethod` scope is: inside it `__FLT_EVAL_METHOD__` is an
error (`'__FLT_EVAL_METHOD__' cannot be expanded inside a scope
containing '#pragma clang fp eval_method'`, note `#pragma entered
here`); outside, it expands to the command line's method.
Known divergence: clang's `LexOnOffSwitch` also leaves a stray
`expected unqualified-id` after `#pragma STDC FP_CONTRACT ON junk`;
kiln reports only the warning.

**Loop hints** (WP-449; clang `PragmaLoopHintHandler`,
`PragmaUnrollHintHandler`, `HandlePragmaLoopHint`): `pragma::classify`
checks the pragma's syntax when it reads it (`missing option`, `invalid
option 'x'`, `expected '('`, extra tokens after `#pragma unroll N` ->
`extra tokens at end of '#pragma unroll' - ignored` [-Wignored-pragmas])
and queues each hint (`LoopHintInfo`: pragma name, option, argument
tokens) in `Parser::loop_hints`, keyed by the location of the token
after the pragma, so the queue survives the replay of saved tokens (the
preprocessor runs with `PpOptions::parser_pragmas`, so the pragma's
tokens are macro-expanded as clang's handlers do: `#pragma unroll N`
with `N` a macro). `parse_statement` takes the hints for its first
token; `loop_hint.rs` then parses each argument (an identifier state
`enable`/`disable`/`full`/`assume_safety`, `fixed`/`scalable` for
`vectorize_width`, or a constant expression parsed with clang's
`ParseConstantExpression` and checked by Sema `CheckLoopHintExpr`: an
integer type, positive, `0` allowed only for `#pragma unroll`) and the
hints become `LOOP_HINT` attributes (`kiln_ast::attr::LoopHint`: option,
state, spelling) of an `AttributedStmt` around the statement. Sema
(`kiln_sema/src/loop_hint.rs`, clang `handleLoopHintAttr`,
`CheckForIncompatibleAttributes`) reports `expected a for, while, or
do-while loop to follow '#pragma <name>'` for any other statement and
`incompatible directives` / `duplicate directives` for a pair of hints
of one category. A hint queued before `}` reports `expected statement`;
at namespace scope `expected unqualified-id` (the declaration is
skipped to its `;`); in a class `this pragma cannot appear in <tag>
declaration`. A value-dependent value is substituted at instantiation
(clang `TransformLoopHintAttr`): rechecked, kept unchanged on error, and
a value `0` or `1` turns the hint into `unroll(disable)`.

A `module` or `import` directive ([cpp.module], [cpp.import]) is
consumed by the preprocessor (spec/modules.md §3) and reaches the parser
as its directive, wherever it appears, a `#pragma` region included (as in
clang 22, a pending `#pragma clang attribute` or FP pragma does not stop
it). With modules off (before C++20, and in C) the preprocessor never
treats the line as a directive: `module`, `import` and `export` are
ordinary identifiers.

**Known divergence: ordering.** The preprocessor processes all the
directives up to the next token before it returns their markers. So a
preprocessor-level warning (for example `#pragma once in main file` from
`_Pragma`) can come before the syntax warnings of an earlier `#pragma`.
Locations and texts match clang; only the order differs, and the test
harness ignores order.

### 2.4 Saved tokens and replay (delayed parsing)
Complete-class contexts ([class.mem.general]/7) are parsed after the
outermost class is complete, so their tokens are saved and re-parsed
(clang's `CachedTokens` and `LateParsedDeclaration`s; §4.1).
- **Capture** (`class.rs`) moves tokens out of the stream into a
  `LateToks { toks, end }`, `end` being the location of the token that
  ended the range:
  - `capture_until(stops, out, stop_at_semi, consume_final)` is clang's
    `ConsumeAndStoreUntil`: balanced over `()`, `[]`, `{}`; it fails at
    end of input, at a `;` when asked, or at a closer of a bracket opened
    before the capture.
  - `capture_initializer(kind)` is `ConsumeAndStoreInitializer` for a
    default argument (ends at `,` or `)`) or a default member initializer
    (ends at `,` or `;`). A `?:` keeps its `:` (`capture_conditional`),
    and `operator,`-style names are taken whole. clang's
    template-argument heuristics are implemented (WP-155): a `,` after an
    unclosed `<` ends the initializer only if the tokens after it form an
    init-declarator-list followed by `;` (default member initializer) or
    parameters that each have `=` (default argument), decided by the
    tentative scanner (`comma_ends_saved_initializer`); otherwise the `<`
    is known to open template arguments and later commas inside it are
    kept. `template name <` is known up front.
  - `capture_default_arg` (at `=`), `capture_exception_spec` (at
    `noexcept`/`throw`, through the `)`), and
    `capture_function_prologue` (an optional `try`, a ctor-initializer and
    the body's `{`; clang's `ConsumeAndStoreFunctionPrologue`), after
    which the body is captured through its `}` (and `catch` handlers).
- **Replay** (`parser.rs`): `begin_replay(toks, end)` saves the
  position, current token, previous end and bracket depths, and makes
  `toks[0]` current. After the last saved token every read sees an
  `Eof` at `end`, so no rule runs past the saved range and
  "expected ..." diagnostics point at the token that ended it.
  `end_replay()` restores the interrupted stream and returns whether
  every saved token was consumed; replays nest (a nested class's items
  replay inside the outer class's). `inject_semi` uses the same stack
  (`inject`) to insert the `;` clang assumes after a class with a
  missing `;`, and the undeclared template-id path to put back the
  keyword clang 19 corrects a template-id to (spec/sema.md "Clang 19
  edit-distance candidates").
- The token source's window (§2.1) is unaffected: saved tokens are owned
  by the parser, not the window.
- Pragma events (§2.3) keyed to tokens inside a saved range fire when the
  range is captured, not when it is replayed.

### 2.5 The lookahead scan memos (WP-086, WP-919)
At each `<` after a template name the parser asks whether the
template-argument-list closes before an operator could
(`skip_template_args(i)`, [temp.names]/4). The scan classifies every name
in the list and recurses into nested lists, so without a memo each of `N`
nesting levels re-scans everything inside it: `W<W<...<char>...>>` was
quadratic in `N` (2,000 levels took 1.4 s in release).
- A named cast keyword (`static_cast`, `dynamic_cast`, `reinterpret_cast`,
  `const_cast`) followed by `<` opens a nested list, so
  `C<static_cast<T>(e)>` closes at the last `>` (WP-130).
- In `X<args>::name` the arguments are not converted: `name` is
  classified by the primary template's pattern, and, when the pattern
  lacks it, by the explicit and then the partial specializations
  (`Sema::classify_template_member`, WP-130). With `X` an alias template
  the alias's pattern is followed (through further alias templates) to
  the class template it specializes, whose member is classified the same
  way (`Sema::classify_alias_template_member`, WP-278), so
  `S<A<int>::type>` is a type-id; an alias template whose pattern names
  no class template (`decltype(...)`) is parsed ahead like an
  unresolved specialization scope (`annotate_template_scope`)
  (`tests/conformance/temp.alias/alias-template-id-qualified-type-as-template-argument.cpp`).
  The class template found may be a member template of a class template
  specialization whose definition is not instantiated yet (`template
  <class T> using G = TO<int>::FSS<T>;`): its members are classified in
  the member template it was instantiated from, so `G<short>::W<1>::type`
  is a type-id (WP-730,
  `tests/conformance/temp.alias/alias-names-member-template-of-specialization-run.cpp`).
- A typedef qualifier `T::name` whose `T` names a class template
  specialization that is not instantiated yet (and is not an explicit
  specialization) is classified the same way, by the specialization's
  template: the lookahead cannot instantiate, and an undefined class has
  no members to find (`typedef X<int> T; W<T::rebind<float>, int>`,
  WP-276).
  A template template argument so classified (`check<Q::fn>`, `Q` a
  typedef of `quote<int>`; [temp.arg.template]/1) is not the pattern's
  member template: the qualifier is parsed, which instantiates the
  specialization, and `fn` is looked up again in it, as for
  `quote<int>::fn` (WP-802,
  `tests/conformance/temp.arg.template/member-alias-template-through-typedef-call-run.cpp`).
- A name not declared in the primary pattern of `X` (in `X<args>::name`)
  is classified in the primary patterns of the class templates its
  dependent bases name, in order (`H<int>::type`, `template<class S>
  struct H : B<S> {}`): clang instantiates `H<int>` to annotate the
  scope, so `int (*p)(H<int>::type)` declares `p` ([dcl.ambig.res]/1,
  WP-802,
  `tests/conformance/dcl.ambig.res/function-type-param-inherited-member-type-run.cpp`).
  A dependent base names a class template when it is `B<S>`, the
  injected-class-name of `B`, `Q<A>::template m<S>` with `m` a member
  class template defined in `Q`'s primary pattern or one of its explicit
  or partial specializations (the first that defines it), or
  `typename Q<A>::m` with `m` a typedef or alias, found the same way or
  inherited through `Q`'s dependent bases, whose type names one
  (`Sema::base_class_template`, depth 16; WP-802,
  `tests/conformance/dcl.ambig.res/function-type-param-member-template-base-run.cpp`,
  `tests/conformance/dcl.ambig.res/function-type-param-typedef-base-run.cpp`).
- A further component after such a qualifier (`X<args>::m::name`, or
  `D::m::name` with `D` a typedef of `X<args>`) where `m` is a typedef
  or alias member of the pattern naming a class template specialization
  (`using m = Y<S>;`) is classified in `Y` the same way
  (`Sema::member_typedef_class_template`, WP-668), so
  `is_same<A, basic<int>::jp::string_t>` takes a type-id; the member
  of a qualifier in a dependent context (`X<T>::m::name`, `m::name` in
  `X`'s own definition) stays dependent
  (`tests/conformance/temp.arg.type/member-typedef-of-specialization-qualifier.cpp`).
  Nor does it apply when `X<args>` is the current instantiation (inside
  `X`'s definition, `X<T>` with its own parameters): a typename-less
  `X<T>::m::name` there names a member of an unknown specialization and
  is an expression, so as a template argument it is "template argument
  for template type parameter must be a type; did you forget
  'typename'?" (WP-676, WP-823;
  `tests/conformance/temp.res.general/missing-typename-current-instantiation-member-typedef.cpp`).
- A further component after a typedef or alias member of the pattern
  naming a dependent type (`X<args>::type::name` with `typedef T type;`
  in `X`'s pattern) cannot be classified there: the lookahead parses the
  qualifier ahead as an unresolved specialization scope
  (`annotate_template_scope`, `in_class_template_pattern`; WP-724), so
  `sizeof(rr<decltype(*p)>::type::value_type)` takes a type-id
  (`tests/conformance/dcl.ambig.res/sizeof-member-typedef-of-specialization-run.cpp`).
- When `m` in `X<A>::m::name` is a typedef member of `X`'s primary
  pattern but `X<A>` has an explicit specialization, the pattern's `m`
  (`void`, or dependent on the parameters) says nothing about the
  specialization's: unless the pattern is the current instantiation, the
  qualifier is an unresolved specialization scope and is parsed ahead for
  real (`annotate_template_scope`), so `v<traits<clk>::spec::fine_clock>`
  takes a type-id (folly's `clock_traits<steady_clock>::spec`, WP-726;
  `tests/conformance/temp.expl.spec/member-typedef-through-specialization-in-template-arg.cpp`).
- Before falling back to `X`'s primary pattern for a non-dependent
  template-id `X<args>::`, the lookahead tries `Parser::lookahead_existing_spec`
  (`Sema::existing_spec_for_lookahead_args`; WP-4103, WP-4150) to match an
  already-defined specialization of `X` read-only without instantiating
  anything — covering both explicit specializations (`template<> struct
  O<int>`) and already-instantiated specializations (e.g. `O<int>` whose
  member class `O<int>::Regular` was explicitly specialized). It accepts
  simple type arguments (builtins or named non-dependent types with
  cv-qualifiers and `*`/`&`/`&&` suffixes) and integer, `bool`, named
  `constexpr`/`const` integral constant / enumerator (`lookahead_const_int`),
  or `sizeof(name)` non-type arguments; complex arguments return `None`.
  `existing_spec_for_lookahead_args` indexes each template's specializations
  incrementally in `ClassifyMemo::spec_lookahead` (including prefixes whose
  omitted trailing arguments equal their defaults via `SpecInfo::defaulted`),
  so lookups are O(1) amortized and PCH/BMI schemas are unchanged.
- When lookahead cannot match an existing specialization and reaches a
  member class of a non-current class template's pattern (`X<A>::Member::`
  or `X<A>::Mid::Member::`; WP-4103, WP-4149, WP-4150), a name not found in
  the pattern member class itself is classified across the corresponding
  specialized member classes in O(1) amortized time via
  `ClassifyMemo::pattern_members` (`Sema::classify_pattern_member_in_specs`,
  incrementally indexed from `specs_of` / `partials_of` and updated on
  `act_on_finish_record_definition`, skipping implicit instantiations whose
  member class is not explicitly specialized, and cleared on `act_on_unit_end`
  for BMI safety). If two specializations disagree on the name's kind, if a
  specialization overrides a primary-pattern member with a conflicting kind
  (`Sema::pattern_member_conflicts_with_specs`), or if an intermediate nested
  class after `Member::` comes from a specialization, the name stays
  unresolved (`Undeclared`/`Dependent`) so `X<A>::Member::` is treated as an
  unresolved specialization scope (`unresolved_specialization_scope`,
  `in_noncurrent_class_template_pattern`) and parsed ahead
  (`annotate_template_scope` at `self.pos`, or `Parser::annotate_scope_at` /
  `Parser::promote_annotated_scope_here` during tentative parameter/type-id
  disambiguation in `is_cxx_function_declarator` and `is_cxx_type_id`,
  WP-4149). Pre-annotated scopes are cached at `(replay_level, start_pos)`
  and promoted into `Parser::decltype_scope` when the parser reaches them,
  preserving written-reference claims, zero orphan expressions, and single
  diagnostics on ill-formed qualifiers
  (`tests/conformance/temp.expl.spec/member-class-fwd-explicit-spec-members-run.cpp`,
  `tests/conformance/temp.expl.spec/member-class-fwd-explicit-spec-forms-run.cpp`,
  `tests/conformance/temp.expl.spec/member-class-param-disambig-run.cpp`,
  `tests/conformance/temp.expl.spec/member-class-param-disambig-errors.cpp`,
  `tests/conformance/temp.expl.spec/member-class-template-vs-value-expr-run.cpp`,
  `tests/conformance/temp.expl.spec/member-template-spec-disambig-run.cpp`,
  `tests/conformance/temp.expl.spec/failed-scope-param-disambig-errors.cpp`,
  `tests/conformance/expr.new/member-spec-paren-type-id-disambig-run.cpp`,
  `crates/kiln_parse/tests/parse_scaling.rs`).
- The same O(1) amortized conflict detection extends to class templates and
  member class templates via `ClassifyMemo::template_spec_members`
  (`Sema::query_template_spec_members`, `Sema::template_member_conflicts_with_specs`,
  `Sema::template_spec_declares`; WP-4133, WP-4197), incrementally tracking
  direct explicit/partial specializations and member-template specializations
  through enclosing template specializations (including CWG 727 class-scope
  specializations and explicit outer specializations overriding member class or
  alias templates). `Parser::annotate_scope_at` and
  `Parser::annotate_template_scope_loop` extend already-annotated scopes when
  resolving an outer specialization reveals another unresolved specialization
  scope (`P<1+2>::Regular::New<1+1>::T`), `Parser::paren_is_type_id`
  pre-annotates unresolved scopes and delegates parenthesized forms to
  `Parser::is_cxx_type_id_annotating_at` for `new (...)` disambiguation
  (WP-4196), and tentative disambiguation advances past failed pre-annotated
  scopes as `Ambiguous` (`Parser::failed_annotated_scope_end`, WP-4198) so
  trailing tokens like `, 1` or `+ 1` still select initializer parsing with a
  single diagnostic.
- `skip_template_args(i)` memoizes its result by token index `i` in
  `Parser::targs_memo`.
- A result is valid while `Sema::lookup_stamp()` is unchanged. The stamp
  hashes what name classification reads: the declaration count, the
  lookup tables' generation (bumped on every insertion), the semantic
  context, the scope stack's revision (spec/sema.md §2: a new one at
  every change of a scope, the one from before a push back at its pop)
  and the prototype-parameter scopes and lambda init-captures. A
  different stamp empties the memo before the lookup. The stamp costs
  O(1) in the scope depth: it hashed every open scope before, which made
  an `else if` chain N deep O(N^2) (WP-2478).
  - Two scope stacks of the same shape reinstated in turn with no
    declaration in between have different revisions. The deferred
    exception specifications of two member function templates with alike
    parameter lists are an example: by counts alone their `_Tp` would
    share a memo entry (WP-919; libc++ 19 `tuple`'s
    `noexcept(_And<is_nothrow_constructible<_Tp, _Up>...>::value)`).
- The token stream changing also empties it: `begin_replay`,
  `end_replay`, `inject_semi` (and the pop of an inject frame in `bump`)
  re-number the indices, and `split_greater` rewrites the current token.
- Parsing `W<...>` nested `N` deep is linear in `N`: the outermost scan
  fills the memo for every nested `<`, and the nested parses hit it.
  `bench/frontend/nested-template-ids.cpp` (128 aliases of a depth-2,000
  template-id) tracks it.
- The name scan (`scan_name_walk(i)`: the qualified name, template-id or
  splice from token `i`, which the lookahead predicates call several
  times per component before the component is parsed) is memoized the
  same way, by `i`, in the same memo and under the same stamp and
  token-stream rules (WP-919). It is not memoized while a decltype
  qualifier is pending (the walk reads it) or after the stack guard halts
  the parse. At most 4,096 results are kept; a full table is emptied.
- `Sema::classify_name` and `Sema::classify_nested_name` memoize their
  result by (name, qualifier, nested) under the same stamp, at most 4,096
  entries (`Sema::classify_memo`; WP-919). The classification is
  side-effect free (spec/sema-class.md), so a hit answers exactly as the
  lookup would.
- These memos make a TU of repeated nested template-ids linear with a
  small slope: `bench/frontend/nested-template-ids-dup.cpp` (generated at
  bench time, 1.3 MB; spec/bench.md "Generated entries") tracks it, and
  docs/status/perf-history.md "WP-919" has the g++-16 comparison.

### 2.6 The token table (`token_table.rs`, WP-2825)
For tooling clients that check that an edited range begins and ends on
a token boundary: the tokens of the unit as the parser received them,
so a client need not lex a buffer a second time (which disagrees with
the first lex in a skipped group and at a split `>>`).

- **The option.** `ParseOptions::token_table` (off by default), set by
  the front-end library entry's `FrontEndOptions::token_table`
  (spec/driver.md "Front-end library entry"). The driver never sets it:
  there is no command-line flag, because nothing the executable prints
  reads it (no dump, no report) and no module file or PCH carries it;
  the flags of the other tooling tables (`-fkiln-written-refs`,
  `-fkiln-builtin-literals`) exist for their dumps and for the module
  cache's key, neither of which applies. Off, the token source pays one
  predictable branch per delivered token (an `Option` test) and
  allocates nothing.
- **The record.** On, the token source (§2.1) appends a `TokenRow` for
  every token `Preprocessor::next_item` delivers, in delivery order, the
  end of file excluded, so the rows before splits number exactly
  `ParsedTu::tokens` (`TokenTable::delivered`). A row is 16 bytes: the
  kind the parser sees (`TokKind`: an alternative token is its
  punctuator, a digraph its primary punctuator, a keyword an
  identifier), the location the parser sees (`Loc`: a file location,
  or a macro location for a token from an expansion), and 32 bits
  holding the length of the token's spelling in bytes (30 bits:
  `span.hi - span.lo` in the location's own space, line splices inside
  the token included) and two flags: *from a macro expansion* (the
  location is a macro location: replacement list, argument, `#`, `##`,
  builtin macro) and *from a macro argument* (the location's own
  expansion entry is `ExpansionKind::MacroArg`). A string-literal
  concatenation ([lex.string]) is its literals, one row each; a
  user-defined literal (`12_k`) is one row; `#embed` data delivered as
  tokens are rows with macro locations (`ExpansionKind::Embed`).
- **Where it lives.** `ParsedTu::token_table: Option<TokenTable>`
  (`None` when off), and `FrontEnd::token_table` in the library entry.
  It is a product of the token source, not of semantic analysis, so it
  is not on `Ast`: the AST's snapshot and module-file field lists
  (spec/ast.md "Snapshot") are unchanged and Sema never sees it. It
  lives as long as the `ParsedTu`, like the AST. `ParsedTu::memory`
  adds a `token_table` row when it exists.
- **Built at the end of the parse.** `finish_tu` builds the table from
  the recorded rows once the parse is over (`TokenTable::build`); no
  index work happens during the parse. `parse_prefix` (a PCH producer)
  records nothing; `continue_preprocessed` records the tokens after the
  prefix; an evaluation session's parse (`parse_preprocessed_retained`)
  drops them.
- **Split tokens.** A `>>`, `>=` or `>>=` the parser split to close a
  template argument list ([temp.names]/4, `Parser::split_greater`) is
  the tokens the parser consumed, not the one lexed token: the `>` it
  took (length 1, at the token's location) and the rest (at location
  + 1: `>` length 1, `=` length 1, or `>=` length 2, itself split again
  into `>` and `=` when the parser took its `>` too). The splits are
  read from `Ast::split_greaters`, which `split_greater` fills (spec/ast.md
  §21.2), so a token replayed (§2.4) and split once more is still split
  once; `TokenTable::len` is `delivered` plus one per split.
- **Not in the table.** Tokens never delivered to the parser: those of
  directive lines (`#include`, `#define`, `#if`, ... including the
  replacement list as written), of skipped groups, of a macro
  invocation's name and parentheses (the expansion's tokens are
  delivered instead), and of a pragma the preprocessor consumes.
  Tokens of a PCH prefix and of an imported module file are not
  delivered to the unit that uses them, so they are not in its table
  (the table is transient, like the builtin-macro literal table:
  nothing is written to a snapshot or a module file). A header unit or
  module interface the preprocessor reads as source (between
  `UnitBegin` and `UnitEnd`, spec/modules.md §3) is delivered, so its
  tokens are rows. The parser's own tokens are not rows: a `;` inserted
  for recovery (`inject_semi`), the replay sentinel.
- **Pragma identifiers.** `pragma_identifiers()` gives the expanded
  identifiers and their locations from parser pragma payloads that can
  enter name lookup. This includes loop hints, `clang attribute`, `unused`,
  `weak`, and `redefine_extname`. These operands are stored separately
  from the delivered token rows and file index.
- **The query.** `starts_token(file, offset) -> bool` and
  `token_at(file, offset) -> Option<row>` (the row whose spelling holds
  the byte; the first in delivery order when several were spelled
  there), O(log n) over a per-file index of *file tokens* built with the
  table. A file token of `file` is a row whose location is a file
  location in `file`, or a macro-argument row whose spelling chain
  (`SourceManager::immediate_spelling_loc`) passes only through
  macro-argument entries and ends in `file` (the argument as written at
  the invocation). A token of a replacement list is not a file token of
  the `#define` line, and the invocation's name starts no token: an edit
  there is an edit of a directive or of an invocation, which the table
  does not describe. An offset can hold several file tokens (a file
  entered twice, an argument substituted twice); `file_tokens(file)`
  lists them all, by offset.
- **Cost.** 16 bytes per row (a split adds one row), plus 8 bytes per
  file token for the index, with no slack (the vectors are trimmed when
  built), and one symbol-location pair per lookup-bearing pragma identifier.
  During the parse the row vector grows by doubling. Measured on `<algorithm>`,
  `<vector>`, `<string>`, `<map>`, `<memory>` and `<iostream>` of
  libstdc++ (one 6-header unit, `-std=c++26`): see the WP-2825 row of
  docs/status/perf-history.md.
- Tests: `kiln_parse/tests/token_table.rs` (kinds and lengths, macro
  expansion and argument, concatenation, the three split forms, a
  skipped group, a UDL, digraphs and alternative tokens, the queries,
  off by default), `kiln_driver/tests/front_end.rs`
  `token_table_of_two_files` (an `#include`, the query per file, the
  entry's option).

### 2.7 Namespace token rewrites (`ParseOptions::ns_token_rewrites`, WP-4534)
- `ParseOptions::ns_token_rewrites: Option<Arc<NsTokenRewrites>>`
  (default `None`) installs an in-place namespace rename rewrite set
  produced by `kiln_ast::ns_lookup::rename_rewrites` (spec/ast.md §4.3.1)
  on `TokenSource` (`TokenSource::set_ns_token_rewrites`).
- **Single push funnel.** Rewrites are applied solely inside
  `TokenSource::read` right before tokens are pushed into the lookahead
  window (`toks`) and token table (`rows`). `kiln_pp::Preprocessor` is
  completely untouched, so macro expansion, directive evaluation, and
  every raw `Loc` allocated in `SourceManager` — including tokens from
  macro expansions — remain identical between the original and rewritten
  elaborations.
- **Span preservation and multi-token splicing.** Single-symbol renames
  swap `TokKind::Identifier` in place, keeping the original `Span` and
  `TokFlags`. Multi-token replacements (`a :: b :: c`, `a :: inline b`),
  dropped `inline` keywords (`NsTokenAction::Drop`), and brace wrappers
  for attributed single-component openings (`WrapOpen` / `WrapClose`)
  emit all synthetic tokens with the exact `Span` (and raw `Loc`) of the
  original token, stamping pending pragma/module events once at that
  location.
- **Zero cost when unset.** When `ns_token_rewrites` is `None` (or
  empty), `TokenSource::ns_rewrites` is `None` and the hot path in
  `TokenSource::read` executes a single pointer-null check (`Option`
  branch), keeping the rewriting helper cold and out of line.
- **Interner independence.** Replacement spellings are interned once into
  the `TokenSource`'s own `Interner` when installed, so a rewrite set
  computed on one elaboration applies directly to a fresh elaboration
  with its own `SourceManager` and `Interner`.
- **Snapshots.** `parse_prefix` refuses to produce a PCH snapshot while
  `ns_token_rewrites` is set (`ParsedPrefix::ready` returns `Err`).
- Tests: `kiln_parse/tests/ns_qual_lookup/rename_rewrites.rs` (every
  layout test's rewritten AST dump matches the equivalent textual edit,
  raw `Loc` identity of macro-expansion tokens across two runs, all C++
  opening and reference forms including C++26 `^^` reflections/splices,
  and all §4.3 refusal rules).

### 2.8 What a fatal error stopped (`ParsedTu::stop`, WP-5444)
- After a fatal error the token source returns `Eof` (§2.1), the parser's
  stack guard returns `Eof` from its halt, and instantiation stops
  (`Sema::instantiation_stopped`). `ParsedTu::stop: Option<UnitStop>` says
  what that stopped: `None` when no fatal error was emitted; otherwise
  `UnitStop { in_parse, instantiation_cut }`.
- `in_parse`: the fatal error came before the end of the unit's parse
  (read at the start of `end_translation_unit`): the rest of the input was
  never preprocessed or parsed. `false`: the whole input was parsed and
  the fatal error came in the end-of-unit work (or a self-check after it).
- `instantiation_cut`: the fatal error came before the end-of-unit
  instantiations (`end_of_tu_instantiations`, [temp.point]/7) finished:
  in the parse or during them. Every cut in the parse sets it, also with
  nothing queued for the end of the unit then: instantiation stops at the
  fatal error, so an instantiation in progress is cut, and a
  specialization that the text after the fatal error, or the drain, would
  have instantiated is missing; what instantiation records is incomplete
  for every site of the unit, before the fatal error too. `false` only for
  a fatal error after the drain (a self-check), when nothing
  instantiation-derived can be missing.
- Where the fatal error was reported is the engine's
  (`DiagEngine::fatal_stop`, spec/diag.md §7.2). The library entry joins
  the two into `FrontEndReport::unit_end` (spec/driver.md "Front-end
  library entry").
- The halt of the stack guard also marks the preprocessing record stopped
  early (`Preprocessor::note_stopped_early`, spec/pp.md "Preprocessing
  record"), as the token source does at a fatal error.
- Tests: `kiln_driver/tests/front_end_cut_short.rs`.

### 2.9 The tables at a fatal error (`ParseOptions::cut_at_fatal`, WP-5444)
- Why: a fatal error drops every later diagnostic, but the parse does not
  end at it. The constructs open at it still finish (their end actions
  record rows: a declaration's extent row is completed, a function's
  body ends), the outermost class open at it is completed and its
  late-parsed parts are replayed from their saved tokens (member function
  bodies, default arguments, default member initializers,
  noexcept-specifications, ctor-initializers), and the tokens already in
  the lookahead window are parsed. Each of these records rows whose
  diagnostics were dropped. So, with `cut_at_fatal` (set by the library
  entry only; no command-line flag), `finish_tu` puts every per-site
  table back as it stood when the first fatal diagnostic was raised,
  before anything is derived from it: a row is present only if it was
  recorded before the fatal error, while every diagnostic was still
  delivered. Recording time decides, not position: a row sited before the
  cut but recorded after it (a replayed member body, a statement read
  ahead) goes; a row sited after the reported position but recorded
  before the fatal error (a call's arguments parsed before its callee's
  error) stays.
- The mark is taken where a fatal error can be raised, so the cost is on
  the error path only (`Sema::note_fatal`):
  - after every emission of Sema's emit wrapper (`Sema::emit`, which the
    parser's `Parser::emit` and `Sema::error` go through) and after each
    direct engine emission of Sema and the parser (the self-checks, the
    held warnings, the stack guard, the constant evaluator's, the release
    of held diagnostics);
  - in the parser's token reader past its window
    (`TokenSource::get_noting`, out of line on the read past the window
    only, for both the current token of `bump` and the lookahead of
    `tok_in`), right after the preprocessor pulls: a fatal error of the preprocessor
    (a missing `#include`, a pragma made fatal) is raised inside a pull,
    and the preprocessor records nothing in Sema's tables, so no row is
    recorded between the raise and the mark.
  - before the parse and after the parser's first pull (`Parser::new`),
    for a fatal error raised while the preprocessor was set up or by the
    first token (a `-include` that is not found): nothing is recorded
    yet.
  - The mark is taken once, at the first fatal error. `note_fatal` reads
    one configuration flag and then the engine's fatal flag; without
    `cut_at_fatal` it is a flag test.
- What is cut, and how (`Sema::apply_fatal_cut`):
  - the written-reference table, its rows and substitution keys and every
    side table they index, by the rule below (`WrittenRefs::arm_cut` at
    the fatal error, `WrittenRefs::apply_cut` at the end);
  - the declaration-extent table (§19, a copy at the fatal error, without
    the rows not completed by then: `DeclExtents::drop_unfinished`, the
    declarations open at the fatal error, and the header of a namespace
    open then, whose row is recorded at its close);
  - the clause-extent table (§27), the `__func__` table (§24), the
    odr-use records (§29.6; `invalid_unit` stays set if it was set later),
    the builtin-macro literal table (§22), `Ast::split_greaters` (so the
    token table's splits, §2.6) and `Ast::non_gluing_rparens`: copies at
    the fatal error;
  - the exact-path logs: Sema's coordinate reads (`pos_reads`, truncated)
    and answer log (a copy), and the parser's ambient-state log and
    ordered-pragma log (`Parser::note_log_write`: a copy taken before the
    first write after the fatal error).
  - `ParsedTu::cut_decls` is the declaration arena's length at the fatal
    error (the declarations past it were made after it). The arena itself
    is not cut: the AST may hold declarations built after the fatal error
    with their diagnostics dropped.
- The rule for the written-reference table (WP-5444, third round): **a
  row is kept only if it was complete at the fatal error**, so that no
  in-place writer could still change it in the unit without the fatal
  error. A row awaiting completion at the fatal error is not kept, whether
  it is completed after it or not:
  - a name awaiting a non-dependent overload resolution (the table's
    pending set), and a name recorded as dependent before its call's
    arguments whose call is still open: no call expression built by then
    holds it (`Sema::open_dependent_calls`, one pass over the expressions
    on the fatal error's path). A dependent name a built call holds is
    complete: its call is resolved per specialization, never in place;
  - a row written in place after the fatal error. Every in-place writer
    of an existing row (`resolve`, `repoint`, `repoint_id`, `set_target`,
    `set_role`, the side-table setters, the claims of a declaration's
    names, the per-specialization rows' and the keys' writers) goes
    through one choke point (`WrittenRefs::wrote` and its siblings),
    which lowers the floor of the row's sequence to it. Unarmed, the
    floor is 0: the choke point is one load and one compare. A debug
    build checks, at the cut, that no row below a floor changed since the
    fatal error (a writer past the choke point);
  - per-specialization rows and keys recorded or committed after the
    fatal error (their floors are their lengths then), and the owner
    links of prototype parameters and member defaults recorded or
    changed after it (each link is kept only as it stood then).
  Row ids are positions, so each sequence (rows, token-less rows,
  per-specialization rows, keys) keeps the prefix of its rows before the
  first one not complete at the fatal error: a complete row recorded
  after an incomplete one is dropped too. A declaration open at the fatal
  error claims its names at its end (their enclosing declaration), so its
  rows, and every row after them, are dropped: `S::S() : m(dep) {}`
  with the fatal error at `dep` keeps no row of the constructor's
  definition. A unit cut with nothing in flight keeps every row recorded
  before the fatal error (standard headers, then a missing `#include`:
  all of them). Each kept row equals the row of the same id in the unit
  without the fatal error, field by field (the tests check it on every
  cut unit).
- The preprocessor's tables (the preprocessing record, the lookup log,
  the consulted files, the delivered tokens) are not cut: the
  preprocessor is not called after a fatal error (§2.1), except to finish
  the item that raised it, so a missing `#include` keeps its inclusion
  row and its lookup.
- A fatal error no raiser marked drops every row (a debug assertion
  fails in tests).
- Tests: `kiln_driver/tests/front_end_cut_rows.rs`.

## 3. Parser core (`parser.rs`)
- **Token access:**
  - `tok`, `peek`, `bump`, `at(p)`, `at_kw(k)`, `eat`, `eat_kw`
  - `ident()` returns a non-keyword identifier.
  - Keywords are identifiers that `keywords.rs` maps to `Kw` with one
    indexed load (§2.2). The table includes the GNU spellings (`__inline__`,
    `__attribute__`, ...).
  - C-only keywords that clang marks KEYNOCXX are not in the table
    (WP-183). `_Bool` is a plain identifier in C++, so `_Bool b;`
    gives "unknown type name '_Bool'", and `sizeof(_Bool)` gives "use
    of undeclared identifier '_Bool'", as in clang. `_Atomic`,
    `_Alignas` and `_Alignof` stay, since clang accepts them in C++.
  - `nullptr` is a keyword from C++11 on (clang `KEYCXX11`); under
    `-std=c++98`/`c++03` it is an identifier, so `int *p = nullptr;` is
    "use of undeclared identifier 'nullptr'" and `int nullptr;` declares
    a variable (WP-421, `tests/conformance/lex.key/nullptr-cxx98.cpp`).
    The other C++11 keywords (`constexpr`, `decltype`, `noexcept`,
    `static_assert`, `thread_local`, `alignas`, `alignof`, `char16_t`,
    `char32_t`; `keywords::CXX11_KEYWORDS`, removed in `Parser::new` in
    C++ only, since C23 has some of them) are identifiers before C++11
    too, as in clang: `struct static_assert;` is valid C++98 (WP-1495).
    Their reserved spellings (`_Static_assert`, `__decltype`, ...) stay.
  - The C++20 keywords `concept`, `consteval`, `constinit`, `co_await`,
    `co_return`, `co_yield` and `requires` (clang `CXX20_KEYWORD` /
    `COROUTINES_KEYWORD`, `KEYCXX20` / `KEYCOROUTINES` in TokenKinds.def;
    clang has no `-fcoroutines` driver flag, so the mode alone decides)
    are identifiers before C++20 (`keywords::CXX20_KEYWORDS`, removed in
    `Parser::new`), as `char8_t` is under `-fno-char8_t`/before C++20: so
    `consteval int f();` in C++17 is "unknown type name 'consteval'" and
    `int requires(int co_await);` declares a function (WP-1134,
    `lex.key/cxx20-keywords-cxx17.cpp`, `-cxx20.cpp`,
    `dcl.constexpr/consteval-constinit-cxx17.cpp`). `__is_identifier`
    follows the same table. clang's "did you mean 'constexpr'?" typo
    correction of an unknown keyword-like type name is not modelled.
  - GNU `__auto_type` (clang `KEYALL`, `TST_auto_type`) is a keyword in
    every mode: a type-specifier that is a placeholder with keyword
    `AutoKeyword::GnuAutoType`, warned by `-Wgnu-auto-type` (in `-Wgnu`,
    `-pedantic`; `parse_gnu_auto_type`). It deduces as `auto` does for
    variables, but it is no C++ placeholder anywhere else
    (spec/sema-templates.md §6.3, "Positions that forbid a
    placeholder"); `__auto_type(1)` is no functional cast ("expected
    expression"). `decltype(auto)` before C++14 warns "'decltype(auto)'
    type specifier is a C++14 extension" (`-Wc++14-extensions`,
    `parse_decltype_auto_ext`).
- **Bracket depth:** `bump` tracks `(`, `[` and `{` nesting, like
  clang's `ParenCount`/`BracketCount`/`BraceCount`.
- **Expected tokens:**
  - `expect(p)` reports `expected 'p'` at the end of the previous
    token (`expected_loc`), as clang does.
  - `expect_closing(close, open, open_loc)` also adds the
    `to match this 'open'` note.
- **Recovery:**
  - `skip_until(stops, consume, stop_at_semi)` is clang's `SkipUntil`.
    It balances brackets and never skips past a closer that belongs to
    an outer bracket.
  - `skip_to_semi` skips to the end of the current declaration or
    statement.
  - A declaration missing its `;` (`expect_declaration_semi`), when
    the next token cannot start a declaration, is skipped by
    `skip_malformed_decl` (clang `SkipMalformedDecl`: through a braced
    body), not to the next `;` (WP-417).
  - A direct-initializer (`(` or `{`) whose expression-list fails is
    skipped through its closer and the declaration goes on (`void
    f4(=) {}`, `int b(*= 2), c = 3;`; clang
    `ParseDeclarationAfterDeclaratorAndAttributes`).
    `parse_assignment_expr` with no operand before a binary operator
    of assignment precedence or tighter reports `expected expression`
    and still parses that operator's right operand on an error
    expression (`int d = (|| 1);`). Test
    `dcl.init.general/direct-init-recovery.cpp`.
  - Diagnostics use clang's wording and locations, for example:
    - `expected ';' after top level declarator`
    - `expected ';' at end of declaration`
    - `expected expression`
    - `expected unqualified-id`
- **Expression results:** `PExpr = Option<ExprId>`. `None` means a
  *syntax* error was reported and the caller must recover. A
  *semantic* error produces an error expression (`act_on_error_expr`),
  so parsing continues normally.
- **Name scanning:**
  - `scan_name(i)` classifies a possibly qualified name starting at
    token `i` without consuming it.
  - `condition_has_init_statement` (stmt.rs) finds whether a `;`
    precedes the `)` of an `if`/`switch` condition, skipping nested
    brackets and braces (clang's `SkipUntil(r_paren, semi)`), so an
    init-statement may hold braces (`if (int n{1}; n)`).
  - `parse_nested_name` consumes `A::B::`.

## 4. Declarations (`decl.rs`)
- **`parse_decl_specifiers`** fills a `kiln_sema::DeclSpec`:
  - storage class, `typedef`, `inline`, `thread_local`, `mutable`
  - `constexpr`, `consteval`, `constinit`: at most one of them
    ([dcl.constexpr]/1; `cannot combine with previous 'X' declaration
    specifier`)
  - function specifiers `virtual` and `explicit` / `explicit(
    constant-expression )` ([dcl.fct.spec]; the condition goes to
    `DeclSpec::explicit_expr`), and `friend`
  - type specifiers, cv-qualifiers, sign/width keywords
  - a type name (`NameClass::Type`) or tag specifier
  - attributes

  With `friend`, a storage class or `thread_local` (clang's
  `DeclSpec::Finish`, [class.friend]/6) is `'X' is invalid in friend
  declarations` (`parse_friend_decl_spec`) at the specifier (at
  `thread_local` with the combined name when both appear: `'static
  thread_local'`), and both are dropped, so the friend declaration goes
  on (`reject_friend_storage`, WP-293;
  `class.friend/friend-storage-class.cpp`). `explicit` is reported the
  same way and dropped ([dcl.fct.spec]/3, WP-1473;
  `class.friend/friend-explicit-and-destructor-template.cpp`, which also
  covers a friend destructor template, "destructor cannot be declared as
  a template", [class.dtor]/1, in sema). The parser records where each
  cv-qualifier was first written (`DeclSpec::cv_locs`); a friend type
  declaration (no declarator: `friend const T;`, or an element of a
  friend-type-specifier-list) reports each of `const`, `volatile`,
  `restrict`, `_Atomic` as `'const' is invalid in friend declarations` at
  the qualifier, in that order, and is still declared
  (`reject_friend_type_quals`, [class.friend]/3, WP-367;
  `class.friend/friend-type-cv.cpp`). A type-specifier-seq takes
  no storage class ([dcl.type.general]/1; clang
  `ParseSpecifierQualifierList`): in `DeclaratorContext::TypeName` (every
  type-id — casts, `sizeof`, `alignof`, `typeid`, template arguments,
  alias-declarations, trailing return types —, a new-type-id, also
  parenthesized, a conversion-type-id and a functional cast's type),
  a condition declaration (`parse_condition`, WP-293) and an
  exception-declaration (`parse_handler`) a storage class or
  `thread_local` is `type name does not allow storage class to be
  specified` at the specifier (else at `thread_local`) and is dropped
  (`reject_type_name_specifiers`, WP-327). spec/sema.md [dcl.stc] lists
  every context that rejects a storage class. In the same contexts (and a
  C member's specifier-qualifier-list) `inline`, `virtual`, `explicit`
  and `_Noreturn` are then each `type name does not allow function
  specifier to be specified`, in that order, and `constexpr`,
  `consteval`, `constinit` (except in a condition, [stmt.pre], where
  `constexpr` is allowed and the others are sema's) `type name does not
  allow constexpr specifier to be specified`; each is dropped (clang
  `ParseSpecifierQualifierList`, WP-1541; `dcl.type.general/type-name-specifiers.cpp`,
  `stmt.pre/condition-specifiers.cpp`, `c/decl/member-function-specifier.c`).

  Sema checks the combination when it converts the DeclSpec to a type
  (`[dcl.type.simple]`, `type_from_declspec_at`).
- **`parse_declarator`** fills a `Declarator`:
  - the name, its qualifier and its location
  - `chunks`, innermost first: pointer/reference with cv, array with
    bound, function with parameters, variadic flag and exception
    specification, and a member pointer `nested-name-specifier * cv`
    (`Chunk::MemberPointer`, [dcl.mptr]). `at_member_pointer` scans
    `::`? `name` (`<args>`)? `::` ... `*` without consuming; the
    nested-name-specifier is parsed with entering-context off, and when
    it fails or does not end at the `*` (`int nope::*p`) the tokens up
    to the `*` are skipped, the declarator is marked invalid and the
    chunk carries `qual: None`. The same form is accepted in abstract
    declarators and in new-declarators (`new int C::*`).
  - the bit-width, attributes, and `init_style`
  - `parens`: every pair of grouping parentheses, in the order they
    close, as (number of chunks inside, `(`, `)`) (clang's
    `DeclaratorChunk::Paren`; WP-191), for `ParenType` sugar and the
    redundant-parentheses warning; `after_comma`: a `,` precedes the
    declarator in its declaration (clang `!isFirstDeclarator()`)
  - a special declarator-id (`Declarator::special`, `SpecialName`):
    a constructor (the class's own name in member context, or `C::C`
    out of line, followed by `(` that opens a parameter-declaration-clause;
    see below), `~C` (`expected a class name after
    '~' to name a destructor`), `operator @` (every overloadable
    operator, `new[]`/`delete[]`, `()`, `[]`, `co_await`), and
    `operator conversion-type-id` (its declarator takes only `*`, `&`,
    `&&` and cv-qualifiers, [class.conv.fct]/1). `operator""` is
    "literal operators is not supported yet". Special declarator-ids are
    recognised at namespace and class scope only; a decl-specifier-seq
    with no type is allowed before a constructor, destructor or
    conversion function.
  - constructor or declarator ([class.ctor.general]/1, [dcl.ambig.res]/1,
    [dcl.decl.general]/4; clang's `isConstructorDeclarator`, WP-1423):
    after the class name and `(`, the name is a constructor only when the
    next tokens are `)`, `...)`, `[[`, `[:` (a splice-type-specifier: the
    parameter-declaration-clause is a type-only context and a splice is
    never a declarator-id; WP-1537), a decl-specifier (a keyword, a type
    trait transform, a type name, a name after a dependent qualifier;
    `this` before one), or a name that is not a type followed by anything
    but `(`, `[`, `::` or `)` (`S(X y)`, a parameter of an unknown type).
    After `S(X)` the name is a constructor before `:` or `try`, and, in
    its own class, before `;` or `{` (`S (a);` is "unknown type name 'a'",
    as in clang 19). Everything else is a parenthesized declarator whose
    declarator-id follows the class name used as the decl-specifier:
    `friend S (::g)(int);`, `S (N::g)(int);`,
    `S (::operator""_s)(const char *, std::size_t);`, `S (*p)(int);`,
    `S (&r)(int);`, `S (S::*pm)(int);`, `S (f)(int);` (a member function
    `f`) and `S ((int));` (clang's "expected member name or ';' after
    declaration specifiers"). The decl-specifier check
    (`at_special_declarator`) and the declarator-id
    (`names_constructor`) use the same rule (`ctor_params_follow`).
    `scan_qualifier` skips optional `template` keywords after `::` inside
    the nested-name-specifier (advancing only when `::` follows the
    component), so qualified constructor, destructor, and conversion-function
    declarators such as `A<T>::template Inner<U>::Inner()`,
    `A<T>::template Inner<U>::~Inner()`, and
    `A<T>::template Inner<U>::operator int()` are recognized as special
    declarators rather than type names while invalid constructor-name-as-type
    uses (`A<int>::template Inner<int>::Inner x;`) still fall through to type
    parsing (WP-4904).
    For `C::C(` the names after `(` are looked up with the scope of the
    qualifier's class entered, as the parameter-declaration-clause will
    be ([basic.scope.class]/1, [basic.lookup.unqual]/3; clang enters the
    declarator scope in `isConstructorDeclarator`): in
    `O::I::R::R(I::R &&)` the name `I` is found through the enclosing
    classes of `R`, so the declarator is a constructor and no access
    check of `O::I` runs outside the member's context (WP-1455).
    When the qualifier's class could not be entered (a class template:
    `template<class C, class T> foo<C, T>::foo(bar) {}`, `bar` a member
    typedef of the pattern), a name found nowhere is taken as that
    class's member type, so the declarator is a constructor (WP-1495).
    In a friend declaration an unqualified name after a dependent
    qualifier in the parentheses is not taken as a type (clang's
    `ImplicitTypenameContext::No`): `friend C(T::fn)();` declares a
    friend function `T::fn` returning `C`. A friend declaration with a
    type specifier never names a constructor (`friend void S(T);` in
    `S`); a member `int S();` in `S` is still a constructor declarator
    (with a return type, an error).
  - a simple-template-id naming the class as a constructor or
    destructor declarator-id in the member-specification (`X<T>();`,
    `~X<T>();`, CWG2237; `names_constructor_template_id`,
    `parse_cdtor_template_id`, WP-1466): valid before C++20; from C++20
    (where [class.ctor.general]/1 and [class.dtor]/1 no longer allow
    it) `template-id not allowed for constructor|destructor in C++20`
    (`ext_template_id_cdtor`, ExtWarn, `-Wtemplate-id-cdtor`, an error
    under `-pedantic-errors`), as GCC 16.1 does; clang 22 accepts it
    silently (spec/diag.md D18). The out-of-class
    `X<T>::~X<T>()` is checked the same way; `X<T>::X()` and
    `p->~X<int>()` are not template-ids as declarator-ids and stay
    silent. A template-id that names another specialization is an error:
    `~Y<int>()` in `Y<T>` is `expected the class name after '~' to name
    the enclosing class`, `X<int>()` in `X<T>` is `expected
    unqualified-id` (GCC rejects it too; clang 22 accepts it).
  - an attribute-specifier-seq right after the declarator-id
    (`declarator-id attribute-specifier-seq(opt)`, [dcl.decl.general]/4),
    for every kind of declarator-id: an identifier or qualified-id
    (`f [[deprecated]] (int)`, a member template `g [[nodiscard]] (T)`),
    an operator-function-id (`operator() [[nodiscard]] (int)`,
    `operator new [[a]] (size_t)`) and `~C [[a]] ()`. It lands in
    `Declarator::attrs`, so it appertains to the declared entity. After a
    conversion-type-id the attributes are parsed with the type (they
    appertain to the type, as in clang).
  - on a function chunk: cv-qualifiers and GNU `__restrict` (a
    duplicate warns `duplicate 'const' declaration specifier`; their
    locations in `Declarator::fn_qual_locs`), clang nullability keywords
    (kept only as `Declarator::fn_nullability`, spec/sema.md §4.1.1;
    WP-1091), a ref-qualifier, and an
    explicit object parameter (`this T self`, [dcl.fct]/6) in
    `Declarator::explicit_object`; in the tentative parse `this` followed
    by a decl-specifier starts a parameter-declaration-clause, so
    `void f(this int);` at namespace scope is a function declarator
  - in member context: virt-specifiers `override`/`final` (a repeat is
    `class member already marked 'X'`; `final` in a friend declaration
    is `'final' is invalid in friend declarations`) and a
    pure-specifier `= 0` (other initializers of a function are
    `initializer on function does not look like a pure-specifier`)
  - outside member context, `final`/`override` after a function
    declarator (and its requires-clause) are each `'X' specifier is not
    allowed outside a class definition` (`parse_virt_specifier_outside_class`)
    and skipped, so the declaration or definition goes on (WP-288)

  The parser peeks at `=`, `(` or `{` to set `init_style` *before* the
  declaration exists, because Sema needs it to create the `VarDecl`.
  Before C++11 a `{` sets none (clang's `ParseDeclarationAfterDeclarator`
  takes a braced-init-list only in C++11): the `;` is missing ("expected
  ';' at end of declaration" after the declarator) and `SkipMalformedDecl`
  skips the braces and the `;` (`int x{};`, `S b[n]{};` at `-std=c++98`;
  WP-1512, `tests/conformance/dcl.array/vla-initializer-cxx98.cpp`).
  Sema builds the type from the last chunk outwards ([dcl.meaning]).
  - A `(` after the declarator-id is a parameter list or a direct
    initializer by `is_cxx_function_declarator` (only where a direct
    initializer may follow; in member context it always starts a
    parameter list, since a member has no direct-initializer, and so it
    does after a template-id declarator-id, as clang's
    `mayBeFollowedByCXXDirectInit`: `template int v<char>(1);` is a
    function declarator, WP-406). A parameter that starts with no
    decl-specifier is "expected parameter declarator" (clang
    `err_missing_param`, exempt from deduplication). The clause ends
    there and the declarator stays valid: the missing `)` is reported at
    the same token, which skips to the `)`. It is a
    parameter list only if its contents parse as a
    parameter-declaration-clause: `T f(T a)`, `T f(T(a))`, `T f(T(*a))`
    and `T f(T())` declare functions, while `T x((a))`, `T x((T()))`,
    `T x((T(a)))` and `T x(T() + T())` declare variables (a
    parameter-declaration cannot begin with `(`, and no declarator is
    followed by `+`); the initializer's expression is then parsed as
    below (an ambiguous parenthesized type-id); when the choice was
    ambiguous the function chunk records it and Sema warns
    `-Wvexing-parse` (`parentheses were disambiguated as a function
    declaration` / `empty parentheses interpreted as a function
    declaration`, with clang's fix-it notes).
  - Parameters: `= initializer-clause` default arguments go to
    `act_on_param_default_init` (a default argument starting with `({`
    is `err_stmt_expr_in_default_arg`, skipped to `,`/`)`). In a member
    declarator whose function chunk applies to the name directly,
    default arguments and a parenthesized *noexcept-specifier* are
    saved instead (§2.4): the parameter gets `DefaultArg::Unparsed(=,
    arg)` (the `=` and the argument's first token), the declarator
    `late_noexcept`, and the chunk `ExcSpec::None` until replay. A friend
    function or friend template declared in the class has its
    *noexcept-specifier* saved too (WP-269); a qualified friend
    (`friend void N::f() noexcept(...)`) does not. The
    parameter-declaration-clause brackets `act_on_start_prototype` /
    `act_on_prototype_param` / `act_on_end_prototype` (closed after the
    trailing return type): each parameter is declared at its point of
    declaration and is in scope in the rest of the declarator
    (sema.md §4.3); a member's exception specification and trailing
    return type are bracketed by `act_on_start_this_scope` /
    `act_on_end_this_scope`. For a lambda closure class,
    `act_on_start_this_scope` pushes the enclosing class's `this` via
    `closure_enclosing_this(..., false)` rather than the closure type
    ([expr.prim.this]/2, [expr.prim.lambda.closure]/12; `Field` NSDMI
    gets enclosing class `this` with no capture check, a function owner
    gets `method_this_type`, and a static member function, static data
    member initializer, default argument, or class-scope `static_assert`
    pushes none; sema-lambda.md §4.2).
    An unnamed parameter (and an abstract `for`-range or condition
    declarator) is located where its name would be (`set_abstract_loc`,
    clang `ParseDirectDeclarator`): the first array bound, else the token
    after the declarator.
  - `-> type-id` after the exception specification is a trailing
    return type (`Chunk::Function::trailing`), required with a
    leading `auto` and diagnosed otherwise by Sema.
  - `decltype ( expression )` and `decltype(auto)` are type specifiers;
    the operand is unevaluated.
  - GNU `typeof` (`parse_typeof_specifier`; spec/sema.md §5.8):
    `__typeof`/`__typeof__` (and `typeof`, a keyword only under
    `-std=gnu++NN`, `Keywords::new(_, gnu)`) and
    `__typeof_unqual`/`__typeof_unqual__` (no `typeof_unqual` in C++)
    followed by the operand of `sizeof` (`parse_trait_operand`, clang's
    `ParseExprAfterUnaryExprOrTypeTrait`): `( type-id )`, or an
    unevaluated unary-expression, a parenthesized one taking its postfix
    suffix (`__typeof(x)(y)` is the type of the call `x(y)`). As an
    intentional extension (WP-3934), kiln accepts `__typeof_unqual` /
    `__typeof_unqual__` consistently as a type-id and decl-specifier
    starter in every disambiguated context (`tentative.rs`,
    `new_delete.rs`: template arguments, function parameter lists,
    `sizeof`, `alignof`, C-style casts, and parenthesized `new (...)`)
    as well as unambiguous contexts (`using`, `typedef`, `static_cast`,
    bare `new`, `catch`, `requires`). Clang 19 and 22 omit
    `kw___typeof_unqual` from their C++ tentative disambiguator while
    accepting it in unambiguous type-id positions, producing an
    inconsistent split (`expected expression` in template arguments,
    `sizeof`, casts, and `variable has incomplete type 'void'` for
    `void p(__typeof_unqual__(const int))`), while GCC 16.1 does not
    recognise `__typeof_unqual__` in C++ at all. Functional casts
    (`__typeof_unqual__(const int)(1)`) remain excluded
    (`is_simple_type_kw` in `expr.rs`), matching clang. Pinned by
    `tests/conformance/ext.gnu.typeof/unqual-type-id.cpp`.
    A concept name followed by `auto` or `decltype ( auto` begins a
    declaration in the statement disambiguator (`tentative.rs`), so
    `std::same_as<X> decltype(auto) r = e;` in a block is a constrained
    placeholder declaration (WP-169).
  - `_Atomic ( type-id )` (a clang extension in C++, C11 6.7.2.4) is a
    type specifier, built by `Sema::act_on_atomic_type` (array, function,
    reference, atomic and qualified operands are
    `sema_atomic_specifier_bad_type`). The bare `_Atomic` qualifier
    (WP-154) is parsed with the cv-qualifiers (`tentative.rs` treats it as
    a decl-specifier when not followed by `(`) and applied as clang's
    `BuildQualifiedType`: `_Atomic T` is `_Atomic(T)`, with the same
    operand checks.
  - The clang nullability qualifiers `_Nonnull`, `_Nullable`,
    `_Null_unspecified`, `_Nullable_result` (WP-398; keywords in every
    language mode, `keywords.rs`) are parsed where clang parses them: in
    a decl-specifier-seq (`DeclSpec::nullability`, in order, with their
    locations), after the `*` of a pointer or member-pointer declarator
    (with the cv-qualifiers, `parse_ptr_quals`) and after `&`/`&&`
    (`parse_ref_quals`), also in conversion-type-ids and new-type-ids.
    A declarator chunk's qualifiers go to `Declarator::push_chunk`, which
    records them against the chunk's index. They never start an
    expression and do not count as a type specifier (`int`-defaulting is
    unchanged); the statement disambiguator treats them as
    decl-specifiers and as ptr-operator qualifiers. Their meaning is in
    spec/sema.md §4.1.1. Not parsed: block pointers `^` (no `-fblocks`).
- **Array bracket qualifiers** (`parse_bracket_quals`, C17 6.7.6.2p1,
  WP-1287; clang `ParseBracketDeclarator`): after `[`, an optional
  `static`, cv/`restrict`/`_Atomic` qualifiers and nullability, and
  `static` again after the qualifiers, then `*` (when the `]` follows)
  or the bound. On a parameter's outermost array they are recorded on
  the declarator (`array_param_quals`, `array_stars`) for sema's
  adjustment (spec/sema.md §1.0.1); in C++ they are "... is a C99
  feature" errors, on an inner array "... non-outermost array type
  derivation", `static` without a bound or with `*` is its own error,
  and `[*]` outside a prototype is "star modifier used outside of
  function prototype". A nullability qualifier applies to the array
  and moves to the decayed pointer.
- **Exception specifications** (`parse_exception_spec`, after the
  function parameters, [except.spec]/1): at most one per declarator.
  - `noexcept` is `ExcSpec::BasicNoexcept`.
  - `noexcept ( constant-expression )` goes to
    `act_on_noexcept_spec(e, loc, start)` (spec/sema.md §4.7).
  - `throw ( [type-id-list] )` goes to `act_on_dynamic_exception_spec`;
    a missing `(` is `expected '(' after 'throw'`, and a type-id
    followed by `...` is a pack expansion (`act_pack_expansion_type`,
    [temp.variadic]/5), expanded at instantiation; an empty expansion
    is `throw()` (WP-722; C++17 rejects the whole form as for any
    dynamic specification, `except.spec/p1-dynamic-pack-expansion*.cpp`).
  - The attributes after a declarator's grouping `(` are parsed before
    deciding between grouping and a parameter list (clang
    `ParseParenDeclarator`): GNU ones are declarator attributes, as after
    a `*`, and a type-id applies GNU `noreturn` among them
    (`act_on_type_id_decl_attrs`; spec/types.md §5.4, WP-708).
  - A second specification is not consumed: the declarator ends and
    the next token is diagnosed by the caller.
- **`parse_simple_declaration`** handles the decl-specifiers, then
  init-declarators. Each one goes to `Sema::act_on_declarator`, then
  `parse_initializer`/`act_on_init` or `act_on_uninit`.
  - The first function declarator followed by `{`, `:`, `try`,
    `= default` or `= delete` is a definition
    (`parse_function_definition_after_declarator`): the body goes
    through `act_on_start_function_def`, `act_on_mem_initializers` (for
    a constructor, §4.1), the compound statement and
    `act_on_finish_function_def`; `= default;` / `= delete;` /
    `= delete("reason");` (P2573) go to `act_on_defaulted` /
    `act_on_deleted`. When Sema made no function the body is skipped.
    Where a definition is not allowed (block scope), `{` is
    `function definition is not allowed here`. A block-scope
    template-declaration whose declaration is a function definition
    (`block_template_function_body`: past the template heads, a
    declarator with a parameter list and then `{`, not a class, concept,
    alias, `= ...`, `;` or function-try-block) gets the same error at
    the `{` under clang 22 and its body is skipped; any other
    block-scope template-declaration is
    `sema_template_outside_namespace_or_class` at `template` (clang 19:
    `expected expression` for both; WP-1091). This includes `template<>`
    explicit specializations; `template` with no `<` (an explicit
    instantiation, [temp.explicit]/3) is `expected '<' after 'template'`
    after the keyword under clang 22 (clang 19: `expected expression` at
    `template`), and the statement is skipped (WP-1745).
  - A namespace-definition at block scope ([namespace.def.general]/2;
    `block_scope_namespace`, clang's `ParseNamespace`): attributes and
    the (nested) name are read; a missing `{` is `expected '{'` (or
    `expected identifier or '{'` with no name) at the token in its place
    and the statement goes on from there; otherwise `namespaces can only
    be defined in global or namespace scope` at the `{` and the braced
    body is skipped (WP-1745).
  - `= delete` / `= default` on a later declarator or a non-function:
    `'= delete' is a function definition and must occur in a
    standalone declaration`, `only functions can have deleted
    definitions`, `only special member functions and comparison
    operators may be defaulted`.
  - A declarator whose special declarator-id was malformed
    (`operator;`) takes the error type, so no `a type specifier is
    required` follows. Neither does a declarator with no name at all
    (`group_base_type`, `member_base_type`): clang reports only
    "expected unqualified-id" (or, in a class, "expected member name or
    ';' after declaration specifiers", highlighting the
    decl-specifier-seq from any leading attribute-specifier-seq) and never
    builds the type. A simple-declaration whose declarator has no name is
    then skipped by `skip_malformed_decl` (clang's `SkipMalformedDecl`: a
    braced group ends it). So a linkage-specification outside namespace
    scope ([dcl.link]/4: `extern "C" void f();`, `extern "C++" { ... }`
    at block scope, `extern "C"` in a class) is the one error at the
    string literal, as in clang
    (`dcl.link/linkage-spec-namespace-scope-only-errors.cpp`).
  - At namespace scope a declaration with no decl-specifiers whose
    first token is a name followed by `;`, `=`, `,`, `[`, `(` or `{`
    (`at_implicit_int_declarator`; `y;`, `y();`) is a declarator, not
    `expected unqualified-id`: Sema reports `a type specifier is
    required for all declarations` at the name and declares it as an
    invalid `int` (clang's implicit-int recovery, WP-371).
  - Group stickiness (clang's `Declarator::InvalidType` surviving
    `Declarator::clear`): after a declarator without a type, or one whose
    type named an unexpanded pack (`Sema::take_declarator_type_invalid`,
    spec/sema-templates.md), the later declarators of the group are
    parsed but not declared and take no initializer.
  - A declaration with no declarator (`struct S;`,
    `union { int a; };`) goes to `act_on_decl_spec_only`.
  - That call returns the implicit object of an anonymous union, if
    any, which then joins the `DeclStmt`.
- **GNU `__extension__`** before a declaration at namespace, class or
  block scope (a member-declaration, or a block declaration whose
  first token after the run starts one) silences default-off extension
  diagnostics for the whole declaration, including with
  `-pedantic-errors` or an explicit warning flag. The unary operator
  applies the same rule to its operand. Default-on extensions use
  their normal warning mapping. A diagnostic marked as a substitution
  failure reaches the SFINAE trap before suppression (WP-4139).
  `Parser::enter_extension` and `leave_extension` count nesting in
  `Sema::extensions_silenced`, a transient snapshot field (WP-1466).
  Unlike clang, an extension diagnostic that kiln issues
  only when the declaration is first parsed is not re-issued at a
  template's instantiation. libc++ `__extension__ using`, libstdc++
  `__extension__ template<>` (WP-237). At namespace
  scope only, it is also dropped before an asm-declaration (libstdc++
  `__extension__ asm(...)`, WP-271); in a class or block `asm` after it
  is an error, as clang.
  `tests/conformance/ext.gnu.extension/`. Elsewhere it is a
  decl-specifier or the unary operator. After `(`, it starts a type
  (a cast or a parenthesized type-id) only if a decl-specifier follows
  the `__extension__` run (clang `isCXXDeclarationSpecifier` skips it
  and looks at the next token): `(__extension__ reinterpret_cast<T(*)[n]>(p))`
  is a parenthesized expression (libstdc++ 16 `<bits/stl_construct.h>`;
  WP-525, `ext.gnu.extension/extension-paren-expr.cpp`).
  The unary operator is kept as a `UnaryOperator` with
  `UnaryOp::Extension` (clang `UO_Extension`), not dropped: sema, the
  Oven and codegen look through it (it has its operand's type, value
  category, bit-field-ness and constant value), but the operand is no
  longer an id-expression, so `decltype(__extension__ x)` is `int &`
  and mangles `DT` (WP-1029, `ext.gnu.extension/extension-transparent-run.cpp`).
- **Pack-index type as a functional cast:** a one-token type name
  followed by `...[ balanced ]` and then `(` or `{` is a
  simple-type-specifier starting an explicit type conversion
  ([expr.type.conv]), so `T...[0]{}` and `T...[0]()` parse
  (WP-1029, `dcl.type.pack.index/functional-cast-run.cpp`).
- **`__restrict` on a reference declarator:** `restrict`, `__restrict`
  and `__restrict__` after `&`/`&&` in a declarator are consumed and
  dropped, as clang (which keeps the qualifier only on pointers and
  diagnoses nothing for a reference; libstdc++ 16 `<cxxabi.h>`
  `__upcast_result& __restrict`; WP-525, `dcl.ref/restrict-reference.cpp`).
- **GNU asm labels** (`parse_asm_label`, clang's
  `ParseSimpleAsm(ForAsmLabel)`): `asm`/`__asm`/`__asm__` `(`
  string-literal... `)` after a declarator, before its attributes and
  initializer. Adjacent literals concatenate ([lex.string]/7); the
  result is stored in `Declarator::asm_label` (the literal's `ExprId`
  and the span of its tokens) for Sema (spec/sema.md §4.2).
  - A missing `(` is `expected '(' after 'asm'`; a missing literal is
    `expected string literal in 'asm'`; a wide, Unicode or empty literal
    is `cannot use {unicode|wide|an empty} string literal in 'asm'`.
  - In a simple declaration a malformed label drops the declarator (the
    parser skips to the `;`, clang's `ParseAsmAttributesAfterDeclarator`);
    in a member declaration it skips to the next `,`.
  - The first declarator of a simple declaration, when it is a function
    declarator, also takes GNU `__attribute__((...))` before its label
    (clang's `ParseDeclGroup`, WP-384): `void f() __attribute__((noinline))
    asm("lbl");` as well as `void g() asm("lbl2")
    __attribute__((noinline));`. A variable or member declarator does not
    (`expected ';' after top level declarator` / `at end of declaration
    list` at the `asm`, as clang). `tests/codegen/asm_label_gnu_attrs.cpp`.
  - Every declarator after the first, in a simple declaration and in a
    member declaration, may begin with GNU `__attribute__((...))`, which
    applies to that declarator (clang `ParseDeclGroup`,
    `ParseCXXClassMemberDeclaration`, WP-1301): `int a, __attribute__((x)) b;`.
    `tests/conformance/dcl.attr.grammar/gnu-attributes-on-later-declarator.cpp`.
  - A function declarator with a label is never a definition: a
    following `{` is parsed as an initializer, which Sema rejects
    (`illegal initializer`).
  - A malformed braced initializer without `=` (`T x{…}`) is skipped
    through its `}` and the declaration continues, as clang's
    `ParseBraceInitializer` does.
- **GNU extensions: `static template` / `inline template`**
  (`parse_external_declaration_inner`, WP-1495): GCC's explicit
  instantiation with `static` or `inline` before `template` (instantiate
  without the vtable and static data members, or as inline) at namespace
  scope in C++. As in clang 22 the keyword is ignored with `ignoring
  'static|inline' keyword on explicit template instantiation`
  (`parse_static_inline_explicit_inst_ignored`, a warning in
  `-Wstatic-inline-explicit-instantiation`) and the rest is parsed as a
  template-declaration, so `static template<class T> void f(T);` is
  still an ordinary template. [temp.pre]/1 puts no decl-specifier before
  `template`, so `inline template<class T> void f();` is ill-formed, and
  GCC 16.1 rejects it; kiln keeps clang 22's plain warning (not promoted by
  `-pedantic-errors`, an error under `-Werror`), a documented difference
  (WP-1536; `temp.pre/decl-specifier-before-template*.cpp`). Any other
  decl-specifier there (`constexpr`, `virtual`) is `expected
  unqualified-id`, `friend` also `'friend' used outside of class`.
- **`export` before C++20** (`parse_export_template`, WP-1744): C++03
  [temp]/1 allowed `export` before a template head; C++11 removed exported
  templates and kept the keyword ([diff.cpp03.temp]). As clang's
  `ParseTemplateDeclarationOrSpecialization`: `export template <...>` (at
  namespace scope, also after an enclosing template head, on an explicit
  specialization) is `exported templates are unsupported`
  (`parse_template_export_unsupported`, a warning in no group) at `export`
  and is parsed as if `export` were absent; `export` not followed by
  `template` is `expected template` (`parse_expected_template`) at the next
  token, which then starts the declaration; `export template` without `<`
  is `expected '<' after 'template'` and the declaration is skipped
  (`temp.export/export-*.cpp`). From C++20 on `export` starts an
  export-declaration ([module.interface]).
- **Tags** (`parse_tag_specifier`):
  - `act_on_tag(kind, name, TagUse, …)`. `TagUse` is reference,
    declaration, definition or friend, decided by the next token, as in
    [dcl.type.elab]. A named class followed by `final` and `{` or `:`
    is a definition; a repeated `final` is `class already marked
    'final'`. `friend class X;` (or `friend class X` followed by `,` or `...`
    in a friend-type-specifier-list) is `TagUse::Friend`; a friend that
    would define a class is `cannot define a type in a friend
    declaration` and is skipped. An unqualified `friend class T;` whose
    name is a template parameter is `declaration of 'T' shadows template
    parameter` ([temp.local]/6, `check_template_param_shadow` in
    `act_on_friend_tag`, WP-367) and declares a new class `T`, so
    `friend class Ts...;` then expands no pack
    (`temp.local/p6-friend-class-shadow.cpp`).
  - Then `act_on_tag_attrs` for the class-head or enum-head attributes.
  - clang nullability on classes (WP-554): after a class-key (not `enum`),
    `_Nullable` may appear any number of times, mixed with the attributes
    there, as in clang's `ParseClassSpecifier`. Each one is a keyword
    attribute `AttrKind::TYPE_NULLABLE` (`act_on_class_nullable`), and a
    union is rejected with "'_Nullable' attribute only applies to
    classes". `at_partial_specialization` skips it, so `template<> class
    _Nullable X<int>` is an explicit specialization. The other
    nullability keywords are not parsed there. spec/sema.md §4.1.1 says
    which class types may then carry a nullability qualifier
    (`tests/conformance/dcl.type.class/nullability-on-classes-*.cpp`).
  - `class-key nested-name-specifier template simple-template-id`
    ([dcl.type.elab]/1; `parse_tag_template_kw`, WP-1495, WP-4859): after a
    dependent qualifier the name is a dependent template-id type
    (`friend class T::template X<int>;`), except in a non-friend template
    declaration when the name resolves to a member `ClassTemplate` and the
    template argument list is followed by a class-head token (`{`, `:`, `;`,
    `[[`, or `final`), in which case `template` is consumed, its span is
    recorded in `tag_template_kw`, and parsing continues on the class-head
    specialization path (`struct A<T>::template Inner<U*> {};`); after a
    non-dependent qualifier that names a class template it likewise records
    `tag_template_kw` and enters the class template-id tag path; a name that
    is not a template is `'X' following the 'template' keyword does not refer
    to a template` with a `declared as a non-template here` note, and a name
    with no `<` is the missing template argument list error. `enum` takes no
    `template`.
  - After `template<>`, a class-key with a name `Q::identifier` whose
    qualifier is a typedef or alias of a class template specialization
    (`at_spec_member_tag_decl`) declares an explicit specialization
    of that specialization's member class, as with the template-id
    spelled out ([temp.expl.spec]/1; WP-775,
    `temp.expl.spec/member-class-via-typedef-run.cpp`).
  - Then the body:
    - `parse_record_body` (§4.1) holds the base clause, member
      declarations, bit-fields and nested records.
      `act_on_finish_record_definition(r, then_semi)` is told whether a
      `;` follows, which decides whether an unnamed class is anonymous.
    - After a class or enum definition the next token must be able to
      follow the type (clang's `isValidAfterTypeSpecifier`); otherwise
      `expected ';' after struct|class|union|enum` at the end of the
      `}` and a `;` is injected (§2.4), so the next declaration parses
      normally. An enum in a member declaration may be followed by `:`
      (a bit-field).
    - `parse_enum_body` holds enumerators, with an optional fixed
      underlying type and `enum class`/`enum struct`. GNU attributes
      right after the closing `}` (`enum E { ... } __attribute__((packed));`)
      are read there and given to `act_on_record_trailing_attrs` before
      `act_on_finish_enum_definition`, as clang's `ParseEnumBody`
      (WP-432).
- **Namespaces:**
  - `namespace N { }`, `inline namespace`, `namespace A::B { }`, and
    unnamed namespaces (§sema 4.6)
  - `extern "C" { }` and `extern "C" decl` (`parse_linkage_spec_with`).
    GNU `__attribute__((...))` specifiers before the `extern` (detected
    by `at_gnu_attrs_before_linkage_spec`) belong to the contained
    declaration's decl-specifiers, as in clang, where `ParseLinkage`
    runs with the outer DeclSpec: for `extern "C" decl` they are handed
    on through `lead_decl_attrs` (`__attribute__((section("s"))) extern
    "C" int f(int);` puts `f` in section `s`), and before a braced body
    they are accepted and dropped. A `[[...]]` or `alignas` list there,
    alone or among the GNU ones, is `an attribute list cannot appear
    here` at its start (clang `ProhibitAttributes`), and the
    declaration is still parsed (WP-777, [dcl.link]/2;
    `dcl.link/gnu-attributes-before-linkage-spec.cpp`,
    `dcl.link/attribute-list-before-linkage-spec-errors.cpp`,
    `tests/codegen/linkage_spec_gnu_attrs.cpp`).
    The language is the concatenation of the adjacent string literals
    ([lex.string]/7: `extern "C" ""` is C linkage). A language other
    than `C` and `C++` ([dcl.link]/3, implementation-defined) is clang's
    `unknown linkage language` at the first string and makes no linkage
    specification: the declarations are parsed in the enclosing context
    with C++ linkage (`Sema::act_on_start_linkage_spec` returns `None`;
    WP-1745, `dcl.link/unknown-language-errors.cpp`,
    `dcl.link/concatenated-language-string-run.cpp`).
  - `using namespace N;`
- **Using-declarations and aliases** (`parse_using`, spec/sema.md §4.8):
  - `using a::x, ::b::y;`: each declarator is a nested-name-specifier
    (`parse_nested_name_nns`, which also builds the specifier as
    written) and an unqualified-id (an identifier, an operator-function-id
    or a conversion-function-id, WP-149) with an optional `...`, passed to
    `Sema::act_on_using_declarator` one at a time as a `DeclName`.
    - `typename` declarators (outside a class) and destructor names are
      "not supported yet".
    - A missing name is `expected unqualified-id`; a missing `;` is
      `expected ';' after using declaration`.
  - `[[clang::using_if_exists]]` is accepted before `using` (at
    namespace and class scope; `at_attributed_using`) and after a
    declarator. Both placements are a clang extension and warn `ISO C++
    does not allow an attribute list to appear here`, as clang does;
    GNU `__attribute__((using_if_exists))` after the declarator does
    not warn.
  - `using enum [qual] name;` classifies the name and calls
    `Sema::act_on_using_enum`. No name: `using enum requires an enum or
    typedef name`. Missing `;`: `expected ';' after using-enum
    declaration`.
  - `namespace Q = [qual] target;` at namespace and block scope calls
    `Sema::act_on_namespace_alias`. A target that is not a name is
    `expected namespace name`; a missing `;` is `expected ';' after
    namespace name`.
- **`static_assert(cond[, msg])`:** the message is optional (C++17).
  The message is an unevaluated string literal when every token up to
  the `)` is a string literal without a ud-suffix (clang 22's
  lookahead); otherwise it is a constant-expression handed to Sema
  (P2741, [dcl.pre]/10), and before C++26 that is
  `parse_ext_static_assert_user_message` (`-Wc++26-extensions`).
  A string message that has an error (an invalid escape, a prefix), or
  a message expression that contains errors, drops the declaration
  (spec/sema.md §4.6, "Unevaluated strings with errors").
- **Varargs ellipsis without a comma** ([dcl.fct]/3,
  [depr.ellipsis.comma], C++26 P3176): in C++26, `(int...)` or
  `(int n...)` — a `...` that follows a parameter-declaration without a
  comma and does not make that parameter a pack — warns
  `parse_deprecated_missing_comma_before_ellipsis`
  (`-Wdeprecated-missing-comma-variadic-parameter`, in `-Wdeprecated`)
  at the `...`. A lone `(...)`, `(int, ...)` and a function parameter
  pack are not deprecated. Before C++26, nothing.
  In every mode, when the parameter before that `...` has its own pack
  `...` (`(Ts......)`, `(Ts...a...)`) or a type naming an unexpanded
  pack, clang's `-Wambiguous-ellipsis` follows (WP-364, clang
  `warn_misplaced_ellipsis_vararg`, after the deprecation in C++26):
  `'...' in this location creates a C-style varargs function` at the
  `...` (`, not a function parameter pack` appended when the parameter
  has no `...` of its own), a note `preceding '...' declares a function
  parameter pack` at the pack's `...` (or `place '...' immediately
  before declared identifier` / `here` at the name or the declarator),
  and `insert ',' before '...' to silence this warning` at the `...`.
  Tests: `dcl.fct/p3176-ambiguous-ellipsis.cpp` (C++23),
  `dcl.fct/p3176-variadic-comma.cpp` (C++26, clang >= 22).
- **Misplaced pack ellipsis** ([dcl.decl.general]/4, [temp.variadic]/5,
  WP-374, clang `DiagnoseMisplacedEllipsisInDeclarator`): a `...` after
  a parameter's complete declarator whose (unadjusted, non-placeholder)
  type names an unexpanded pack — `Ts a...`, `Ts (*)()...`, `Ts[2]...`,
  `Ts......a` — is consumed and diagnosed at the `...`:
  `parse_misplaced_ellipsis_in_declaration`, `'...' must immediately
  precede declared identifier` (named) or `'...' must be innermost
  component of anonymous pack declaration` (abstract). The parameter
  becomes the pack (unless it already has its own `...`), so calls and
  template arguments then work without further errors. Exceptions,
  where the `...` stays the varargs `...` above: a function parameter
  whose declarator has its own `...` and the `...` is followed by `)`
  (`(Ts......)`), and in a lambda any `...` followed by `)`
  (`[](Ts a...)`) — clang's observable split. In a parameter, `(` then
  `...` starts a nested parameter list (an abstract function declarator)
  only for `(...)`; `(...x)` groups a pack's declarator-id
  ([dcl.decl.general]/4, `is_param_list_start`). For a non-type template
  parameter (no varargs there) every such `...` is the error, unexpanded
  pack or not (`template<int a...>`); `Ts......a` then fails at `a`
  (`expected ')'` / `expected ',' or '>' in template-parameter-list`).
  As in clang, which emits the error inside the declarator, the check is
  syntactic and runs before the parameter's Sema action
  (`Sema::declarator_has_unexpanded_pack(ds, d)`, clang's
  `containsUnexpandedParameterPacks(Declarator&)`: the named type, an
  array bound, a function chunk's parameter types, `noexcept` operand or
  trailing return type), so the error precedes any diagnostic of the
  parameter's type or specifiers (WP-385), and the `...` is the
  declarator's own from then on. Known gap: when that type diagnostic
  makes the type invalid (`Ts a[-1]...`), clang's recovered type is `int`
  and it adds `type 'int' of function parameter pack does not contain any
  unexpanded parameter packs`; kiln's error type suppresses that
  follow-on. Tests: `dcl.fct/misplaced-pack-ellipsis.cpp` (function,
  member, friend and lambda parameters), `temp.param/misplaced-pack-ellipsis.cpp`,
  `dcl.fct/misplaced-pack-ellipsis-order.cpp` (the order with a second
  error).
  In a lambda, `[](Ts a...)` keeps the varargs reading, so the lambda's
  call operator names the unexpanded `Ts`: the enclosing initializer is
  then "initializer contains unexpanded parameter pack 'Ts'" ("expression
  contains ..." for an expression statement; spec/sema-templates.md §2.7; `temp.variadic/p5-lambda-param-unexpanded.cpp`).
  An abstract declarator's location (`Declarator::abstract_at`, used by
  the -Wambiguous-ellipsis "place '...' here" note) is where its identifier would go
  at the innermost position, as clang's identifier location: set by
  `parse_direct_declarator` when nothing names it, else the first array
  bound or the next token (WP-385).
- **Template template parameter kinds** (P2841R7 [temp.param]/1,
  WP-746, `parse_template_template_param` in `templ.rs`): after the
  template-head of a template template parameter, `concept` makes a
  concept-tt-parameter and `auto` a variable-tt-parameter
  (`template<class> concept C`, `template<class> auto V`); the rest is
  the type-tt-parameter grammar (named or unnamed, `...` pack, `=`
  default). The keys are recognised only at `-fclang-compat=22` (at 19
  they reach the existing "expected 'class'" path, as clang 19). Before
  C++26 each is an error with clang 22's wording,
  `parse_ext_concept_template_param` "concept template parameter is a
  C++2c extension" / `parse_ext_variable_template_template_param`
  "variable template template parameter is a C++2c extension", at the
  key, and the parameter is still declared with its kind. The parser
  records the kind with `Sema::act_on_ttp_kind(p, kind, loc)`
  (spec/sema-templates.md §2.1.1). A default argument that names a
  concept or variable template is a template name when the parameter's
  kind is not Type (`Sema::ttp_kind(p)`); for a type-tt-parameter it is
  `act_on_wrong_kind_ttp_default`. In a template-argument-list a bare
  concept or variable-template name (ending the argument, no `<`) is a
  template-name argument at clang compatibility 22, as clang's
  `ParseTemplateTemplateArgument`; Sema then checks it against the
  parameter's kind ([temp.arg.template]). At 19 a bare concept stays
  "too few template arguments for concept". Tests:
  `temp.param/concept-variable-ttp.cpp`,
  `temp.param/concept-variable-ttp-cxx23.cpp`,
  `temp.param/concept-variable-ttp-defaults-errors.cpp`.
- **Initializers** (`parse_initializer`, crate-visible):
  - `= expr`, `= { … }`, `( expr )` and `{ … }`
  - designated initializers `.x = …` (C++20)
  - The result is a `kiln_sema::Initializer` tree.

### 4.1 Classes (`class.rs`)
- **Class body** (`parse_record_body`, clang's `ParseCXXMemberSpecification`):
  `act_on_start_record_definition`, then `act_on_class_final` for a
  class-virt-specifier, then `act_on_base_specifiers` (always, with an
  empty slice when there is no base clause), the members, `}`, any GNU
  `__attribute__((...))` run right after it (`act_on_record_trailing_attrs`:
  they appertain to the class, WP-416; spec/sema.md §4.5) and
  `act_on_finish_record_definition`. A missing `{` after a base clause
  is `expected '{' after base class list`; the class is still finished.
- **Base clause** ([class.derived]): `[attrs] [virtual] [access]
  [virtual] class-or-decltype [...]`; a second `virtual` is
  `duplicate 'virtual' in base specifier`. Each base becomes a
  `BaseSpecInfo`. A class-or-decltype is a decltype-specifier, a
  simple-template-id or a (possibly qualified) class-name; the qualifier
  may begin with `decltype(e)::` (WP-119). The class-name is a
  type-only lookup ([class.derived.general]/2; `classify_nested_name`,
  as clang's `getTypeName` with `isClassName`): a function or variable
  of the same scope that hides the class from ordinary lookup does not
  hide it here (WP-686).
- **Member declarations** (`parse_member_declaration`, clang's
  `ParseCXXClassMemberDeclaration`):
  - leaders: `;`, `public:`/`protected:`/`private:` (a missing `:` is
    `expected ':'`; `act_on_access_spec`), `static_assert`, `using`,
    `template` (unsupported), and access declarations: one or more
    `name ::`, then an identifier and `;`, or `operator` up to a `;`
    before any `{` or `(` (but `operator()`) (`A::f;`, `T::m;`,
    `A::B::f;`, `A::operator int;`; `at_access_declaration`, scanned only
    after a name followed by `::`; clang's tentative parse in
    `ParseCXXClassMemberDeclaration`, WP-1466). A name followed by `<`
    starts the scan too and template arguments in the qualifier are
    skipped (`I<T>::B::f;`, WP-1495; from C++11 too since WP-1513, so
    `B<T>::f;` gets clang's error rather than a parse error: a member
    whose type is a template-id costs one argument-list skip). C++98
    [class.access.dcl] made them deprecated (`access declarations are
    deprecated; use using declarations instead`, `-Wdeprecated`); from
    C++11 they are ill-formed (`ISO C++11 does not allow access
    declarations; use using declarations instead`), reported at the
    unqualified-id, both as clang 22 (GCC 16.1 warns in every mode). Each
    is then parsed as the using-declaration it means
    (`parse_using_declaration`), so access to the member is adjusted.
    Before C++11 one naming a constructor (`B::B;`, `D<T>::D;`) gets no
    warning, only sema's `using declaration cannot refer to a
    constructor`, which a C++98 `using B::B;` gets too (clang
    `ActOnUsingDeclaration`; WP-1513, `namespace.udecl/using-constructor-cxx98.cpp`).
  - `decl-specifier-seq ;`: `act_on_friend(ds, base, None, loc)` for
    `friend class X;`, else `act_on_decl_spec_only`.
  - No decl-specifiers and no special declarator: a name followed by
    `;`, `=`, `,`, `[`, `(` or `{` (`at_implicit_int_declarator`) is
    parsed as a member-declarator and declared as an invalid `int`
    member (data member or, for `y();`, member function, so `S::y`
    resolves and its uses are silent) after `a type specifier is
    required for all declarations` at the name, once per declarator
    (clang's implicit-int recovery, `err_missing_type_specifier`;
    WP-371). Otherwise (`member_without_type`, WP-367) `()` is
    `expected member name or ';' after declaration specifiers` at the
    `)` (clang's parenthesized declarator), anything else at the token,
    and the declaration is skipped to its `;`.
    `class.mem/member-without-type.cpp`,
    `dcl.type/missing-type-specifier-implicit-int.cpp`.
  - A friend-type-specifier-list ([class.friend]/3, P2893, WP-359): with
    `friend` and the next token `...` or `,`, `parse_friend_type_list`
    takes each friend-type-specifier, an optional `...`, and calls
    `act_on_friend_type(ds, base, ellipsis, friend_loc)`. The later
    specifiers are parsed by `parse_decl_specifiers_from(Member,
    Some(friend_loc))`, so `friend` applies to them and an elaborated
    `struct A` before `,` or `...` is `TagUse::Friend`. A specifier with no
    type is `a type specifier is required for all declarations` (skipped
    to `;`); a missing `;` is `expected ';' after friend declaration`,
    with nothing skipped: the rest is parsed as the next member
    declaration (clang's `ExpectAndConsume`; `friend A, B int y;` goes on
    with `y;`, `class.friend/p2893-recovery.cpp`).
    Before C++26 the list warns `parse_ext_variadic_friend` ("variadic
    'friend' declarations are a C++2c extension", `-Wc++26-extensions`)
    at its first `...` or `,`.
  - member-declarators: each goes to `act_on_declarator` with
    `DeclaratorContext::Member` (or `act_on_friend` with the declarator
    for a friend). A bit-field `: width` may carry a default member
    initializer (C++20); an unnamed one may not (`anonymous bit-field
    cannot have a default member initializer`). A missing `;` is
    `expected ';' at end of declaration list`; an unparseable
    declaration is skipped as clang's `SkipMalformedDecl` does.
  - A function definition's body, ctor-initializer included, is saved
    (§2.4) when Sema made the function; `= default`/`= delete` and
    `= 0` are handled in place. A static data member's initializer is
    parsed in place (it is not a complete-class context).
  - A default member initializer (`= x` or `{x}`) is saved; the field
    is created first, with its `InitStyle`.
- **Delayed parsing.** The parser keeps a stack of `LateClass { record,
  items }`, one per class being defined. Items are, in declaration
  order: `Method` (saved default arguments and noexcept of a member
  function), `Nsdmi`, `Body`, and `Nested(LateClass)` for a nested class
  with items. After the outermost class's `}` and
  `act_on_finish_record_definition`, three phases run over the class
  tree (clang's `ParseLexedMethodDeclarations`,
  `ParseLexedMemberInitializers`, `ParseLexedMethodDefs`). Each class
  that has items of the phase is re-entered with
  `act_on_start_delayed_class` / `act_on_finish_delayed_class`, the
  nested ones inside their parent's, in declaration order:
  1. **Method:** `act_on_start_delayed_method(f)`, then each default
     argument (`act_on_param_default_arg(p, e)`; leftover tokens are
     `unexpected end of default argument expression`; a braced default
     argument is parsed as an *initializer-list* and goes to
     `act_on_param_default_list(p, list)`, WP-136) and the *noexcept-specifier*
     (`act_on_exception_spec(f, spec)`; leftovers are `unexpected end of
     exception specification`), then `act_on_finish_delayed_method(f)`.
  2. **Nsdmi:** `act_on_start_field_init(field)`, the initializer, then
     `act_on_field_init(field, init)` if it parsed (not for a field Sema
     marked invalid).
  3. **Body:** the function definition as at namespace scope (§4).
  Then `act_on_finish_class_contexts(r)`. A nested class finishes its
  definition at its own `}` but replays with the outermost class. A
  lambda (`parse_lambda_expr`) or `consteval` block
  (`parse_consteval_block`) written inside a class body (for example in
  a `static constexpr` initializer or a `decltype([...])` field type)
  saves and clears both `late` and `late_fn`, giving it its own
  delayed-member queue: local classes inside it replay at their own
  closing `}` before the lambda or block scope closes rather than with
  the outermost class, and the lambda's declarator never delays default
  arguments or `noexcept` onto an enclosing member declarator
  (WP-4097). The exact call sequences are the `#[cfg(test)]` trace
  tests in `class.rs` (§10).
- **Ctor-initializers** (`parse_mem_initializer`, [class.base.init]):
  `mem-initializer-id ( expression-list ) | braced-init-list [...]`,
  separated by `,` (a missing one between two initializers is `missing
  ',' between base or member initializers`). The id is a `MemInitId`:
  an identifier, or a type for a qualified class name or a
  decltype-specifier (`decltype(e)(args)`, class-or-decltype; a dependent
  one is resolved at instantiation, and a type that is not a class is
  `constructor initializer ... does not name a class` in sema;
  `decltype(auto)` is `'decltype(auto)' not allowed here` and counts as
  a failed initializer, `QualType::ERROR`, so no implicit base or member
  initializers are added — a constant evaluation of that constructor
  sees the bases it does not initialize as never constructed); a
  qualified non-type is clang's `member initializer 'x' does not name a
  non-static data member or base class`. Oven notes differ (WP-385,
  diagnostics of an already rejected constructor; the same for
  `decltype(t)(t)` naming a non-class in a non-template): clang reports
  `constructor of base class 'B' is not called` at the base-specifier and
  a later read of a base member as `read of object outside its
  lifetime`; the Oven models the unconstructed base's fields as
  uninitialized instead (`subobject 'v' is not initialized`, `read of
  uninitialized object`). The parse and Sema sides match clang. All initializers go to
  one `act_on_mem_initializers(ctor, inits, colon)`; a constructor
  without a ctor-initializer gets an empty slice at its `{`. A
  ctor-initializer on a non-constructor is `only constructors take base
  initializers`.
- **`this`** goes to `act_on_this(loc)`.

## 5. Expressions (`expr.rs`)
- **Binary operators** use operator-precedence parsing
  (`parse_expr_prec(min)`) with clang's `prec::Level` values, from
  comma (1) to pointer-to-member (15).
  - Assignment and `?:` are right-associative.
  - The middle operand of `?:` is a full expression.
- **Below a cast-expression**, parsing is recursive descent:
  - `parse_cast_expr` handles the unary operators, `sizeof`/`alignof`,
    `noexcept ( expression )` (`parse_noexcept_expr`: the operand is
    parsed between `enter_unevaluated`/`exit_unevaluated`, then
    `act_on_noexcept_expr`; a missing `(` is `expected '(' after
    'noexcept'`), and `(type-id) cast-expression` when
    `is_cxx_type_id_at(pos + 1, InParens)` says the parentheses hold a
    type-id. `( type-id ) { ... }` is a compound literal instead
    (`act_on_compound_literal`), followed by postfix operators as in
    clang's `ParseCompoundLiteralExpression`; after `sizeof` or
    `alignof` too, where it is the operand expression
    (`trait_type_or_literal`; `sizeof (struct S){ 0 }.m`), but not after
    GNU `typeof`, whose `( type-id )` may precede a function body.
  - When that type-id was *ambiguous* (the second flag: the abstract
    declarator could also be an expression, `(T())`, `(T(*)())`), the
    tokens after the matching `)` decide ([dcl.ambig.res]/2,
    [expr.cast]; clang's `ParseCXXAmbiguousParenExpression`,
    `ambiguous_paren_is_cast`): a `{` makes it a compound literal, `(`
    `)` makes it an expression, and any other token is a cast exactly
    when it can begin a cast-expression (`starts_cast_expr`, the tokens
    clang's `ParseCastExpression` accepts without `NotCastExpr`:
    literals, identifiers and the keywords that start a primary or
    unary expression or a functional cast, `(`, `[`, `::`, `^^`, `[:`,
    and the unary operators `++ -- & && * + - ! ~`; after a run of
    `++`/`--` the next token decides the same way, as clang's
    `ParseCastExpression` recurses, so `(T())++;` is a postfix increment
    of a parenthesized expression, WP-1466). So `(T())x` and
    `(T())*x` are casts, while `(T());`, `(T())/x`, `(T())()` and the
    direct-initializer `T x((T()))` (libc++ `count_new.h`'s
    `MemCounter counter((MemCounter::MemCounterCtorArg_()))`) are
    parenthesized expressions. Unlike clang, kiln decides by looking
    ahead without parsing the operand first; the only difference is
    that the cast's type is built before its operand.
  - `throw [assignment-expression]` (the operand is optional before
    `)`, `]`, `}`, `;`, `,` and `:`) and `typeid ( type-id |
    expression )`, disambiguated with `is_cxx_type_id`; the operand of
    a type-id-shaped `typeid` is unevaluated.
  - Then postfix operators (`parse_postfix_suffix`): calls, subscripts,
    `.`, `->`, `++`, `--`. A call argument may be a braced-init-list
    (`act_on_braced_arg`, converted once the parameter type is known).
    A member destructor name may be a template-id, `p->~C<T>()`
    ([expr.prim.id.dtor]/1): the template-id is parsed as a type and
    passed to `Sema::rebuild_member_destructor` (WP-149). A qualified
    one, `x.N::~T()`, is parsed with the nested-name-specifier as the
    qualifier; when the object is not of class type or is dependent
    (`Sema::may_be_pseudo_destructor`) and the designator is
    `[nns] type-name :: ~ type-name`, the last `type-name ::` is not a
    nested-name-specifier but the pseudo-destructor's first type-name
    (clang's `MayBePseudoDestructor`; `parse_pseudo_destructor`). Both
    go to `Sema::act_on_member_destructor_q` (WP-223). On a class
    object, the template-id of `x.~C<T>()` or `x.N::~C<T>()` is
    classified with `Sema::classify_member_destructor_template` (the
    qualifier, its prefix, the object's class) and goes to
    `Sema::act_on_member_destructor_type_q`. If the name is not a
    template, the argument list is skipped and
    `Sema::diagnose_destructor_non_template` reports it (WP-1152). On
    the pseudo-destructor path either type-name may be a
    simple-template-id (`p->~A<int>()`, `p->N::I::~B<int>()`,
    `p->A<int>::~A()`; a template-id first type-name is taken there only
    on a non-dependent object, as `C<T>::` on a dependent one stays a
    nested-name-specifier): `parse_pseudo_dtor_template_id` classifies
    the template-name with `Sema::classify_pseudo_destructor_template`
    (in the prefix `S`, else here), forms the type, or reports a
    non-template with `Sema::diagnose_pseudo_destructor_non_template`;
    after a dependent `S` it forms `S::template Q<args>`. The types go to
    `Sema::act_on_pseudo_destructor_type_q` (WP-1155).
    `~decltype(e)`
    after `.`/`->` ([expr.prim.id.dtor]/1, a computed-type-specifier) is
    parsed with `parse_decltype_specifier` and passed to
    `rebuild_member_destructor` (`~decltype(auto)` is the
    `decltype(auto)` error; WP-457).
    A member name after `.`/`->` and an optional nested-name-specifier
    may be an operator-function-id or a conversion-function-id
    (`a.A::operator==(b)`, `p->A::operator int()`; [expr.ref]/1,
    [over.oper.general]/1, [class.conv.fct]/1): `parse_operator_function_name`
    gives the `DeclName` for `Sema::act_on_member_q`. A qualified
    operator- or conversion-function-id is also an id-expression, so
    `&A::operator==`, `&A::operator<=>`, `&A::operator()`,
    `&A::operator[]` and `&A::operator int` form pointers to members
    (WP-130; tests
    `tests/conformance/expr.prim.id.qual/qualified-operator-{function-id,member-access,ast}.cpp`,
    WP-456).
  - Then primary expressions:
    - literals and `this`-less id-expressions
    - qualified names `N::x`
    - `( expr )`, and `( { ... } )`, a GNU statement expression
      (`check_stmt_expr_allowed`, `act_on_start_stmt_expr`,
      `act_on_stmt_expr`; at namespace scope it is skipped to `)`)
    - functional casts `T(x)`, `T()`, `T{...}` and `T(a, b)` for a simple
      type specifier or type name. A type name not followed by `(` or
      `{` is `expected '(' for function-style cast or type
      construction` after a keyword or qualified name, and
      `unexpected type name 'T': expected expression` (at the name) for
      a lone identifier, as clang only annotates the latter before `(`
      or `{`.
    - named casts `static_cast<T>(e)` etc.
    - `__builtin_offsetof ( type-id , designator )`: an identifier
      followed by `.name` and `[expr]` components, each handed to
      `act_on_builtin_offsetof` as an `OffsetofComponent`. clang's
      parser errors: `expected '(' after '__builtin_offsetof'`,
      `expected ','`, `expected identifier` (skip past `)`), a missing
      `]` (reported, parsing continues) and a missing `)` (reported;
      the expression fails).
    - `__builtin_va_arg ( assignment-expression , type-id )` (WP-171) goes
      to `act_on_va_arg` with the type's begin location and the `)`.
      Errors as clang: `expected '(' after '__builtin_va_arg'`,
      `expected ','`, a missing `)`.
- **`_Generic ( operand , association-list )`** (WP-1114; clang
  `ParseGenericSelectionExpression`, a C11 extension in C++):
  - The keyword draws `'_Generic' is a C11 extension`
    [-Wc11-extensions], which is silent unless `-pedantic` is given.
  - The operand is a type-id when `is_cxx_type_id` (the
    `AsGenericSelectionArgument` context) says so. That form also
    draws `passing a type argument as the first operand to '_Generic'
    is a C2y extension` [-Wc2y-extensions]. Otherwise the operand is an
    assignment-expression, parsed unevaluated.
  - Each association is `default` or a type-id, then `:`, then an
    assignment-expression. Its location is the type's begin after
    leading cv-qualifiers, which is clang's TypeLoc begin
    (`type_loc_begin`).
  - Errors, as in clang:
    - `expected '(' after '_Generic'`;
    - `expected ','` when there is no association;
    - `expected ':'`;
    - `duplicate default generic association`, with the note `previous
      default generic association is here`; the association is skipped;
    - a missing `)` (`expect_closing`).
  - The result goes to `act_on_generic_selection` (spec/sema.md
    "`_Generic` selection").
- **The GNU `x ?: y`** goes to `act_on_binary_conditional`; the middle
  operand of an ordinary `?:` is a full expression.
- **Missing closers** (`expect_closing`) are reported at the current
  token with `to match this '('`, then, unless already at a closing
  bracket, the parser skips to the closer and takes it (clang's
  `BalancedDelimiterTracker::diagnoseMissingClose`).
- **Expression-list recovery** (`parse_expr_list`, clang's
  `ParseExpressionList`; WP-391): an argument that fails to parse is
  skipped to the next `,` or the closing `)` without taking it, nested
  `()`/`[]`/`{}` skipped whole (`SkipUntil(comma, r_paren,
  StopBeforeMatch)`; stopping at a `;` under clang 22, past it under
  clang 19), and parsing goes on after the `,`: in
  `f(undeclared<int> 7, "a"*2)` the second argument is diagnosed too. An
  argument is invalid when it fails to parse or leaves `expr_invalid`
  set: the parser went on past clang's `ExprError` (an undeclared
  template-id, a call missing its `)`, a failed subscript; the flag is
  per argument and restored after the list). A
  `...` after an argument is taken even when the argument failed. A list
  with a failed argument then takes its `)` (skipping to it, stopping at
  `;`) and is invalid. Its call is then a parse error under clang 19 and
  a recovery expression over the callee under clang 22, which goes on
  with what follows. A call whose last valid argument is not followed by
  `,` or `)` (`f(1 2)`) reports "expected ')'" and is an error expression
  with no overload resolution. The skip to the `)` is quiet instead when
  the callee or an argument holds a delayed typo (clang 19,
  `correct_delayed_typos_in`), or contains an error expression (clang 22,
  `Sema::contains_errors`, clang's `containsErrors`). Tests:
  `tests/conformance/expr.call/expression-list-recovery-22.cpp`,
  `expression-list-recovery-19.cpp`.
- **Undeclared plain identifiers as operands** (WP-420): under clang 22
  an unqualified undeclared identifier is `ExprError` (an error
  expression with "use of undeclared identifier 'u'" and the range of
  the name). Parsing goes on with it (`expr_invalid` set) when an
  operator, a postfix token (`[ . -> ++ --`) or a closing token (`) ] }
  , ; :`) follows; otherwise the operand fails, so `f(u 8, "a"*2)` skips
  to the `,` and `a[u 8]` to the `]`. Under clang 19 it is a delayed typo
  (reported at the end of the full-expression or where the parser gives
  up on it). A parenthesized expression whose operand fails or is
  invalid skips quietly to its `)` (stopping at `;`) and is an error
  expression: `(u 8) + "a"*2` still diagnoses the right operand (clang's
  `ParseParenExpression`). Under clang 19 the same holds for a
  parenthesized expression beginning with an undeclared identifier not
  followed by `(`, `<` or `::` (clang's `ClassifyName` makes it
  `ExprError`) once its delayed typo is corrected. Tests:
  `tests/conformance/expr.prim.id/undeclared-error-operand-recovery-*.cpp`.
  Not modelled: a qualified undeclared name (`S::nom 8`) as `ExprError`
  under clang 22.
- **Subscript recovery** (WP-399, clang's `ParsePostfixExpressionSuffix`
  for `[`): the subscript is `ExprError` (an error expression with
  `expr_invalid` set, so an enclosing expression-list skips to its `,`
  and an expression statement or `= initializer` skips to its `;`/`,`)
  when its expression-list failed (its `]` then matched with "expected
  ']'" if missing: `a[u<int>] 3, x` skips the `]` as the first token
  and reports at the `;`), when the list is not followed by `]` (no Sema
  action), or when its Sema action reports an error and yields an error
  expression (`i[1]` on an `int`, a non-integer index, no viable
  `operator[]`). A subscript over an operand that merely contains errors
  (`g(u<int> 7)[0]`) stays a recovery expression. Tests:
  `tests/conformance/expr.sub/`.
- **Extraneous token before `;`** (clang's `ExpectAndConsumeSemi`,
  WP-420): an expression statement or a simple-declaration whose `;` is
  preceded by one `)` or `]` (`a[1]];`, `f(1));`, `int x = a[1]];`)
  reports "extraneous ']' before ';'" at that token, with a removal
  fix-it, and takes both. A missing `;` there is "expected ';' after
  expression" with an insertion fix-it `;` at the end of the previous
  token. Other statements (`return a[2]];`) only say "expected ';' after
  return statement" (clang's `ExpectAndConsume`; also with the `;`
  fix-it). Tests: `tests/conformance/expr.post/extraneous-token-before-semi.cpp`.
- **Literals:**
  - Integer, floating and character literals are classified by
    `kiln_lex::literal` and typed by `kiln_sema::literal`
    (spec/sema-conv.md §8).
  - Adjacent string literals are concatenated
    (`act_on_string_literal(pieces, unevaluated, ud_loc)`).
    Pieces with two different ud-suffixes get `differing user-defined
    suffixes ('_x' and '_y') in string literal concatenation`
    ([lex.ext]/8). It is reported at the second suffix's piece. A piece
    without a suffix takes the other's suffix (WP-1017; test
    `lex.ext/differing-ud-suffixes.cpp`).
  - A user-defined literal suffix goes to Sema as `ud_loc`, and Sema
    reports clang's `no matching literal operator`.
- **`sizeof...(x)`:**
  - The parenthesized form goes to `act_on_sizeof_pack`, which reports
    `'x' does not refer to the name of a parameter pack`.
  - The unparenthesized form is "not supported yet".

- **Coroutine operators (WP-351):**
  - `co_await cast-expression` ([expr.await]/1) is a unary operator
    parsed in `parse_cast_expr` (clang's `ParseCastExpression`,
    `kw_co_await`); it goes to `act_on_coawait(operand, kw_loc)`.
  - A yield-expression ([expr.yield]/1) is an alternative of
    assignment-expression, tried before the conditional-expression
    (like `throw`): `co_yield assignment-expression` or
    `co_yield braced-init-list` (the list goes through
    `act_on_braced_arg`), then `act_on_coyield(operand, kw_loc)`.
    A parenthesized one is an expression, as a parenthesized `throw`
    is, not a fold operand: `i = (co_yield i) + i` and
    `42 == (co_yield *next)` (Boost.Asio's `experimental::coro` tests;
    WP-812, `tests/conformance/expr.yield/parenthesized-run.cpp`).
  - `operator co_await` is an overloadable operator name (§4.1).
  - Where the keyword may appear (a function body, not a handler, not
    unevaluated) is Sema's call (spec/sema.md §"Coroutines").

### 5.1 New- and delete-expressions (`new_delete.rs`, WP-061a)
clang's `ParseCXXNewExpression`, `ParseDirectNewDeclarator` and
`ParseCXXDeleteExpression`; `parse_cast_expr` dispatches at `new`,
`delete`, and `::` followed by either.
- **Placement or type-id.** After `new (`, `paren_is_type_id` decides
  without a tentative parse (clang's `isTypeIdInParens`; every shape
  tested matches clang's choice): the tokens must start a type-id; then
  simple-type keywords and type names are skipped, and the next token
  decides. `{` means an expression (`new (int{1}) T` is a placement); a
  `(` is a type-id only when followed by `* & && ^ ) [ ( ...`, a type-id
  start or a decl-specifier keyword, so `new (short(n), 'x') int` is a
  placement and `new (int (*)[2])` a type-id. An empty `()` (`T()`, a
  function type) is a type-id only when the token after it can continue
  one (`) & && [ (`, `const`, `volatile`, `noexcept`, `throw`, or `->`
  after `auto`), so `new (A<T>().allocate(1)) T` is a placement (WP-803,
  `expr.new/placement-temporary-member-call-run.cpp`). A `(` followed by a
  member-pointer declarator (`new (void (T::*)())`, `member_pointer_at`;
  WP-216) is a type-id too. `decltype`, `typeof`, `__typeof_unqual`,
  `typename` and a class-key are always a type-id, and so is a
  decl-specifier keyword that is no type-specifier (`new (static int)`,
  clang `isCXXDeclarationSpecifier`; its storage class is then rejected,
  §4, WP-327).
- **new-type-id.** The decl-specifiers and an abstract new-declarator
  (`*`, `&`-free ptr-operators, then `[expr]` bounds); the first bound
  is an expression, the later ones constant expressions (checked by
  Sema). A parenthesized `( type-id )` may follow a placement:
  `new (p) (int)(5)`.
- **new-initializer.** `( expression-list(opt) )` or a braced-init-list
  (`parse_init_list`). The result goes to `Sema::act_on_cxx_new(global,
  start, placement, NewTypeId, NewInit, end)`.
- **delete.** `delete`, then `[` `]` for the array form, then a
  cast-expression; `Sema::act_on_cxx_delete`. `[` `]` followed by `{`,
  `<`, `(` `)`, or `(` and two identifiers (not keywords) is clang's
  lambda lookahead and is reported as `lambda expressions is not
  supported yet` (clang's `err_lambda_after_delete` recovery is not
  implemented); anything else, such as `delete[] (char*)p`, is array
  delete (WP-446, `tests/conformance/expr.delete/array-delete-cast-operand.cpp`).
- **No postfix suffix.** A new-expression is a unary-expression: a
  following `[`, `(`, `++`, `--`, `.` or `->` reports `expression cannot be
  followed by a postfix '[' operator; add parentheses` and parses the
  suffix for recovery (except `[`/`(`/`++`/`--` at the start of a line,
  where the caller's `expected ';'` is better).

### 5.2 Reflection (`reflect.rs`, `-freflection`)
This section is the grammar only. Semantics are in spec/reflection.md (§2
for `^^`, §5 for splices).
- The tokens `^^`, `[:` and `:]` exist only when `ParseOptions::reflection`
  is set and the standard is C++26 (spec/lex.md Phase 3). Without the
  flag, `^^x` is `^` `^x` and gets clang 19's errors
  (`tests/conformance/reflection/flag-off.cpp`).
- **`^^` operand** ([expr.reflect]). If the operand can be a type-id (the
  test is the trailing-return-type one, so `void (*)(int)` is a type), it
  is parsed as a type-id → `act_on_reflect_type`. Otherwise it is an
  optional nested-name-specifier and an unqualified-id →
  `act_on_reflect_name` / `act_on_reflect_dn`. The unqualified-id is an
  identifier, an operator-function-id, a conversion-function-id or a
  literal-operator-id, each optionally followed by template arguments
  (`at_operator_template_args`, as in an id-expression, [temp.names]/1)
  → `act_on_reflect_template_id` (WP-1246:
  `^^ns::operator== <int>`, `^^ns::operator""_x<'1'>`).
- **Splice brackets.** `splice-specifier: [: constant-expression :]`.
  `splice_end` finds the matching `:]` (nested splices balance), and the
  tentative-parse scanner and template-argument scan use it to skip a
  splice as one unit. `parse_splice_specifier` parses the operand as a
  constant-expression; the position decides the Sema action (WP-474):

  | Production | Where | Sema |
  |---|---|---|
  | `splice-type-specifier: typename? splice-specifier` [dcl.type.splice] | after `typename` (not followed by `::`); bare in the decl-specifier loop when no type specifier was seen and `typename_required(ctx)` is false (a type-only context: namespace scope, member-declaration, member function parameters, trailing return, template parameter default, cast and `new` type-ids, alias-declaration); a template type argument ([temp.arg.general]/3; always a type until WP-482) | `act_on_splice_type` |
  | `splice-expression: splice-specifier` [expr.prim.splice] | a primary-expression starting with `[:` that is not a splice-scope-specifier | `act_on_splice_expr` |
  | `postfix-expression . splice-expression`, `-> splice-expression` [expr.ref] | the member-access suffix when `[:` follows `.`/`->` and the splice is not followed by `::` | `act_on_member_splice` (with the `.`/`->` location) |
  | `splice-scope-specifier: splice-specifier ::` [expr.prim.id.qual] | `decltype_scope_end` treats `[: e :]::` like `decltype(e)::`: the start of a nested-name-specifier in an expression, a type, an elaborated-type-specifier (`parse_tag_qualifier`), a `typename`-specifier, a using-declarator and a ptr-operator (`int [: r :]::* p`) | `act_on_nested_name_splice` → `DecltypeScope` annotation |
  | `using namespace splice-specifier ;` [namespace.udir] | `parse_using_attrs`, when the splice is not followed by `::` (else it leads the namespace-name's nested-name-specifier) | `act_on_splice_namespace` → `act_on_using_directive` |
  | `namespace identifier = splice-specifier ;` [namespace.alias] | `parse_namespace_alias`, when the splice is not followed by `::` | `act_on_splice_namespace` → `act_on_namespace_alias_to` |
  | `~ typename splice-specifier` [class.dtor] | `parse_member_destructor_name` after `.~`/`->~` | `parse_splice_type` → `rebuild_member_destructor` (as `~decltype`) |
  | `typename splice-specifier < args > ::` [temp.names]/3 | `parse_typename_specifier` (`typename_splice_scope_end`); the tentative scanner skips the whole qualified name (`typename_splice_end`) | `act_on_splice_template_type` → `act_on_nested_name_decltype` (pending first component) |
  | `^^ nested-name-specifier template identifier` [expr.reflect]/1-2 | `reflect_lookahead` returns `Template` (never the type-id path); after any qualifier the identifier must denote a template | `reflect_template_kw_non_template` otherwise (clang's "does not refer to a template") |

  A declarator-id's nested-name-specifier may begin with a
  decltype-specifier (`friend void decltype(Bq<8>{})::g();`, WP-3141):
  `parse_direct_declarator` takes the qualified path at a `decltype (
  expression ) ::` (`decltype_scope_end`), and `parse_nested_name_nns`
  annotates it as any other `decltype(e)::` qualifier (the written
  reference after it is qualified by the specifier, `q=specifier:L:C`,
  spec/ast.md §18.11.2). clang accepts it in a friend declaration; in any
  other declaration it is sema's `err_decltype_in_declarator`, "a
  'decltype' specifier cannot be used in a declarative nested name
  specifier", at the name, after the scope checks of
  `diagnose_qualified_declaration` ([expr.prim.id.qual]/3); the
  declaration is kept, as clang keeps it. Tests:
  `expr.prim.id.qual/decltype-qualifier-*.cpp`,
  `written_refs/decltype-qualifier-friend.cpp`.

  A tag specifier's nested-name-specifier (`parse_tag_qualifier`) likewise
  accepts any computed-type-specifier leading `::` (`decltype_scope_end`,
  WP-4917), including `decltype(e)::` in elaborated-type-specifiers and
  explicit instantiations (`template struct decltype(a)::B<int>;`,
  `extern template struct decltype(a)::B<long>;`,
  `template struct decltype(a)::template B<int>;`,
  `struct decltype(a)::B<int> x;`, `friend struct decltype(a)::B<int>;`),
  skipping any remaining `::` components (`skip_nested_name_rest`) and a
  trailing `template name<args>` after a failed qualifier, and reporting a
  standalone tag qualifier error when a failed explicit instantiation drops
  its `template` head. `at_qualified_enum` also recognizes
  `decltype_scope_end`, so `[extern] template enum [class] decltype(o)::E;`
  is diagnosed as `sema_enum_explicit_instantiation`. Sema allows a
  `decltype`-headed nested-name-specifier on non-declarative tag uses
  (explicit instantiations, elaborated-type-specifier references, and
  friends) and diagnoses `sema_decltype_in_declarator` at the name on
  declarative tag declarations, definitions, explicit specializations, and
  partial specializations (`act_on_tag_qual`, `act_on_class_template_id_tag`,
  [expr.prim.id.qual]/3). Tests:
  `temp.explicit/decltype-qualifier-verify.cpp`,
  `temp.explicit/decltype-qualifier-ir.cpp`,
  `temp.explicit/decltype-qualifier-two-tu-run.cpp`.

  A declarative nested-name-specifier that starts with a splice
  ([expr.prim.id.qual]/3) is diagnosed by the parser, which then skips the
  qualifier: in `parse_direct_declarator` (the declarator-id; the
  declaration is dropped) and in `parse_tag_specifier` (a class or enum
  definition; the specifier is invalid). `template splice-specifier
  <args>` is WP-482.

  In `parse_direct_declarator`, a `template` keyword immediately after a
  declarator's nested-name-specifier is consumed and recorded on
  `Declarator` (`template_kw` and `template_kw_span`) whenever
  `template_kw_before_decl_template_id` sees a template-id declarator name:
  either `ident <...>`, `operator op <...>` for any overloadable operator
  token (`operator()`, `operator[]`, `operator new`, `operator new[]`,
  `operator delete`, `operator delete[]`, `operator co_await`, `operator->*`,
  and single-token operators; WP-4859), or a `literal-operator-id`
  `operator ""_x <...>` / `operator "" _x <...>` (WP-4904). In
  `parse_special_declarator_id`, a `literal-operator-id` with a non-namespace
  qualifier is rejected immediately with
  `sema_literal_operator_id_outside_namespace` (`[over.literal]/2`), and a `<`
  following a `literal-operator-id` in a declarator (not
  `DeclaratorContext::TypeName`) is parsed by
  `parse_literal_operator_template_id` for explicit specializations, explicit
  instantiations, friend specializations, partial-specialization errors, and
  missing-`template<>` recovery (`Declarator::missing_spec_header`, WP-4904);
  non-function declarators with an operator or literal-operator name (including
  template-ids) are diagnosed as `sema_operator_overload_variable` /
  `sema_typedef_not_identifier` or `sema_explicit_inst_not_known` in sema
  (`[over.literal]`, `[dcl.meaning]`).
  Sema diagnoses declarative uses of `template` under
  `-Wtemplate-in-declaration-name` (spec/sema.md).

## 6. Statements and attributes

### 6.1 Statements (`stmt.rs`)
- **Declaration or expression** ([stmt.ambig], [dcl.ambig.res]):
  `is_cxx_declaration_statement` (§2.1) decides, as clang's
  `isCXXDeclarationStatement` does. A qualified destructor name
  (`X::~X();`, `::N::Z::~Z();`, only `name ::` pairs walked) starts an
  expression, an explicit destructor call (CWG272; WP-1466,
  `at_qualified_destructor_name`); in a non-static member function the
  id-expression `Q::~X` names the destructor of the implicit object,
  `(*this).Q::~X` (`parse_id_expression_rest`). A `[` after a declarator is clang's
  `TryParseBracketDeclarator`: `[{` or a top-level `,` before the `]`
  means an expression; `[[` is a declarator suffix (the attributes are
  then `an attribute list cannot appear here` after a parenthesized
  declarator, `discard_prohibited_cxx11_attrs`). A condition is a
  declaration when the declarator is followed by `=`, `{`, `[[`, `asm`
  or `__attribute__`. `condition_has_init_statement` looks for a `;` at
  the top level of the parentheses, skipping balanced groups, so
  `if (int n{1}; n)` has an init-statement.
- **Ambiguous names** ([basic.lookup.general]/1; WP-197): before that
  decision, a statement that starts with an unqualified identifier
  (not followed by `::`) asks Sema's `diagnose_ambiguous_name(name,
  None, loc)`. When the lookup is ambiguous it reports `reference to
  'x' is ambiguous` with candidate notes and the statement is skipped
  to its `;` (clang's `ClassifyName` error in
  `ParseStatementOrDeclaration`). Where a type name was already
  classified (a decl-specifier's simple type, a qualified
  `typename`-less type name) the same call reports the ambiguity and
  recovery keeps the classified type, as clang's `getTypeName` does.

  Audit against clang 19 (WP-180). `T` is a class, `U` a template type
  parameter, `a` a variable, `I` a typedef; tests are under
  `tests/conformance/stmt.ambig/` and `tests/conformance/dcl.ambig.res/`.

  | Form | clang 19 | kiln |
  |---|---|---|
  | `T x(T(a)), y;` | `x` a function with parameter `a`, `-Wvexing-parse` | same |
  | `T(a)->f();` | expression (cast) | same |
  | `T(*p)(int);` | declaration of `p`, `T*` from `int` | same |
  | `T(e)[3];` | declaration of an array | same |
  | `T(e) = 1;` | declaration | same |
  | `T(e), b;` / `T(e), y = 2;` | declarations | same |
  | `T(a)++;`, `T(a, 5) << c;`, `T(a)->m = 7;` | expressions | same |
  | `int(a)++;` | expression; `assignment to cast is illegal, lvalue casts are not supported` | same (fixed in WP-180) |
  | `T(f) = {1};` | declaration | same |
  | `T(*g)(nullptr);` | declaration, type sugar `T (*)` | declaration, `T *` (no ParenType sugar) |
  | `T(n) [[maybe_unused]];` | declaration; `an attribute list cannot appear here` | same (fixed in WP-180) |
  | `T(a);`, `T(a)(b);`, `U(a);` with `a` declared | declaration; `-Wvexing-parse` redundant-parentheses warning | declaration, no warning |
  | `void g(T(a));` / `void g(T(I));` | parameter `a` / parameter `T (*)(I)` | same |
  | `sizeof(T(a))`, `sizeof(T(a).m)` | expressions | same |
  | `sizeof(T())`, `sizeof(T(*)())` | type-ids (the first a function type: error) | same |
  | `typeid(T(a))` / `typeid(T())`, `typeid(T(I))` | expression / type-ids | same |
  | `for (T(e); ;)` | declaration | same |
  | `if (T(e) = 1)` / `if (T(a).m)` | declaration / expression | same |
  | `if (T(n){1})`, `while (T(n){1})` | declaration with a braced initializer | same (fixed in WP-180) |
  | `if (int n{1}; n)`, `switch (int m{2}; m)` | init-statement | same (fixed in WP-180) |
  | `(T()){}` | `illegal initializer type 'T ()'` | same (fixed in WP-180) |
  | `U(e);`, `U(*p)(int);`, `U(f), g = 1;`, `U(h)[2];` | declarations | same |
  | `(U)a`, `(U(a))`, `U(a) + 1`, `U(a)->m` | expressions | same |
  | `typename U::type(e);` / `U::type(a);` | declaration / call | same |
  | `X<U>::m d, e;`, `X<U>::m *p;`, `(X<U>::m)0;` | expressions (a dependent template-id qualifier) | same (fixed in WP-291) |
  | `U::m const a = 0;`, `U::m b, c;` | declarations; `missing 'typename'` | same (fixed in WP-291) |
  | `void h(U::m);` | variable; `variable has incomplete type 'void'` | same (fixed in WP-291) |
- **Expression statements** ([stmt.expr]): a missing `;` is `expected ';'
  after expression` at the end of the expression, and nothing is skipped:
  the next statement starts at the current token (clang's
  `ExpectAndConsumeSemi`), so `X<U>::m d, e;` goes on to report `d` and `e`.
  A statement `Q::name ...` whose class template specialization
  qualifier `Q` is undefined or failed to instantiate (diagnosed when the
  qualifier was parsed ahead) is neither, whatever follows the name
  (`Q::name *g;`, `Q::name & r;`): it is skipped to `;` silently
  and declares nothing (clang's `ClassifyName` `NC_Error`,
  `at_failed_scope_declaration`).
  A statement `S::name ...` with `S` a non-dependent class or namespace
  (or `::`) that has no `name` (`unresolved_scope_name`, clang's
  `ANK_Unresolved` after a scope) is decided by the declarator
  (`is_simple_declaration`, WP-300): `S::name(e);`, `S::name *g;`,
  `S::type d;` are declarations whose decl-specifier reports `no type
  named 'name' in 'S'` (`in namespace 'N'`, `in the global namespace`;
  `parse_type_name_spec`), and `S::name = 1;` is an expression (`no
  member named`). An identifier after the name that is a non-type, or
  undeclared before `(`, makes it an expression (clang annotates it,
  and no declarator accepts the annotation): `S::pn y(e);`. The same
  decl-specifier rule applies at
  namespace scope (`N::gt gv;`) and in a parameter clause, where the
  name is ambiguous (`param_decl_specifier`: `void a1(S::pn);` declares
  a function)
  (`tests/conformance/stmt.ambig/qualified-unresolved-name.cpp`).
- **Delayed `no member named`** ([stmt.expr]/1, WP-308): an
  expression statement brackets its expression and its `;` with
  `Sema::begin_delayed_typos` / `end_delayed_typos`. In between, a
  qualified name lookup does not find (`S::nom`, `N::nom`;
  `act_on_id_expression_dn` through `Sema::emit_delayed_typo`) is held,
  and emitted after the `expected ';' after expression`, in source order,
  as clang's delayed typo correction reports it at the end of the
  full-expression. Elsewhere (a declaration's initializer, a condition, a
  `return`, a template instantiation) and for an unqualified name or a
  member access (`s.nomember`) it is reported where it is written.
  Under `-fclang-compat=19` (WP-399) a `return` operand, a declaration's
  `=`/`(`/`{` initializer, an expression condition and a `decltype`
  operand are scopes too, ended where clang 19 corrects them: the
  `return` operand before its `;` and the return's checks, the
  initializer after the initialization, the condition and the
  `decltype` operand right after the expression (the correction points
  of spec/sema.md "Clang 19 correction to the qualified function").
  **Compat-19 correction scopes** (WP-408): a condition declaration's
  initializer is a scope ended after its initialization, as any
  initializer. A default member initializer, a default argument, a
  template argument (clang 19's `ActOnConstantExpression`), a `decltype`
  operand (`ParseDecltypeSpecifier`) and each
  element of a braced list (`ParseBraceInitializer`) are flush scopes
  (`Parser::begin_typo_correction` / `correct_typos`): ended
  right after the expression is parsed, before its conversion, and
  reported even inside an enclosing scope; one whose expression failed
  to parse leaves its typos to the enclosing scope. A `return` operand
  whose typo stays uncorrected (`Sema::holds_uncorrected_typo`) is
  replaced by an error expression, as clang 19's `TransformTypos`
  returns `ExprError`, so the return's conversion is not checked. An
  undeclared template-id whose nearest candidates are all keywords
  (`template_id_keyword_typo`) is no expression: the keyword is injected
  in its place after "expected unqualified-id" and the enclosing
  construct skips it (`template` instead is consumed, "'template'
  keyword not permitted here", and an error operand stands before a
  binary operator).
  Scopes nest: an inner scope's held typos stay held while an outer
  one is open (`end_delayed_typos`), and each held typo records the
  recovery expression that stands for clang's `TypoExpr`
  (`Sema::correct_delayed_typos_in` finds them in a subexpression).
  The points where clang's parser corrects a subexpression's typos
  early (WP-318, WP-330; `ParsePostfixExpressionSuffix`,
  `ParseExpressionList`):
  - A call whose `)` is missing (`f(S::nom x);`, `S::nom(1;`,
    `g(1, S::nom x);`) reports the callee's and the arguments' typos at
    once, before what follows (`a = g(S::nom x) + ;` reports the typo,
    then "expected expression"); if there were any, the parser skips to
    the `)` (stopping at `;`) with no "expected ')'", and the
    expression is invalid (clang's `ExprError`; `Parser::expr_invalid`):
    an expression statement missing its `;` after it (`a = g(S::nom x)`
    then a newline) skips to the next `;` with no "expected ';' after
    expression", as clang's `ParseExprStatement`; an invalid `= expression`
    initializer (also after a non-template name followed by `<...>`,
    `int q = 1 + v<S>{};`) skips to the next declarator's `,` or the `;`
    with no "expected ';'", as clang's
    `ParseDeclarationAfterDeclaratorAndAttributes`. In a
    parenthesized expression (`(S::nom x);`) "expected ')'" and its note
    come first.
  - A subscript's base is corrected at the `]` (`S::nom[1 2]` reports
    the typo before "expected ']'"). Its index list is a scope of its
    own: with the `]` present it ends normally; with the `]` missing
    the index is dropped and its typos are kept
    (`Sema::drop_delayed_typos`) until the end of the translation unit,
    after the pending instantiations and before the
    `ActOnEndOfTranslationUnit` checks (`act_on_end_of_translation_unit`),
    as clang, which never corrects a dropped `TypoExpr` before then;
    this holds in a declaration's initializer too (`int v = arr[S::nom
    x];`).
  - An expression list that fails to parse (a call's or a
    subscript's) reports the typos of what it parsed, then the
    callee's or base's, after the syntax error.
  - A lambda body and a statement expression suspend the enclosing
    scopes (`Sema::suspend_delayed_typos`): their statements and
    declarations end their own full-expressions, so `[] { int v =
    S::nom; }(), 1 +;` reports the typo before "expected expression".
  Tests: `tests/conformance/stmt.expr/delayed-no-member-after-missing-semi.cpp`,
  `tests/conformance/stmt.expr/delayed-no-member-nested-full-expression.cpp`,
  `tests/conformance/stmt.expr/delayed-typo-correction-points.cpp`
  (kiln_parse `delayed_no_member_after_missing_semi`,
  `delayed_no_member_nested_in_expression_statement`,
  `delayed_typo_correction_points`).
- **Compound statements:** `parse_compound(new_scope)` pushes a `Block`
  scope. A function body reuses the `Function` scope that holds the
  parameters, so a body-level redeclaration of a parameter is diagnosed
  ([basic.scope.block]/2).
- **Control statements** push a `Control` scope for their
  init-statement and condition (`if`, `switch`, `while`, `for`).
  - Their sub-statements go through `parse_sub_statement`. That pushes
    an implicit `Block` *unless* the sub-statement is a compound
    statement, as clang does with `InnerScope`.
  - The compound's own block therefore sits directly on the `Control`
    scope, which lets Sema forbid redeclaring condition names there.
- **Conditions:**
  - `parse_paren_condition` handles `( [init-statement] condition )`.
  - An init-statement may be an alias-declaration (`using T = int;`,
    [stmt.pre]/1, C++23 P2360) in `if`, `switch`, `for` and, since
    WP-356, range-based `for`; before C++23 it is
    `parse_ext_alias_in_init_statement` (`-Wc++23-extensions`) at
    `using`, once the declaration has parsed (clang
    `ParseAliasDeclarationInInitStatement`).
  - A structured binding declaration may be the condition
    ([stmt.pre]/4, C++26 P0963); Sema owns its rules (spec/sema.md §4.9).
  - A condition declaration is `decl-specifiers declarator = expr` or
    `{ … }` (`act_on_condition_var`). Without an initializer the error
    is `variable declaration in condition must have an initializer`.
- **Labels:**
  - `case`, `default`, `identifier:`
  - A label at the end of a block labels a null statement (C++23).
- **Jumps:** `goto`, `break`, `continue`, `return`.
- **`co_return`** ([stmt.return.coroutine]/1, WP-351):
  `co_return expr-or-braced-init-list? ;` (`parse_coreturn`, clang's
  `ParseReturnStatement` for `kw_co_return`) goes to
  `act_on_coreturn(operand, kw_loc)`. A failed operand skips to the
  enclosing `}` and eats a `;`; a missing `;` is
  `expected ';' after co_return statement`.
- **`if constexpr`, `if consteval`, `if !consteval`** ([stmt.if]):
  - `if constexpr ( [init-statement] condition )` takes the ordinary
    `if` path; the condition goes to `act_on_constexpr_condition`
    instead of `act_on_condition`, and the statement is built with
    `IfKind::Constexpr`.
  - `if [!] consteval compound [else compound]`
    (`parse_if_consteval`): both substatements must be compound
    statements; otherwise `expected { after consteval` (at the
    `consteval` keyword) or `expected { after else` (at the `else`),
    and the statement is dropped. The branch run under constant
    evaluation is parsed between `enter_immediate_context` and
    `exit_immediate_context`.
  - `if constexpr` or `if !` not followed by `(` (or `consteval`) is
    `expected '(' after 'if'`; the parser skips to the next `;`.
- **GNU statement forms.** Case ranges (spec/sema.md, WP-205),
  statement expressions (`( { ... } )`, above) and range-based
  `for` (WP-356) are parsed as clang parses them.
  - **Computed goto (GNU, WP-444):** `goto *e;` (clang
    `ParseGotoStatement`) is "use of GNU indirect-goto extension"
    (`-Wgnu-label-as-value`) at the `*`; the operand is parsed as an
    expression and `Sema::act_on_indirect_goto` builds an
    `IndirectGotoStmt` (spec/ast.md; sema in spec/sema.md "Jump
    checks"). A missing operand is "expected expression" and the
    statement is skipped to the `;`.
  - **GNU address-of-label `&&l` (WP-424):** parsed in
    `parse_cast_expr` as clang's `tok::ampamp` case
    (`Parser::parse_addr_label`): a non-identifier operand is "expected
    identifier" at it; outside a function body it is "use of
    address-of-label extension outside of a function body" at the label
    name, without the extension warning; otherwise "use of GNU
    address-of-label extension" (`-Wgnu-label-as-value`, in `-Wgnu` and
    `-pedantic`) at the `&&`, then `Sema::act_on_addr_label` looks the
    label up or declares it (as a `goto` does: marked used, so an
    undefined one is "use of undeclared label" at the function's end)
    and builds an `AddrLabelExpr` of type `void *`. No postfix suffix
    follows. Template instantiation looks the label up again by name.
    Returning one is "returning address of label, which is local"
    (`-Wreturn-stack-address`, spec/sema-class.md §5.6). Code
    generation is a `blockaddress` (spec/codegen.md §7t), constant
    evaluation a label-address pointer (spec/oven.md "Label
    addresses"), so `&&l` also works in a constant expression and a
    static initializer. Tests: `tests/conformance/ext.gnu.label.value/`,
    `tests/conformance/stmt.goto/computed-goto-*.cpp`.

### 6.2 Attributes (`attr.rs`)

**Attributes after a namespace name (WP-4533).** A named, single-component
namespace definition accepts a `[[...]]` specifier after its name. The
specifier reaches the same namespace subject checks as one before the
name, including the use-site warning for `deprecated`. The first
post-name `[[` gets `an attribute list cannot appear here` under
`-Wpedantic`, using clang 22's diagnostic wording. Both compatibility
levels accept the spelling by default, following clang 19's acceptance.
GNU attribute specifiers keep their existing placement rules. The
opening records the attribute placement (spec/ast.md §19.4).
A post-name `alignas` retains the hard placement error in clang 22
compatibility and the namespace subject diagnostic in clang 19 compatibility.
On an alias, post-name `[[...]]` gets a hard error at the specifier in both
modes. Clang 19 compatibility uses `attributes cannot be specified on namespace
alias`, and clang 22 compatibility uses `an attribute list cannot appear here`.
The parser consumes the attributes and still parses the alias target.

After `namespace` and before an alias name, both compatibility levels
diagnose `attributes cannot be specified on namespace alias` at the start of
the attribute sequence (WP-4551). An empty sequence such as `[[]]` or one
containing unknown attributes also gets this error. The parser drops the
alias attributes, suppresses their unknown-attribute warnings, and parses
the alias target at namespace or block scope. Namespace definitions still
report unknown attributes.
With clang 19 compatibility and attributes in both positions, before and
after the alias name, the only error is the one at the attributes after
the name.

- **Syntax:** `[[ ]]` (with `using ns:`), `alignas(…)`, and GNU
  `__attribute__((…))` are all collected as scope, name and arguments.
- **Attribute scopes** (WP-889/WP-891; clang
  `TryParseCXX11AttributeIdentifier`): a `[[...]]` scope, name, or `using`
  prefix is an identifier, keyword or alternative token
  (`[[and, bitor]]`, `[[class]]`, `[[x::new]]`, `[[using if: else]]`,
  [dcl.attr.grammar]/4, WP-1466, WP-1536; `cxx11_attr_ident`): an unknown
  one is `unknown attribute 'x' ignored`, and `[[alignas]]` is not the
  alignas specifier. `using` after `[[` starts an attribute-using-prefix
  only when what follows it is not `,`, `]`, `::`, `(` or `...`; otherwise
  it is an attribute-token (`[[using]]`, `[[using::x]]`: the grammar
  allows no prefix there; GCC 16.1 agrees, clang 22 says "expected
  identifier"; `dcl.attr.grammar/attribute-token-using-keyword.cpp`).
  Before C++17 a prefix is `default scope specifier for attributes is a
  C++17 extension` [-Wc++17-extensions] at `using`. Under a prefix an
  attribute starts at the prefix's namespace, and an
  attribute-scoped-token is `attribute with scope specifier cannot follow
  default scope specifier` at its scope (which is kept; clang
  `err_using_attribute_ns_conflict`). C23 `[[...]]` shares the code
  (`c/c23/attribute-token-keywords.c`). `__clang__` is
  a predefined macro, so `[[__clang__::x]]` arrives as the number `1`; a
  numeric token whose macro expansion is spelled `__clang__` is read as
  `_Clang` (the clang scope, spec/sema.md §4.5 "Attribute namespaces")
  with the warning `'__clang__' is a predefined macro name, not an
  attribute scope specifier; did you mean '_Clang' instead?`
  [-Wignored-attributes] and a fix-it to `_Clang`; the attribute itself
  is kept. Any other number is not a name. Tests:
  `tests/conformance/dcl.attr.grammar/clang-scope-predefined-macro{,-silenced}.cpp`.
- **GNU list recovery** (WP-878; clang `ParseGNUAttributes`): in
  `__attribute__((...))` anything other than a name or `,` ends the list;
  each of the two closing `)` that is missing is `expected ')'` after the
  previous token (no `to match this '('` note), followed by a skip to
  the next `)` that stops at `;`; both are reported when both are
  missing. Test: `tests/conformance/dcl.attr.grammar/gnu-attribute-list-recovery.cpp`.
- **Arguments:**
  - Arguments are parsed as expressions only for attributes that take
    them (`takes_expr_args`): `deprecated`, `nodiscard`, `aligned`,
    `warn_unused_result`, with or without `__` around the name.
    `alignas` has its own parser.
  - **Argument table** (WP-1879): the argument clause of any other GNU,
    `[[gnu::x]]` or `[[clang::x]]` attribute clang knows is parsed and
    counted as clang does, from a table generated from clang itself
    (`scripts/gen-attr-args.py`, which probes clang++-19 and clang++-22
    on aarch64 and x86-64 with every attribute name of
    `kiln_pp::features_table` at 35 subject positions; output
    `crates/kiln_sema/src/attr_args_table.rs`, readable as
    `docs/status/attr-args.tsv`). One row per name and set of
    configurations (spelling × clang release × target, a 12-bit mask):
    the fewest and most arguments, whether a leading identifier is an
    identifier argument (`attributeHasIdentifierArg`), which positions
    must be string literals (`attributeStringLiteralListArg`), whether
    an argument may be a pack expansion (`attributeAcceptsExprPack`),
    and whether clang parses the clause its own way (`availability`,
    `type_tag_for_datatype`, ...) or late (the thread-safety
    attributes), which kiln still skips as balanced tokens. The
    generator checks the derived rule against every probe and fails on
    a mismatch; `cargo test -p kiln_driver --test attr_args_table`
    checks the table against kiln's triage.
    - The clause is clang's `ParseAttributeArgumentList`: an
      identifier argument first when the rule says so, then
      assignment-expressions or braced lists, as an unevaluated operand.
      The parser keeps operands that sema checks against function
      parameters (WP-4467). A non-string at a string position is
      `expected string literal as argument of 'x' attribute` (positions
      counted from the first argument at clang 22, from the first after
      an identifier at clang 19); a pack expansion where none is allowed
      is `attribute 'x' does not support argument pack expansion` at the
      `)`; a missing `)` is `expected ')'` after the previous token. Any
      of these, or an invalid argument, drops the attribute, with no
      further diagnostic about it.
    - Then the count, as clang's `handleCommonAttributeFeatures`: `'x'
      attribute takes no arguments`, `takes one argument`, `requires
      exactly N arguments`, `takes at least N argument(s)` or `takes no
      more than N argument(s)`, at the attribute (a scoped one's scope),
      named as written (clang 22: `scope::name` for `[[...]]`), held
      with the unknown-attribute warnings to the end of the
      attribute-specifier-seq; the attribute is dropped. Deviation:
      clang checks the subject and placement first, so a wrong-subject
      attribute (`__attribute__((cold(1))) int v;`) is only its
      subject warning there; kiln checks the count at parse time.
    - Otherwise the attribute takes no arguments as far as sema is
      concerned, as before.
    - An attribute kiln interprets (its arguments parsed as expressions
      for a handler) is counted by its handler, after the subject
      checks, as clang; the table's count is checked at parse only for
      the handlers that would accept a wrong count or word it otherwise
      (`counted_at_parse` in `crates/kiln_parse/src/attr.rs`: `aligned`,
      `alloc_size`, `format`, `mode`, `section`, ...). Not `abi_tag`:
      the table's minimum of 1 was probed on a function, but clang's
      handler allows no tags on an inline namespace (its name is the
      tag), so its handler counts after the subject (spec/abi.md §8.15,
      WP-3844).
  - A known attribute's invalid argument drops it (clang
    `ParseAttributeArgsCommon` returns on an `ExprError`), so nothing
    more is said about it (WP-1880): `aligned(undeclared)` and
    `leaf(undeclared + 1)` are the undeclared identifier alone. An
    argument that recovered, a `RecoveryExpr` over error-free operands
    (`leaf(f())` with `f` undeclared, a call with no viable function, a
    missing member), is valid there: clang keeps the attribute and
    checks it further, so `leaf(S().zz)` is also `'leaf' attribute takes
    no arguments` (`Sema::is_invalid_attr_arg`, the rule of
    `ExprArena::is_erroneous_operand`).
  - `visibility`, `type_visibility` and `pcs` take a leading identifier
    argument (WP-1881): `visibility(hidden)` is `'visibility' attribute
    requires a string` at the identifier, after the subject check
    (`type_visibility` on a function is its subject error alone);
    `pcs(aapcs)` is that error and then the unsupported calling
    convention warning. Their string position is checked as for the
    table's.
  - A decl-specifier-seq that declares a class or enumeration alone
    (`__attribute__((x)) struct S { };`) does not process its GNU
    attributes: an unknown one, or one with a wrong argument count, is
    `attribute 'x' is ignored, place it after "struct" to apply
    attribute to type declaration` like the known ones (WP-1882:
    `gcc_struct` at clang 19), not its own diagnostic; the diagnostics
    are held on the `DeclSpec` (`held_attr_diags`) to the end of the
    decl-specifier-seq. Tests:
    `tests/conformance/dcl.attr.grammar/attribute-argument-table*.cpp`,
    `attribute-invalid-argument-dropped*.cpp`,
    `attribute-identifier-string-argument*.cpp`,
    `attribute-free-standing-tag-unknown*.cpp`,
    `attribute-nvptx-kernel-argument*.cpp` (WP-1883: clang 22's
    `nvptx_kernel` argument is parsed as an expression and counted).
  - `alignas(type-id)` is recognised by the tentative type-id test
    `sizeof(...)` uses (clang `isTypeIdInParens`), so a class template's
    injected-class-name in its own scope is a type-id there (WP-691,
    [dcl.align]/1, [temp.local]/1); a trailing `...`
    makes the operand a pack expansion (`act_on_alignas_operand`,
    spec/sema.md §4.5).
- **Sema's role:** Sema (`act_on_attribute`) decides what is known,
  checks the argument count and kinds, and encodes the arguments
  (spec/sema.md §4.5).
  - Unknown attributes warn `unknown attribute 'x' ignored`. The
    warnings of an attribute-specifier-seq are held until it ends
    (`Sema::hold_unknown_attrs` / `release_unknown_attrs`, WP-1854), as
    clang issues them when the declaration's attributes are processed:
    after the syntax errors later in the sequence.
  - In `[[...]]`, a list element that is not an attribute-token ends the
    list at `expected ']'` (after the previous token), each of the two
    `]` then expected and skipped to; no name after `scope::` is
    `expected identifier` at the token (clang
    `ParseCXX11AttributeSpecifierInternal`; WP-1854,
    `tests/conformance/dcl.attr.grammar/attribute-list-missing-token.cpp`).
  - Known but unimplemented GNU attributes warn `'x' attribute ignored`.
  - A scoped attribute is printed by name only, as clang 19 does.
- **Placement:** the parser attaches attributes where the grammar puts
  them:
  - the decl-specifier sequence and the declarator, for the
    declaration
  - the class-head and enum-head, for the tag (`act_on_tag_attrs`)
  - before a statement, for the statement (`fallthrough`, `likely`);
    GNU `__attribute__((...))` specifiers directly followed by `;` are
    an attributed null statement in every mode
    (`__attribute__((fallthrough));`, clang
    `ParseStatementOrDeclarationAfterAttributes`; WP-691)
  - before a declaration statement in a block, when none of them is a
    statement attribute, for the declaration (WP-203): `parse_statement`
    hands them on through `Parser::stmt_attrs` / `lead_decl_attrs` and
    `parse_decl_specifiers` takes them into the `DeclSpec` (clang's
    `ParseSimpleDeclaration` with `DeclSpecAttrs`), so `[[maybe_unused]]
    int x;` marks `x`.
  - after the declarator-id (`int x alignas(8);`, [dcl.decl.general]/4,
    [class.mem.general]/1), for the declaration; `alignas` there may be
    followed by a bit-width (`int b alignas(8) : 3`, then rejected by
    sema on the bit-field) (WP-312). After a member's bit-width or asm
    label, or a member function declarator with virt-specifiers, an
    attribute-specifier-seq is not allowed ([class.mem.general]/1):
    each run of `[[...]]`/`alignas` specifiers is parsed, dropped and
    reported once as `an attribute list cannot appear here` at its
    start (clang `DiagnoseAndSkipCXX11Attributes`); GNU attributes
    between them are kept (`parse_member_tail_attrs`; WP-324). The
    same holds after a member function declarator's GNU attributes
    (`void f() __attribute__((cold)) [[nodiscard]];`): only the
    `[[...]]`/`alignas` run right after the parameter clause is the
    function type's (WP-381). Outside a class, after a declarator's asm
    label only GNU attributes follow (clang `ParseDeclGroup`,
    `ParseAsmAttributesAfterDeclarator`): a C++11 run there ends the
    declarator, so at namespace scope a first function declarator gets
    `expected function body after function declarator` and the
    declaration is skipped through its `;`, and any other declarator
    `expected ';' after top level declarator` (`expected ';' at end of
    declaration` at block scope)
    (`tests/conformance/dcl.attr.grammar/attribute-list-after-gnu-attributes.cpp`).
    The same error ends any first function declarator at namespace
    scope followed by a token that neither continues the declaration
    (`=`, `,`, `;`, `asm`, `__attribute__`, in C++ `(`) nor starts a
    function body, a declaration specifier or `namespace` (clang
    `ParseDeclGroup`, so also at the end of the file); the skip through
    the `;` consumes a `}` it starts at (WP-1849,
    `tests/conformance/dcl.fct.def.general/missing-function-body-cxx98.cpp`)
  - between decl-specifiers (clang `ProhibitAttributes` in
    `ParseDeclarationSpecifiers`), at the end of the decl-specifier-seq
    ([dcl.spec.general]/1), after a ptr-operator ([dcl.ptr]/1), after
    an array declarator ([dcl.array]/1) or after a function declarator
    ([dcl.fct]/1, parsed after `parse_function_suffix`): attributes
    there appertain to a type. The parser hands each list to
    `Sema::act_on_type_position_attrs`, which reports and removes the
    declaration attributes (spec/sema.md §4.5, type-position
    attributes). The rest are attached to the declaration at the end of
    the decl-specifier-seq and after a function declarator, and dropped
    after a ptr-operator or array declarator
    (`skip_type_position_attrs`; WP-312, WP-324)
  - leading, before a declaration whose grammar has no
    attribute-specifier-seq ([dcl.pre]/5, clang `ProhibitAttributes`):
    `an attribute list cannot appear here` at the list's start, and the
    list is dropped. At namespace scope (file scope or inside a
    namespace) this covers a namespace-definition or
    namespace-alias-definition, static_assert-declaration,
    template-declaration, explicit instantiation or specialization,
    linkage-specification and export-declaration (a C asm-declaration
    too) (`discard_attrs_before_unattributed_decl`); in a block, a
    static_assert-declaration and namespace-alias-definition
    (`parse_statement_after_attrs`, `prohibit_attrs_at`); in a
    member-specification, a `friend` declaration that is not a
    definition (`prohibit_friend_lead_attrs`). The list's start is
    recorded as `DeclSpec::lead_cxx11` (and `stmt_attrs_loc` at block
    scope) even when the list is empty (`[[ ]]`, `[[,]]`,
    `[[unknown]]`) across block, namespace, member, and template scopes
    (WP-324, WP-4883).
  - before `using` ([namespace.udir]/1, [namespace.udecl]/1,
    [enum.udecl]/1, [dcl.typedef]/2, [class.mem.general]/1, [temp.pre]/2;
    `parse_using_leading`, `parse_attributed_using_in`, in every scope;
    WP-4883, WP-4931): in a class member-specification
    (`DeclaratorContext::Member`), a `using namespace` directive
    (plain, attributed with C++11/`alignas`, or after a template head)
    is rejected first with `'using namespace' is not allowed in classes`
    at `using` (`parse_using_namespace_in_class`), discarding held
    unknown-attribute warnings and skipping to `;` without checking
    attributes or emitting `cannot template a using directive`.
    Otherwise, before a using-directive the attributes are the
    directive's (subject-checked by sema); before an alias-declaration
    or alias template `an attribute list cannot appear here` (even when
    empty, such as `[[]]`, `[[ ]]`, `[[,]]`, or unknown-only, with held
    unknown-attribute warnings discarded) and they are dropped (they
    belong after the alias name); before a using-declaration or
    using-enum-declaration each `[[...]]`/`alignas` gets clang's
    `ext_cxx11_attr_placement` warning `ISO C++ does not allow an
    attribute list to appear here` at the attribute (the scope token of
    a scoped one), and a using-declaration's are then checked on each
    declared using-declaration. GNU `__attribute__((...))` sequences
    before non-template `using` are dispatched to `using`
    (`at_attributed_using_with_gnu`; WP-4883, WP-4954) at
    translation-unit scope, after a braceless linkage-specification
    (`extern "C++"` / `extern "C"`), and under clang >= 22 inside a
    braced linkage-specification (`extern "C++" { ... }` /
    `extern "C" { ... }`), as well as at block scope
    (`at_gnu_attr_before_using`). Inside namespace bodies (including
    inline and nested namespaces), `export` declarations (`export { ... }`
    and `export <decl>`), and clang < 22 braced linkage-specifications,
    only pure C++11/`alignas` prefixes (`at_attributed_using`) dispatch
    to `using`; any leading attribute sequence containing GNU
    `__attribute__((...))` (and any leading attribute sequence after
    `__extension__`) is rejected via `parse_rejected_attr_using` with
    `expected unqualified-id` at `using` (checking post-GNU
    C++11/`alignas` runs in type position and skipping semantic
    declaration-attribute checks on dropped runs, matching clang 19 and
    clang 22). At block scope, compat 22 also
    accepts following `[[...]]`/`alignas` specifiers in the same leading
    sequence and rejects leading attributes on block-scope
    using-directives, using-declarations, and using-enum-declarations
    with `'X' attribute cannot be applied to a statement`
    (`Sema::act_on_decl_stmt_attrs`), while compat 19 keeps accepting
    GNU attributes before block-scope `using enum` without that error.
    After a template head (`parse_templated_using`,
    `parse_attributed_templated_using`, [temp.pre]/2, [temp.alias];
    WP-4883, WP-4919, WP-4931), only an alias-declaration is accepted as an
    alias template; at namespace scope templated using-directives emit
    `cannot template a using directive` at `using` (whereas at class
    scope they emit `'using namespace' is not allowed in classes`
    first), and templated
    using-declarations and using-enum-declarations emit
    `cannot template a using declaration` at `using` (after any
    `-Wcxx-attribute-extension` warning on leading C++11/`alignas`
    attributes) at both namespace and class scope. At namespace scope
    (`at_attributed_using_with_gnu`), leading GNU
    `__attribute__((...))` specifiers after a template head and before
    `using` are parsed for syntax and parse-time arguments only
    (`parse_gnu_attr_seq_dropped`) and then dropped without semantic
    attribute handlers, argument-count checks, or unknown-attribute or
    subject warnings (matching clang's
    `ParseSingleDeclarationAfterTemplate`, which places them in
    decl-specifier attributes rather than forwarding them to
    `ParseUsingDirectiveOrDeclaration` or `ProcessDeclAttributeList`),
    so a GNU-only prefix before a namespace-scope alias template is
    accepted while any C++11 or `alignas` run in the prefix is still
    passed to `using` (with each new C++11/`alignas` run updating the
    prefix-attribute start location; alias templates, non-template
    alias-declarations, using-enum-declarations, and templated
    using-declarations likewise skip semantic attribute handlers on
    dropped leading attribute runs while keeping parse-time syntax and
    argument checks). At class scope, only C++11/`alignas` prefixes
    (`at_attributed_using`) enter `parse_attributed_templated_using`;
    a leading GNU `__attribute__((...))` before a member `using` falls
    through to member-declaration parsing, matching clang 19 and
    clang 22.
  - before a declaration that declares only a tag (`[[x]] struct S
    { };`, `alignas(4) struct S;`, [dcl.pre]/5: the attributes would
    appertain to the declared entities, and there are none): at file
    or namespace scope, `misplaced attributes; expected attributes
    here` at the end of the class-key (`err_attributes_misplaced`);
    `[[x]] int;` gets `an attribute list cannot appear here`
    (file or block scope). Either way the leading C++11 attributes are
    dropped (`prohibit_free_standing_lead_attrs`, `drop_lead_cxx11`);
    GNU attributes stay. In a member-specification no error; sema's
    place-it warning (spec/sema.md §4.5) covers both.
  - before a statement that is not a declaration (`[[nodiscard]]
    return;`, [stmt.pre]/1): the non-statement attributes are reported
    by sema `act_on_stmt_decl_attrs` (`'X' attribute cannot be applied
    to a statement`). `alignas` may also start such a list.
  - **Attributes on an asm-declaration** (CWG2262, [dcl.asm]/1,
    WP-1536; `at_attrs_before_asm`, `parse_asm_decl_attrs`): in C++ an
    attribute-specifier-seq (any mix of `[[...]]`, `alignas` and GNU
    specifiers) before `asm` at namespace or block scope is parsed without
    attaching anything: each `[[...]]` attribute and each `alignas` is
    `'x' attribute ignored` [-Wignored-attributes] at its start (an
    attribute of a using-prefix at its name; clang 22 names a scoped one
    `'ns::x'`, clang 19 `'x'`), unknown ones too and not as unknown, the
    arguments skipped unparsed (clang 22's block-scope handling). clang
    22 rejects any attribute before a namespace-scope asm-declaration;
    the text allows it, so kiln does as at block scope (GCC 16.1 accepts
    and warns; `dcl.asm/attributes-namespace-scope.cpp`). GNU specifiers
    are skipped silently at namespace scope (clang) and are `an attribute
    list cannot appear here` at the first one in a block (clang
    `ProhibitAttributes`). An annotation is `an annotation cannot
    appertain to an asm-declaration` at its `=` ([dcl.attr.annotation]/1).
    Tests: `dcl.asm/attributes-*.cpp`,
    `dcl.asm/gnu-attributes-namespace-scope.cpp`,
    `dcl.attr.annotation/non-declaration.cpp`.
  - an attribute-declaration (`[[x]];`, `alignas(4);`, [dcl.pre]/1):
    at namespace scope its attributes are subject-checked against
    nothing (sema `act_on_decl_attrs` on the enclosing context); in a
    member-specification it is `declaration does not declare anything`.
    At namespace scope one whose specifiers are all empty (`[[]] [[]];`,
    `__attribute__(()) [[]];`) is silent, as in clang 22 and GCC 16.1
    (WP-1466).
  - a statement may start with a sequence that mixes GNU
    (`__attribute__((...))`) and C++11 (`[[...]]`, `alignas`) specifiers
    in any order (`at_gnu_attr_null_stmt`, WP-1466): followed by `;` it
    is an attribute-declaration statement (`__attribute__(()) [[]]
    __attribute__((fallthrough)) [[]];`, also `assume`), and it may also
    precede a label, a compound statement, `return` and a declaration.
  - after the class-name of a class-head (`struct S [[x]] { };`,
    `struct S alignas(4) final : B { };`, `struct S [[x]];`,
    `template<> struct A<int> [[x]] { };`, [class.pre]/1): `an
    attribute list cannot appear here`, and the attributes are moved
    onto the class (`parse_class_head_attrs`); after `final` (`struct S
    final [[x]] { };`) the same error and they are dropped
    (`parse_class_virt_specifiers`). A reference (`struct S [[x]] *p;`)
    keeps them as type-position attributes.
  - before an enumerator (`enum E { [[x]] e };`, [dcl.enum]/1: they
    follow its name): `expected identifier`, then parsing resumes at
    the next `,` (clang `ParseEnumBody`).
- **`[[assume(e)]]` (WP-160):** `parse_assume_arg` parses a
  conditional-expression. If the next token is not `)`, it reparses the
  full expression, reports `use of this expression in an 'assume'
  attribute requires parentheses` at its expression location, and drops
  the attribute. A statement whose leading `[[...]]` holds an `assume`
  goes through `act_on_attributed_stmt` after the sub-statement is parsed,
  passing the language standard (sema has none of its own). So does one
  holding `likely`, `unlikely` or `fallthrough` (WP-182; spec/sema.md).
- **Identifier argument (WP-230):** for `enum_extensibility` (clang
  `attributeHasIdentifierArg`) a leading identifier is passed as
  `AttrArg::Ident(name, loc)`; any further arguments, or a first one that
  is not an identifier, parse as expressions. `flag_enum` and
  `enum_extensibility` parse their arguments (so Sema can count them);
  other attributes outside `takes_expr_args` skip theirs.
- **Standard attributes' argument clauses (WP-182, WP-1852; clang
  `ParseCXX11AttributeArgs` for an `IsBuiltInOrStandardCXX11Attribute`,
  `std_arg_clause`):** in `[[...]]`, a standard attribute that takes no
  arguments (`carries_dependency` before C++26, P3475R2, `fallthrough`,
  `noreturn`, `no_unique_address`, `likely`, `unlikely`, `maybe_unused`,
  `indeterminate` from C++26; in C only `fallthrough`, `noreturn`,
  `maybe_unused`) with `(...)`, even empty, reports `attribute 'x'
  cannot have an argument list` at the `(`; `deprecated` and `nodiscard`
  with an empty `()` report `parentheses must be omitted if 'x'
  attribute's argument list is empty` there. Either way the clause is
  parsed first (the no-argument attributes' as a list of expressions,
  clang's `ParseAttributeArgsCommon`), and when that fails only its own
  error is reported (`[[noreturn(undeclared)]]` is `use of undeclared
  identifier`, `[[deprecated(x)]]` `expected string literal as argument
  of 'deprecated' attribute`); the attribute is dropped. As clang, the
  name is the attribute kind's, so `__noreturn__` counts as `noreturn`,
  except `nodiscard` and `maybe_unused`, whose kinds have GNU spellings
  too and which clang matches by their exact names (`[[__nodiscard__()]]`
  is valid); the diagnostic shows the name as written. Of the scoped
  spellings only `[[clang::fallthrough]]` (and `_Clang::`, C++ only) is
  checked; `[[gnu::...]]` follows the GNU attribute, which accepts `()`.
  Not followed: clang checks the last attribute it has added, which is
  an earlier one when the current one's clause failed
  (`[[nodiscard, deprecated(x)]]` also reports the empty clause and drops
  `nodiscard`), a defect on code that already has an error.
- **String-literal arguments (WP-954, WP-1853; clang
  `attributeStringLiteralListArg`, `string_literal_arg`):** the argument
  positions clang parses as an unevaluated string literal: the first of
  `target`, `target_version`, `unavailable`, `annotate`, `model`,
  `nodiscard`, `warn_unused_result`, `section` and `tls_model`, the first
  two of `deprecated`, every one of `target_clones`, `no_sanitize`,
  `abi_tag` and `no_builtin`. As clang's
  `ParseUnevaluatedStringInAttribute`, the literal (adjacent literals
  concatenated, perhaps from a macro) may be written in any number of
  parentheses, which are dropped: glibc's fortify headers write
  `__diagnose_if__((c), (msg), "warning")` (WP-3844; the same holds for
  the string positions of the argument table). Another token there,
  inside the parentheses if any, is `expected string literal as argument
  of 'x' attribute` at that token, then each unclosed `(` is `expected
  ')'` there (clang's `BalancedDelimiterTracker`, which skips to the
  `)`); the rest of the clause is skipped and the attribute dropped,
  without the token being parsed as an expression (`[[deprecated(x)]]`
  reports no undeclared `x`). Tests:
  `tests/conformance/dcl.attr.grammar/attribute-string-argument-parenthesized{,-invalid}.cpp`,
  `tests/conformance/ext.gnu.builtins/fortify-source-glibc-headers-run.cpp`.
- **Attribute-list recovery (WP-182):** after an attribute in `[[...]]`,
  anything but `,` or `]` reports `expected ','` after the previous token
  (`[[assume x]]`, `[[assume(x)(x)]]`), then skips to the `]` (stopping
  at `;`) without consuming it, as clang's
  `ParseCXX11AttributeSpecifierInternal` does; there is no
  `expected ']'` / `to match this '['` pair. The argument-count error of
  an `assume` without `(...)` still comes from Sema.

- **Annotations (P3394, WP-481):** inside `[[...]]`, `=` starts an
  annotation: `= constant-expression ...opt` (`parse_annotation`), handed
  to `act_on_annotation`, which returns an `AttrKind::ANNOTATION` node
  that rides in the attribute vector until sema takes it
  (spec/annotations.md §2). An attribute-list holding both annotations
  and attributes, or an annotation after `using ns:`, is an error
  (`parse_annotation_mixed`); before C++26 each annotation warns
  `annotations are a C++26 extension`. Positions where the parser alone
  knows the declaration is not an entity (a label, a concept, a namespace
  alias) reject them through `reject_annotations_in`.

## 7. Driver (`kiln++ -fsyntax-only [-fdump-ast]`)
- The driver builds the preprocessor exactly as `-E` does
  (`Job::build_preprocessor`: search list, predefines, `-D`/`-U`/
  `-include`, `#if` evaluation, feature queries; spec/driver.md). It
  then calls `parse_preprocessed` with the `-fconstexpr-*` limits,
  writes the `-fconstexpr-report=` from the returned Oven (spec/oven.md),
  and prints diagnostics.
- With `-fdump-ast` it prints `kiln_ast::dump` (spec/ast-dump.md) of the
  main file's top-level declarations; `-fdump-ast=all-files` adds those
  from included files, whose locations name their file.
- The exit code is 1 if any error was reported.

## 8. (Removed) lexer-diagnostic stopgap
`lexdiag.rs` is gone (WP-055). Literal diagnostics use
`kiln_pp::literal_diags` (§2.2). The `lex_*` diagnostic ids it used stay
in `kiln_diag` for now; nothing emits them.

## 9. To be implemented (M3+)
- **Pragmas:** applying `#pragma pack` to layout, `GCC visibility` to
  linkage, `clang diagnostic` to the diagnostic engine; `weak name =
  alias` and the other unsupported pragmas of §2.3.
- **Classes** (parsed by WP-065; their Sema is WP-066b):
  - qualified non-type mem-initializer-ids, braced
    default arguments
  - literal operators (`operator""`)
  - pragma events inside saved tokens (they fire at capture)
  - diagnostics clang gives that the parser skips: a decl-specifier
    after a virt-specifier, the missing-`{` fix-it after a base clause,
    a typedef function definition, virt-specifiers on a non-function
- **Templates:** declarations, template-ids, `typename`, `template`,
  packs, concepts, requires-clauses. Design: spec/sema-templates.md §2.
- **Other expressions:**
  - lambdas; `new`/`delete` of class types (§5.1)
  - `dynamic_cast` semantics, polymorphic `typeid`
  - class `T()`, `T{…}` and `T(a, b)` temporaries
  - fold expressions
  - braced-init-list subscripts and functional-cast operands
  - pointer-to-member operators on classes
  - reflection beyond the `-freflection` spike (§5.2): template
    splices (WP-482), `^^` of a template-id
- **Statements:** range-based `for`, contracts.

**Landed (WP-100).** `try` compound-statement handler-seq ([except.pre]/1)
in `stmt.rs`: a handler is `catch ( exception-declaration )
compound-statement`, the declaration `...` or a type-specifier-seq with
an optional (possibly abstract) declarator, sent to
`act_on_exception_decl`; the handlers to `act_on_catch` and the whole to
`act_on_try`. The abstract declarator may be a parameter list
(`catch (int(...))`, `catch (T())`: `parse_direct_declarator` takes
`Parser::catch_declarator` for the outermost declarator and reads a `(`
starting a parameter list as a function declarator, not a grouping
paren; WP-417, `except.handle/catch-function-type.cpp`). A `...`
before the declarator-id of a variable, member, exception or condition
declarator (`int ...x;`, also before a ptr-operator or a grouping
paren) is kept in `Declarator::ellipsis` and Sema reports "only
function and template parameters can be parameter packs"
(`temp.variadic/non-parameter-pack-declarator.cpp`). A `try` without a handler is `expected catch`. A
function-try-block (`class.rs` captured prologue and the free-function
path) parses `try`, then the ctor-initializer, then the body and its
handlers; the body statement given to `act_on_finish_function_def` is the
`CXXTryStmt` (as clang's AST: no enclosing `CompoundStmt`).

**Landed (WP-119).** `decltype ( expression ) ::` as the first component
of a nested-name-specifier ([expr.prim.id.qual]/1), in every place a
nested-name-specifier is parsed: decl-specifiers, `typename`,
id-expressions, template-ids (`decltype(e)::template M<T>`),
base-specifiers, member-pointer declarators (`int decltype(e)::*p`),
using-declarations, template arguments, conditions and statements. The
parser has no annotation tokens, so it keeps a one-slot equivalent of
clang's `annot_decltype`: `annotate_decltype_scope` (at a
`decltype(...)::` found by `decltype_scope_end`, never `decltype(auto)`)
parses the decltype-specifier, calls `Sema::act_on_nested_name_decltype`
and records the result at the `::` (replay depth and index; cleared by
every `bump`). `scan_name_qual_at` and `parse_nested_name_nns` start
from a pending annotation; a failed one (diagnosed "'decltype(i)' (aka
'int') is not a class, namespace, or enumeration") makes the name
unclassifiable, and the rest of the qualified name is skipped silently
(`skip_failed_decltype_scope`), as clang recovers. The decision points
that look at the current token annotate first: the decl-specifier loop
(after a type specifier the form starts a member-pointer declarator),
primary expressions, `is_cxx_declaration_statement`,
`is_cxx_condition_declaration`, `is_cxx_type_id` and template
arguments. A `decltype(e)::name` seen by lookahead at another index (the
tentative scanner after the `(` of a possible cast or `sizeof`, template
argument skipping) is first looked up without parsing when the operand
is an unparenthesized id-expression naming a variable, parameter, data
member or enumerator whose declared type is a non-dependent, defined,
non-reference class or enumeration (`peek_decltype_scope_name`; that type
is the decltype's, [dcl.type.decltype]/1.3): the name is then classified
by lookup in it (`void g(decltype(m)::key_type);` declares a function,
`int v(decltype(m)::value);` a variable; WP-843, WP-851). Otherwise it is
skipped syntactically (`skip_qualified_rest`) and
classified by what follows the name: an identifier, a `*`/`&`/`&&`
before `)`/`,`/`>`, or a `)` before an identifier, literal or `(` make it
a type. A name begins at the `decltype` keyword (`name_begin`).
The `(` of a possible cast, parenthesized expression or `sizeof`/`alignof`
operand followed by `decltype(...)::` is consumed and the qualifier
annotated before the scan (`open_paren_template_scope`, as for a class
template specialization qualifier), so the name is classified by lookup:
`sizeof(decltype(m)::key_type) + 1` takes a type operand and
`(decltype(m)::v) + 1` is a parenthesized expression (WP-811).

**Landed (WP-379).** A pack-index-specifier `T ... [ expression ] ::`
(C++26 [dcl.type.pack.index], the other computed-type-specifier) is the
same pending first component: `decltype_scope_end` also matches a type
name followed by `...[`, a balanced bracket group and `::`
(`pack_index_scope_end`), and `annotate_decltype_scope` then parses the
name and its index (`parse_pack_index_scope`,
`Sema::act_pack_indexing_type_named`) before
`Sema::act_on_nested_name_decltype`, so every decision point above takes
it (`typename Ts...[0]::type`, `Ts...[0]::v`, `Ts...[0]::template M<U>`,
`Ts...[1]::In` as a base). A name that is not a pack is "'T' does not
refer to the name of a parameter pack" at the name, and the qualified
name is then skipped like a failed decltype scope; an index out of range
is diagnosed when the pack is substituted ("invalid index 2 for pack 'Ts'
of size 2" at the index). A base-specifier also takes an unqualified
`Ts...[I]` ([class.derived.general]/1: a class-or-decltype). Tests:
`dcl.type.pack.index/nested-name-specifier{,-errors}.cpp`.
**Landed (WP-140).** GNU asm ([dcl.asm], `asm.rs`): the asm-declaration
`asm ( string-literal ) ;` at namespace scope goes to
`act_on_file_scope_asm`; in a function body `asm`/`__asm`/`__asm__` with
the qualifiers `volatile`, `inline`, `goto` (duplicates diagnosed,
`const`/`restrict` ignored with clang's warnings) and the extended form
`( template : outputs : inputs : clobbers [: labels] )`, operands
`[name] "constraint" ( expression )`, goes to `act_on_gcc_asm_stmt`. A
wide, Unicode or empty literal is diagnosed at the following token, as
clang does. `asm goto` lowers to `callbr` (`dcl.asm/asm-goto.cpp`).
MS-style `__asm { }` blocks are a Microsoft extension kiln does not
offer (as `-fms-extensions` is not accepted).

**Landed (WP-140).** The predefined identifiers `__func__`,
`__FUNCTION__` and `__PRETTY_FUNCTION__` are keywords and primary
expressions ([dcl.fct.def.general]/8) passed to `act_on_predefined_expr`.

- **Other declarations:**
  - `auto` deduction from braced lists (`std::initializer_list`)
  - `typename`, `operator` and pack forms of using-declarators, and an
    attributed `[[...]] using` as a block-scope statement
  - `asm goto`, MS `__asm` blocks, modules
- **Diagnosed as clang does (WP-1745):** `__declspec(...)` (clang's
  `'__declspec' attributes are not enabled` without `-fdeclspec`, the list
  skipped); a destructor in a using-declarator (`using declaration cannot
  refer to a destructor`, [namespace.udecl]/1); `template` starting an
  expression other than a splice (`expected expression`); a lambda after
  `delete []` (`'[]' after delete interpreted as 'delete[]'`, the lambda
  parsed with its postfix suffix and deleted as an object,
  [expr.delete]/1); a qualified mem-initializer-id that names no type
  (`member initializer 'x' does not name a non-static data member or
  base class`, a failed initializer, [class.base.init]/2). `X::X` after a
  qualifier is a constructor name only when the qualifier names class `X`
  (also through a typedef: `T0::S0`), not after a namespace, an
  enumeration or a template type parameter ([class.qual]/2, clang
  `isCurrentClassName`; `Parser::qualified_ctor_name`).

## 10. Tests
- **Per-rule tests** in `crates/kiln_parse/tests/`, each tagged with
  its standard section:
  - `decl.rs`: [dcl.*], [class.*], [namespace.*], [basic.def.odr],
    [basic.link]
  - `class.rs`: class heads, member declarations, special
    declarator-ids, bit-fields, `= default`/`= delete`,
    ctor-initializers, missing `;` after a definition, an unterminated
    class
  - `expr.rs`: [expr.*], [lex.string], [lex.ext]
  - `stmt.rs`: [stmt.*]
  - `sema.rs`: rules that need the parser in front of Sema
  - `tokens.rs`: the token source: macro-expanded tokens, alternative
    tokens, pragmas, module directives, and window/whole-buffer parity
  - `common/mod.rs` provides `parse(src) -> Parsed` with
    `assert_clean`, `assert_diag(substr)` and `assert_dump(substr)`.
- **Sequence tests** in `class.rs`'s `#[cfg(test)]` module: the parser
  records each `act_on_*` call of a class in `Parser::trace` (test
  builds only), and the tests pin the order (§4.1). The same module
  tests capture and replay (§2.4).
- **Conformance tests:** `diag:` tests under
  `tests/conformance/{dcl.*,expr.*,stmt.*,basic.*,class.*,namespace.*}/`.
  Tests of the token source are under `cpp.pragma`, `cpp.pragma.op`,
  `cpp.include` (with headers in `Inputs/`), `cpp.replace`,
  `lex.digraph`, `lex.string.uneval` and `module.import`.
  They pass with both `cargo xtask test` and
  `cargo xtask test --compiler clang++-19`.
- **AST goldens:** `tests/conformance/ast/` (spec/ast-dump.md),
  generated with `cargo xtask clang-ast`.
