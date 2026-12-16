# Design round: macro-produced reopenings of a re-homed namespace

Scope: `llvm::yaml` -> `mason::yaml` (`new_ns=[mason under TU]`, `rehome_ns=[(llvm::yaml, New(0))]`),
where some openings of `llvm::yaml` are produced by macro text kiln cannot edit.

## 1. Verdict

- **Layout with the primary truly in `::mason::yaml` and the macro text unchanged: NO.** It is
  excluded by [namespace.def] + [temp.expl.spec] (section 3), not by a tooling gap. Every such
  candidate is rejected by clang++-19, clang++-22, g++ 14 and kiln 1.4.0, in C++17 and C++20.
- Layouts in which the unchanged macro text does specialize the primary exist, but in each the
  primary's qualified and mangled name still contains `llvm` and `yaml`: (I) `llvm::mason::yaml`
  with `mason` an *inline* namespace of `llvm`; (I') `llvm::yaml::mason` inline; (E) the primary
  retained in `llvm::yaml`. None is the requested target.
- **Recommended route: R, "retained primary" as an in-place split**, on machinery kiln already
  has (`RequalSession::with_nested_split_segments`, `SplitRedeclaration`): macro-produced openings
  stay `llvm::yaml`; the templates they specialize and the namespace members their text names are
  pinned there; everything else moves to `::mason::yaml`. The C++ was verified on the real LLVM 19
  `YAMLTraits.h`/`YAMLParser.h` with all four compilers (2.3). It was **not** run through kiln's
  split session in this round. kiln's part: (A) a precise refusal instead of `NotPlainText`,
  (B) a pin report, (C) twins that lock the split behaviour (section 5 for size).
- Under R, by the C++ rules: the **ScalarTraits keys (~20 + 4) can move**, together with their
  primary, as long as no TU of the migrated program expands a macro that specializes
  `ScalarTraits`; the **SequenceElementTraits family (~11) cannot**, because `YAMLTraits.h` itself
  expands `LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR` four times (lines 2144-2147), in every TU.
- Moving all ~31 entities to a true `::mason::yaml` requires editing the `#define` replacement
  lists (route M, 4.5): outside this round's premise, needs its own design round.

## 2. Evidence

### 2.1 What sits at the five offsets (LLVM 19 `llvm/Support/YAMLTraits.h`, 73581 bytes)
| offset | line | text at the offset |
|---|---|---|
| 12138 | 359 | `(sizeof(test<`**`ScalarTraits<T>`**`>(nullptr, nullptr, nullptr)) == 1);` in `has_ScalarTraits` |
| 33166 | 1008 | **`ScalarTraits<T>`**`::output(Val, io.getContext(), Buffer);` in scalar `yamlize` |
| 33280 | 1010 | `io.scalarString(Str, `**`ScalarTraits<T>`**`::mustQuote(Str));` |
| 33371 | 1014 | `io.scalarString(Str, `**`ScalarTraits<T>`**`::mustQuote(Str));` |
| 33428 | 1015 | `StringRef Result = `**`ScalarTraits<T>`**`::input(Str, io.getContext(), Val);` |

All five are unqualified uses of the primary's name from templates in the same namespace (the
twin's `Seq` -> `Trait<T>` shape); they fail only because the whole view is refused. The
macro-produced openings in that TU are the header's own four
`LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::HexNN)` lines; they specialize
`SequenceElementTraits`, not `ScalarTraits`. Invocation counts in an LLVM source tree at hand
(newer than 19, so indicative): Support headers 4 flow-sequence + 2 sequence; unittests/Support
10 sequence, 3 flow-sequence, 4 document-list, 2 string-map, **0** `LLVM_YAML_DECLARE_SCALAR_TRAITS`;
all of `llvm/`: 8 scalar, 29 mapping, 31 enum, 16 bitset.

### 2.2 Layout probes (twin; same verdicts from clang++-19/22, g++ 14 and kiln; C++17 = C++20)
| probe | layout (macro text unchanged) | result | mangled `Trait<int>` |
|---|---|---|---|
| p00 | original | ok | `N4llvm4yaml5TraitIiEE` |
| p01 | primary in `::mason::yaml`, nothing else | error: explicit specialization of undeclared template | - |
| p02 | + `namespace llvm { using namespace mason; }` | same error (macro creates a new `llvm::yaml`) | - |
| p03, p04, p17 | + `llvm::yaml` (plain or inline) holding `using namespace mason::yaml;` or `using mason::yaml::Trait;` | error: specialization not in a namespace enclosing `yaml` | - |
| p05 | + alias template `llvm::yaml::Trait` | error: cannot specialize an alias template | - |
| p06, p07 | namespace alias `llvm::yaml = mason::yaml`, or `llvm = mason` | error: redefinition as different kind of symbol | - |
| p10, p10c | `mason { inline namespace llvm { yaml } }`; `mason::llvm::yaml` + `using namespace mason;` at TU | error (macro creates a new `::llvm`) | - |
| p08 | **(I)** `llvm { inline namespace mason { namespace yaml {..} } }`, `namespace mason = llvm::mason;` | ok; `mason::yaml::Seq<int>` and `llvm::yaml::Seq<int>` are one type | `N4llvm5mason4yaml5TraitIiEE` |
| p09 | **(I')** `llvm { namespace yaml { inline namespace mason {..} } }` | ok | `N4llvm4yaml5mason5TraitIiEE` |
| p10b | `inline namespace mason { inline namespace llvm { yaml } }` at TU | ok (warning: inline reopened non-inline) | `N5mason4llvm4yaml5TraitIiEE` |
| p11 | **(R)** primary in `llvm::yaml`; `mason::yaml { using llvm::yaml::Trait; Seq }` | ok, incl. a later partial specialization | `N4llvm4yaml5TraitIiEE`, Seq is `N5mason4yaml3SeqIiEE` |
| p11b | (R) without the using-declaration or a requalification | error: no template named `Trait` | - |
| p12 | (I) but an unanchored `llvm { namespace yaml {` precedes the inline opening | error: reference to `yaml` is ambiguous | - |
| p12b | (I) anchored order | ok (also C++11/14: CWG2061 is applied in every mode) | - |
| p14 | primary in `llvm::yaml::impl` + `using impl::Trait;` | clang/kiln ok, **g++ error** (outside its namespace) | - |
| p15/p16 | macro text edited (qualified name at TU / body says `mason`) | ok | `N5mason4yaml5TraitIiEE` |

### 2.3 Route R on the real headers (`probes/real/`)
Copies of LLVM 19 `YAMLTraits.h` and `YAMLParser.h` edited as a split would edit them: the main
opening becomes `namespace mason { using namespace llvm; namespace yaml {` (the using-directive
is a probe shortcut for the enclosing-`llvm` names); the `SequenceElementTraits` primary (l.258)
and its specializations (l.2025-2039) are wrapped back into `namespace llvm { namespace yaml {`;
every `#define` untouched. `use.cpp` expands the sequence, flow-sequence and document-list macros
unchanged, specializes `ScalarTraits`/`MappingTraits` in `mason::yaml`, and instantiates
`Output <<` / `Input >>` (which reach all five offsets).

- Step 1, only `SequenceElementTraits` pinned: the document-list macro fails as predicted (`no
  template named 'DocumentListTraits'`, `not in a namespace enclosing 'yaml'`): `step1_errors.txt`.
- Step 2, `DocumentListTraits` pinned too, three variants, each **rc=0 on clang++-19, clang++-22,
  g++ 14 and kiln, C++17 and C++20** (`step2_results.txt`, `step3_results.txt`):
  `inc/` using-declarations both ways, macro arguments requalified to `mason::yaml::Hex64`;
  `incB/` arguments unchanged plus `using mason::yaml::HexNN;` in `llvm::yaml`;
  `incC/` **no using-declarations at all**: `SequenceTraitsImpl` (named by a macro body) pinned as
  well, 12 lines of moved code requalified to `llvm::yaml::...`, the pinned body to `mason::yaml::...`.
- Symbols: moved family `_ZN5mason4yaml12ScalarTraitsI...`; retained families keep `N4llvm4yaml`.
- Mutant `use_scalar_macro.cpp` (`LLVM_YAML_DECLARE_SCALAR_TRAITS` with `ScalarTraits` moved):
  error. The ScalarTraits family is pinned as soon as the program expands that macro.

## 3. Why no layout exists (standard basis)

Paragraph numbers: C++17 N4659 (C++20 N4861 the same here) / C++23 N4950 (after P1787R6).

1. **Where the macro's two openings land.** [namespace.def]/2 (CWG2061 wording; C++23
   [namespace.def.general]/2): a named-namespace-definition extends a namespace only if lookup
   finds a namespace-name, *not a namespace-alias*, declared in the namespace it appears in or in
   a member of that namespace's **inline namespace set**; otherwise it introduces a new namespace
   there. The set is downward only ([namespace.def]/8). A using-directive adds no members
   ([namespace.udir]; p02, p10c) and an alias cannot be reopened ([namespace.alias]; p06, p07).
   P1787 restated the rule as a search of the scopes of A and of the elements of its inline
   namespace set: same outcome. So `namespace llvm { namespace yaml {` at scope S always ends in
   a namespace **Y named `yaml`** whose parent, through inline namespaces only, is a namespace
   **named `llvm`**, itself reached from S through inline namespaces only.
2. **Where a specialization may be declared.** [temp.expl.spec]/2 (C++23 /3) and
   [temp.class.spec]/5: only where the primary may be defined, i.e. in its own namespace or, by
   [namespace.memdef]/2 (C++23 [dcl.meaning.general]/3.4, [class.pre]/3), a namespace *enclosing*
   it; [namespace.def]/7 (C++23 /6) lets the enclosing namespace of an inline namespace do it
   unqualified. A using-declaration or using-directive makes the name visible but not the scope
   eligible (p03, p04, p17); an alias template cannot be specialized ([temp.alias]; p05).
3. So the primary's namespace is Y or is enclosed by Y. `::mason::yaml` has parents `mason` and
   the TU; neither is Y nor inside Y. **Contradiction.** Corollary: in every working layout the
   Itanium name of the primary contains `4llvm` and `4yaml` (p08, p09, p10b).
4. Route R is sound because a qualified name or using-declaration that reaches a class template
   reaches all its specializations: explicit ones are selected by template-id, and by
   [temp.class.spec]/6 a using-declaration "does not restrict the set of partial specializations".

Costs of the layouts that work:
- **(I)** `llvm` stays; every symbol changes to `N4llvm5mason4yaml...` (neither old nor target);
  `llvm::yaml::X` stays valid everywhere, so nothing forces references to migrate; spelling
  `mason::yaml` at TU scope needs `namespace mason = llvm::mason;`, which excludes a real
  `::mason` namespace ([namespace.alias]); every TU must see a plain inline-wrapped opening before
  its first macro expansion (p12). (I') is the same with the order reversed.
- **(E)** with `namespace mason { namespace yaml = llvm::yaml; }`: every reference can be spelled
  `mason::yaml::`, no symbol changes, nothing moves, `mason::yaml` cannot be reopened.
- **(R)** pinned families keep their `llvm::yaml` symbols (out-of-tree users of the macros keep
  working); moved entities get true `N5mason4yaml` names.

## 4. Implementer spec (route R)

### 4.1 Part A: precise refusal (replaces `NotPlainText` for this cause only)
New variant, raised from `View::check_plain_runs` for an opening `o` of an effectively re-homed
namespace when `o` has no plain run **and** its `namespace` keyword, name or a brace is a token
produced by macro expansion (the extent starts or ends strictly inside an outermost invocation):

```rust
NsViewError::MacroProducedOpening {
    opening: DeclId,   // the opening of the re-homed namespace (first in TU order)
    macro_name: Symbol,// macro invoked at the outermost expansion site (e.g. LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR)
    site: Loc,         // file location of that invocation
    spelled: Loc,      // spelling location of the opening's name/keyword token (inside the #define that wrote it)
}
```
Tally rule `-layout:macro-opening`. Directive/inclusion crossings and missing evidence stay
`NotPlainText`/`MacroStateUnknown`. An opening that is exactly one complete outermost invocation
keeps its plain run and moves as today. The cause is recorded in `finish_ns_layout`
(`written_refs_ns_layout.rs`), which has the `SourceManager` and the outermost expansion spans;
`View` has no source manager, so the layout table carries `opening extent -> (macro, site, spelled)`.

### 4.2 Part B: pin report (new read-only query, per TU; the client unions over TUs)
```rust
pub fn ns_macro_openings(ast: &Ast, ns: DeclId) -> Result<Vec<MacroOpening>, NsViewError>;
pub struct MacroOpening { pub opening: DeclId, pub macro_name: Symbol, pub site: Loc, pub spelled: Loc,
                          pub members: Vec<DeclId>, pub pins: Vec<MacroPin> }
pub struct MacroPin { pub decl: DeclId, pub why: PinWhy, pub at: Loc }
pub enum PinWhy { Specializes, Redeclares, NamedByBody, NamedByArgument }
```
Rules, for each macro-produced opening `o` of `ns` (and of namespaces nested in `ns`):
- R1 `members`: every declaration lexically in `o`. They stay in the retained namespace.
- R2 `Specializes`: a member that is an explicit or partial specialization or an explicit
  instantiation pins its primary template (section 3, item 2); for a member specialization, the
  outermost enclosing namespace-scope primary.
- R3 `Redeclares`: a member that redeclares or defines an entity first declared elsewhere in `ns`
  (function, class, variable, out-of-line member via `X::f`) pins that entity.
- R4 `NamedByBody`: a written reference spelled in a replacement list that resolves to a
  declaration of `ns` (inline set and nested namespaces included) outside the macro openings: the
  client pins it (a using-declaration in the retained namespace also works in C++, but kiln's
  forwarders are function-only today). `NamedByArgument`: same, spelled in a macro argument
  (file text), so it may instead be requalified.
- R5 Names resolving outside `ns` (`StringRef`, `std::`) are not pins.
- R6 Closure is not computed here: every other declaration of a pinned entity (specializations,
  redeclarations, deduction guides, member definitions) must be Retained; the split session
  already refuses otherwise (`SplitRedeclaration`).
- R7 Fail closed (`MacroStateUnknown`) if a reference inside `o` has no written-reference row or
  the expansion evidence is incomplete.

### 4.3 Part C: split sessions with untouched macro openings (expected: tests only)
A macro opening is never listed in `edited_openings`, so it is wholly `Retained`. Lock with twins
that `with_nested_split_segments` (old root `llvm`, nested `yaml`, new root `mason`) certifies the
moved side and refuses exactly the ill-formed or meaning-changing plans. A defect found by these
twins is in scope. Class-template using-declarations are **not** required (`incC/`): references
from moved code to a pinned template are requalified (`llvm::yaml::Trait<T>`);
`forwarder_admissible` stays function-only (class templates: a separate package if rows need it).

### 4.4 Twins and mutants (each certified result also compiled with clang++-19 and clang++-22)
Part A, view = re-home `llvm::yaml` under new `::mason`:
- A1 the twin: `MacroProducedOpening{macro_name: REGISTER, site: the invocation}`.
- A2 `OUTER(T)` expanding to `REGISTER(T)`: `macro_name` is `OUTER`, `spelled` is in `REGISTER`. A3 two macros, three expansions: first in TU order.
- A4 `#define BEGIN namespace llvm { namespace yaml {` / `#define END } }` around plain members: refused, `BEGIN`.
- A5 `#define NS(a,b) namespace a { namespace b {`, `NS(llvm, yaml)`: refused (keyword and braces are body tokens).
- A6 control: `namespace llvm { WHOLE }`, `#define WHOLE namespace yaml { struct A; }`: one complete invocation, plain run, answered as today.
- A7 control: `#if` inside a plain opening: still `NotPlainText`.
- A8 control: `namespace other { DECL(X) }` and `namespace { DECL(X) }`: creates `other::llvm::yaml`, not an opening of the re-homed namespace; not blamed by this rule.

Part B:
- B1 the twin: `pins = [Trait: Specializes]`, `members = [Trait<int>]`.
- B2 document-list shape (`template<unsigned N> struct D<V<T,N>> : public Impl<..> {}`): `D: Specializes`, `Impl: NamedByBody`.
- B3 macro declaring only a new name: no pins. B4 macro defining a function declared in plain text: `Redeclares`. B5 `void S::m() {}`: `Redeclares` S. B6 `template struct Trait<T>;`: `Specializes`.
- B7 `REGISTER(llvm::yaml::Hex64)`: `Hex64: NamedByArgument` at the file token. B8 body names `llvm::StringRef` / unqualified `StringRef`: no pin.
- B9 macro opening containing a using-directive or using-declaration: reported as members; the split session decides (the moved side loses them).

Part C (split: `Trait` segment Retained, `Seq` segment Moved unless stated):
- C1 `Seq` requalified to `llvm::yaml::Trait<T>`: certifies (`incC/`). C2 unqualified kept: refused (p11b).
- C3 primary on the Moved side: `SplitRedeclaration` naming the macro's `Trait<int>` (p01). C4 plain-text partial specialization Moved, primary Retained: same.
- C5 reduced header shape: `has_X` detection via `test<X<T>>` plus the three `yamlize` uses, `X` unpinned and moved with its plain specializations: all sites `Same`.
- C6 C5 plus a `DECLARE_SCALAR`-shaped expansion: `X` pinned; sites need requalification; `QuotingType`-like enum reported `NamedByBody`.
- C7 unqualified call found by ADL through a retained specialization argument while the function moved: refused (existing split ADL rules).
  C8 macro argument naming a moved type by its old path: certifies only with the argument requalified or the type pinned.

### 4.5 Route M (follow-up design, not this package)
Rewrite the namespace-name token in the replacement list (`spelled` above). To design: the opening
is wholly produced by one definition; every expansion in every TU is at global scope; no `#`/`##`
or redefinition interplay (`MacroNamespaceName` in `ns_rename.rs` is the refusal to lift;
`SharedMacroToken` is the precedent); unqualified body names that relied on `llvm` re-resolve.

### 4.6 If layout (I) is ever accepted as a target (certified in-place reopening)
View `new_ns=[{parent: llvm, name: mason, inline: true}]`, `rehome_ns=[(yaml, New(0))]`. A
macro-produced opening `o` is exempt from PP1 (kept in place) iff: (i) the namespace `o` is
written in reaches the destination parent through inline namespaces only; (ii) [namespace.def]/2
lookup of the name there under the view finds only the re-homed namespace (existing
`InlineNamespaceCollision`/L1); (iii) in TU order `o` follows a moved plain opening of the same
namespace (else p12); (iv) all plain openings pass PP1-PP3. Receipt: a query listing `{opening,
macro_name, site, anchored_by}`; `resolve_ns_path` keeps its shape and resolves `[llvm, yaml]` and
`[llvm, mason, yaml]`, never `[mason, yaml]`. Any other target keeps `MacroProducedOpening`.

### 4.7 DONE
- All twins in one test binary (`crates/kiln_driver/tests/ns_requal_in_place`, new module) plus
  `kiln_ast` unit tests for the layout-table cause. Only A1-A5-shaped expectations change
  (`NotPlainText` -> `MacroProducedOpening`); views without macro openings answer identically.
- `spec/ast.md` 4.3.1: the variant, the query, rules R1-R7, and the statement that a re-home of a
  namespace with a macro-produced opening is answered only by a split.

## 5. Where the change goes, and size

- `crates/kiln_ast/src/ns_lookup.rs`: `NsViewError` (l.653; `NotPlainText` l.714), `Display`
  (l.805), `rule::` ids (l.240), `View::check_plain_runs` (l.2923-2968, loop over
  `redecls_of(primary)` at l.2957). `resolve_ns_path` (l.1030) / `resolve_complete`: no change.
- `crates/kiln_ast/src/written_refs_ns_layout.rs`: `finish_ns_layout` (l.265) and `plain_run`
  (l.617) record the cause; `NsLayout` gains one map.
- New `crates/kiln_ast/src/ns_macro_openings.rs` for Part B. Split behaviour (Part C) lives in
  `kiln_driver/src/requal/split.rs` and `kiln_ast/src/ns_lookup_split.rs`.
- Size: A about 150 lines + 200 test; B 300-400 + 300 test; C about 400 test, source only if a
  twin fails. One package for A+B, one for C.
- `admit_image_lookup_failed` is not a kiln identifier: the downstream refactoring tool maps
  kiln's error to it, and for namespaces with macro openings would take its image lookup from
  the split projection (`split_moved_namespace`, `lookup_split_namespace_at`) instead of the re-home view.

## 6. Risks and open points

- **Pinning is whole-program.** A header edit must hold for every TU that includes it; kiln
  answers per TU. Over all of LLVM, `ScalarTraits` (8 expansions), `MappingTraits`,
  `ScalarEnumerationTraits` and `ScalarBitSetTraits` are pinned too and the ScalarTraits keys stay.
  Users of an unpinned macro outside the program break, which argues for pinning every primary a
  registration macro can specialize; that policy is the downstream tool's (Part B reports expansions only).
- **Not run through kiln in this round:** every expected result in Part C is a prediction from
  the spec text. Open: whether `with_nested_split_segments` certifies C1/C5 today, and whether
  requalification is admitted for a template-name in a dependent qualified-id
  (`Trait<T>::flow`) and for tokens inside macro arguments (C8). The probes verify the C++ only.
- Compiler divergence p14: clang and kiln accept, g++ rejects. No rule above relies on it.
- If `NsLayout` is carried in PCH snapshots or module images, the new map needs a format bump.
- ADL: moved classes change associated namespace, retained templates keep `llvm::yaml`. The
  existing split ADL rules are relied on (C7); the real-header probe exercises only `<<`/`>>`/`yamlize`.
- [namespace.udir], [namespace.alias] and [temp.alias] are cited by section only (paragraphs not
  re-checked against the drafts); the numbered citations were checked.
