# spec: C++20 modules (part A: in-process modules, header units, `import std;`; part B: module files)

Standard: [module] (module.unit, module.interface, module.import,
module.global.frag, module.private.frag, module.context, module.reach),
[basic.link]/8-11, [basic.lookup.argdep]/4, [cpp.module], [cpp.import],
[cpp.pre]/1 (import-seq / directive tokenisation), [dcl.module] grammar.
Reference: clang 22 (`clang++-22 -std=c++20`) for diagnostics, mangling and
`__cpp_modules`; libc++ 19's `std.cppm` / `std.compat.cppm`.

## 1. The design: no binary module interface in part A

A kiln invocation that imports a module **builds that module in-process
from its interface source** (a file, or a buffer an embedder holds in
memory, §2 item 0). There is no BMI and no serialisation: the
imported unit is preprocessed, parsed and analysed by the same
`Preprocessor` / `Parser` / `Sema` / `Ast` as the importer, its tokens
spliced into the token stream at the import, with every declaration tagged
with the module unit that owns it. The module cache is per-invocation
memory: a unit is built once per invocation, and a second import of it only
records the import edge (and, for a header unit, re-applies its macros).

This is clang's "implicit module build" kept inside one compilation. The
cost of importing a module is the cost of parsing its source; for
`import std;` with libc++ 19 that is about the cost of including every
standard header once.

Part B (§11, WP-917) adds a module file, so that an interface is compiled
once and imported by separately compiled TUs; its first format is a
*source capsule* from which the importer rebuilds the unit exactly as
above. The ownership model below is designed so that a serialised-AST
format can be added later without reworking lookup: everything lookup
and codegen consult is the `kiln_ast::modules::ModuleTable` (units, the
owner of every declaration, the import graph), which a BMI writer can
serialise with the AST and a reader can rebuild.

Crate placement. Data lives in `kiln_ast::modules` (read by sema, the
mangler in `kiln_abi` and codegen); the semantic rules live in
`kiln_sema::modules`; the directives in `kiln_pp` (`modules.rs`); the
directive events and export declarations in `kiln_parse`. No new crate is
needed: no dependency edge is added.

## 2. Activation and driver flags

Modules are enabled for `-fsyntax-only` and code generation under
`-std=c++20` and later (`PpOptions::modules = Some(ModuleOptions)`).
`-E` and `-M` run with `ModuleOptions::text` (WP-1744): module
declarations and named-module imports stay text, printed as written,
while a header-unit import is performed for its macros (built from its
source; its tokens are not printed and its files are dependencies) and
printed as `import "<path as found>";`, as clang 22 prints it. A module
file given to `-E` or `-M` is skipped with clang's `<file>: previously
preprocessed input` warning. Before C++20 (and in C) `module`, `import`
and `export` are ordinary identifiers, as in clang: a line `import m;`
is a declaration of a variable `m` of an unknown type name.

Module sources are found in this order (spec/driver.md, "Modules"):

0. **In-memory interface sources (WP-2824; embedders only, the driver
   never sets it).** `ModuleOptions::module_buffers` lists `(name,
   FileId)` pairs: module `<name>` (`M:P` for a partition) is built from
   that buffer of the run's `SourceManager` (typically one
   `add_virtual` made), the last entry of a name winning, as for
   `-fmodule-file`. It is asked first, right after the per-invocation
   cache (a unit built or being built, a cycle diagnosed), for every
   import: the main unit's, an implementation unit's implicit import of
   its interface (§3), a partition's, and those of a unit itself built
   from a buffer. The import is then exactly that of a source named by
   item 1, from `begin_unit` on (§1: the unit's includes go through the
   include resolver, its imports through this same order, a cycle is
   `pp_module_cycle`), so the `ModuleTable`, owners and diagnostics are
   those of the same text read from disk, with the buffer's name as the
   file name. Before `begin_unit` nothing happens: a buffer is always a
   source, never sniffed or read as a module file whatever its first
   bytes or name (`.pcm` included), and no path is opened, stat'ed or
   canonicalised for it (nor for a header unit from a buffer, §11.6).
   The list is the run's option: nothing is cached across runs.
   A field and not a resolver method: the buffers live in the run's
   `SourceManager`, whose `FileId`s are only meaningful to it, and a
   list in the options keeps the lookup a pure function of the run's
   inputs with no new trait surface; an embedder that wants a module
   lazily adds its buffer before the parse. Under `ModuleOptions::record`
   (a module file of the main unit is being recorded), an import the
   main unit itself would record is refused with
   `error: module 'M' is built from the in-memory buffer 'B', which a
   module file cannot record as its import` (`pp_module_buffer_recorded`)
   and the unit is still built: the module file would name the buffer as
   the import's path, which no importer of it can find, and a host file
   of that name could stand for it. Imports of units built from source
   are not recorded and are not refused.
1. `-fmodule-file=<name>=<path>`: the interface source, or the module
   file (§11), for module `<name>` (a partition is named `M:P`). A
   `-fmodule-file=<path>` without a name must name a module file, whose
   header gives the module (§11.6).
2. `-fprebuilt-module-path=<dir>` (repeatable, in order): `<dir>/<name>.pcm`
   (§11), then `<dir>/<name>.cppm`, `.ixx`, `.cpp`; a partition `M:P` is
   looked up as `M-P.*`.
3. `std` and `std.compat`: `<prefix>/share/libc++/v1/std.cppm` and
   `std.compat.cppm`, where `<prefix>/include/c++/v1` is the libc++ header
   directory `-stdlib=libc++` resolved to (spec/driver.md; symlinks
   resolved, so Debian's `/usr/include/c++/v1` yields
   `/usr/lib/llvm-19/share/libc++/v1`); when no `share/libc++/v1` sits
   beside those headers, `<llvm>/share/libc++/v1` of the selected LLVM
   installation (spec/driver.md "LLVM discovery"; the llvm-19 and llvm-22
   layouts are the same).

A module that is not found is `fatal error: module 'M' not found`. A file
that cannot be read is the include "file not found" error.

The files items 2 and 3 ask about are the module probes of the lookup
log (WP-3276, spec/pp.md "Lookup log"): each candidate, joined onto the
working directory, a hit or a miss, in that order, up to the first hit.

Activation inside a TU. The preprocessor scans the main file's text once
for a line starting with `module`, `import` or `export`; if there is none
the TU pays nothing (no ownership records, no visibility checks). An
import first reached through an `#include` still works; only the dedup of
§6 for declarations before that point is lost.

## 3. Directives (kiln_pp)

A directive is recognised exactly where [cpp.pre]/1 says: `module`,
`import`, `export module`, `export import` at the start of a logical line,
followed on the same line by an identifier, `:`, `;` (for `module`) or a
header name / `<` / string (for `import`). Elsewhere `import` and `module`
are ordinary identifiers (`int import = 1;` keeps working).

With modules enabled, the preprocessor consumes the directive (tokens up to
`;`, unexpanded; module names are never macro-expanded and an object-like
macro of that name is diagnosed) and queues a `Marker::Module` carrying a
parsed `ModuleDirective`. The directive ends at its `;`: the rest of that
line is ordinary text, as clang lexes it (`import M; int x;` declares
`x`; GCC 16 rejects it, "expected end of line"). Only an invalid
directive discards the rest of its line (WP-1198, which fixed kiln
dropping it silently):

- `module;` - global module fragment introducer;
- `[export] module M[.N][:P] [attrs];` - module declaration;
- `module :private;` - private module fragment;
- `[export] import M;` / `import :P;` / `import M:P;` / `import <h>;` /
  `import "h";`.

Attributes on module and import declarations are skipped (no attribute
applies to them in C++26).

**Performing an import.** After an import directive (and after `module M;`,
which implicitly imports the primary interface of `M`, [module.unit]/8), the
preprocessor resolves the source (§2; header units through the
`IncludeResolver` as for `#include`). If the unit is already built or being
built it does nothing more (a cycle is an error). Otherwise it queues
`Marker::UnitBegin`, saves its unit-local state (macro table, `#pragma once`
files, include guards, poisoned identifiers, `push_macro` stacks, include
depth), starts the unit with only the predefines (`<built-in>`, re-entered)
and pushes the unit's file. When that file ends, the importer's state is
restored and `Marker::UnitEnd` is queued. The unit's tokens therefore reach
the parser between the two markers.

**Header units** ([cpp.import]/5, [module.import]/5). A live import that
has to build a header unit compares the primary text of a supplied
module file with the source (§11.6). It replays the file when the text
matches, or builds an implicit header unit in-process when the text
differs or no module file was supplied. No `-fmodule-header` is needed.
A direct import and a named-module replay reuse one header unit when their
inputs agree (§11.6). Conflicting inputs produce a fatal diagnostic at
the import that would reuse the unit (WP-4194).
When the unit ends, the macros it defined (all definitions whose
location is outside `<built-in>`) become visible in the importer at
the import, and are re-applied on every later import of the same header. An `#include` of an
importable header stays a textual include: the include-to-import
translation of [cpp.include]/10 is implementation-defined and not done.

[module.import]/6 (WP-1800): while a header unit is built (at an import,
or as the main file of a `-fmodule-header` build, where unit 0 is a
header unit from its first token), a definition of a non-inline function
or variable whose name has external linkage is clang's `error:
non-inline external definitions are not permitted in C++ header units`
at its name, and the declaration is invalid. As clang
(`ActOnStartOfFunctionDef`, `AddInitializerToDecl`), a function is checked
at the start of its body and a variable when an initializer is attached:
a variable without one (`int v;`), an `extern` variable, an inline,
constexpr, consteval, deleted, defaulted or in-class function, a
templated entity, an instantiation (explicit or implicit), a variable
template or static data member specialization, and a static data member
declared in its class are not diagnosed; explicit function
specializations, structured bindings, `main` and `extern "C"`
definitions are. From clang 22 a `weak` or `selectany` entity is exempt
(`-fclang-compat=19` diagnoses it). `-fsyntax-only` with `-fmodule-header`
checks the header as a plain header (clang's job then produces nothing),
so the rule is not applied.

Named module units export no macros.

## 4. Unit kinds and the preamble (kiln_parse, kiln_sema::modules)

Directive events reach the parser keyed by the index of the token they
precede and are processed at the start of the next namespace-scope
declaration (never inside one). Sema tracks the current unit's phase:
`Start` → (`module;`) `Gmf` → (module declaration) `Purview` →
(`module :private;`) `Private`. Errors (clang 22 wording):

| Rule | Diagnostic |
|---|---|
| [module.global.frag]/1 `module;` first | `'module;' introducing a global module fragment can appear only at the start of the translation unit` |
| [module.unit]/1 one module declaration, first or after the GMF | `module declaration must occur at the start of the translation unit` (+ note `add 'module;' to the start of the file to introduce a global module fragment`); `translation unit contains multiple module declarations` |
| [module.private.frag]/1 | `private module fragment declaration with no preceding module declaration`; `private module fragment in module implementation unit`; `private module fragment redefined` |
| [module.import]/1 imports before other declarations | `imports must immediately follow the module declaration` |
| [module.import] partitions | `module partition imports must be within a module purview` |
| [module.interface]/1 | `export declaration can only be used within a module interface`; `export declaration appears within another export declaration`; `export declaration appears within anonymous namespace`; `anonymous namespaces cannot be exported` |
| [module.interface]/1, /6: an export declares namespace members only (WP-1159) | `cannot export 'x' as it is not at namespace scope`, at the declarator-id (a tag's name), for a qualified definition or redeclaration of a class member (static data member, member function, member function template, nested class or enumeration, of a class or class template) directly in an export (through `export { }` and `extern "C++"`, not through an exported namespace); a template-id declarator (`export template<> void S::g<int>()`) is exempt, a namespace member's qualified redeclaration is checked by the module-linkage rule below instead (with no `-Wextra-qualification`), and `export void ::f()` (also `export struct ::X {}`, which is then still checked as an exported redeclaration, WP-1174) is `definition or redeclaration of 'f' cannot name the global scope`, as clang (`diagnoseQualifiedDeclaration`). The member is still declared and defined as written; clang drops a member function or variable (so its body's uses of the class's members are `use of undeclared identifier`) and an enumeration's enumerators, kiln does not cascade. Deviation: `namespace B { export void A::g() {} }` keeps kiln's `cannot define or redeclare 'g' here because namespace 'B' does not enclose namespace 'A'`, which clang 19/22 miss |
| [module.interface]/3 (C++20 wording) | `declaration of 'x' with internal linkage cannot be exported`; `cannot export redeclaration 'x' here since the previous declaration has module linkage`; `using declaration referring to 'x' with internal linkage cannot be exported` / `... with module linkage ...` (+ note `target of using declaration`) |
| [module.global.frag]/1, [cpp.pre] (P3868, `-fclang-compat=22`) | a preprocessing directive other than null, line-marker, `#line`, `#pragma`, `#error`, `#warning` or `#ident`, in the main file before `module;`, makes `module;` the first declaration too late: the two errors above, with clang 22's note at the first such `#` (kiln_pp records it in `ModuleDirective::after_directive`; sema `module_note_pp_directive`) |
| [cpp.module]/2 (P3034) | `module name component 'X' cannot be an object-like macro` (clang 19 and 22 expand the macro instead) |
| import at top level only | `import of module 'M' appears within namespace` |
| missing module | `module 'M' not found` (fatal) |
| [basic.link]/11 | `declaration of 'x' in module M follows declaration in the global module`, `... in the global module follows declaration in module M`, `... in module N follows declaration in module M`; also an out-of-line definition of a member (function, destructor, static data member, nested class, member template), attached where it is written ([module.unit]/7: `void X::f() {}` in M's purview for an `extern "C++"` class; compared with the class's attachment; not checked for an exported one, which already has `cannot export`, or an explicit instantiation; WP-1634, `basic.link/module-attachment-out-of-line-member.cpp`) |

Locations follow clang 22: preamble errors (`module declaration must
occur ...`, `multiple module declarations` and its note) are at the
`module` keyword; a missing module at its name; unnamed-namespace errors and
notes at the namespace's `{`; `export block begins here` is attached only
when the export is a `{ ... }` block. P2615 (meaningful exports): `export
static_assert(...)`, `export using namespace n;`, `export { ; }`, exported
explicit specializations and instantiations are accepted, as clang 22.

Imports are allowed at the start of the private module fragment
([module.import]/1, "and of the private-module-fragment"), as clang does.

`export` declarations build `DeclKind::Export` contexts (transparent, like
linkage specifications). `export import M;` re-exports `M`. Inside a header
unit, `export import` (re-exporting another header unit or module) is accepted
as in clang 19 and 22 (WP-4165), while other `export` declarations remain
diagnosed with `export declaration can only be used within a module interface`.

`__cpp_modules` is defined as `1` from C++20 on: clang 22's value
(verified with `clang++-22 -std=c++20 -dM -E`; it does not claim `201907L`
while its implementation is incomplete; kiln follows the reference
compiler). clang 19 does not define it, and no libc++ or libstdc++ header
tests it.

## 5. Ownership and visibility

`ModuleTable` (kiln_ast) holds the units (`UnitInfo`: kind, module name,
partition, imports, exported imports, where its private module fragment
begins) and the owner of every declaration as
change points `(first DeclId, Owner)`: `Owner { unit, purview, exported }`.
Sema pushes a change point when the current owner changes (unit begin/end,
module declaration, private fragment, export begin/end), so the owner of a
declaration is a binary search on its id. Unit 0 is always the main file.

Attachment ([module.unit]/7): a declaration in a purview is attached to the
named module unless it is in a linkage specification; everything else is
attached to the global module. `Ast::module_attachment` walks lexical
contexts, so a namespace first opened in the purview and reopened inside
`extern "C++"` attaches that reopening's members to the global module
(WP-389).

**Visibility** of declaration `D` (owner `O`) from the current unit `C`
(`Sema::module_visible`), consulted by `Sema::filter` (every ordinary,
qualified and class-scope name lookup), by ADL, and by redeclaration lookup:

1. modules inactive, or `D` not at namespace scope, or `D` a namespace:
   visible (members are filtered one by one);
2. `O.unit == C`: visible;
3. `D` is in a range `C` merged (§6): visible;
4. `O.unit` not imported by `C`: not visible. Imports are transitive
   through `export import` ([module.import]/7), and a unit of module `M`
   importing another unit of `M` also imports what that unit imports;
5. `O.unit` is a header unit: visible;
6. `D` in the private module fragment of `O.unit`
   (`UnitInfo::in_private_fragment`): not visible ([module.reach]/3); so the
   importer calls `f` without a default argument that a redeclaration there
   adds; a class member's default argument is not filtered in a direct call
   `B().m(0)`, as in clang
   (`module.reach/private-fragment-default-argument-run.cpp`, WP-5941);
7. `D` in the purview and exported, or in the purview and `C` is a unit of
   the same named module: visible; otherwise (the GMF of an imported unit,
   non-exported purview declarations of another module) not visible.

A using-declaration is filtered by its own owner, not its target's: `export
namespace std { using std::vector; }` makes `std::vector` visible to an
importer although the class template, declared in std's GMF, is not. A
purview shadow is filtered the same way, so the shadow of a non-exported
using-declaration is invisible even when its target is visible (WP-1068).
A global-module shadow (a header's `using ::size_t;`) is exempt, like every
implicit declaration, since an importer's own `#include` of the guarded
header does not redeclare it (`module.import/import-std-compat.cpp`).

For a namespace function, ADL and its written-reference route first
search redeclarations as in ordinary lookup, testing each for ADL visibility. In particular,
a definition in the private module fragment leaves the exported declaration
available even when the argument type belongs to a header or another
module. Outside an instantiation the private definition adds no default arguments for
either lookup (`module.reach/private-adl{,-default}-run.cpp`, WP-5941). During an
instantiation `Sema::module_adl_visible` answers from the instantiation context before
it looks at the private fragment, so an unqualified call that depends on a template
parameter, in an importer's template, can still use a default argument that only the
private fragment adds, and can call a function declared only there
(`module.reach/private-adl-template-default-run.cpp`,
`private-adl-template-fragment-run.cpp`; WP-6857). The qualified call of the first
test does not use the default argument.

For a declaration outside the private fragment that ordinary lookup cannot
see, ADL ([basic.lookup.argdep]/4,
`Sema::module_adl_visible`) has an additional rule: a function that is *exported*, attached to a named module
`M` and only reachable (its unit is not imported by the current one) is
visible when it has the same innermost enclosing non-inline namespace as
an associated entity attached to `M` (an associated class or enumeration;
clang 22 and 19 consider classes only: deviation 10); hidden friends of associated classes are always visible. The
standard's /5 example: `f(x)` finds `R::f` through `R::X`, `f(x, S::Z())`
does not consider `S::f` although `S` is associated
(`basic.lookup.argdep/module-example.cpp`, `module-enum.cpp`). `R::f(x)`
is `no type named 'f' in namespace 'R'` (`R::f` is not visible to
qualified lookup). Its invalid declaration of `x` does not hide the valid
`x`, so the example's later errors follow, in the standard's order (spec/sema.md
§3, "Invalid declarations"). A
non-exported function of the module's interface is not found by an
importer's ADL: clang 22 reads "in the interface of M" as "exported", and
kiln follows it (`module.interface/visibility.cpp`). Inside an
instantiation every reachable declaration is visible (the instantiation
context, [module.context]), except to ADL a TU-local (internal-linkage)
declaration of another named-module unit, which naming would make
ill-formed ([basic.link]/14) and which clang 22 does not find (`g(t)` in
the /5 example's `apply`; kiln_driver `module_adl_example`).

**Missing imports.** When a lookup finds nothing visible, it is redone
ignoring visibility (`Sema::module_hidden_lookup`) at the sites that would
report the failure: an id-expression (qualified or not), an unqualified
call after ADL, and a type-name in a decl-specifier (qualified or not;
only a type is offered there). What it finds is reachable but not
visible, and is reported as clang 22's `diagnoseMissingImport` does:

- a declaration in the purview of module `M` (exported from a unit or
  partition that is not imported, or with module linkage):
  `declaration of 'x' must be imported from module 'M' before it is
  required`; a partition's declaration names the primary module;
- a global-module declaration (an imported unit's GMF):
  `missing '#include'; 'x' must be declared before it is used`, or
  `missing '#include <h>'; ...` when a header is known (clang
  `getHeaderToIncludeForDiagnostics`): walking out from the declaration's
  file along its `#include`s (stopping at the module unit; an `#include`
  written with a macro is walked through, as in clang), the first
  include-guarded file (a controlling macro; not `#pragma once`), named as
  kiln_pp suggested (spec/pp.md `suggest_include`): relative to the
  longest *absolute* search directory holding it, else to the main file's
  directory, else its whole path (clang 22 and 19 read the header's path
  back from the BMI as absolute and compare the search directories as
  written, so a relative `-I` never matches; WP-396);
- either way with `note: declaration here is not visible` at the
  declaration.

An unqualified lookup does not offer a module-linkage declaration of
another module: that stays `use of undeclared identifier` / `unknown type
name` (clang 22 does too until a qualified lookup has loaded the
namespace's declarations from the BMI, an artifact kiln does not model).
The use then recovers with the declaration found; for an exported one its
unit (and what that re-exports) becomes visible for the rest of the unit,
so it is reported once (clang's `createImplicitModuleImportForErrorRecovery`),
while a GMF or module-linkage declaration is reported at every use
(`module.reach/missing-import.cpp`).

Redeclaration matching ([basic.link]/8) excludes non-exported purview
declarations of another named module (a declaration with module linkage of
another module is a different entity); internal-linkage declarations of
other units are excluded as well. A matched previous declaration attached
to a different module is the [basic.link]/11 error. A declaration an
instantiation made (a befriended function template of `It<char>`
instantiated in an importer) is attached as the declaration it was
instantiated from (`instantiated_from`), not as the unit performing the
instantiation (WP-1314; `module.unit/friend-template-instantiated-attachment.cpp`).

**Instantiation.** While any template is being instantiated
(`inst.stack` non-empty) the filter is off: the instantiation context
([module.context]) is approximated as "every declaration reachable in the
invocation". This is a documented deviation: it can accept a program that
names a non-visible entity from a template instantiated in the importer
only when the same name is also findable by the template's own definition
context, which is what clang's instantiation-context rule allows anyway in
every case libc++ exercises.

**Reachability.** Every declaration of an imported unit is reachable
([module.reach]/3 allows it): member access, class completeness, default
arguments and inline / constexpr / template definitions all work through
import, since they never go through the namespace-scope filter.

GMF discarding ([module.global.frag]/3-4) is not done: it only shrinks a
BMI, and part A has none. Not discarding is observable only as accepting
some programs that name a discarded declaration through a template
instantiated in an importer (the instantiation deviation above).

## 6. Cross-unit deduplication (the substitute for ODR merging)

An importer and its imports routinely see the same header text (std's GMF
includes every header; the importer may `#include <vector>` too; std.compat
re-includes them all). Since there is no deserialiser to merge
definitions, the parser deduplicates by source position.

Each namespace-scope declaration parsed while modules are active records
`(start key, end key, token count, DeclId range, unit)`, where a key is the
(file, offset) of a token's expansion location and of its spelling
location. At the start of a namespace-scope declaration, if a record from
**another unit** has the same start key, and the token `count - 1` ahead
has the same end key, the declaration is skipped (its tokens consumed, its
pragma events still processed) and the DeclId range of **every** record
from another unit with the same start key, end key and length is merged
into the current unit (visible as if declared there). Merging all of them
matters when one text was parsed several times, as `<stddef.h>`'s
`__need_size_t` sections are under std.compat: lookup can find any of the
resulting redeclarations. Re-parsing the same text
in the *same* unit is never skipped, so genuine redefinitions are still
diagnosed.

The check compares positions and length, not the tokens: two expansions of
the same text under different macro definitions with the same length would
be merged. A mismatch falls back to finer records (a namespace block that
differs is entered and its members checked one by one); a declaration that
still differs is parsed and can then be a redefinition error, where real
ODR merging would accept it. Both are documented deviations.

**Merging by entity (WP-460).** Where the positions differ (another
header path, an importer's GMF that declares the entity itself), the
declarations still merge as entities ([module.global.frag]/1: the global
module is one module; [basic.def.odr]/15), as clang's
`makeMergedDefinitionVisible` does. A declaration of another named unit's
global module fragment is never visible to the current unit except by a
merge, and neither is a global-module declaration of a non-module unit or
header unit the current unit does not import: the importer's own
declarations before the `import` that builds a module unit in-process
belong, for that unit, to another translation unit (WP-1156). Both are
*hidden global* declarations (`module_hidden_global`), so:

- *Lookup* takes the found declaration when it is visible, else a visible
  redeclaration of the same entity (`module_visible_redecl`, clang
  `findAcceptableDecl`; a template's through its pattern's chain): the
  lookup table holds only the latest redeclaration, which may be the
  hidden one.
- *A redefinition* whose previous definition is such a hidden global
  declaration is not diagnosed: the previous definition (and the template
  it describes) is merged into the current unit (`module_merge_hidden_
  definition`). A class or enumeration body is then skipped like a
  redefinition's (§4.4 of spec/sema.md), and so is the body of a class
  template's explicit or partial specialization ([temp.expl.spec]/1,
  [temp.spec.partial.general]/1; WP-1156: libstdc++'s
  `numeric_limits<_Float32>`, whose tokens differ between units once
  glibc's `<math.h>` has defined `__builtin_nansf32` as a macro, so the
  position check above cannot match it); a variable, a variable template
  specialization and a function keep the new definition as a
  redeclaration of the entity; a concept is created out of lookup.
- *An opaque enum redeclaration* (which creates no declaration of its
  own) merges the hidden enumeration it redeclares
  (`module_merge_hidden_redecl`).
- *An enumerator looked up in its enumeration* (`En::ea`, `Sc::sa`, `E::ea`,
  `EnAlias::ea`, `decltype(e)::ea`) is always visible once its enumeration
  is named, whether scoped or unscoped ([module.reach]/5; WP-4300). In
  unqualified or namespace-qualified lookup (`ea`, `::ea`, `N::ea`), an
  unscoped enumerator follows its enumeration and is also visible in a
  namespace `ns` that holds a visible `UsingShadow` targeting that
  enumeration (`export using ::En;`, `export namespace N { using N::En; }`;
  matching clang 22 and GCC, WP-4300).

The new definition is not checked against the old for ODR equivalence
(clang checks with its ODR hash): a documented deviation (§10, item 11).

**Exposures (WP-1669).** [basic.link]/17 makes a declaration of an
entity that is not TU-local, in the purview of a module interface unit
or module partition outside its private module fragment, ill-formed when
it is an exposure. kiln checks one of /15's two kinds: the definition of
a constexpr variable (namespace scope or a static data member; external
or module linkage, so exported or not, [basic.link]/3.2.1) whose value
is TU-local, that is, is or points to (a reference: is bound to) a
variable or function with internal linkage, or is an object holding one
in a subobject ([basic.link]/16): "constexpr variable 'p' is initialized
to a TU-local value: it exposes TU-local entity 'hidden'", at the
variable, after its value is computed (`module_check_constexpr_exposure`;
kiln's wording: clang 22 accepts, GCC 16.1 rejects with its own text at
the same column). A `const` variable that is not constexpr has its
initializer ignored (/15.2) and is not checked; a TU-local constexpr
variable (static, in an unnamed namespace) may hold such a value; in the
private module fragment the rule does not apply (/17: deprecated
elsewhere; GCC 16.1 rejects there too, kiln follows the text). Tests:
`basic.link/exposure-constexpr-tu-local-value.cpp`,
`basic.link/exposure-constexpr-not-tu-local.cpp`.

The other kind (WP-1678): a declaration that names a TU-local entity
outside what /15 ignores, "declaration of 'f' exposes TU-local entity
'helper'" (an error; GCC 16.1 rejects with its own text, clang 22 only
warns, `-WTU-local-entity-exposure`: a deviation from the oracle,
docs/status/deviations.md). A TU-local entity here is a function,
variable, class, enumeration or template with internal linkage (in an
unnamed namespace too), or a class template specialization with a
TU-local type argument (/16.1, /16.4). Checked, once per declaration,
at its name (`modules/exposure.rs`):
- a function's return and parameter types and a default argument, a
  variable's type, a base class, a non-static data member's type (the
  error at its class), when the declaration is written; a member
  function's default argument at its end, in the complete-class context
  (WP-1684). In a default argument a TU-local type written in a `sizeof`
  or `alignof` operand or an explicit type conversion counts, and so does
  an odr-use of a TU-local constant (below). A name in an unevaluated
  operand of a declarator counts too (WP-1821): `decltype(helper) *fp;`
  (the standard's example), `decltype(hidden) v;`, `auto g() ->
  decltype(helper());`, `void g() noexcept(noexcept(helper()));`,
  `A<sizeof(hidden)> v;`, a member `decltype(helper()) m;` (the error at
  its class); GCC 16.1 and clang 22 accept these silently;
- a default member initializer (WP-1684): a use there is held and the
  error is at its class (at the lambda, for a use in one), when the class
  is not TU-local; for a member of an anonymous struct or union, the named
  class around it; a local class's only in an inline function;
- a use in the body of an inline function (`inline`, `constexpr`,
  `consteval`, a member defined in a class not attached to a named
  module, an inline function template), including a lambda there (the
  error at the lambda) and a call to a TU-local inline function. A use in
  an unevaluated operand (`sizeof`, `alignof`, `decltype`, `noexcept`, a
  requires-expression, a type in `sizeof(S)`) or in a discarded statement
  (an `if constexpr` branch not taken, in a template definition too) is
  one (WP-1821): [basic.link]/14 counts every expression and type a
  declaration contains, and /15 ignores neither; GCC 16.1 accepts these
  (it folds them away before its check, except in a template definition)
  and clang 22 warns (not for `sizeof(S)` or in a template definition).
  So is a use in a full-expression that folds to a constant (WP-1847):
  a discarded-value expression that only names a function or variable or
  takes its address (`(void)helper;`, `(void)&hidden;`), a branch of a
  conditional never taken (`0 ? helper() : 1`), an odr-use of a TU-local
  constant in a comparison that folds (`&K != nullptr`), in an inline
  function and a default member initializer: /14 names what the
  expression names, and its only exemption for a value is /14.4 (a
  reference to a constant that is not an odr-use, so `return K;` stays
  valid); no CWG issue exempts a folded expression. GCC 16.1 folds these
  away first and accepts most of them (it rejects a folded conditional in
  a constexpr function or a default member initializer); clang 22 warns
  (docs/status/deviations.md). Test:
  `basic.link/exposure-full-expression-folded.cpp`;
- the declarations of a local class of an inline function that is not
  TU-local, which are part of its body (WP-1814; also a class nested in
  one, and one in a lambda there): a base class and a data member's type
  (the error at the class), a member function's return and parameter
  types and default arguments (at the member), and the body of a member
  function that is inline (written `inline`, `constexpr` or `consteval`;
  the item above). GCC 16.1 rejects each at the same declaration;
- the declarations of a local class or closure type of a function that
  is not inline whose deduced return type names it (WP-1820, below), and
  of a specialization of a function template so (WP-1846, below);
- the constraint-expression of a concept that is not TU-local (WP-1845):
  a concept is a template ([temp.concept]/1) and its
  concept-definition names what its constraint-expression names, which
  is neither a function body nor an initializer /14 ignores. A call
  there (in an unevaluated operand or a requires-expression too, and the
  overload set of a dependent call), a TU-local type (in `sizeof`, a
  type-requirement, a requires-expression parameter), a TU-local
  concept's concept-name, a `decltype` operand, and a use in a lambda
  there (the error at the lambda) are exposures, "declaration of 'C'
  exposes TU-local entity 'helper'" at the concept's name; GCC 16.1
  rejects them (but `decltype`), clang 22 accepts. Collected while the
  constraint is parsed (`module_start_concept`), decided at the concept
  (`module_check_concept_exposure`). Not exposures, as everywhere: a
  constant read without an odr-use (/14.4) and an enumerator of a
  TU-local enumeration (GCC 16.1 rejects both), a lambda whose body
  names nothing TU-local (CWG2988, open, asks whether its closure type
  makes the concept an exposure; kiln does not make a closure type
  TU-local). A concept in an unnamed namespace is TU-local; a
  concept-name denoting one in an inline function's body is an exposure
  too (GCC 16.1 accepts that one). Tests:
  `basic.link/exposure-concept-definition.cpp`, `-accepted.cpp`;
- the template-head of a template-declaration that is not TU-local
  (WP-1855): /15 ignores no part of it. A type-constraint's concept-name
  (a type parameter's, an abbreviated function template's `Hid auto`
  parameter's, a placeholder type's in a variable's type, a
  return-type-requirement's), a requires-clause (also a trailing one,
  and a requires-expression in either) naming a TU-local concept,
  function, type or variable, a template parameter's type and default
  argument, and a template template parameter's head. Each such use is
  held for the innermost template-head being parsed that no
  declaration has taken yet (`note_template_head_use`; a lambda's own
  head is never that head) and decided when the template is formed
  (`module_check_head_exposure`, from `finish_template_pattern` and for
  a partial specialization and a deduction guide; a concept's head with
  its constraint-expression, `module_check_concept_exposure`):
  "declaration of 'f1' exposes TU-local entity 'Hid'" at the
  declaration's name. A use in a
  lambda's template-head or parameters is a use in the lambda (the
  error at the variable, or at the lambda in an inline function's body,
  WP-1684). A friend (/15.3) and a TU-local template are not checked;
  a constant read without an odr-use (/14.4) and an enumerator of a
  TU-local enumeration are not exposures (GCC 16.1 rejects both, and
  the private module fragment's templates too); GCC 16.1 accepts a
  placeholder's type-constraint (`export Hid auto v = 1;`), which kiln
  rejects (its text names the concept-name). An odr-use of a TU-local
  constant in a constraint-expression is not seen: constraints are
  parsed unevaluated, as clang does (GCC 16.1 rejects `requires (&K !=
  nullptr)`). Tests: `basic.link/exposure-template-head.cpp`,
  `-accepted.cpp`;
- a use of an instantiation that is TU-local by /16.5 (WP-1814): an
  instantiated inline function (of a function template, or a member of an
  instantiated class template) whose instantiated body names a TU-local
  entity, found there (a call resolved by argument-dependent lookup in the
  instantiation) or in the template, or names an instantiation that is
  TU-local so. A use of an instantiation of the purview's templates is
  held as any other use and decided at the end of the unit, after its instantiations
  (`module_resolve_deferred_exposures`): "declaration of 'call' exposes
  TU-local entity 'by_adl<N::A>'" at the declaration using it. While an
  instantiated function's body is formed, its uses are held for it as
  for an inline function and recorded at its end. GCC 16.1 rejects the
  instantiation itself, at the template; clang 22 accepts one found by
  argument-dependent lookup.

**Overload sets (WP-1819).** [basic.link]/14.5 (the working draft's
/13.5) makes a declaration name a function E when it contains "an
id-expression that refers to a set of overloads that contains E": every
function of the set, whether or not overload resolution selects it. So
an id-expression whose set holds a TU-local function is an exposure
wherever a use of that function would be: a call (the set lookup found,
and the functions argument-dependent lookup adds), a conversion to a
function pointer, a qualified name, an operator function named as a call
(`operator+(a, b)`), a function template in the set, a template-id
(`tf<int>(1, 2)`), an unevaluated operand, a default argument, a default
member initializer, a lambda in an inline variable's initializer:
"declaration of 'call' exposes TU-local entity 'f'"
(`module_note_overload_set`). A dependent call in an inline template's
definition names the set its unqualified lookup finds there (GCC 16.1
rejects this one too); in an instantiation, a set holding a TU-local
function that argument-dependent lookup adds makes the instantiated
declaration an exposure, so the specialization is TU-local (/16.5,
above: "exposes TU-local entity 'calls_adl<N::A>'"). Not a set: the
candidates of an operator expression (`a + b` is not an id-expression;
[over.match.oper] finds them) and a non-dependent name in an
instantiated declaration ([basic.link] note 8; it was checked in the
definition). GCC 16.1 checks only the selected function, clang 22
nothing: a deviation (docs/status/deviations.md). Tests:
`basic.link/exposure-overload-set.cpp`, `-accepted.cpp`,
`module.interface/exposure-overload-set-importer-run.cpp`.

**Local classes of functions that are not inline (WP-1820).** /15.1
ignores the body of a function that is not inline, "but not the deduced
return type". A local class or closure type is declared in that body and
is part of it, whatever its members' specifiers: a constexpr or inline
member function's body, a base, a data member's type, a member's
signature and a lambda called there name no TU-local entity in an
exposure (one rule for every member kind; [class.mfct]/1 makes the other
members of a class attached to a named module not inline). The exception
is a class the deduced return type names, through pointers, references,
arrays, function and member pointer types, template arguments, and the
data members and bases of local classes it names (a class nested in one
too): /15.1 keeps that type, so the class is reached from an exposure
and all of its declarations are checked as a local class of an inline
function's (above): its base and data member types, default member
initializers (the error at the class), member signatures and default
arguments, the body of an inline member function, and a returned
lambda's body (the error at the function). Held per function and
decided at its end (`module_resolve_escapes`). The body of a member
function that is not inline stays ignored; an importer that calls it
through the deduced type emits its own internal definition, as clang 22
(the member has no linkage, [basic.link]/8). GCC 16.1 rejects the same
declarations (and a lambda around a returned class too); clang 22
accepts them. [basic.link]'s non-normative example (`int y =
([]{f();}(),0);`, "closure type is not TU-local") is about a variable's
initializer and is kept accepted (/15.1.2, WP-1684). Tests:
`basic.link/exposure-local-class-escape.cpp`,
`basic.link/exposure-local-class-not-inline-accepted.cpp`,
`module.interface/exposure-local-class-importer-run.cpp`.

A function template's deduced return type is known only in its
specializations (WP-1846): the uses held in the local classes and
closure types of its definition wait (kept for each instantiation), and
at the end of an instantiated function that is not inline, the local
classes and closure types its deduced return type names (instantiated
from the held ones, or holding a use found in the instantiation: an
instantiated lambda's body, an instantiated inline member function's
body, a name argument-dependent lookup finds there) decide it: when one
names a TU-local entity, the specialization's declaration is an
exposure, so it is TU-local (/15.5), not an error itself
(`module_resolve_escapes`). A use of it is held as a use of any
instantiation of the purview's templates and is an exposure where that
is (an inline function's body, at the end of the unit): "declaration of
'u' exposes TU-local entity 'lambda<int>'". A use of an instantiation in
those classes makes the specialization TU-local when that one is. A
local class the return type does not name, a member function that is
not inline, a specialization named only in an ignored body and a
template never instantiated expose nothing. GCC 16.1 rejects the
instantiated member function or lambda itself, at the template ("[with
T = int]"), only where its body names the entity (and also a local class
not returned); clang 22 warns at some of the uses. Tests:
`basic.link/exposure-local-class-instantiation.cpp`,
`module.interface/exposure-local-class-instantiation-importer-run.cpp`.

A variable's type and a function's deduced return type are kept by /15
(WP-1856): a variable declared with a placeholder (`auto`,
`decltype(auto)`, `auto *`, `const auto &`) whose deduced type names a
TU-local type, and a function that is not inline whose return type is
deduced to one, are exposures, "declaration of 'w1' exposes TU-local
entity 'S'" at the name (`module_check_deduced_exposure`, after the
initializer or at the end of the function's body). A local class or
closure type of a specialization the deduced type names (also a
variable's written type, `decltype(te(2))`, and a parameter's) is
TU-local when the specialization is (/16.1, /16.5), which is known only
at the end of the unit: such a declaration is held
(`modules.deferred_local_types`) and decided after the deferred
exposures, "declaration of 'v1' exposes TU-local entity 'L'" (a closure
type printed as `(lambda at ...)`). GCC 16.1 rejects the same programs,
at the variable for a TU-local type and at the specialization's local
class or its member otherwise; clang 22 accepts them. Tests:
`basic.link/exposure-deduced-type.cpp`, `-accepted.cpp`.

A variable usable in constant expressions with internal linkage is
TU-local, but /15.4 ignores a reference to it that is not an odr-use.
An odr-use of one (`return &K;`, a reference bound to `K`, found where
the full-expression marks its odr-uses, `module_note_odr_use`) is held
as any other use (WP-1684): an exposure in an inline function's body, a
default member initializer and a default argument, whatever the
full-expression folds to (`&K != nullptr`, WP-1847).

A lambda's body is part of its closure type, whose function call
operator is inline: a use there is held for the variable being
initialized, whatever its specifiers, and is an exposure when the
variable's type is that closure type (`export inline auto f = [] {
return helper(); };`, the error at the lambda; WP-1684).

The initializer of a variable is otherwise not an exposure (/15.1.2;
/17 makes only a constexpr variable's TU-local value one, above). For
each use of a TU-local entity in the initializer of an inline variable
that is not constexpr (exported or not, also in a lambda there whose
closure type is not the variable's type), except an odr-use of a
constant, kiln gives clang 22's warning at the use, "TU local entity 'hidden' is exposed"
(`-WTU-local-entity-exposure`, on by default; from
`-fclang-compat=22`). GCC 16.1 rejects such a variable when it is
constant-initialized to a TU-local value (`export inline int *ip =
&hidden;`): kiln follows the text and clang (docs/status/deviations.md).

Not exposures by the text, with clang 22's warning "TU local entity
'e1' is exposed" at each use (from `-fclang-compat=22`, not in a
template definition; GCC 16.1 accepts each; WP-1814):
- an enumerator of a TU-local enumeration of the purview, named in an
  inline function's body (a lambda there, a local class's member), in
  an inline variable's initializer, with or without its enumeration (the
  warning at the qualified name's first token): /16.1 makes only a type,
  function, variable or template TU-local, and GCC 16.1 replaces an
  enumerator by its value. No warning in a default member initializer
  or a default argument, as clang 22;
- a TU-local entity named in the body of a member function of a local
  class of an inline function that is not inline itself (a class
  attached to a named module, [class.mfct]/1): /15.1 ignores that body;
- a use of a specialization of a function template that is not inline
  whose definition names a TU-local entity where it is written (also
  explicitly instantiated, in an unevaluated operand and in a discarded
  statement; WP-1821): /15.1 ignores its body, so it is not TU-local.
  A name found by argument-dependent lookup only in the instantiation and
  a member of a class template get no warning, as clang 22;
- an enumerator in an unevaluated operand or a discarded statement
  (WP-1821, as the first item);
- a use of a specialization of an inline function template whose body
  names only an enumerator or a local class's member function that is
  not inline (WP-1821): it is not TU-local; the warning is at a direct
  use only (a call through another template gets none), as clang 22.
  Tests: `basic.link/exposure-unevaluated-warning.cpp` (and
  `exposure-unevaluated-discarded.cpp` for the exposures).

Not checked, as the text exempts them: a friend declaration (/15.3), a
variable that might be usable in constant expressions except an odr-use
of one, a non-module or implementation unit, a header unit, the private
module fragment; and, as GCC 16.1 (which only warns,
`-Wexpose-global-module-tu-local`), a function or variable from the
global module fragment. As clang 22, the instantiations of a template
declared outside the purview (the global module fragment, a header unit,
an imported module) are not followed: a standard library template
instantiated with a module's type whose body finds a TU-local operator by
argument-dependent lookup leaves the inline function calling it valid
(GCC 16.1 rejects `std::less<void>::operator()`'s instantiation; WP-1814).

Kept against GCC 16.1 (it rejects, the text exempts; clang 22
accepts, docs/status/deviations.md): a default argument that only reads
a TU-local constant (/15.4), the initializer of a class template's static
inline data member or of a variable template, an inline variable
initialized to `&K` (/15.1.2).
Tests: `basic.link/exposure-names-tu-local-entity.cpp`,
`-declarations.cpp`, `-bodies.cpp`, `-accepted.cpp`,
`basic.link/exposure-inline-var-initializer.cpp`,
`basic.link/exposure-member-init-default-arg.cpp`, `-accepted.cpp`,
`basic.link/exposure-odr-use-and-closure.cpp`,
`basic.link/exposure-initializer-gcc-rejects.cpp`,
`basic.link/exposure-enumerator-warning.cpp`,
`basic.link/exposure-local-class-members.cpp`, `-accepted.cpp`,
`basic.link/exposure-instantiation.cpp`, `-accepted.cpp`,
`-gmf-accepted.cpp`.

## 7. Code generation and mangling

Codegen treats a declaration owned by an imported named-module unit
(its purview or its global module fragment; not a header unit) like
clang treats one from a BMI: a non-inline function, variable,
constructor or destructor definition is emitted as a declaration only
(the owning unit's object file defines it, so two importers of one
interface link without duplicate symbols); inline functions, templates
and internal-linkage entities are emitted on use as usual. Internal-linkage
variables (`static`, anonymous-namespace, GMF `const`, `static inline`,
`static thread_local`, internal structured bindings, members of internal
classes) owned by an imported named-module unit — or by a header unit
reached only through an imported named-module unit — are never emitted
eagerly in importers even when `var_must_emit` holds (dynamic initializer,
non-trivial destructor, `used`): their owning unit's object file runs
their ordered/TLS initializer once (via `_ZGIW...` or `__tls_init`), and
importers defer them to first use unless the main unit also parsed the
same declaration through a shared header (`ModuleTable::is_merged_into_main`;
WP-4143). Header-unit reachability from unit 0 is precomputed once per
translation unit via `ModuleTable::main_header_units` (WP-4165). Note that
clang 19 and 22 re-run the dynamic initializer of a file-scope `static`
variable such as `static int s = bump(); export int get() { return s; }`
in every importer and module implementation unit (executing `bump()` once
per translation unit rather than once in the module interface unit); kiln
follows the C++ standard ([basic.start.dynamic], [basic.link]) and
initializes `s` once in the owning interface unit (`module.interface/
internal-var-init-static-getter-run.cpp`, oracle-exempt because clang 19
and 22 are not valid once-only oracles for that shape; WP-4165). Non-internal
discardable variables (inline variables, inline static data members,
implicit instantiations) keep their eager comdat-keyed guarded initializer
so partially-ordered initialization precedes the importer's own (WP-1653).
Direct imports of a header unit still emit and initialize the header unit's
internal-linkage variables once per importing translation unit, as clang 22
does. GNU `alias` / `ifunc` target lookup (`deferred_visible_to_alias`)
ignores deferred definitions owned solely by an imported named-module unit
(not merged into unit 0) when attached to the named module
(`Ast::module_attachment(d).is_some()`) or having internal linkage;
global-module non-internal inline entities (from a module's global module
fragment or `extern "C"` / `extern "C++"` linkage specifications) and
header-unit statics remain visible to `alias` / `ifunc`, matching clang 19
and 22 (WP-4165). Compiling the module unit itself emits everything, its
global module fragment included.

**Classes attached to a named module** ([class.mfct]/1,
[class.friend]/7): a member or friend function defined in the class
definition is implicitly inline only when the class is attached to the
global module (`kiln_sema` `enter_definition_scopes`), so a purview
class's in-class definitions are ordinary definitions: the owning unit
emits them strongly, used or not, right after the namespace-scope class
that contains them (in member order, nested classes in place; clang
`HandleInlineFunctionDefinition` / `EmitDeferredDecls`), and importers
only declare them. Defaulted functions and implicit members stay inline.
**Local classes** ([class.local], WP-1815) of the purview are attached
to the module as well, so their in-class definitions are not inline
either; in an inline function (the members then have the function's
linkage, not internal) the owning unit emits them strongly whether or
not it emits the function, right after the top-level declaration whose
definition encloses them (a member class of a local class, and a local
class of a local class's member or of a lambda, included; codegen
`emit_local_class_module_defs`), and an importer's copy of the function
only declares them, as clang 22 and 19 do. A local class of a non-inline
function is internal and its members are emitted where used. A local
class of a function template, or of a member of a class template, is
instantiated by the unit that instantiates the function, which emits its
members `linkonce_odr` like any implicit instantiation. This also holds
when the interface explicitly instantiates the function template or the
class template member function ([temp.explicit]/10: an explicit
instantiation does not instantiate its local classes), so an importer
emits their members and vtables `linkonce_odr` on use (WP-4439). A
member declared `inline` or `constexpr` is emitted `linkonce_odr` where it is used,
importers included. The vtable of a dynamic local class of an inline
function is the owning unit's (strong) even when nothing in that unit
uses it, as for a namespace-scope class below (`module_dynamic_classes`
lists the local classes too): clang 22 and 19 define it only where the
module unit uses it (in a constructor or key function it emits), so an
importer that constructs such an object fails to link with them; kiln's
importer declares it `external` as theirs do (deviation 13). Tests:
`module.interface/local-class-members-{link,virtual,nested,lambda,template,owners}-run.cpp`,
`module.interface/explicit-inst-local-class-run.cpp`.
**Vtables** (clang `ActOnTagFinishDefinition`, `isVTableExternal`): a
dynamic class completed in the purview of an interface or partition unit
has its vtable used there even when nothing uses it (`kiln_sema`
`mark_module_vtable_used`, which also defines its virtual members, so
a defaulted virtual destructor is emitted `linkonce_odr`), and that
unit's vtable is strong whether or not the class has a key function;
every other unit declares it `external`, at every optimization level:
an importer never copies it `available_externally` (clang
`canSpeculativelyEmitVTable` refuses a class whose definition comes from
a named module, `Decl::shouldEmitInExternalSource`; WP-1198). A
dynamic class attached to the module and defined in a module
implementation unit has its tables defined there, strongly: when the
unit defines its key function, even if unused, and otherwise only where
the unit uses them (clang 19 and 22; `tests/codegen/module_class_impl.cpp`,
`tests/codegen/module_class_impl_key.cpp`; WP-3867). A
global-module-fragment class with a key function gets its vtable from
the unit defining the key function, the module unit itself (deviation
7); at -O1 an importer may copy it `available_externally`, and its
destructor slots then name the `D1`/`D0` declarations. Any reference to
a constructor or destructor variant whose non-inline definition an
imported unit owns is such a declaration from its first use (never a
complete-object alias this unit would define later). The implicit global
`operator new`/`operator delete` declarations are attached to the global
module ([basic.stc.dynamic.general]/2) even when the first use is in a
purview, so they are never `_ZW`-mangled.

**Imported constants (WP-1653).** A namespace-scope variable an
imported unit defines in its purview, not inline, not an instantiation
and not `thread_local`, has its one strong definition in that unit's
object. The importer declares it; when it is `const` with no `mutable`
member, its destruction is constant and its initializer folds to a value
naming no internal-linkage entity, the declaration is
`available_externally` with that value (clang 22
`GetOrCreateLLVMGlobal`: no definition here, an initializer), so
optimization can fold through it: constexpr and `const` scalars,
pointers, arrays, class objects, an explicit specialization of a
variable template, `constinit const`, `volatile const`. Inline
variables and implicit instantiations are the importer's own
`linkonce_odr` copies, as before. Two clang 22 results are not
followed: a `thread_local` one is a strong definition in the importer
(a duplicate symbol at the link), and a value naming an internal-linkage
variable points at the importer's own copy of it (a different object;
the exported declaration is an exposure, [basic.link]/15-17: GCC 16.1
and, for a constexpr one, kiln reject it, §5 "Exposures"); kiln keeps
both `external`. For `thread_local` (WP-1669) clang 22 defines every
such variable again in each importer, constant or not, with the
`_ZTH` alias of its own `__tls_init`, which the module object also
defines: the program does not link. kiln's importer does what it does
for an `extern thread_local` declaration (Itanium ABI §3.4 "Thread-local
storage"; clang's own non-module output): an `external thread_local`
declaration, a `linkonce_odr hidden` comdat `_ZTW` wrapper when the
variable may have a dynamic initializer, and an `extern_weak` `_ZTH`
declaration; a constant-initialized one with constant destruction is
accessed directly (`module.import/thread-local-vars-run.cpp`, a module
and two importers). A
lifetime-extended temporary bound to such a variable's reference is an
`external` symbol of the module unit (clang 22: `internal`, deviation
12), which an importer declares, `available_externally` with its value
when constant (as clang 22). Tests:
`tests/codegen/module_const_var_importer.cpp`,
`module.import/const-var-address-run.cpp`,
`module.import/const-ref-temporary-address-run.cpp`.

**Imported `used` functions (WP-1825).** An inline function an imported
named unit owns that has GNU `used` (an x86-64 `interrupt` handler is
implicitly `used`, spec/sema.md §4.5) is the importer's own
`linkonce_odr` definition once the importer names it, in
`llvm.compiler.used`, as clang 22 and 19 emit it: clang loads the
declaration when a name lookup of the importer finds it and hands it to
codegen at once, where `used` makes it `DeclMustBeEmitted`. Sema records
it where a reference to it is built (`Sema::note_imported_used_fn`), with
the other `used` inline functions of that name in its context (the
lookup's overloads, named in an unevaluated operand too), in
`TemplateTables::ref_var_insts`; codegen defines it right before the
namespace-scope declaration that named it (§2a of spec/codegen.md, as a
variable instantiated at a reference), and one the importer never names
is not emitted. Before, the importer only declared it, without the
`x86_intrcc` convention of an interrupt handler (it linked against the
module's copy).

The body of an imported function (WP-1832): clang 22 and 19 read it
when the importer odr-uses the function (`MarkFunctionReferenced`: not
in an unevaluated operand, not in a template definition), and every
`used` inline function it names is handed to codegen then, in the order
the module file stores the body (`ASTStmtWriter` writes a node's
sub-statements and the reader resolves them last to first, each subtree
before its node's own declaration: `if` is init, else, then, condition;
`switch` init, body, condition; `do` body, condition; `while`/`for` body,
increment, condition, init). The body's callees, its local variables'
initializers, its lambdas' bodies and the default arguments it uses are
not read with it; their bodies come when codegen reaches them, which
emits the `used` functions they name right there. Sema walks the body in
that order (`Sema::note_imported_body_used`, once per function) and
records the functions at the namespace-scope declaration being parsed
(for a use inside an instantiation, the one the instantiation was
started from) or, for an instantiation of the end-of-unit drain, among
the definitions the drain hands over; codegen emits one that a lazily
read part names (an imported inline callee's body, an initializer, a
lambda's body) as it creates its reference, nested, so the enclosing
function's `nounwind` is clang's. Not followed: a body the module file
does not carry for the importer (a non-inline function's, and a member
function's defined in a named module's class, [class.mfct]/1, §11.11):
clang reads it too and emits the `used` inline functions it names; kiln
does not (the module unit's own object defines them, so only the IR
differs, by those extra `linkonce_odr` copies). Tests:
`tests/codegen/module_used_inline_importer.cpp`,
`tests/codegen/module_used_inline_body_importer.cpp`,
`tests/codegen/module_x86_interrupt_importer.cpp`,
`module.interface/image-used-inline-run.cpp`,
`module.interface/used-inline-body-run.cpp`,
`module.interface/image-x86-interrupt-run.cpp`, the driver test
`used_inline_bodies_emit_in_order_in_every_mode`.

**Explicit instantiations** ([temp.explicit], [temp.spec.general]/5,
WP-1354; the PCH and module-file image side is WP-1307 in §11.11). The
unit that writes an explicit instantiation definition owns the
specialization's definition, whichever unit declared the template or an
`extern template` for it. Sema records it (`ModuleTable::explicit_defs`,
keyed by the first declaration of the function, variable or class
specialization, with the current unit; `kiln_sema`
`module_note_explicit_inst_def`). Codegen asks
`explicit_def_imported` for the governing explicit instantiation (the
entity's own, or its enclosing class specialization's,
`governing_explicit_inst`): an imported named unit (purview or GMF)
means declare only, at every optimization level (never
`available_externally`, even for an inline member at -O1, as clang);
this unit or a header unit means define `weak_odr`. With no record (a
module-file import) the owner is the unit that owns the governing
explicit instantiation declaration. The table, for a function template,
member function, static data member, variable template and whole class,
in a named-module purview, its GMF or a header unit (clang 22 matches
every row except those marked; tests in `module.interface/explicit-inst-*`
and `codegen/module_explicit_inst_importer.cpp`):

| module | importer | importer emits |
|---|---|---|
| `extern template` | definition | `weak_odr` definition |
| `extern template` | declaration, or implicit use | declaration (ill-formed NDR unless defined elsewhere) |
| nothing | definition | `weak_odr` definition |
| nothing | declaration | declaration |
| nothing | implicit use | `linkonce_odr` |
| definition | implicit use | declaration; the module object has `weak_odr` (a header unit: `weak_odr` in the importer) |
| definition | definition | error: duplicate explicit instantiation ([temp.spec.general]/5) |
| definition | declaration | error: explicit instantiation declaration follows definition |

The two errors also hold for a static data member outside modules
(they used to be accepted silently). clang 22 rejects valid code in two
rows that kiln accepts: an importer's explicit instantiation definition
(and clang 19, any implicit instantiation) of a named-module static data
member or whole class ("declaration of 'v' in the global module follows
declaration in module"), and an explicit instantiation naming a function
template through an exported using-declaration of a GMF template.
Ordering: the vtables of imported explicit-instantiation classes are
emitted after the deferred definitions (clang's order), so
`run_tu` drains `imported_explicit_vtables` after `emit_deferred`.
Known difference: for a GMF class whose explicit instantiation
definition is in the module unit, kiln's module object also defines the
vtable `weak_odr` where clang's does not (follow-up).

**Module initializers** (Itanium ABI §3.2.6, clang 22
`EmitCXXModuleInitFunc`; `kiln_codegen/src/module_init.rs` and
`global_init.rs`). [basic.start.dynamic]/5 orders a variable after those
of every unit its unit has an interface dependency on; the initializer
functions implement that across object files:

- An interface or partition unit (interface or implementation partition)
  defines `define void @_ZGIW<module>[WP<partition>]()`: external, not
  `dso_local`, the initialization-function attributes, in
  `.text.startup`, an `@llvm.global_ctors` entry (priority 65535) in
  place of `_GLOBAL__sub_I_<file>`. When it calls anything, its body is
  guarded by `@<name>__in_chrg = internal global i8 0, align 1`: load,
  `icmp eq 0`, a branch weighted `!{"branch_weights", i32 1, i32 1023}`,
  then `store i8 1` before the calls, so that it runs once however many
  importers call it. It calls the initializers of its imports, the
  `export import`ed ones first, then the others in source order (each
  once), then its own ordered `__cxx_global_var_init`s. With nothing to
  call the body is just `ret void` and there is no guard.
- Any other unit (non-module, implementation unit) calls its direct
  imports' initializers, in import order (an implementation unit's
  implicit import of its primary interface first), at the start of
  `_GLOBAL__sub_I_<file>`, which is then emitted even with no
  initializers of its own.
- An imported unit's initializer is declared (`declare void @_ZGIW...()`,
  no attributes, created just before the calling function) and called
  only when it does something (clang `NamedModuleHasInit`): the unit, in
  any fragment, defines a namespace-scope variable, or an inline static
  data member in its class (clang `addModuleInitializer`, WP-1653), that
  clang must emit
  (`DeclMustBeEmitted`: a definition that is not discardable, or one with
  a dynamic initializer or a non-trivial destructor), or one of its
  imports (named-module or header-unit) has an initializer that does
  something (a header unit has no `_ZGIW` of its own, so a named module
  importing one runs its internal-linkage initializers inside the named
  module's `_ZGIW`; WP-4143). An out-of-class
  definition of a static data member initialized in its class (`const
  int A::m;`, or the redundant `constexpr int A::n;` that makes an
  inline member `weak_odr`) counts as a declaration there (clang
  `ActOnUninitializedDecl`), so it gives the unit no initializer; the
  importer exposes such an inline member's value as an
  `available_externally` constant (clang `GetOrCreateLLVMGlobal`;
  WP-1523, `tests/codegen/module_static_member_redecl_importer.cpp`).
  A member's dynamic initialization is not repeated: the interface unit
  and each importer run the same guarded initializer
  (`class.static.data/inline-member-module-init-once-run.cpp`;
  three units: `basic.start.dynamic/inline-member-module-once-run.cpp`).
  **Order (WP-1653).** Such a variable (an inline variable or inline
  static data member with a dynamic initializer) has partially-ordered
  initialization, and its definition in the interface is
  appearance-ordered before every definition in an importer
  ([basic.start.dynamic]/3: the importer has an interface dependency on
  the unit), so it must be initialized before the importer's ordered and
  partially-ordered variables, whether or not the importer names it
  (their initializers can have side effects). The `_ZGIW` call does not
  do it: clang's `_ZGIW` runs only the ordered initializers, and kiln's
  is the same. What does it is the importer's own comdat-keyed copy of
  the guarded initialization, placed in `@llvm.global_ctors` ahead of the
  importer's own entries: whichever object's copy the linker keeps is
  linked, and so runs, no later than the importer
  (`basic.start.dynamic/inline-member-module-order-run.cpp`). kiln emits
  that copy in every importer, at the import, before the importer's own
  definitions; clang 22 emits it only when the importer references the
  variable, and then after the function that first does (so with no
  reference, an importer linked ahead of the module object initializes
  its own variables first). The text order of the functions therefore
  differs from clang's (`tests/codegen/module_init_inline_member.cpp`, an
  `Abi` deviation). Calling `_ZGIW` for a unit whose only
  initializers are such members is clang's choice, followed because it
  costs a call to an empty function. A unit with only
  functions, such as libc++'s `std` (whose GMF is all inline/template
  code), has an empty initializer that importers do not call. Header
  units have no initializer.
  **Instantiated members (WP-1669).** A static data member of a class
  template specialization, or a variable template specialization, that
  the unit instantiated (by an explicit instantiation definition of the
  class or of the member, or implicitly) counts too, when its
  initialization or destruction does something (clang
  `InstantiateVariableDefinition` → `CheckCompleteVariableDeclaration`):
  one under an explicit instantiation declaration does not, nor one with
  a constant initializer, except a variable template specialization an
  explicit instantiation definition names (`template int vt<int>;`:
  `weak_odr`, not discardable; clang 22 counts it, but not `template
  int V<int>::v;`; `tests/codegen/module_init_const_inst_member.cpp`). A member the importer instantiates again
  counts for the unit that created the specialization. Its
  initialization is unordered ([basic.start.dynamic]/1): nothing orders
  it against the importer's initializers, it is only complete before
  `main` and done once (the definitions of an explicit instantiation are
  the module's, an implicit one's copies are comdat-keyed and test one
  guard). The call is clang's choice again
  (`tests/codegen/module_init_inst_member.cpp`;
  `basic.start.dynamic/inst-member-module-{once,order}-run.cpp`).

Mangling (Itanium `<module-name>`, clang 22): an entity at namespace scope
attached to named module `A.B` with linkage gets `W1AW1B` before its
unqualified name (`_ZW1AW1B1fv`, `_ZN2nsW1M1kEv`, class members through
their class: `_ZNW1M1S1mEv`); each module-name prefix is a substitution
candidate. Partitions do not appear in entity names. Entities in
`extern "C++"` and internal-linkage entities carry no module name.
Variables attached to a module are always mangled, and a `const` variable
attached to a named module has module linkage (P2788), so it is
`_ZW1M1c`, not `_ZL1c`. `kiln_abi::mangle_module_initializer` gives the
initializer's name, `_ZGIW1M` / `_ZGIW1MWP1P` (spec/abi.md §8.19).
The standard abbreviations `Sa`/`Sb`/`Ss`/`Si`/`So`/`Sd` do not apply to
`std` templates attached to a named module (including a module-attached
`char_traits<char>` / `allocator<char>` argument); `St` still does:
`_ZW1M2g1StS_9allocatorIiE` (spec/abi.md §8.20, WP-389).

## 8. `import std;` (libc++)

`std.cppm` is a GMF including every header, then `export module std;` and
`#include "std/*.inc"`, each `export namespace std { using std::X; }`.
`std.compat.cppm` has its own GMF (deduplicated against std's, §6), then
`export import std;` and the `::` re-exports. Both work under `-std=c++20`
and later. The libc++ 22 layout adds partitions-free `std.cppm` too.

Cost (aarch64): `import std;` plus a small `main` takes about 15 s with a
debug kiln++ and 1.8 s with the `harness` profile, and 100 MiB, roughly the
cost of including every standard header once; link and run are instant, so
neither libc++ test needs the long run limit (`slow_tests.txt` governs only
the run step, spec/libcxx.md). libc++'s own modules tests (`std/modules/`,
`libcxx/selftest/modules/`, 6 tests) went from 6 UNSUPPORTED to 2 PASS
and 4 UNSUPPORTED, and since WP-984 all 6 PASS: the 4 `.sh.cpp`
self-tests of lit's module plumbing grep `%{compile_flags}` for the
`-fmodule-file=std=%T/std.pcm %T/std.pcm` that libc++'s `format.py` adds
after its `--precompile` step, which the libc++ driver now reproduces
(spec/libcxx.md "RUN lines"; under clang++-22 too).

## 9. Part B hooks

Part B is §11. Step 1 (WP-917) delivers the source-capsule module file,
`--precompile`, `-fmodule-output`, module-file `-fmodule-file=` and
`-fprebuilt-module-path=` lookup, `.pcm` inputs, the mismatch diagnostics
and the harness's two-step mode (§11.1-§11.8). The serialised-AST format,
in which a reader appends a unit with fresh `DeclId`s and its `UnitInfo`
and ODR merging replaces §6 dedup, is step 2 (§11.10), as are header-unit
files; dependency scanning and CMake are §11.9 (WP-982).

## 10. Deviations

1. A module file is a source capsule (§11): importing it re-parses the
   interface unit, so an import costs the unit's parse (clang's BMI is a
   serialised AST, §11.1). `--precompile` of a unit that is not an
   importable module unit is an error rather than a PCH (§11.6).
2. Visibility is not enforced during template instantiation (§5).
3. Cross-unit merging by source position and length, not by ODR (§6).
4. (Retired: module initializers are emitted, §7.)
5. `#include` is never translated into an import (§3).
6. Attributes on module / import declarations are ignored (§3).
7. **Deliberate, at every compat level (WP-396).** A class in a module
   unit's global module fragment, whose key function that unit's fragment
   defines, has its vtable, `type_info` and type name emitted by that
   unit, and importers declare the vtable `external` (§7; Itanium ABI
   §5.2.3, [basic.def.odr]/15).
   - clang 22 and clang 19 do the same thing as each other, which is the
     opposite. The module unit omits `_ZTV1G`/`_ZTI1G`/`_ZTS1G`. Every
     importer defines them `dso_local`, with no comdat, together with
     G's deleting destructor.
   - So with either clang, an interface linked with two importers fails:
     `multiple definition of 'vtable for G'` (and `typeinfo for G`,
     `typeinfo name for G`). This was probed with `--precompile`, `-c`
     of the BMI and both importers, and one link (WP-396).
   - Defining the key function in the purview instead is ill-formed in
     both clangs (`declaration of 'f' in module m follows declaration in
     the global module`), so this is the only form of the case.
   - kiln keeps the placement that links. Tests:
     `module.global.frag/gmf-dup-run.cpp` (links and runs) and
     `tests/codegen/module_gmf_vtable.cpp` (importer IR against clang 22;
     the difference is an `Allow::Abi` row in `ir_vs_clang.rs`).
8. (Retired: a reachable but non-visible declaration is reported as a
   missing import, §5.)
9. A named module's `thread_local` variables are defined (with their
   `__tls_init`, `_ZTH` aliases and `weak_odr` `_ZTW` wrappers,
   spec/codegen.md §7p) by the unit that owns them only; an importer
   declares them `external thread_local` and reaches them through a
   `linkonce_odr` `_ZTW` wrapper that calls the `extern_weak` `_ZTH`
   initializer when it is present, as for any `extern thread_local`
   declaration. clang 22 instead re-defines the variables, their
   initializers and `_ZTH` aliases in every importer, so a program of a
   module unit and an importer fails to link (`multiple definition of
   x@tm`); kiln follows the Itanium rule
   (`basic.stc.thread/module-tls-run.cpp`).
10. **Deliberate, at every compat level (WP-396).** Module ADL
    ([basic.lookup.argdep]/4) counts an associated *enumeration* attached
    to `M`, as the standard says. clang 22 and 19 count associated
    classes only. Both clangs agree, and spec/sema.md §1.1 keeps the
    accepted language the same at every level, so there is no compat
    gate. The difference is observable:
    - `basic.lookup.argdep/module-enum.cpp`: `h(get_en())`, where `h` is
      reachable through a scoped `P::En` of a non-visible module E, is
      `use of undeclared identifier 'h'` in clang.
    - `basic.lookup.argdep/module-enum-overload.cpp`: with an unscoped
      `P::Un` and a visible `::h(int)`, kiln calls the exact match
      `P::h(Un)` and exits 1, which is the standard's result. clang
      calls `::h(int)` and exits 7. The same shape changes which
      operator a flag enumeration's `|` uses in a module consumed
      transitively.
    - libc++ is unaffected: the `std` module exports declarations of its
      global module fragment, which are attached to the global module,
      so the /4 rule does not apply to them.
11. **No ODR check on a merged GMF definition (WP-460).** A definition
    merged with another unit's GMF definition of the same entity (§6,
    "Merging by entity") is accepted without comparing the two; clang
    compares ODR hashes and reports a mismatch. Bodies that differ are
    ill-formed, no diagnostic required ([basic.def.odr]/15), so kiln
    conforms; the reference repro is
    `module.global.frag/gmf-merge-importer.cpp`.
12. **Deliberate, at every compat level (WP-1653).** The
    lifetime-extended temporary of a reference variable that another
    unit can import (a non-inline, non-template, non-`thread_local`
    variable with external or module linkage in the purview of an
    interface or partition unit) is an `external` symbol of that unit
    (`_ZGR...`), not `internal` as in clang 22. An importer that names
    the temporary (`&r` of `export constexpr int &&r = 3;`) declares it,
    as clang 22's importer does, so the program links and `&r` is one
    address in every unit; with clang 22 it fails to link
    (`module.import/const-ref-temporary-address-run.cpp`).
13. **Deliberate, at every compat level (WP-1815).** The vtable of a
    dynamic local class of an inline function in the purview of an
    interface or partition unit is a strong definition of that unit
    whether or not anything there uses it (§7 "Local classes"; Itanium
    ABI §5.2.3 for one with a key function, which that unit defines).
    clang 22 and 19 define it only when the unit uses it, while their
    importers, like kiln's, declare it `external`; an importer that
    constructs such an object fails to link with them. GCC 16.1 emits it
    `weak` in the module unit. Test:
    `module.interface/local-class-vtable-run.cpp`.

## 11. Part B: module files and separate compilation (WP-917)

Part B adds a module file (a *BMI*) so that a module interface is compiled
once and its importers are compiled separately, with clang's driver
spellings. Step 1 (this section's §11.1-§11.8, WP-917) is the format, the
driver and the harness; step 2 is dependency scanning and CMake (§11.9,
WP-982), then header-unit files and a serialised-AST format (§11.10).

### 11.1 Decision: a staged source capsule

The three candidates were: (a) a *source capsule*, the interface unit's
inputs, from which the importer rebuilds the unit in-process as part A
does; (b) a serialised AST plus `ModuleTable` (the old §9 plan); (c) (a)
now, in a format versioned so that (b) can replace it. **kiln takes (c).**

Measured on aarch64 with the `harness` profile (peak RSS from
`/usr/bin/time -v`):

| run | time | peak RSS |
|---|---|---|
| part A: `import std;` + small `main`, `-fsyntax-only` | 1.41 s | 94 MiB |
| part A: the same, `-c` | 2.04 s | 94 MiB |
| `std.cppm -fsyntax-only` (the interface alone) | 1.23 s | 90 MiB |
| `#include <vector>` TU, `-fsyntax-only` | 0.43 s | 32 MiB |
| clang 19 `--precompile std.cppm` (31.2 MB BMI) | 1.87 s | 261 MiB |
| clang 19 importing that BMI, `-fsyntax-only` | 0.27 s | 140 MiB |

`std.cppm` reads 1247 files and 8.1 MB of text, so its capsule is about
8.5 MB, and importing it costs part A's parse plus reading and checking
8.5 MB: measured in §11.8 at 1.05x part A's peak memory and the same
time, within the 1.2x budget (the capsule's texts become the source
manager's buffers, so nothing is held twice). Option (b)
would bring `import std;` towards clang's 0.27 s, but needs a serialiser
for every AST node, type, template and constant-evaluator object, and
makes every later AST change a format change. It is the stage-2 format
(§11.10), behind the same magic with a different kind byte; the driver,
the lookup order, the diagnostics and the harness of this section do not
change when it lands.

A capsule unit is rebuilt by the same `Preprocessor`/`Parser`/`Sema` as
part A, so everything part A guarantees holds unchanged: ownership and
visibility (§5), cross-unit dedup (§6), codegen and initializers (§7).

### 11.2 What a capsule holds

A capsule records exactly the inputs of the interface unit's
preprocessing, so that replaying it is the original compile:

- the module key (`M`, `M:P`) and unit kind (interface, interface
  partition, implementation partition);
- the predefines text: the `<built-in>` buffer of the compile that wrote
  it (`-D`, `-U` and `-include` included), so the unit sees the macros it
  was built with whatever the importer defines (the isolation [module]
  requires and clang's BMI has);
- the flags fingerprint (§11.4) and the kiln version (`CARGO_PKG_VERSION`)
  and the identity of the kiln build that wrote it (spec/driver.md "Build
  identity");
- the named-module imports of the unit, each with the path it was found
  at (a source or a module file);
- the file table: the spelled path, exporter absolute disk path (empty
  for virtual/in-memory buffers; added in format version 2, WP-3875), and
  text of the unit's main file and of every file its preprocessing read
  (headers, header units nested in it), in first-read order, the main file
  first;
- the include log: every `#include`, `#include_next`, `#import`,
  `__has_include(_next)` and header-unit lookup, keyed by (includer's file
  index or `<built-in>`, name, `<>`/`""`, kind, `lookup_from`), with its
  result (file index, `lookup_index`, system, `extern "C"`, path) or "not
  found";
- the embed log: every `#embed`/`__has_embed`, keyed by (includer, name,
  `<>`/`""`, `limit`, `offset`, query-only), with its bytes or "not
  found".

Recording (`kiln_pp::bmi`, `ModState`). When the driver asks for a module
file, every resolver call made while the innermost *named-module* unit
being read is the main unit is logged; header units nested in it are part
of its capsule, while a named module it imports is not (it has its own
module file, or is rebuilt from its source as in part A).

Replay. A capsule unit (an import resolved to a module file, or a module
file given as the main input) gets a *replay resolver* instead of the
header search: each request is looked up in the include log and answered
with the logged file. A file is loaded lazily, through
`SourceManager::load_regular_file_expecting(path, text)`: when the file
exists, is not loaded yet and has the recorded text's size, the recorded
text becomes its buffer under the file's identity without reading it;
when it is already loaded or its size differs, the loaded or read text is
compared with the recorded one. Either way an unchanged file keeps one
`FileId` (so the unit and an importer that includes the same header share
the `FileId` that §6 dedup and `#pragma once` key on); a changed or
missing file is added as a virtual buffer under the recorded path, which
keeps the build hermetic when headers have changed or moved. A subsequent
live load checks the bytes of a buffer admitted by size alone using the
open file. Identical bytes share the buffer. Different bytes, including
a same-size edit to a header in a named module's global module fragment,
get a separate live buffer. The module continues to use its recorded
bytes (WP-4195). Replays of the same recorded file share a fallback copy
when its name, exporter path, and text agree. When a live include shares
the module's buffer, quoted lookups inside it start from the directory
of its live path. Recorded locations retain their display name.
The replayed unit enters its own `<built-in>` buffer, holding the
recorded predefines, instead of the importer's. A request missing from the log
(possible only for a hand-made file: another build's file, whose log may
lack one, is refused before, §11.4) is "file not found". The resolver of
the enclosing named-module unit also serves header units nested in a
capsule unit. Diagnostic suggestions (`missing '#include <h>'`, §5) still
use the real header search.

A named-module import inside a capsule unit is looked up first through the
importer's own flags (§11.6) and then at the path the capsule recorded, as
clang does with the module files a BMI names.

### 11.3 Byte format

All integers are little-endian. A file is:

```
magic      8 bytes   "KILNBMI\0"
format     u32       4 (the build identity is compared, WP-5749)
kind       u8        1 = source capsule, 2 = capsule plus sections (§11.11)
header     version string, build identity string, module key, unit kind (u8)
body       optional header-input digest (u64), predefines, fingerprint, imports, files,
           include log, embed log
sections   kind 2 only: u32 count (at least 1), then per section
           u32 tag and its bytes (u32 length), tags strictly increasing
checksum   u64       FNV-1a 64 of every preceding byte
```

A kind-1 file has no section list. Kind 2 adds that list. Tag 1 is the
carried constant results (§11.11); tag 0 and
unknown tags are "corrupt" (a newer kiln writes a newer kiln version,
which is a version mismatch before any section is read).
The header-input digest is present only for a header unit with stable
preprocessing inputs (§11.6). A named module leaves it absent. The
reader also accepts format 2, whose body has no optional digest field.
A format-2 header unit has no evidence and recomputes constants on import.

A string is a `u32` byte length and UTF-8; a list is a `u32` count and its
elements; an optional value is a `u8` tag (0 absent, 1 present) and the
value; a file index is a `u32` (`0xFFFF_FFFF` is `<built-in>`, `0xFFFF_FFFE`
no includer). Each `CapsuleFile` entry carries `path`, `disk_path`, and
`text`: a non-empty `disk_path` must be absolute (empty is allowed for
virtual/in-memory buffers), and a relative one is rejected as
`BmiError::Corrupt` (WP-3941).

- **Deterministic.** The same inputs give the same bytes: lists are in
  first-occurrence order (no hash-map iteration), there is no timestamp,
  and paths are recorded as the compile spelled them (no
  canonicalisation). Duplicate log keys are recorded once.
- **Total reading.** The reader (`bmi::read_file`/`read_from`, safe
  Rust) checks the magic and format version, then decodes the body as it
  streams in, every length and count checked against the bytes that
  remain (known from the file's size) before anything is allocated,
  validates UTF-8, every file index, and that every non-empty
  `CapsuleFile::disk_path` is absolute (rejecting relative ones as
  `BmiError::Corrupt`), rejects trailing bytes, and
  finally checks the checksum of everything read. A body that fails to
  decode is reported as "checksum mismatch" when the checksum is wrong
  too (damage), and by the decoding failure otherwise. Any failure is a
  `BmiError`, reported as a diagnostic (§11.4); nothing user-derived
  panics. Streaming matters for memory: a file's text is read straight
  into the buffer the source manager keeps (§11.8). FNV-1a's step is a bijection of its state
  for a fixed input byte, so changing any single byte always changes the
  checksum: a flipped byte is always "corrupt", and a truncated file
  fails the length or checksum check.
- **Written atomically**: to `<path>.tmp.<pid>` and renamed, so a failed
  or interrupted compile leaves no half-written module file, except where
  the file is written in place through a symbolic link (below). A
  compile with errors writes no module file (and removes nothing). An
  output path that exists and is not a regular file (`-o /dev/null`, a
  FIFO) is written in place, as clang does: renaming over it would
  replace the device with a regular file (WP-1281). A symbolic link
  stays, as with clang 22's module files (WP-6019): the file it names,
  through any number of links, is the one replaced, with the temporary
  file beside that file. The file is written in place where no temporary
  file can be made beside it, and when the link names no file yet; a
  loop of links is an error, and so is a file that may not be opened for
  writing, though the directory would allow the rename. Two limits of
  writing through a link. The rename makes a new file: one that is open
  elsewhere keeps the old content there, and so does another name of it
  (a hard link); the file gets the mode of a new file, not the old one's;
  and in a sticky directory another user's file cannot be replaced, which
  is an error. Where the file is written in place, its old content is lost
  when the write begins: a write that fails removes the file if the run
  made it and empties it otherwise, a run that is killed leaves a part of
  it, and a concurrent reader can see one; a reader rejects a part with a
  checksum error. A module file is never written over an input of the run
  (spec/driver.md "Output, diagnostics, exit status"). A path that is not a link is replaced
  even if the file there is read-only (WP-6122). All of this holds for
  the `-emit-pch` record too. A stamp of the module cache is also renamed
  into place, or written in place where a file that is not a regular one
  is there.

The format version changes whenever the layout does; the reader accepts
only its own. `kiln_pp::bmi` holds the format because a capsule is
preprocessor input; no new crate is needed. A section's contents belong
to the crate that reads them: the carried constants are
`kiln_sema::bmi_ast` (they key on sema's evaluation contexts and intern
into its constant store), and `kiln_pp::bmi` frames them as opaque bytes
(§11.11 "Encoding").

### 11.4 Fingerprint and mismatch diagnostics

The fingerprint is a list of (key, flag spelling) pairs for the options
that change what the unit means or its ABI, each resolved to its
effective value: `-std=`, the target triple, `-f[no-]exceptions`,
`-f[no-]rtti`, the signedness of `char`, `-f[no-]char8_t`,
`-f[no-]sized-deallocation`, `-f[no-]aligned-allocation` and
`-fnew-alignment=` (WP-1485), `-ffreestanding`, `-f[no-]short-enums`
(WP-1461), `-f[no-]reflection`,
`-fkiln-reflection-mangling=` and `-fclang-compat=`. A module file built with
the hidden `-fkiln-omit-completion-places-for-testing` has one more field,
`completion-places` (WP-5819). Options a unit is
isolated from (`-D`, `-I`, warnings) or that only affect the object file
(`-O`, `-g`, `-fPIC`) are not part of it. Nor are `-f[no-]finite-loops`,
`-flifetime-dse=`, `-fstack-reuse=`, `-f[no-]optimize-sibling-calls` and
`-falign-functions=`: an imported inline function is compiled with the
importer's value (WP-6144, WP-6267).

On import (and for a module file given as the main input), each field
that differs is an error, then one fatal error, as clang 19/22 do:

```
error: module file 'm.pcm' was built with '-std=c++20' but the current compilation uses '-std=c++23'
fatal error: module file 'm.pcm' cannot be loaded due to a configuration mismatch with the current compilation
```

The other diagnostics, at the import's module name (or without a location
for a driver input):

| condition | diagnostic |
|---|---|
| no module file or source found | `fatal error: module 'M' not found` (§2, unchanged) |
| `-fmodule-file=` names a missing file | `fatal error: module file 'x.pcm' not found` |
| the file holds another module | `fatal error: module file 'x.pcm' holds module 'N', not 'M'` |
| built by another kiln version, or another format version | `fatal error: module file 'x.pcm' was built by kiln V1; this is kiln V2` / `... has format version F, expected 4` |
| read by a program without a build identity | `fatal error: module file 'x.pcm' cannot be read: this program has no kiln build identity: kiln was built without all of its sources ('--version' says 'Build: none'), or the program does not set kiln_pp::ModuleOptions::build` |
| written by another build of this version, or by one without an identity (`unknown`) | `fatal error: module file 'x.pcm' was written by another build of kiln (B1); this is build B2: build the module file again` |
| written by this build with other predefined macros' data beside it (`KILN_RESOURCE_DIR`, `-resource-dir`; spec/driver.md "Build identity") | the same error, B1 and B2 followed by `, predefined macros <digest>` |
| bad checksum, truncated, malformed | `fatal error: module file 'x.pcm' is corrupt: <reason>` |
| clang's PCM (`CPCH` magic) | `fatal error: module file 'x.pcm' was built by clang; kiln reads only its own module files` |
| a `.pcm` input that is not a kiln module file | `fatal error: 'x.pcm' is not a kiln module file` |

A capsule is not only source, so it is read only by the build of kiln
that wrote it (WP-5749). Its constants (§11.11) and its declaration image
are results of that build. So are the predefined macros and the include
and embed logs a replay takes from it: a build that defines a macro
otherwise, or asks for a header the writer did not ask for, would
otherwise get the writer's answer, or "not found", without a message. The
check compares build identities (spec/driver.md "Build identity") after
the format and kiln versions and before anything else of the file; a build
without an identity reads no module file. The digest of the predefined
macros' data (`resource/predefines/<triple>.<std>.txt`, as the writer read
it) is the field `predefines` of the recorded fingerprint. It is compared
last, after the options: another `-std=` or `--target=` reads another file
of that data and keeps its own message, and options that change macros
without changing the data (`-D`, `-U`, `-O2`, `-march=`) are not in it, so a
module file is accepted across them as before. It is one check in
`check_capsule` (`kiln_pp`), which every way to a module file goes through:

| the file is found by | another build's file |
|---|---|
| `-fmodule-file=`, for a named module or a header unit | the fatal error above |
| `-fprebuilt-module-path=` | the fatal error above; no other directory is tried |
| the path a module file recorded for one it imports | the fatal error above, for the imported file |
| a `.pcm` as the input | the fatal error above, without a location |
| kiln's own cache of `std` and `std.compat` (§11.12) | a miss: the entry's stamp names another build, so the unit is built again and written over the entry, with nothing but the `-v` remark of a miss |

### 11.5 Ownership and codegen across TUs

Nothing new is needed: §7 already treats a declaration owned by an
imported named-module unit as clang treats one from a BMI. The interface
TU's object file (from `-c m.cppm`, or `-c m.pcm`) defines the module
initializer `_ZGIW...` and every non-inline function and variable with
module or external linkage, the in-class member definitions of purview
classes and the purview vtables; an importer declares them and emits only
inline functions, template specialisations and vtables it needs by the
vague-linkage rules. §6 dedup works across the capsule boundary because
the capsule's headers share `FileId`s with the importer's (§11.2); a
header changed on disk since the module file was written becomes a
separate virtual buffer, so its declarations are merged by entity (WP-460)
or diagnosed as redefinitions, which matches clang's ODR checking for that
case. Module mangling (`W` prefixes, `WP` initializer partitions,
substitutions) was compared on `export module a.b:part` with namespace,
class, template, variable and vtable entities: kiln, clang 19 and clang 22
agree symbol for symbol (`_ZGIW1aW1bWP4part`, `_ZN2nsW1aW1b1S1mEv`,
`_ZW1aW1b1c`, `_ZW1aW1b2tfIiET_S2_`, `_ZTVN2nsW1aW1b1SE`), so kiln and
clang objects of one module program link together.

### 11.6 Driver surface

clang's spellings (spec/driver.md, "Modules"):

- `--precompile`: compile a module interface or partition to a module
  file only (default `<stem>.pcm`, or `-o`). The input must be an
  importable module unit; anything else is
  `error: --precompile requires a module interface or partition unit` (clang
  writes a PCH; kiln has none).
- `-fmodule-output` / `-fmodule-output=<path>`: with `-c`, `-S`,
  `-emit-llvm` or a link, also write the module file: to `<path>`,
  or to the `-o` object path with `.pcm`, or `<stem>.pcm` in the working
  directory. For a unit that is not importable it is clang's
  `warning: argument unused during compilation: '-fmodule-output'`.
- `-fmodule-file=<name>=<path>`: `<path>` may be a module file or, as in
  part A, a source. A file is a module file when it starts with the magic;
  otherwise it is a source.
- `-fmodule-file=<path>`: the module name is read from the file's header
  (clang 19/22 also accept this form, with
  `warning: the form '-fmodule-file=<BMI-path>' is deprecated for standard C++ named modules;consider to use '-fmodule-file=<module-name>=<BMI-path>' instead [-Weager-load-cxx-named-modules]`,
  which kiln gives too). A file that is not a kiln module file is an
  error. It is never ignored.
- `-fprebuilt-module-path=<dir>`: `<dir>/<name>.pcm` first (`M-P.pcm`
  for partition `M:P`), then the sources of §2.
- A `.pcm` input is compiled from the module file: `-c m.pcm`
  rebuilds the unit from its capsule and writes its object, as clang does
  in its two-phase build (libc++'s `format.py` adds `%T/std.pcm` as an
  input). The fingerprint is checked against the command line.
- `-x c++-module`, `.cppm`, `.ixx`: a C++ source, as in part A (whether a
  unit is an interface is decided by its module declaration, not its
  suffix).
- **Header-unit module files (WP-1744).** `-fmodule-header` builds every
  C++ header input as a header unit and makes the action `--precompile`
  (its module file is `-o`, else `<stem>.pcm`); `-fmodule-header=user`
  and `=system` look the input up as `#include "..."` (from the working
  directory, then the search path) and `#include <...>` would, with
  clang's `fatal error: module header file 'h.h' not found`. `-x
  c++-header-unit-header`, `-x c++-user-header` and `-x
  c++-system-header` do the same per input; under a compile or a link
  those inputs are built first and the others go on. The module file is
  a capsule of kind 4 (`UnitKind::HeaderUnit`) whose module is `"` plus
  the header's canonical path (`kiln_pp::header_unit_key`), so
  `-fmodule-file=<h.pcm>` (always the nameless form, with no warning)
  matches every spelling of the import that finds the same file. An
  importer looks for a header unit's module file in `-fmodule-file`
  and in the imports of module files read so far. Its identity reuses
  the canonical path established by the source manager. A header from an
  in-memory buffer (`SourceManager::add_virtual`, `FileOrigin::Virtual`)
  is keyed by `"` plus its name as given, with no file-system call: its
  name is not a host path, so no host file of that name, nor a module
  file built from one, stands for it. When a live import builds a
  header unit, kiln compares the primary header buffer already read by
  import resolution with the capsule's primary text (WP-4187).
  Matching text allows replay, with the module file as the
  dependency. A mismatch silently rebuilds the unit from current source
  with the importer's `-D`, `-I` and `-std` options. This applies to
  same-size edits and size changes. Clang reports a fatal error for a
  size change. After a rebuild, dependency output includes the source
  and the module file consulted.
  Header-unit replay resolves nested inclusions, include queries,
  embeds, and imports in the enclosing unit's input context. Replay
  keeps carried constants when the recorded include and include-query
  results match that context, including the selected files, their text,
  and the lookup characteristics (WP-4188). The check uses the active
  search for a live importer and the recorded lookup log for a named
  capsule. A changed or unverified input causes recomputation. Even with
  no recorded lookups, reuse requires byte-identical predefines,
  including the effective command-line `-D` and `-U` directives, and
  equal header-input digests. The digest covers the resolved feature-test
  flags (including sanitizer mode and coverage), per-function builtin
  switches, target builtins and their enabled features, host-call
  availability, floating-point evaluation method, condition evaluation,
  and the lexer options, including trigraphs, dollars and digraphs.
  Providers without comparable inputs do not certify reuse. A forced
  inclusion from the predefines buffer (`-include` or `-imacros`)
  also prevents reuse. The producer
  omits the digest on any expansion of `__DATE__`, `__TIME__`,
  `__TIMESTAMP__`, `__BASE_FILE__`, `__FILE__`, `__FILE_NAME__`,
  `__LINE__`, `__INCLUDE_LEVEL__`, or `__COUNTER__`.
  This includes names affected by `-fmacro-prefix-map` through the file
  builtins, expansions reached through token pasting, and expansions in
  nested source headers. The record covers any use of those builtins
  because their expansions can change which lookups execute. Both runs
  must also have `__FLT_EVAL_METHOD__` equal to zero, so the evidence
  covers the value used by floating-point configuration queries. A version-2
  header unit or a unit without a digest recomputes its constants. Embed
  records lack file identities, and import records lack content
  witnesses, so these dependencies also cause recomputation. Another
  supplied, recorded, or built header unit causes recomputation when
  its canonical disk path matches a capsule input file or recorded
  lookup target. A unit built from recorded fallback text uses the
  producer's recorded disk path for this check. An unrelated header
  unit does not affect reuse.
  A named module that uses the header-unit capsule records it among
  its imports. Named capsule replay uses the inputs captured by the
  named module. Those inputs can differ from the header-unit capsule's
  producer inputs, including when the named module was built after a
  nested file changed.
  A header unit has one build per translation unit. The module-file
  mapping for an import comes from the command line or the enclosing
  module files' own import records. Reusing a unit across resolver contexts
  requires the same primary buffer and header classification. Each
  textual inclusion must find the same buffer and classification too.
  A different search rank is permitted when subsequent `#include_next`
  lookups from the new rank also agree. File-name macros and source-location
  builtins use the capsule's recorded spelling for its primary header and
  for each textual include that finds the recorded file and bytes.
  Diagnostics, debug information and sanitizer locations use the ordinary
  source locations. Imports of the same artifact
  therefore agree on those spellings even when the resolver spells a
  search directory differently. They still compare the selected files,
  their classification, and the query answers. Dependencies entered live
  without a matching capsule entry still use their live spellings. A
  spelling difference matters when a file-name macro or source-location
  builtin observed that file. A default argument that obtains the caller's
  location observes the caller's file when the argument is used. Merely including
  `<source_location>` does not observe the includer's file. Basename
  builtins compare just the basename. Under GCC source-path mode, the
  semantic builtins use the recorded requested spelling, which can
  distinguish `inc//dep.h` from `inc/dep.h`. A conflict note names the
  builtin that observed the spelling.
  `__has_include`, `__has_include_next`, and `__has_embed` compare their answers.
  `#embed` compares the bytes inserted. These checks include nested
  header units.

  The same module-file artifact supplies the same predefines. Across
  different predefines buffers, an initial macro is compared when the
  header consulted it. The check includes absent definitions, names made
  by token pasting, and definedness tests. A definedness test only compares
  whether the macro is defined. Predefines with other actions such as
  forced includes need a matching buffer. A conflict produces a fatal
  diagnostic at the import that encounters it in either order, with
  the earlier import and the input that differed (WP-4194). When a
  command-line header-unit PCM (`-fmodule-file=<h.pcm>`) overrides a
  named module's recorded header-unit input, the module's recorded
  predefines and consulted macros are not compared against it (WP-4406).
  `-fmodule-header` with an input that is not a header follows clang's
  driver (WP-1801): a source (`.cpp`, `-x c`, `-`, `.S`) has no
  precompile phase, so it is preprocessed, to `-o` or standard output,
  whatever `-c`, `-S`, `--precompile` or `-fsyntax-only` says; a module
  unit by its type (`.cppm`, `.ixx`, `-x c++-module`) is precompiled
  under `--precompile` or `-fclang-compat=19` and preprocessed otherwise;
  a `.i`/`.ii` or module file is an unused `'compiler'` input, a `.s` an
  `'assembler'` one and anything else a `'linker'` one. Consecutive
  inputs of one job kind run together, in order; `-o` with more than one
  output is `cannot specify -o when generating multiple output files`
  (also for header-unit `-x` inputs beside others; a lone one writes its
  module file to `-o`). The phase options such a job leaves unclaimed
  are `argument unused during compilation`, in command-line order: with
  a final phase before the backend (`-E`, `-M`, `-fsyntax-only`,
  `--precompile`, `-fmodule-header`) every `-c` and `-S` from clang 22,
  and at `-fclang-compat=19` every `-S` when `-c` is also given;
  `-fsyntax-only` when no input is a header checked by it; and
  `-fmodule-output[=<path>]` when no input is a header or module unit.
  As clang's `getFinalPhase`, `-E` beats `-fsyntax-only`, which beats
  `-c`, `-S` and `-emit-llvm`, wherever each is written. A module
  declaration in a header-unit build is clang's `'module' declaration
  found while building header unit`. Without a module file for the
  header, the header unit is built from its source, as in part A, where
  clang requires one (spec/pp.md deviation 11).
- `-fkiln-bmi-kind=1|2` (hidden, WP-985): the module file kind written,
  for tests and measurements (§11.11 "Fallback").

Part A's single invocation (`kiln++ -fmodule-file=m=m.cppm m.cppm
main.cpp`) is unchanged.

### 11.7 Harness: two-step mode

`cargo xtask test` (spec/harness.md) drives separate compilation for both
the compiler under test and the clang oracle:

- `module: <name>=<path>` is allowed for `run` tests. Each unit is
  compiled in listed order, with the earlier units' `-fmodule-file=` flags,
  to an object and a module file
  (`-c -fmodule-output=<scratch>/<name>.pcm -o <scratch>/<name>.o`;
  clang: `--precompile` then `-c` of the `.pcm`), the test file is
  compiled to an object against the module files, and all objects are
  linked. A non-inline function defined only in an interface therefore
  links exactly once or the test fails.
- `unit: <path>`: an implementation unit (or any other TU) compiled with
  the same module flags after the module units and linked (`run` only).
- `two-step`: kiln, too, gets module files in a compile-kind test (it is
  given sources otherwise, so the existing tests keep testing part A).

The oracle's module files and objects are `oracle-<name>.pcm`/`.o` in the
same scratch directory. A module unit the compiler under test rejects (or
crashes on) fails the test; one the oracle rejects makes it broken. The
GCC oracle is not run for tests with `module:` or `unit:` lines (GCC's
module flags differ).

### 11.8 Cost of a capsule import

Measured after the implementation landed (release profile, aarch64, one
session, so the ratios are like for like; the absolute numbers are lower
than §11.1's, taken on a busier host), for the `import std;` program of
§11.1 against libc++ 19's `std.cppm`:

| run | time | peak RSS | vs part A |
|---|---|---|---|
| part A, `-fsyntax-only` | 1.01 s | 84.8 MiB | |
| capsule import (`-fmodule-file=std=std.pcm`), `-fsyntax-only` | 1.02 s | 89.6 MiB | 1.06x |
| part A, `-c` | 1.15 s | 85.4 MiB | |
| capsule import, `-c` | 1.12 s | 89.5 MiB | 1.05x |
| `--precompile std.cppm` (writes the 8.9 MB `std.pcm`) | 1.07 s | 96.8 MiB | |
| `-c -x c++-module std.cppm -fmodule-output=std.pcm` | 1.16 s | 96.8 MiB | |

The import is within the 1.2x budget; the remaining 5 MiB is the include
log (9012 entries for `std.cppm`) and its replay maps. Time is part A's:
a capsule import is O(parse) (§11.1). The importer's object defines only
`main`; `std`'s object owns the rest, and the two link and run. The writer
holds a second copy of every text (the recorder's) until the file is
written, hence the precompile's extra 12 MiB.

A first reader that read the whole file into one buffer peaked at
98-101 MiB (1.18x): freeing that 8.9 MB buffer raised glibc's dynamic
mmap threshold to its size, so the parser's later large allocations came
from the heap and were never returned. With the threshold pinned
(`MALLOC_MMAP_THRESHOLD_=131072`) the same reader measured 86 MiB. The
streaming reader (§11.3) never allocates a whole-file buffer.

### 11.9 Dependency scanning and CMake (WP-982, WP-1148)

CMake 3.28+ identifies kiln as clang (it defines `__clang__`; the version
it computes, `CMAKE_CXX_COMPILER_VERSION`, follows `__clang_major__`, so 22
by default and 19 under `-fclang-compat=19`) with the GNU front-end
variant, and for clang 16+ builds `FILE_SET CXX_MODULES` targets (Ninja
generator) in three steps per source, as `Modules/Compiler/Clang-CXX.cmake`
and `Clang-FindBinUtils.cmake` of CMake 3.31 spell them:

1. scan: `${CMAKE_CXX_COMPILER_CLANG_SCAN_DEPS} -format=p1689 --
   <compiler> <flags> -x c++ <src> -c -o <obj> -resource-dir <dir> -MT
   <obj>.ddi -MD -MF <obj>.ddi.d > <obj>.ddi.tmp`, P1689r5 on stdout;
2. collate: `cmake -E cmake_ninja_dyndep --modmapfmt=clang`, which writes
   one module map per source;
3. compile: `<compiler> <flags> -MD -MT <obj> -MF <obj>.d @<obj>.modmap
   -o <obj> -c <src>`, the map holding `-x c++-module` and
   `-fmodule-output=<bmi>` for an interface or partition and one
   `-fmodule-file=<name>=<bmi>` per module the source needs, transitively.

CMake finds the scanner with `find_program` for
`clang-scan-deps-<major>.<minor>`, `clang-scan-deps-<major>`,
`clang-scan-deps<major>` and `clang-scan-deps`, looking first in the
compiler's resolved directory and its spelled directory, then on `PATH`.

**Decision: one binary, dispatching on `argv[0]`.** `kiln-scan-deps` is
not a second executable: like `kiln++`, it is a link to the one `kiln`
binary, whose driver (`kiln_driver::scan_deps`) runs the scanner when the
program name (stripping path and `.exe`) is `kiln-scan-deps`,
`[<triple>-]clang-scan-deps` or `[<triple>-]clang-scan-deps-<version>`. A
separate binary would duplicate the whole
front end (the scan is a run of kiln's own preprocessor, with its include
search, predefines and `-fclang-compat`, so the scan sees what the compile
sees) and double the install size; a link costs nothing and cannot drift
from the compiler it scans for. The install tree (`cargo xtask dist`,
spec/driver.md "Installation layout") and the dev tree (`kiln_driver`'s
build script, in the cargo profile directory) both hold `kiln-scan-deps`,
`clang-scan-deps-22`, `clang-scan-deps-19` (the name CMake looks for
under `-fclang-compat=19`, WP-1148) and `clang-scan-deps` beside
`kiln++`, so CMake's search finds kiln's scanner before any system
clang's with nothing set. To name it explicitly (a wrapper as
`CMAKE_CXX_COMPILER`, as the OSS harness's kiln-cxx), pass
`-DCMAKE_CXX_COMPILER_CLANG_SCAN_DEPS=<kiln prefix>/bin/kiln-scan-deps`.

**Flavour and `-fclang-compat`.** Under the program name
`[<triple>-]clang-scan-deps-19` (or `-19.<minor>`, with optional `.exe`)
the scanner behaves as clang-scan-deps 19 where 19 and 22 differ: the
failure header (`Error while scanning dependencies for <src>:`, unquoted,
in place of 22's `Diagnostics while scanning dependencies for '<src>':`)
and the `-format=experimental-full` shape below. Every other name behaves
as 22. In addition (WP-4729, `clang_compat_from_scanner_name`), any
versioned scanner alias `[<triple>-]clang-scan-deps-NN` with a supported
major `NN` supplies compat `NN` to entries with unversioned compilers
(`clang`, `clang++`, `c++`, `cc`, `kiln`, `kiln++`) when no explicit
`-fclang-compat=` flag is present, without overriding entries that name a
versioned clang compiler (e.g. `clang++-22`) or pass `-fclang-compat=`
explicitly; unsupported majors (e.g. `clang-scan-deps-20`) silently keep
the default (`22`).

The scanner behaves as clang-scan-deps 22 for the options CMake and
build tools pass (spec/driver.md "Dependency scanning"):

- The command after `--` (or each entry of `-compilation-database`) is
  parsed by kiln's driver; it must be one compile of one input (otherwise clang's `unable to handle compilation,
  expected exactly one compiler job in '<command>'`).
- `-format=p1689`: the P1689r5 document, byte for byte clang's: keys
  sorted, two-space indent, `revision` 0, `version` 1, one rule with
  `primary-output` (the `-o` value, else `<stem>.o`), `provides` (an
  importable unit: `logical-name` (`M` or `M:P`), `is-interface` (false
  only for an implementation partition), `source-path` as given) and
  `requires` (each imported module once, in source order: `import :p;`
  in `M` requires `M:p`, an implementation unit `module M;` requires
  `M`); an empty array is omitted. `-format=make` (the default) prints
  the make rule. `-o <file>` writes the output to a file.
- `-MT`/`-MD`/`-MF` in the command write the dependency file of the files
  the scan read (spec/driver.md "Dependency output"), only after a clean
  scan.
- The scan runs the full preprocessor in module-scan mode
  (`kiln_pp::ModuleOptions::scan`): module and import directives are
  recorded instead of performed (no module file is read), and `#error`
  and `#warning` are skipped, as clang-scan-deps's source minimizer drops
  them; everything else (`#include`, conditionals, macros, `__has_include`)
  is evaluated, so a scan sees exactly the imports the compile will.
- A failed scan (a missing input, an unterminated conditional, an
  argument error) prints `Diagnostics while scanning dependencies for
  '<src>':` and the diagnostics (no caret snippet, no error count) to
  stderr, the empty document `{"revision": 0, "rules": [], "version": 1}`
  to stdout, writes no dependency file and exits 1.
- `import "h";` / `import <h>;` (a header unit, WP-1744) is built from
  the header's source during the scan, as at a compile: its macros decide
  the conditionals that follow, and its files are dependencies (`-format=
  make`, `-MF`). It is not a `requires` entry, as in clang-scan-deps 22
  given the header units' module files; a header-unit build
  (`-fmodule-header`) provides no named module.
- No `--` and no `-compilation-database`, or both, is clang's `The
  compilation command line must be provided either via
  '-compilation-database' or after '--'.` (exit 1); an unknown `-format`
  value is `<prog>: for the --format option: Cannot find option named
  '<v>'`.
- `-compilation-database <file>` (WP-1148) scans every entry of a JSON
  compilation database, as clang-scan-deps 19 and 22 do. Each entry is
  an object with `directory`, `file` and either `arguments` (a list,
  which wins when both are present) or `command` (one string, split as a
  POSIX shell does: quotes, backslash escapes, no expansion), and
  optionally `output`; a missing key is checked in the order `file`,
  `command`/`arguments`, `directory`, and an unknown key is an error,
  with clang's wording (`Error while opening JSON database: <reason>` on
  stderr, exit 1, nothing on stdout: `Expected array.`, `Expected
  object.`, `Missing key: "file".`, `Missing key: "command" or
  "arguments".`, `Missing key: "directory".`, `Expected sequence as
  value.`, `Expected string as value.`, `Unknown key: ""<k>""`, or the
  open error). Trailing commas are accepted, a scalar is taken by its
  text and a repeated key keeps its first value, as LLVM's YAML-based
  JSON reader does; `[]` is a clean empty scan. Each entry is scanned
  in its `directory` (relative to the scanner's working directory),
  which is restored before the output is written. The outputs, in
  entry order: `make` concatenates one rule per entry, its files
  spelled as the directory joined with the path (so `./p.cppm` for
  `"directory": "."`); `p1689` is one document whose rules are sorted
  (stably) by `primary-output` (the entry's `output`, else empty), each
  `source-path` is the entry's `file`, and a `requires` of a module
  another rule provides gets that rule's `source-path`;
  `experimental-full` is one translation unit per entry. A failed entry
  prints its diagnostics under the header, is left out of the output
  (an empty `commands` in `experimental-full`), and makes the exit
  status 1; the other entries are still scanned.
- `-format=experimental-full` (WP-1148) is clang's build-system JSON:
  `{"modules": [], "translation-units": [...]}` with one element per
  input, each `{"commands": [{...}]}` holding `clang-context-hash`,
  `clang-module-deps` (always `[]`: kiln scans no Clang module maps),
  `command-line` (the compile's arguments after the program name),
  `executable` (the program, resolved on `PATH` when it has no `/`),
  `file-deps` (every file the scan read, absolute: relative ones joined
  to `<cwd>/.` after `--`, as clang spells them, or to the entry's
  directory), and `input-file` (as given); for clang 22 also
  `named-module` (the unit's module, `M` or `M:P`, for an interface or
  any partition) and `named-module-deps` (the imports, as in `requires`;
  omitted when empty). The 22 flavour prints the keys in that streaming
  order, `named-module` and `named-module-deps` before
  `clang-module-deps`, with no newline at the end; the 19 flavour sorts
  the keys, has no named-module fields and ends with a newline. Both use
  LLVM's two-space JSON layout. `clang-context-hash` is kiln's: the
  FNV-1a 64-bit hash of the kiln version, the GCC installation when the
  compile's program chose it (spec/driver.md "GCC installation",
  WP-5681), and the compile's arguments (a response file's words in its
  place) without its inputs, `-o`, the
  dependency-file options and their values, and the options of GCC's that
  were ignored (spec/driver.md "Options of a GCC driver's command",
  WP-6144), printed in uppercase base 36,
  so two compiles that would build the same module agree.

Deviations: the `-format=make` output names files as kiln's `-M` does
(`hdr.h`) where clang-scan-deps normalises them (`./hdr.h`); a
header-unit import scans without the header unit's module file (clang
fails with "header file ... is not known to be a header unit" unless the
compile line names one); the one-job message is kiln's (clang's quotes
its own expanded command); system headers in the dependency file
are spelled with kiln's toolchain paths. With `-compilation-database`:
a JSON syntax error is reported as `Error while opening JSON database:
<file>:<line>:<col>: error: <what>` (clang's text is its YAML parser's);
an entry whose directory does not exist fails with `error: cannot change
to directory '<dir>': <reason>` under the header (clang scans through a
virtual working directory and reports the missing input instead); the
make rules come in entry order (clang's come in completion order, the
same only with `-j 1`); and each module or import is listed once, where
clang repeats a duplicated `import M;` (kiln's preprocessor records an
import once, `kiln_pp::modules`). In `experimental-full`, `command-line`
is the compile as given, where clang prints its own expanded `-cc1`
line, and an interface unit is one command, where clang 19 prints two (a
`-cc1` that builds the module file, then the object compile).

Every flag CMake 3.31 puts on these lines was already kiln's (WP-917,
WP-799): `-x c++` / `-x c++-module`, `-fmodule-output=`,
`-fmodule-file=<name>=<bmi>`, the `@<file>.modmap` response file,
`-MD`/`-MT`/`-MF`, `-resource-dir`, `-std=gnu++20`, and at link
`-Xlinker --dependency-file=`. `-fmodules-reduced-bmi` (clang 18+; CMake
3.31 does not pass it, other build systems do) is accepted and ignored:
kiln's module file has one form, the source capsule (§11.1), which is
already as small as a reduced BMI gets.

The end-to-end check is `scripts/oss/selftest.sh` `cmake_modules`: an
interface, an interface partition, an implementation unit and a consumer
built through `FILE_SET CXX_MODULES` with Ninja and `kiln++` as the
compiler; the program runs, the scanner CMake found must be kiln's link,
and touching the interface recompiles it, the implementation unit and the
consumer but not the partition. `import std;` through CMake
(`CXX_MODULE_STD`) is §11.12.

Real builds go through the OSS harness (WP-1148, spec/harness.md): a
`modules = true` row of `scripts/oss/projects.toml` is generated for
Ninja and given `-DCMAKE_CXX_COMPILER_CLANG_SCAN_DEPS=` (kiln-scan-deps
beside the kiln++ under test, or clang-scan-deps-19 for the clang 19
control), with `-DCMAKE_CXX_FLAGS=-stdlib=libc++` under `--stdlib
libc++` because the scanner is run directly, not through kiln-cxx.
`fmt_module` builds {fmt} 12.1.0 as the named module `fmt` with an
importer, and `cmake_modules` builds the fixture above (with `import
std;` under libc++); their results are docs/status/oss/fmt_module.md and
docs/status/oss/cmake_modules.md.

### 11.10 Step 2 (follow-up work packages)

- **`import std;` module file.** Landed as §11.12 (WP-984).
- **Header units as files.** Landed in §11.6 (WP-1744).
- **Serialised-AST format (kind 2).** Designed in §11.11 "Kind 2: the
  serialised-AST module file (WP-985)". Part 1 (WP-985) carries the
  unit's self-contained constant results beside the capsule, so an
  importer does not run the Oven again for them. Part 2 is the
  declaration, type and expression image that replaces the replay (a
  reader that appends a unit's declarations with fresh `DeclId`s and its
  `UnitInfo`, with ODR merging in place of §6 dedup; lookup does not
  change, §1), and with it carried pointer, reflection and
  instantiation results (§11.11 "Part 2").

### 11.11 Kind 2: the serialised-AST module file (WP-985)

Kind 2 is the module file that lets an importer skip work the interface
unit already did. A full AST image (option (b) of §11.1) needs a
serialiser for every declaration, type, expression, statement, template
and evaluator object, and a reader that remaps every id. That is several
work packages. **Part 1 (WP-985) is a clean cut**: a kind-2 file is the
kind-1 capsule plus *sections*, and the one section it defines carries the
unit's self-contained constant-evaluation results. The importer still
replays the capsule (§11.2), so every declaration, lookup and diagnostic
is exactly part A's. It no longer runs the Oven for an evaluation whose
result the file carries. That is the work kiln most wants to avoid
repeating, and the constexpr report shows when it is avoided. Part 2
replaces the replay with the image designed below, behind the same
section framing. Its item 1 (WP-1046) is done: the section also carries
results of evaluations inside template instantiations (see
"Instantiation keys").

#### Inventory

What an image must hold, the id it is keyed by, and where it stands:

| state | id / owner | part 1 | part 2 |
|---|---|---|---|
| declarations, redeclaration groups, `UnitInfo` (owner, attachment, visibility) | `DeclId`, `RedeclId`; `Ast`, `Ast::modules` | replayed | image, appended (see "Identity") |
| types | `QualType` into the type context | replayed; a carried value's type is its expression's | type table, re-interned |
| expressions, statements, attributes, lists | `ExprId`, `StmtId`, `AttrId`, `ListId` | replayed | bodies the importer can use (inline, constexpr, templates), per declaration |
| template specializations and implicit instantiations | sema's instantiation tables | replayed | carried, merged by (template, arguments) |
| constant values | `ConstValueId` in the `ConstStore` | **carried**: integers, enumerators, `bool`, floating point, null pointers; pointers, references and pointers to members by the entities they name, reflections, and aggregates holding any of these (WP-1047); pointers to string literals, lifetime-extended temporaries and labels, and reflections of alias template specializations (non-type arguments as converted values, WP-1168), data member specifications and annotations (WP-1160); not an annotation `define_aggregate` made | the same encoding, its entities remapped; the values part 1 leaves out |
| Oven state (frozen heap objects, memo tables) | the Oven | not carried | frozen objects as constant values; memo tables stay per TU |
| silent-failure marks (`DeclArena::subst_failed`, spec/ast.md §4.1, WP-3281) | `DeclId` | not carried | not carried: an image refuses invalid declarations and holds no implicit specialization; the importer re-forms specializations, and a formation that fails silently marks its own (no image field, no version bump) |
| source positions | `FileId`, `Loc` | keys only (see "Identity") | location table over the capsule's file table |
| identifiers | `Symbol` (`kiln_source::Interner`) | replayed | string table, re-interned |
| macros, include state, pragmas | `kiln_pp` | replayed (the capsule) | replayed: a named module exports no macros (§3), and the capsule stays the source of truth for diagnostics |
| lookup tables, scopes | sema | rebuilt by the replay | rebuilt from the appended declarations (§1: lookup does not change) |

#### Identity and remapping

Part 1 needs no id remapping. A carried result is keyed by *where* the
evaluation happens, which the replay reproduces exactly:

- `kind`: one byte, the `EvalKind` (static assertion, initializer,
  template argument, immediate invocation, `if constexpr`, constraint,
  other) with bit 4 = the enum range check and bit 5 = "evaluates an
  object's initializer". These are the context fields that change a
  result. A consteval block (it can inject declarations) and a `plain`
  evaluation are never carried.
- two positions, the construct's (`EvalContext::loc`) and the evaluated
  expression's first token, each as (path index, offset) of its expansion
  location and then of its spelling location. Paths are the source
  manager's names, stored once in the section's path table. A file named
  `<...>` (the `<built-in>` buffer, scratch buffers) or with no name
  gives no key: the replay does not reproduce its offsets.

The value's type is not stored. It is the canonical, unqualified type of
the evaluated expression; the writer checks that it is, and the reader
takes it from its own replayed copy of the expression. The one exception
is a reference's value (a reference variable's initializer, a reference
template argument), whose type is the reference type while the
expression's is the referee: it is written `typed`, with the reference
type, and both sides check that its referee is the expression's type. Outside any instantiation the two positions are the whole key
(instantiation index 0), and a result is used only while the importer
reads the unit the file holds (`module_current_unit` is that unit's), so
the same header text read by the importer itself never matches. Inside
an instantiation the positions are within the pattern, shared by every
instantiation of it, so the key also names the instantiation (see
"Instantiation keys"). Such a result is used whenever the importer makes
that evaluation in that instantiation, first from the table of the unit
being read and then from any other: a unit's pending instantiations
(function bodies used outside a constant context, [temp.point]/7) run at
the importer's end of TU, after the replay. That the importer's
instantiation gives the same result as the writer's is [temp.point]/7's
rule, whose violation is ill-formed, no diagnostic required.

#### Instantiation keys (Part 2 item 1, WP-1046)

An evaluation made while an instantiation is in progress is keyed by
the innermost instantiation frame (spec/ast.md §8.4, `InstFrame`),
written as a byte string that names no `DeclId`, so the
producing compile and the importer's replay build the same bytes for
the same specialization and compare them as they are:

- **Entity frames** (class, member class, member function, function
  specialization, static data member, variable template and its
  initializer, enumeration, default member initializer, default function
  argument, exception specification, lambda): the frame's entity.
  - `S` template, canonical arguments: a specialization (a class,
    function or variable template's).
  - `M` context, pattern: a member of a specialization instantiated
    from member `pattern`; `P` context, pattern: any other declaration
    instantiated from a pattern (a local class, a closure type, a
    local variable).
  - `D` kind, name kind, name (identifier bytes or operator code),
    position: a declaration that was not instantiated, inside nothing
    that was (a template, the namespace scope). Its position is the
    replay-stable (path index, offset) pair of "Identity". Implicit
    declarations have no `D` key, and a top-level key is never `D`.
  - `U`: the translation unit itself (the global namespace, as a
    reflection or a `D` key's context).
- **Substitution frames** that record their arguments (concept check,
  constraint check, deduced, explicit and prior argument substitution,
  default template argument): `F`, a one-byte frame code, the template,
  the entity (the template or the parameter), the canonical arguments.
  Only a template whose parameters are its outermost level (depth 0) is
  keyed; then the arguments are all the substitution uses.
- **Arguments**: a count, then per argument `T` type, `V` type and value
  (part 1's value encoding, extended by WP-1047 to the values that
  name entities, see "Encoding": a pointer or reference argument is its
  object's entity plus its byte offset, a reflection argument its
  reflectee's entity, type or value, so `X<&g>` and `Wrap<^^S>` merge),
  `N` template (an entity), `K` pack (an argument list). A value naming
  something without a key (a string literal, an unkeyed entity) gives
  the argument list no key.
- **Types** structurally: the canonical type's cv byte, then a tag and
  its operands (builtin, `_BitInt`, pointer, references, member pointer,
  arrays, function with parameters, flags and a `noexcept` bit, record
  and enumeration as entities, `_Complex`, `_Atomic`, vectors). A
  dependent or other type gives no key.
- Keys nest at most 48 levels and 16 KiB; deeper or longer keys are not
  formed.

The frames this leaves out are not keyed, and their evaluations stay
uncarried: alias template substitution and default-argument checking
(they record no arguments), and the other substitution frames
(constraint substitution, partial specialization deduction).

The writer interns each distinct key once and caches the key per frame
(entity, template, arguments), so a frame's key is built once however
many evaluations it makes. The reader does the same per table, and an
unknown key costs one hash lookup per frame. The evaluation's two
positions stay part of the key: within one instantiation they tell its
evaluations apart.

Part 2's remapping, one table per id space, built as the image loads:

- `DeclId`: the file numbers the unit's declarations 0..n. The reader
  appends them, so local index i becomes `base + i`. A reference to
  another unit's declaration is (module key, local index), resolved
  through that module's load; a reference to a global-module-fragment or
  header entity is an ODR key (enclosing context's key, name, kind,
  signature), resolved by lookup.
- `QualType`: a type table in dependency order. Each entry is the type's
  structure with remapped operands, re-interned through the type context,
  so the importer's canonical types stay canonical. cv bits stay on the
  `QualType`.
- `ExprId` / `StmtId`: appended with a base offset, written only for
  bodies an importer can use, and loaded per declaration.
- `FileId` / `Loc`: (file index, offset) into the capsule's file table.
  Files load through `load_regular_file_expecting` as today (§11.2), and
  macro expansions are rebuilt from recorded expansion records only when
  a diagnostic needs them.
- `Symbol`: a string table, interned once per load.
- Constant values: part 1's encoding plus pointer (remapped base
  declaration and path), member pointer and reflection (remapped entity).

**§6 dedup becomes ODR merging.** Today an importer's and a unit's
copies of a GMF entity are merged because both come from the same
`FileId` and offset (§6, "Merging by entity"). With an image there is no
second parse to compare against. A GMF declaration in the file merges
into the importer's redeclaration group with the same ODR key; two
definitions are compared by a structural hash and, if they differ, give
clang's "different definitions in different modules" error. Implicit
instantiations merge the same way, keyed by (template, remapped
arguments), and keep the first result. This is also how a carried
instantiation's result reaches an importer that instantiates the same
specialization.

#### Encoding

All in safe Rust in existing crates (no new crate, no new dependency).
`kiln_pp::bmi` frames sections (§11.3: a count, then strictly increasing
tags, each with its length) as opaque bytes. Their contents belong to the
crate that reads them: the carried constants are `kiln_sema::bmi_ast`.
Section 1, little-endian:

```
marker   u32 0xffffffff, then u32 version (4)
paths    u32 count, then each path (u32 length, UTF-8)
insts    u32 count, then each instantiation key (u32 length, bytes,
         see "Instantiation keys"), numbered from 1 in first-use order
entries  u32 count (at least 1), then each entry:
  inst   u32     (0: outside any instantiation; else an index into insts)
  kind   u8      (see "Identity"; low nibble 0..6, bits 6-7 zero)
  at     4 x u32 (expansion path index, offset, spelling path index, offset)
  expr   4 x u32 (the same, for the expression's first token)
  value  u8 tag, then
         0 integer:   u8 signed, u32 width (1..=2^24-1), ceil(width/64) x u64 words
         1 bool:      u8 0|1
         2 float:     u8 kind (FloatKind), u128 bits (no bits above the kind's width)
         3 null pointer
         4 aggregate: bytes (u32 length), u32 padding count, then
                      (u32 start, u32 length) ranges, sorted, non-empty,
                      not adjacent, within the bytes
         the values naming entities (version 3, WP-1047); `var` is an
         unsigned LEB128 varint (at most 10 bytes), `ty` a type and `ent`
         an entity as in "Instantiation keys":
         5 member null:    u8 NullKind (a null pointer to member)
         6 pointer:        u8 flags (bit 0 past the end, bit 1 designated,
                           bit 2 (version 5, WP-2200) union path),
                           u8 base, then
                             0 declaration (a variable): ent
                             1 function: ent
                             2 typeid object: ty
                             3 template parameter object: ty, value
                             4 constant object: ty, value
                             (version 4, WP-1160:)
                             5 string literal: at (its expression's
                               position, as an entry's `at`)
                             6 lifetime-extended temporary: ent the
                               extending declaration, var its mangling
                               index, ty the temporary's type, u8 0|1,
                               then if 1: ty, value (its value)
                             7 label: ent the label, at (the
                               `&&label` expression's position)
                           var byte offset, [ty designated subobject],
                           [var count (at least 1), count x ent: the
                           union path's members, outermost first
                           (spec/ast.md §9.1 "Union paths")]
         7 member pointer: u8 flags (bit 0 function, bit 1 derived),
                           ent member, var count, count x ent path
         8 reflection:     u8 reflectee tag (`Reflectee::tag`), then
                             type: u8 0 then ty, or 1 then ent (an alias),
                               or (version 4) 2 then ent (an alias
                               template), args (as in a key), ty (the
                               aliased type): an alias template
                               specialization
                             declaration, namespace, namespace alias,
                             template: ent
                             null: nothing
                             value, object: ty, value
                             base, parameter: ent, var index
                             (version 4, WP-1160:)
                             data member specification: ty, u8 flags
                               (bit 0 name, 1 alignment, 2 bit width,
                               3 no_unique_address), [name: bytes
                               (u32 length, an identifier)], [u32
                               alignment], [u32 width], var count,
                               count x reflectee (its annotations)
                             annotation: u8 0 (of the entity) or 1 then
                               var base index (of that base specifier),
                               ent the entity (the class, for a base),
                               at (the annotation's position), var
                               ordinal among that list's annotations at
                               that position
         9 aggregate+:     bytes (u32 length), var padding count, then
                           (var start, var length); var reloc count, then
                           (var at, ty, value); var union count, then
                           (var at, ent active member)
        10 typed:          ty (a reference type), then the value
        11 aligned reflection (version 6, WP-4171; extended in version 7,
                           WP-4401/WP-4402): u32 encoded reflection alignment
                           (`ReflAlign`: plain power-of-two top-level bytes or
                           bit-31 tagged 6-level indirection shift register),
                           then a type (0), data member specification (9,
                           version 7), or scalar value (6) of type info, as in
                           tag 8
```

A value part 1 could carry keeps part 1's bytes (tags 0-4), also inside
an aggregate+ or a key. Tags 5–10 appear from version 3, the
pointer bases 5–7 and reflection forms marked version 4 from version 4,
and pointer flag bit 2 from version 5. Tag 11 carries the layout of an
evaluated reflection from version 6, and from version 7 also accepts
data member specification reflectees (tag 9) and packed multi-level
pointer/reference alignments (`ReflAlign`). Entity keys retain tag 8
because typedef alignment does not change the reflection's identity.
Values nest at most 48 levels, like keys (an entry's value has no length cap).

- **Versioned.** Version 1 (WP-985) had no marker, version or
  instantiation table, and no `inst` field; its first word is the path
  count, never `0xffffffff`. The reader reads version 1 as written (every
  entry at index 0) and accepts versions 1 through 38. Version 2 (WP-1046)
  is version 3 without tags 5–10 and the `U` entity. Version 3 (WP-1047)
  omits the forms marked version 4 above. Version 4 omits pointer flag
  bit 2, version 5 omits tag 11, and version 6 omits tag-11 data member
  specifications and bit-31 tagged `ReflAlign` words. Version 8 marks
  results produced with the substituted NTTP type check for partial matching
  (WP-4563). Version 9 also requires the check for deduced array bounds
  (WP-4562). Version 10 also requires lexical namespace lookup for
  block-scope using-directives (WP-4655). Version 12 also requires the
  unqualified lookup at the `= default` for a template's defaulted
  comparison (WP-5557, spec/sema-class.md §4.12). Version 17 also requires a
  source-location builtin in a macro invocation to have the position of
  the invocation's last token (WP-5556, spec/ast.md §5.8 "Position").
  Version 28 tells `T{y}` with a prvalue `y` of the class from `y` in the
  written expressions of an instantiation key (WP-6087, spec/ast.md §21.2).
  Version 30 also requires the bound of the later definition for a static
  data member template declared as an array of unknown bound and used before
  that definition (WP-5674).
  Version 31 also requires the lookup of a member access's qualifier in the
  object's class at the instantiation (WP-5792, spec/sema-templates.md).
  Version 32 also requires the layouts of arrays, atomic types and
  enumerations completed after their first use, and the alignment of an
  array of unknown bound (WP-5906, spec/oven.md).
  Version 33 also requires that a name of an enumeration in its own list means
  the instantiated enumeration (WP-5944, spec/sema-templates.md).
  Version 34 also requires the size of an array of enumerations written before
  the enumeration was aligned, in `offsetof` (WP-6345, spec/sema.md §4.2).
  Version 35 also requires a variable's initializer to be decided at its
  declaration, and arithmetic on addresses in an array of unknown bound to
  fold (WP-5584): an older file can hold the other value of a
  `__builtin_constant_p` and of what depends on it.
  Version 37 also requires a friend declaration to redeclare the function an
  earlier block-scope declaration declared, whose `nothrow` a `noexcept` of a
  call through the friend reads (WP-5751, spec/sema.md, block-scope `extern`
  declarations).
  Version 38 also requires the reference check for zero-length arrays
  inside an array of unknown bound (WP-6481, spec/oven.md). An older
  section can carry a value that depends on a different overload.
  Capsule replay validates earlier sections and recomputes their constants
  from source. Only carried keys are written.
  Instantiation keys that no kept entry uses are dropped and the rest
  renumbered.
- **Deterministic.** Paths are in first-use order and entries in
  first-evaluation order (no hash-map iteration), so the same inputs give
  the same bytes, and the driver test checks this.
- **Hardened reader.** `bmi_ast::decode` checks every count against the
  bytes left before sizing anything by it, validates UTF-8, flags,
  widths, words (`IntBits::from_words`: no bits above the width),
  float bits, padding ranges, path indices, duplicate keys and trailing
  bytes. Each instantiation key is parsed in full against the grammar of
  "Instantiation keys" (tags, nesting depth, path indices, values),
  duplicate keys and out-of-range `inst` indices are rejected, and so is
  every value of tags 5-10 (tags, flags, varints over 10 bytes or
  64 bits, offsets and counts beyond `u32`, entities, types). An entity
  in a value resolves to the importer's own declaration: a `D` entity
  by its kind and position (among the first, non-implicit declarations;
  two at one position resolve to neither), an `S` among its template's
  specializations, an `M`/`P` through the specialization's members.
  Every resolved declaration is checked by writing its key again and
  comparing the bytes, so a value names exactly the writer's entity or
  is not used (`bmi_ast/value.rs`). The version-4 forms resolve the same
  way (WP-1160): a string literal or label address to the importer's
  own `StringLiteral` or `&&label` expression at the position (two at
  one position resolve to neither; a label must be the label the value
  names), a temporary to the importer's lifetime-extended temporary of
  that extending declaration and mangling index whose type is the
  written one, an annotation to the ordinal-th of the entity's (or base
  specifier's) annotations at that position, unless the entity's
  annotations are still to be instantiated; a data member specification
  is checked as `data_member_spec` checks its options (an identifier,
  a power-of-two alignment, a name or a width, not both alignment and
  width, nor width and `no_unique_address`, no name on a zero width;
  annotations that are values or objects) and interned in the Oven. Any failure is a `SectionError`, turned into §11.4's
  `fatal error: module file 'x.pcm' is corrupt: carried constants:
  <reason>`. The framing errors (`a kind-2 file without sections`,
  `unknown section`, `sections out of order`) are `BmiError`s with the
  same diagnostic. A decoded value that does not fit its expression's
  type (width, signedness, float kind, `bool`, pointer type, aggregate
  size), or that the constant store rejects as non-canonical, is not
  used: the evaluation runs. The whole file is still covered by the
  checksum (§11.3), so a damaged section is only seen when the checksum
  was recomputed. Nothing panics on file contents (the fuzz tests below).

#### Laziness, measured

Part 1 decodes the section eagerly, once per imported unit, when the
replay enters the unit, into one hash map. Laziness does not pay off
here: the replay makes every evaluation the table can answer, in order.
For libc++ 19's `std` the section is 139,200 bytes (1.5% of the file,
2900 entries, 48 bytes each). Its decoding cost is below the measurement
noise: with kind-1 and kind-2 imports interleaved, kind 2 is never slower
(`-c` median of 5 runs, 1.43 s against 1.46 s), and its peak memory is
the same within 1 MiB. Part 2 must be lazy: an offset table per
declaration, with bodies, specializations and constant values loaded on
first use. Its target is clang's import cost (0.23 s, measured below),
and it is measured the same way.

#### Constant state keyed by the fingerprint

A carried result is valid only for the compile that produced it. The
section travels inside the module file, whose fingerprint (§11.4) and
kiln version are checked before any section is read. So a result is used
only under the same `-std=`, target, exceptions, RTTI, `char`
signedness, `char8_t`, sized deallocation, freestanding, reflection
flags, `-fclang-compat=` and kiln build. Named capsule replay uses the
writer's predefines and file texts (§11.2). Header units resolve
dependencies in the enclosing unit's context. Their carried results
apply only with the preprocessing digest (format 3, WP-4188) and verification of
the other inputs described in §11.6. The kiln version
check covers the Oven. A kiln that evaluates differently is a different
version. Two inputs outside the fingerprint remain part of a reused
result, as with clang's evaluated BMI values:

- the evaluation limits (`-fconstexpr-steps=`, `-fconstexpr-depth=`): a
  result the writer computed is used even if the importer's limit is
  lower;
- `__DATE__` / `__TIME__`: a reused value derived from them keeps the
  writer's result. A value recomputed during header-unit replay uses
  the spellings provided by that replay.

#### What is carried (the writer)

The driver turns recording on only for a compile that writes a module
file and does not force kind 1. Sema then records every evaluation
`eval_const` makes while it reads the main unit (`module_current_unit()
== 0`), and keeps a result only if all of these hold:

- no template instantiation is in progress, or the innermost one has an
  instantiation key (see "Instantiation keys");
- a key exists (see "Identity");
- the evaluation is pure: it added no declaration, expression or
  statement and emitted no error or warning (a carried result would
  silence a diagnostic the importer must give, and an evaluation that
  instantiated a template must still instantiate it);
- it succeeded, its value's type is its expression's (or it is a
  reference's value, see "Identity"), and every entity, type and value it
  names has a key (see "Encoding", and "Identity of the WP-1160 values"
  below for the ones that have none);
- no other evaluation with the same key gave a different result (the
  same evaluation made again, a constraint checked twice, keeps its
  result).

The rest are evaluated again by the importer, as in kind 1.

#### Identity of the WP-1160 values

Each carried value must be the object or entity the importer's replay
would have produced, so a pointer compares equal to the importer's own
pointer to the same object and a reflection to its own reflection of the
same entity:

- **String literal.** The replay creates the literal's object from the
  literal's expression; the value names that expression by position, and
  the importer's own expression there is the replay's ([lex.string]/9
  lets two evaluations of one literal give one object; kiln always does).
  A non-dependent literal in a template body is one expression every
  specialization shares (substitution keeps it), so `name<int>()` and
  `name<long>()` both carry. Two literal expressions at one position (a
  template expression formed again by an instantiation) resolve to
  neither, and the importer evaluates. `__func__` and the other
  predefined names are carried as the string literal they denote.
- **Lifetime-extended temporary.** The replay makes the temporary when it
  analyses the extending declaration, numbered by its mangling index; the
  value names it by both ([class.temporary]/6), so the importer's pointer
  is to its own temporary (the one its IR emits). The temporary's value
  travels with it and is given to the importer's temporary if it has none
  yet, as the replay's evaluation would; one that has a different value
  is not used. A temporary that is not lifetime-extended cannot be a
  constant's result ([expr.const]), so there is nothing to carry.
- **Label.** The value names the label and the `&&label` expression's
  position; the importer's own expression there must name the same
  label.
- **Alias template specialization.** `^^Ptr<int>` keeps the alias
  specialization with its canonical arguments and aliased type
  (`Ast::reflection_type`), and the type store interns it, so the
  importer's rebuilt type is its own `^^Ptr<int>`. A non-type argument is
  its converted value there (sema-templates.md §4.10, WP-1168), so
  `^^Arr<char, 1 + 2>` is carried and equals the importer's
  `^^Arr<char, 3>`
  (`tests/conformance/module.interface/carried-alias-value-arg-run.cpp`). A specialization whose list still is not canonical
  falls back (`a reflection of an alias template specialization with no
  key`).
- **Data member specification.** The Oven interns specifications by
  their contents ([meta.reflection.define.aggregate]: two calls with
  equal arguments give one reflection), so the importer interning the
  same contents gets the reflection its own `data_member_spec` call
  gives. One whose type or annotation values have no key falls back.
- **Annotation.** An annotation is a property of its entity
  ([dcl.attr.annotation]); the value names the entity, its position and
  its ordinal among the entity's annotations at that position (a macro
  argument expanded twice puts two at one position), so it is the
  importer's own annotation.
  One `define_aggregate` made has no position (`an annotation reflection
  made by define_aggregate`), and one whose entity has no key or whose
  position is outside the replayed source falls back too.

#### Fallback

The default writes kind 2 when at least one result is carried, and kind 1
otherwise. The hidden `-fkiln-bmi-kind=1` always writes kind 1, and `=2`
is the default. The choice is never a warning. Under `-v` the driver
prints one of:

```
note: wrote module file 'm.pcm' as kind 2, carrying N constant results[, M inside template instantiations][ (first not carried: <reason>)]
note: wrote module file 'm.pcm' as kind 1: no constant result to carry (first not carried: <reason>)
note: wrote module file 'm.pcm' as kind 1, as -fkiln-bmi-kind=1 requests
```

The `<reason>` is the first evaluation that was not carried, one of: `an
evaluation in a substitution that is not an instantiation` (a frame
"Instantiation keys" leaves out), `an instantiation whose arguments have
no key`, `a consteval block`, `an
evaluation at a position a replay does not reproduce`, `an evaluation that
changed the AST`, `an evaluation that emitted a diagnostic`, `an
evaluation that failed`, `a value whose type is not its expression's`, `a
pointer or reference value whose object has no key`, `a pointer-to-member
value whose member has no key`, `a reflection value with no key`, `an
aggregate holding a value with no key`, `a reference value` (a reference's
value naming something without a key), `two evaluations at one
position`, and (WP-1160) `a pointer to a string literal outside the
replayed source`, `a pointer to a temporary whose declaration has no
key`, `a label address whose label has no key`, `a reflection of an
alias template specialization with no key`, `a data member
specification with a value that has no key`, `an annotation reflection
made by define_aggregate`, `an annotation reflection whose entity has no
key`, `an annotation reflection outside the replayed source`. The reason
is printed whenever any evaluation was not carried, also beside a kind-2
count (WP-1160; before, only when nothing was carried). When every
evaluation was carried, or the unit made none, the parenthesis is left
out. The reader accepts both kinds, so
mixing them in one build is fine.

On libc++ 19's `std.cppm`, part 1 carried 2900 results, and part 2
item 1 carries 8774, 5744 of them inside template instantiations
(WP-1047 adds one: the file grows by 167 bytes, from
9,840,072 to 9,840,239) (most
of the rest in alias template substitution and default-argument checking
frames, which record no arguments). Before part 2, of the evaluations
that were not carried, 10142 happened inside a template instantiation, 141
are two evaluations at one position, 74 failed, 23
are at positions a replay does not reproduce, 13 have a value whose type
is not its expression's, 6 are aggregates holding a pointer, and one
changed the AST. libc++ 22 gives the same mix (2961 carried, 9637 inside
instantiations). Of the 28 interface-unit builds in the 16 `module:` tests, 3 are kind 2
(`gmi_inner`, `gmi_outer`, and `two-step-visibility`'s `m`). The other 25
make no constant evaluation at all and are kind 1.

#### Measurements

Harness profile, aarch64, one session, `/usr/bin/time -v` (wall time and
peak RSS, median of 3; kind-1/kind-2 `-c` imports median of 5,
interleaved). Workloads: the `import std;` program of §11.1 against
libc++ 19's `std.cppm`, and a synthetic constexpr-heavy interface (eight
`constexpr long` initializers of 500,000 loop iterations each and a
512-entry prime table as a `constexpr` aggregate, with a
`static_assert`) whose importer reads them in a `static_assert` and
`main`.

| run | `import std;` (libc++ 19) | constexpr-heavy module |
|---|---|---|
| kiln `--precompile`, kind 1 | 1.05 s, 97.7 MiB, 8,990,697 B | 0.25 s, 10.8 MiB, 23,384 B |
| kiln `--precompile`, kind 2 | 1.06 s, 99.5 MiB, 9,129,897 B | 0.25 s, 10.7 MiB, 25,966 B |
| kiln import, kind 1, `-fsyntax-only` | 1.12 s, 95.9 MiB | 0.25 s, 10.5 MiB |
| kiln import, kind 2, `-fsyntax-only` | 1.09 s, 95.6 MiB | **0.02 s**, 10.3 MiB |
| kiln import, kind 1, `-c` | 1.46 s, 96.1 MiB | 0.27 s, 60.6 MiB |
| kiln import, kind 2, `-c` | 1.43 s, 97.0 MiB | **0.05 s**, 60.6 MiB |
| kiln part A (`-fmodule-file=std=std.cppm`), `-fsyntax-only` | 1.13 s, 91.1 MiB | |
| clang 19 `--precompile` | 1.55 s, 261.7 MiB, 31,255,932 B | 4.80 s, 85.3 MiB |
| clang 19 import, `-fsyntax-only` | 0.23 s, 141.1 MiB | 0.06 s, 84.6 MiB |
| clang 19 import, `-c` | 0.46 s, 158.9 MiB | |
| clang 22 `--precompile` (libc++ 19 headers) | 1.71 s, 294.8 MiB, 32,373,840 B | 4.67 s, 88.0 MiB |
| clang 22 import, `-fsyntax-only` | 0.40 s, 169.3 MiB | 0.06 s, 86.5 MiB |
| clang 22 import, `-c` | 0.56 s, 184.9 MiB | |

The constant state carried, from the importer's `-fconstexpr-report=`:

- constexpr-heavy module: kind 1 re-evaluates 4,074,689 Oven steps, and
  kind 2 evaluates nothing (0 steps, 0 evaluations), so the import drops
  from 0.25 s to 0.02 s and becomes faster than clang's 0.06 s;
- `std`: an importer makes 17,222 evaluations instead of 20,119. `std`'s
  own constant work is small (618 steps, 17 ms in all), so its import
  time is still the replay's (§11.8), which is part 2's to remove.

With libc++ 22's `std.cppm`, kind 2 carries 2961 results (10,655,331 B
against 10,485,735 B), and the imports again match kind 1 within noise
(`-c` 1.94 s against 2.02 s, 105 MiB).

**Part 2a, the declaration image (WP-1048).** Same method (harness
profile, aarch64, `/usr/bin/time`, median of 3, `-std=c++26`), image off
(`-fno-kiln-bmi-image`, the default) against on (`-fkiln-bmi-image` at
both the precompile and the import). Three workloads: `import std;`
(libc++ 19, a `vector`, `ranges::sort`, `string` and `println` program),
the constexpr-heavy module above, and a synthetic interface inside 2a's
coverage: 200 exported namespaces, each with a scoped enumeration of 8
enumerators, an alias, a `typedef`, a variable and 10 non-inline
functions with loop bodies (3201 lines, 4800 image records), whose
importer calls two of the functions.

| run | `import std;` (libc++ 19) | constexpr-heavy module | image-eligible module |
|---|---|---|---|
| kiln `--precompile`, image off | 1.13 s, 98.1 MiB, 9,129,636 B | 0.24 s, 10.9 MiB, 26,075 B | 0.11 s, 15.4 MiB, 385,446 B |
| kiln `--precompile`, image on | 1.16 s, 98.2 MiB, 9,129,636 B (no image) | 0.24 s, 10.9 MiB, 26,075 B (no image) | 0.11 s, 17.0 MiB, 763,088 B |
| kiln import, image off, `-fsyntax-only` | 1.25 s, 93.7 MiB | 0.04 s, 10.8 MiB | 0.11 s, 14.5 MiB |
| kiln import, image on, `-fsyntax-only` | 1.21 s, 96.0 MiB (replay) | 0.04 s, 10.5 MiB (replay) | **0.03 s, 12.2 MiB** |
| kiln import, image off, `-c` | 1.57 s, 96.5 MiB | 0.06 s, 60.9 MiB | 0.13 s, 60.9 MiB |
| kiln import, image on, `-c` | 1.67 s, 95.7 MiB (replay) | 0.06 s, 60.9 MiB (replay) | **0.05 s, 60.9 MiB** |
| clang 19 `--precompile` | 1.72 s, 259.0 MiB, 31,179,192 B | 3.96 s, 85.6 MiB, 26,556 B | 0.11 s, 91.3 MiB, 1,827,160 B |
| clang 19 import, `-fsyntax-only` | 0.20 s, 143.3 MiB | 0.05 s, 84.8 MiB | 0.01 s, 84.4 MiB |
| clang 19 import, `-c` | 0.37 s, 160.6 MiB | 0.06 s, 91.7 MiB | 0.01 s, 91.9 MiB |
| clang 22 `--precompile` | 1.79 s, 291.9 MiB, 32,250,900 B | 4.17 s, 88.3 MiB, 30,024 B | 0.11 s, 94.6 MiB, 1,861,336 B |
| clang 22 import, `-fsyntax-only` | 0.39 s, 175.5 MiB | 0.05 s, 87.0 MiB | 0.01 s, 86.5 MiB |
| clang 22 import, `-c` | 0.56 s, 190.6 MiB | 0.06 s, 94.0 MiB | 0.02 s, 94.0 MiB |

- `std` and the constexpr-heavy module fall back (a global module
  fragment; `constexpr` functions), so "on" is the replay, and the rows
  match "off" within noise. `std`'s gain waits for S2–S5.
- The image-eligible module's import drops from 0.11 s to 0.03 s
  (`-fsyntax-only`) and from 0.13 s to 0.05 s (`-c`, whose 60.9 MiB is
  LLVM's), and the importer's peak RSS from 14.5 MiB to 12.2 MiB: the
  loader holds the section once (moved out of the capsule) and maps only
  the main file. The image grows the file by 377,642 B, about 79 B per
  record, and doubles this module file (its functions' bodies are kept in the
  capsule for `-c m.pcm`).
- Materialised fraction: 100% (4800 of 4800 records; the importer names
  4 of them). The eager load is the remaining gap to clang's 0.01 s
  (S-lazy).
- Commands: `kiln++ -std=c++26 [-fkiln-bmi-image] --precompile m.cppm -o
  m.pcm`, then `kiln++ -std=c++26 [-fkiln-bmi-image] -fmodule-file=m=m.pcm
  -fsyntax-only|-c use.cpp`; for `std`, add `-stdlib=libc++
  -Wno-reserved-module-identifier` and use
  `/usr/lib/llvm-19/share/libc++/v1/std.cppm`. clang the same, without
  the kiln flag.

**Part 2a, stage S2: bodies (WP-1064).** Same method (load ~22, so
compare columns, not absolute times). Four workloads: `import std;` as
above; the corpus's largest module (`module.interface/Inputs/img-bodies.cppm`,
65 image records); a constexpr module (a sieve plus an FNV hash,
imported by `static_assert(work(20000))`, also included textually); and a
synthetic interface inside S2's coverage: 200 exported namespaces of 10
`constexpr`/`inline` functions with loop bodies, a scoped enumeration and
initialized variables (13,201 lines, 8800 image records), whose importer
calls two of the functions in a `static_assert` and at run time.

| run | `import std;` (libc++ 19) | largest corpus module | constexpr module | S2-eligible module |
|---|---|---|---|---|
| kiln `--precompile`, image off | 1.18 s, 99.1 MiB, 9,129,636 B | 0.06 s, 9.8 MiB, 25,872 B | 0.05 s, 9.8 MiB, 23,309 B | 0.17 s, 18.3 MiB, 671,566 B |
| kiln `--precompile`, image on | 1.28 s, 97.6 MiB, 9,129,636 B (no image) | 0.05 s, 11.1 MiB, 41,403 B | 0.04 s, 10.7 MiB, 26,929 B | 0.21 s, 40.8 MiB, 4,595,063 B |
| kiln import, image off, `-fsyntax-only` | 1.26 s, 96.0 MiB | 0.06 s, 10.2 MiB | 0.07 s, 10.3 MiB | 0.16 s, 16.0 MiB |
| kiln import, image on, `-fsyntax-only` | 1.28 s, 96.7 MiB (replay) | 0.05 s, 11.3 MiB | **0.04 s, 11.0 MiB** | **0.09 s**, 25.8 MiB |
| kiln import, image off, `-c` | 1.64 s, 95.4 MiB | 0.07 s, 61.9 MiB | 0.09 s, 60.6 MiB | 0.20 s, 61.3 MiB |
| kiln import, image on, `-c` | 1.63 s, 96.5 MiB (replay) | 0.07 s, 61.8 MiB | 0.08 s, 60.6 MiB | **0.13 s**, 61.4 MiB |
| kiln textual, `-fsyntax-only` | | | 0.06 s, 11.1 MiB | |
| clang 19 `--precompile` | 1.62 s, 261.6 MiB, 31,179,192 B | 0.01 s, 85.8 MiB, 32,708 B | 0.02 s, 84.2 MiB, 23,524 B | 0.13 s, 91.2 MiB, 1,811,184 B |
| clang 19 import, `-fsyntax-only` | 0.21 s, 142.9 MiB | 0.01 s, 84.5 MiB | 0.33 s, 84.2 MiB | 0.01 s, 84.0 MiB |
| clang 19 import, `-c` | 0.38 s, 160.4 MiB | 0.02 s, 93.3 MiB | 0.34 s, 90.4 MiB | 0.02 s, 92.0 MiB |
| clang 19 textual, `-fsyntax-only` | | | 0.36 s, 84.8 MiB | |

- `std` still falls back (its global module fragment, S5), so "on" is
  the replay and matches "off" within noise; the rest of what it needs
  is listed in "What `import std;` still needs after S3".
- An imported `constexpr` function evaluates no slower from the image
  than textually included: 0.04 s against 0.06 s textual and 0.07 s for
  the replay (clang 19: 0.33 s and 0.36 s with
  `-fconstexpr-steps=100000000`).
- The S2-eligible module's import drops from 0.16 s to 0.09 s
  (`-fsyntax-only`) and from 0.20 s to 0.13 s (`-c`), but the file grows
  6.8x (671,566 B to 4,595,063 B, about 0.5 KB per record and 2 KB per
  small body) and the importer's peak RSS rises from 16.0 MiB to
  25.8 MiB (precompile 18.3 to 40.8 MiB): S2's fixed-width `u32` records
  and the eager decode. The compact encoding and building straight from
  the bytes are a follow-up under WP-1064.
- Use of the image was verified by blanking the capsule's source text
  (and recomputing the checksum): the importer still compiles, links and
  runs. Two pitfalls hid it at first: a namespace named like its module
  (`import m;` interned `m`, so the gate in "ODR merging" always
  replayed; fixed by WP-1096's unseen names), and pre-interned short
  names (`c`). The S2 corpus inputs therefore use namespaces `ib` and
  `ic`.
- Commands as for Part 2a; the textual runs compile the module's body
  as a header; clang adds `-fconstexpr-steps=100000000` for the
  constexpr module.

**Part 2a, stage S3: classes (WP-1065).** Same method (harness profile,
aarch64, `/usr/bin/time`, median of 3, load ~19). Two workloads: the
corpus's largest module that takes the image
(`module.interface/Inputs/img-class.cppm`, 108 image records: bases,
constructors with ctor-initializers, a destructor, nested classes,
static members, qualified member types), imported by
`image-class-run.cpp`; and a class-heavy synthetic interface: 200
namespaces of four exported classes each (a point with operators, a
base, a derived class with a member subobject, ctor-initializers and an
out-of-line member, a class with a member enumeration, typedef and
private fields) plus a `constexpr` variable computed through them (8001
lines, 10,000 image records), whose importer evaluates members of two
namespaces in a `static_assert` and runs members of two others.

| run | largest corpus module | class-heavy module |
|---|---|---|
| kiln `--precompile`, image off | 0.03 s, 11.2 MiB, 26,458 B | 0.09 s, 16.3 MiB, 277,178 B |
| kiln `--precompile`, image on | 0.03 s, 11.4 MiB, 42,713 B | 0.12 s, 25.5 MiB, 1,888,335 B |
| kiln import, image off, `-fsyntax-only` | 0.04 s, 11.1 MiB | 0.10 s, 15.3 MiB |
| kiln import, image on, `-fsyntax-only` | 0.05 s, 10.7 MiB | **0.05 s**, 16.6 MiB |
| kiln import, image off, `-c` | 0.06 s, 61.9 MiB | 0.12 s, 61.7 MiB |
| kiln import, image on, `-c` | 0.07 s, 61.9 MiB | 0.11 s, 61.5 MiB |
| clang 19 `--precompile` | 0.01 s, 85.4 MiB, 41,572 B | 0.10 s, 93.3 MiB, 1,746,980 B |
| clang 19 import, `-fsyntax-only` | 0.01 s, 85.4 MiB | 0.01 s, 85.3 MiB |
| clang 19 import, `-c` | 0.02 s, 93.7 MiB | 0.01 s, 93.2 MiB |

- The class-heavy import halves (`-fsyntax-only` 0.10 s to 0.05 s); the
  importer's peak RSS rises 1.3 MiB (15.3 to 16.6 MiB) for the eager
  decode. Under `-c` the gain is 0.01 s, since codegen of the used
  inline members dominates. The corpus module is too small to separate
  from noise (one record decode against one tiny parse).
- The image grows the file 6.8x (277,178 B to 1,888,335 B, about 160 B
  per record) and precompile's peak RSS from 16.3 to 25.5 MiB: the
  fixed-width records of S2, whose compact encoding is WP-1095.
- On/off equivalence: identical diagnostics and LLVM IR from the image
  and from the replay for both importers (and for every module test of
  the corpus under `cargo xtask test --bmi-image`), and the same exit
  status at run time; the blank-source check (as for S2) shows the
  image was used.

**Part 2a, stage S4 first slice: function templates (WP-1066).** Same
method (harness profile, aarch64, `/usr/bin/time`, median of 3, load
~20, `-std=c++26`). Two workloads: the corpus module
`module.interface/Inputs/img-template.cppm` (43 image records), imported
by `image-template-run.cpp`; and a template-heavy synthetic interface:
200 exported namespaces of ten function templates each (type and
non-type parameters, locals, loops, compound assignments, casts,
`sizeof`; 2401 lines, 8000 image records), whose importer instantiates
templates of five namespaces in a `static_assert` and in `main`.

| run | corpus module | template-heavy module |
|---|---|---|
| kiln `--precompile`, image off | 0.08 s, 10.7 MiB, 24,170 B | 0.14 s, 11.3 MiB, 184,460 B |
| kiln `--precompile`, image on | 0.10 s, 10.8 MiB, 30,458 B | 0.13 s, 18.3 MiB, 1,258,218 B |
| kiln import, image off, `-fsyntax-only` | 0.29 s, 11.0 MiB | 0.13 s, 12.9 MiB |
| kiln import, image on, `-fsyntax-only` | 0.07 s, 11.2 MiB | **0.06 s**, 13.9 MiB |
| kiln import, image off, `-c` | 0.11 s, 54.6 MiB | 0.19 s, 54.0 MiB |
| kiln import, image on, `-c` | 0.11 s, 54.6 MiB | 0.16 s, 54.0 MiB |
| clang 19 `--precompile` | 0.08 s, 82.4 MiB | 0.11 s, 85.4 MiB |
| clang 19 import, `-fsyntax-only` | 0.02 s, 82.7 MiB | 0.03 s, 82.9 MiB |
| clang 19 import, `-c` | 0.02 s, 90.9 MiB | 0.03 s, 90.4 MiB |

- The template-heavy import halves (`-fsyntax-only` 0.13 s to 0.06 s),
  for 1.0 MiB more peak RSS (the eager decode of 8000 records); `-c`
  gains 0.03 s. The corpus module's 0.29 s image-off `-fsyntax-only`
  is load noise (its `-c` is 0.11 s); it is too small to separate.
- The image grows the file 6.8x (about 135 B per record), the same
  ratio as S3, and precompile's peak RSS from 11.3 to 18.3 MiB
  (compact encoding: WP-1095).
- On/off equivalence: identical LLVM IR for both importers, identical
  instantiation diagnostics (`kind2_declaration_image_templates`), and
  the importer's `heavy<int>` reuses the interface's carried constant
  (no module evaluation in either mode).
- Re-run: the synthetic interface is `export module th;` and 200
  copies of `export namespace n<i> { ... }` holding `add`, `scale<T,
  N>`, `square<N>`, `addr`, `twice`, `width`, `narrow`, `pick` and
  `sum_to` as in `img-template.cppm` (all `constexpr` but `addr`,
  `twice`, `narrow`) plus `template <class T, int K> constexpr T
  poly(T x)` (a K-step loop); the commands are `kiln++ -std=c++26
  [-fkiln-bmi-image] --precompile th.cppm` and `kiln++ -std=c++26
  [-fkiln-bmi-image] -fmodule-file=th=th.pcm {-fsyntax-only | -c} u.cpp`.

**Part 2a, stage S4 second slice: class templates (WP-1139).** Same
method (harness profile, aarch64, `/usr/bin/time`, median of 3, load
~20, `-std=c++26`). Two workloads: the corpus module
`module.interface/Inputs/img-class-template.cppm` (73 image records),
imported by `image-class-template-run.cpp`; and a class-template-heavy
synthetic interface: 200 exported namespaces each holding `Box`, `Arr`
(a nested class, an out-of-line member, a static data member defined
out of line), `Fixed<int N>`, `Base`/`Derived` (a dependent base),
`W`, `Def` (type defaults), `Acc` and the function templates `boxed`
and `unbox` as in the corpus module (7401 lines, 13,800 image
records), whose importer uses five namespaces in a `static_assert` and
in `main`.

| run | corpus module | class-template-heavy module |
|---|---|---|
| kiln `--precompile`, image off | 0.04 s, 11.3 MiB, 25,088 B | 0.12 s, 14.7 MiB, 303,307 B |
| kiln `--precompile`, image on | 0.06 s, 11.4 MiB, 33,981 B | 0.15 s, 24.0 MiB, 1,746,634 B |
| kiln import, image off, `-fsyntax-only` | 0.05 s, 11.4 MiB | 0.12 s, 15.4 MiB |
| kiln import, image on, `-fsyntax-only` | 0.04 s, 11.5 MiB | **0.06 s**, 16.2 MiB |
| kiln import, image off, `-c` | 0.09 s, 60.2 MiB | 0.14 s, 60.5 MiB |
| kiln import, image on, `-c` | 0.09 s, 60.2 MiB | 0.09 s, 60.5 MiB |
| clang 19 `--precompile` | 0.05 s, 85.9 MiB | 0.10 s, 96.6 MiB |
| clang 19 import, `-fsyntax-only` | 0.01 s, 85.8 MiB | 0.01 s, 87.7 MiB |

- The class-template-heavy import halves (`-fsyntax-only` 0.12 s to
  0.06 s; `-c` 0.14 s to 0.09 s), for 0.8 MiB more peak RSS (the eager
  decode of 13,800 records). The image grows the file 5.8x (about
  105 B per record) and precompile's peak RSS from 14.7 to 24.0 MiB.
- On/off equivalence: identical LLVM IR, identical member-instantiation
  diagnostics and the interface's carried constants reused
  (`kind2_declaration_image_class_templates`); both programs print the
  same output.
- `import std;` (libc++ 19 `std.cppm`): still 0 image records; the unit
  falls back at its first node, "a global module fragment" (S5), and
  its purview is using-declarations (S6). Inside the headers the next
  class-template gaps are the "Still falling back" list above (packs,
  member templates, partial specializations and non-type arguments
  are on nearly every libc++ class template).
- Re-run: the synthetic interface is `export module cth;` and 200
  copies of `export namespace n<i> { ... }` holding the class templates
  above plus `template <class T> struct Acc { T s; constexpr Acc
  &add(T x); constexpr T sum_to(int n) const; }` (a loop); the commands
  are `kiln++ -std=c++26 [-fkiln-bmi-image] --precompile cth.cppm` and
  `kiln++ -std=c++26 {-fkiln-bmi-image | -fno-kiln-bmi-image}
  -fmodule-file=cth=cth.pcm {-fsyntax-only | -c} u.cpp`.

**Part 2 item 1, results inside instantiations (WP-1046).** Same method
(harness profile, aarch64, `/usr/bin/time`, load ~20; precompile median of
3, imports median of 5, interleaved). "Part 1" is the base commit's binary
(cfa635ab3), "Part 2" this one. The harness profile has 16 codegen units
and no LTO, and the base binary happens to be about 15% faster than every
other build of this period on a plain constexpr TU (0.17 s against 0.20 to
0.21 s for five unrelated branches), so compare kind 1 with kind 2 within
a binary. Workloads: the `import std;` program of Part 2a, `import std;`
with an empty `main` (a use of the section that finds nothing), and a
template-heavy constexpr interface: 64 instantiations `H<i>` of a class
whose static member runs a 50,000-iteration loop, checked by a
`static_assert`, a function template `pick<i>` with a local `constexpr`
variable and `if constexpr`, and `Buf<i>` whose bound is `H<i>::slot`,
imported by a program that names them in a `static_assert` and at run
time.

| run | `import std;` (libc++ 19) | `import std;`, empty `main` | template-heavy module |
|---|---|---|---|
| Part 1 `--precompile`, kind 1 | 1.13 s, 98.9 MiB, 8,993,259 B | | 0.17 s, 13.4 MiB, 25,990 B |
| Part 1 `--precompile`, kind 2 | 1.06 s, 99.5 MiB, 9,131,988 B | | 0.17 s, 13.4 MiB, 32,087 B |
| Part 2 `--precompile`, kind 1 | 1.16 s, 98.2 MiB, 8,990,956 B | | 0.22 s, 12.9 MiB, 25,990 B |
| Part 2 `--precompile`, kind 2 | 1.15 s, 101.3 MiB, 9,840,073 B | | 0.23 s, 13.3 MiB, 70,695 B |
| Part 1 import, kind 1, `-c` | 1.44 s, 97.4 MiB | 1.11 s, 91.7 MiB | 0.18 s, 60.9 MiB |
| Part 1 import, kind 2, `-c` | 1.42 s, 96.6 MiB | 1.11 s, 91.2 MiB | 0.19 s, 60.9 MiB |
| Part 2 import, kind 1, `-c` | 1.52 s, 96.5 MiB | 1.19 s, 91.8 MiB | 0.24 s, 60.9 MiB |
| Part 2 import, kind 2, `-c` | 1.54 s, 98.4 MiB | 1.18 s, 92.1 MiB | **0.06 s**, 60.9 MiB |
| Part 2 import, kind 1, `-fsyntax-only` | 1.20 s, 95.6 MiB | | 0.22 s, 12.0 MiB |
| Part 2 import, kind 2, `-fsyntax-only` | 1.20 s, 98.2 MiB | | **0.04 s**, 11.7 MiB |
| clang 19 `--precompile` | | | 3.50 s, 86.4 MiB |
| clang 19 import, `-c` | 0.37 s, 160.4 MiB | | 0.01 s, 90.8 MiB |

- Carried: `std` 8774 results (part 1: 2889 from this build), 5744 of
  them inside instantiations: about 5744 of the 10,142 are now carried. The
  importer's `-fconstexpr-report=` evaluations: 20,350 (kind 1), 17,464
  (part 1), 9006 (part 2). The template-heavy module carries 513 (part 1:
  129), 384 inside instantiations, and its importer drops from 578
  evaluations and 3,329,216 steps (part 1: 449 and 3,264,640) to 65 and 0.
- Section size: `std`'s grows from 138,729 B to 849,117 B (6.1x, about
  97 B per result against 48 B: each instantiation's key is written once,
  but every entry has a `u32` index and eight `u32` position fields); the
  template-heavy module's from 6,097 B to 44,705 B. A compact encoding is
  a follow-up.
- Imports that find little in the section do not slow down: a second run
  of `std`'s `-c` import over 9 interleaved rounds gives 1.54 s for kind 1
  and 1.53 s for kind 2, and the empty `main` 1.19 s and 1.18 s. The
  table costs about 1 to 2 MiB of RSS on `std`. `std`'s own constant work
  is about 15 ms, so its import time is still the replay's. The eager
  decode stays: a lazy table would save at most the decode, which is
  within noise here.
- Kind-1 files are byte-identical between the two binaries apart from the
  resource directory's path (its length prefixes and the checksum).
- Commands as for Part 2a, with `-fkiln-bmi-kind=1|2` at the precompile;
  the report runs add `-fconstexpr-report=r.json` to the import, and the
  `-v` note gives the carried counts.

#### Part 2

Next, in order:

1. **done (WP-1046)**: carried results for evaluations inside
   instantiations, keyed by the instantiation (see "Instantiation keys");
   measured under "Measurements", "Part 2 item 1";
2. pointer, reference and reflection values (they need `DeclId`
   remapping);
3. the declaration and type image with ODR merging (see "Identity"),
   loaded lazily, which retires the replay and brings `import std;`
   towards clang's 0.23 s.

The section framing, the fallback note, the harness variant and the fuzz
tests are reused as they are.

#### Part 2a: the declaration and type image (WP-1048)

Part 2a is the first cut of item 3. It defines the image section (tag 2,
`SECTION_IMAGE`), its writer and its reader, and an importer path that
builds the imported unit's declarations from the section *instead of*
replaying the capsule. It covers a finished set of node kinds (below).
Any other node makes the writer emit no image section, and the importer
then replays exactly as in part 1. The capsule is always written, so a
file with an image can still be replayed. Everything is behind the
hidden `-fkiln-bmi-image` (spec/driver.md), **off by default**: when it
is off at precompile no section is written, and when it is off at import
a section that is present is ignored.

**Arenas serialised.** Declarations (the purview's, in id order, plus
the locals of carried bodies), the types they name, the per-context name
tables, and since S2 (WP-1064, "Bodies" below) the expressions,
statements, constants and string literals of every carried body and
initializer. The body of an inline, `constexpr` or `consteval` function,
every variable initializer and every default argument are carried as
records, because an importer evaluates and inlines them. A non-inline
function's body is not needed by an importer, because the module's
object file defines it (§7, deviation 7). The writer drops it, and the
reader gives the function an empty body `{}` at the original brace
positions, so "is defined" is as it was; codegen never emits it, since
its owner is an imported named unit. Function templates are carried as
patterns (S4, below); other templates still fall back.

**Coverage (2a).** A unit qualifies when all of these hold:

- it is a primary module interface unit (`export module M;`, no
  partition) that imports nothing;
- it has no global module fragment (no declaration from a real file
  before `module`) and no private module fragment;
- it reverted no trait keyword to an identifier (`struct __is_void`,
  spec/parse.md §1 "Trait keywords"): the image does not carry the
  revert, which an importer must see as in clang 22, so such a unit is
  replayed ("a trait keyword reverted to an identifier"; WP-1721);
- every purview declaration that is not a local or a parameter is one
  of the following:
  - a named, non-inline namespace;
  - an `export` declaration;
  - a namespace-scope function that is not a template, not deleted or
    defaulted, not a coroutine and has no contract assertions, and is
    not `main`, with an identifier name and a compound body (no
    function-try-block). Since WP-1278 it may have C linkage and the
    attributes "Attributes" lists. Since S2 it may be
    inline, `constexpr` or `consteval` (its body is carried, "Bodies"),
    have a deduced return type, and have default arguments;
  - since S3, a class and its members as "Classes (S3)" below lists;
  - a namespace-scope variable that is not a template. Since S2 it
    may be `const`, `constexpr`, `constinit` or `inline`, and have an
    initializer (carried as records, with its evaluated value when that
    is a scalar). Since WP-1824 it may have thread storage duration
    (`thread_local`, `__thread`, `_Thread_local`, with a `tls_model`),
    as may a static data member and a block-scope `static` of a carried
    body: an importer then declares and reaches it as after a replay
    (§10, deviation 9), with the same IR (before, such a unit fell back:
    "a variable with specifiers the image does not carry");
  - a `static_assert` declaration, which is checked when the module is
    compiled and not carried (since S2);
  - an enumeration (scoped or unscoped, fixed or not) or an enumerator;
  - a `typedef` or alias declaration that is not a template;
- no declaration is invalid or implicit (since S3, except the implicit
  special members of a carried class; since WP-1278 also the builtin
  functions sema declared and their linkage specification, "Scopes and
  reserved names"), or carries an attribute "Attributes" does not list
  (before WP-1278, any attribute);
- every type is built from builtins, pointers, references, constant
  arrays (the bound's expression is dropped), arrays of unknown bound,
  function types (exception specification none, `noexcept` or
  `noexcept(true)`), the unit's own enumerations, typedefs and (since
  S3) classes, parenthesised types, elaborated types and cv-qualifiers.
  Since S3 an elaborated type may be qualified (`ns::S`, `::ns::C::T`)
  when every qualifier step is `::`, one of the image's namespaces or
  one of its classes;
- every location is invalid, or one the location records carry: since
  S7 (WP-1070) in any file and in macro expansions, except a predefined
  buffer or a file with `#line` directives (see "Locations (S7)");
- before WP-1278, no name lies in a namespace named `std` or is
  reserved. Since WP-1278 such names are carried; a declaration at
  global scope named `main`, with a builtin's name, or with a name sema
  predeclares there falls back ("Scopes and reserved names"). Inline and
  unnamed namespaces and linkage specifications (except a C one in a
  namespace) are carried too.

The first offending node's reason is the `-v` note's (see "Fallback").
Before the per-kind checks, a declaration kind 2a never carries names
its family: "a template", "a using-declaration,
using-directive or namespace alias" (before S6), "a linkage
specification" (before WP-1278), or "a declaration the image does not
carry yet" for the rest. Inside a carried
body, the expression, statement and local-declaration kinds are those of
"Bodies" below; any other node falls back with its own reason.

**Remapping per id space.** This is the "Identity" design, restricted to
what 2a carries:

- `DeclId`: records are numbered 0..n in the writer's id order, and a
  record refers only to lower numbers (context, lexical context,
  previous declaration, enumeration, types). The reader appends each
  record through `AstBuilder`, so local index i maps to the id it gets,
  and a reference to an index that is not yet built is malformed.
- `QualType`: a type table in dependency order. Each entry is a
  structural record whose operands are earlier entries, builtin indices
  or declaration indices. It is re-interned with the type context's
  constructors (`pointer_to`, `function`, `enum_type`, ...), so the
  importer's types stay canonical, and cv bits travel on each reference.
- `Symbol`: a string table, interned once per load.
- `Loc`: an offset into the unit's main file, which the reader loads
  through `load_regular_file_expecting` as the replay does (§11.2). It
  shares the `FileId` and so the positions are the replay's exactly.
  Diagnostics, `-g` and `__builtin_source_location` therefore point at
  the module source. Only that one file is mapped, and the other capsule
  files are not loaded at all.
- `ExprId` / `StmtId` (S2): one index space per arena, in post order,
  so an operand or sub-statement is always a lower index. The reader
  appends each record through `AstBuilder` and maps index i to the id
  it gets. A dropped non-inline body is a new empty `CompoundStmt`.
- `ConstValueId`: an enumerator's value, as (signed, 128-bit integer)
  re-interned with the enumerator's type; since S2 also a constant
  table (integer, `bool`, floating, null pointer) for literals, constant
  expressions and evaluated variables, re-interned through the constant
  pool.
- `StringLitId` (S2): a string table of (encoding, bytes), re-interned.

**ODR merging.** A 2a image has no global module fragment, so it has no
GMF entity to merge with other imports (WP-460's merge-by-entity case
needs one, so it falls back). It could still collide with the importer's
own declarations, or with another import's (for example, two modules
that both open `namespace util`). 2a does not merge. Instead the image
lists its *gated names* up front, and the preprocessor uses the image
only if **none of them has been seen at global scope yet** (WP-1096,
narrowed by WP-1162).

The gated names are those of the image's declarations whose context is
the translation unit, seen through export blocks, unnamed namespaces and
unscoped enumerations (whose names are visible in the enclosing scope);
the writer computes them, and the header lists them as indices into the
declared names. Every other declaration of the image sits in one of its
classes, named namespaces or functions, or is a template parameter: an
importer's declaration can meet it only inside a scope that a gated name
declares (`m::g` is a member of the gated namespace `m`, `Box::get` of
the gated class `Box`), so a gated name covers it.

A name is seen at global scope when an identifier token with that
spelling reached the parser (`Preprocessor::next_item`) outside every
opaque brace, or among a pragma's tokens (wherever the pragma is), or
when an image that is used gates it. The preprocessor tracks the braces
of the tokens it returns (`kiln_pp::name_gate`, one bit per symbol and a
few comparisons per token, only under `-fkiln-bmi-image`). A `{` is
transparent, and its names count, when it opens a linkage specification
(`extern` and string literals before it), an export block (`export {`),
an enumeration body (`enum` since the last `;`, `{` or `}`: unscoped
enumerators are declared in the enclosing scope; scoped ones count too,
which only costs a replay) or an inline or unnamed namespace (the lookup
of a namespace name searches the inline namespace set, [namespace.def]/2,
so `inline namespace v { namespace m {} }` meets the image's `m`). Every
other `{` (a class or function body, a named non-inline namespace, an
initializer, a lambda, a requires-expression) is opaque.

The rule tracks what reached the parser rather than what sema declared
because the gate runs in the preprocessor, ahead of the parser's
lookahead: sema may not yet have declared the tokens before the
`import`. Every importer declaration of a global-scope name (a
declarator-id, a namespace or class name, a using-declaration, an alias,
an enumerator) is such a token at global scope, in this file, a header
or an earlier replay, and an earlier image's gated names are marked. Sema
declares identifiers at global scope by itself only for builtins and the
hidden namespace `std`; an image never declares a name of either kind at
global scope (it falls back, or extends the namespace `std` as the
parser does: "Scopes and reserved names"). What the gate does not
count cannot meet a gated declaration:

- an identifier that never reached the parser: a macro name or an
  unexpanded macro body (`#define USE m::f`), an `#if` operand, a
  module or partition name component (`import m;` interns `m`, but
  the directive is consumed by the preprocessor);
- a member of the importer's class, a declaration in its named
  namespace (`namespace o { int twice; }` against the image's
  `::twice`), a local, an operand inside an initializer.

The only declarations inside an opaque brace that land at global scope
are block-scope `extern` and friend declarations of functions and
variables. Those cannot correspond to a declaration attached to the
imported module ([basic.link]/11: ill-formed, no diagnostic required),
and with other signatures they overload in either case. What the gate
does count without a declaration (a use, an expression, a declaration
in another scope spelled at global scope such as `using X = m::T;`) only
costs a replay.

So `export module m; export namespace m { ... }` and the dotted
`export module a.b; export namespace a { namespace b { ... } }` are
built from their images, as is a unit whose names the importer spelled
before the import only in a macro, as members of its own class, in its
own namespace, as locals, or declared in another scope (`int g;` against
the image's `m::g`). An importer that declared `namespace m`, a global
`twice` overload, `extern "C++" { namespace m {} }`, an enumerator `m`
or `inline namespace v { namespace m {} }` before `import m;`, a global
module fragment `#include` that declares `namespace m`, or an earlier
image or replay that declared `m`, still replays. A fresh name cannot
meet an earlier declaration, and later declarations and imports find the
image's declarations through ordinary lookup, as they would find the
replay's. Any overlap at global scope replays, so the semantics are part
A's by construction. With `-v` the driver notes each import whose module
file holds an image: `imported 'm' from its declaration image`, or
`replayed 'm': ` and why (the first seen gated name, an import of other
units, or another main file). The names of a carried body's locals (S2)
are not gated: they are in the parameter-name table, since no lookup
outside the body can find them. Real merging needs WP-460 semantics
without a second parse: an ODR key per GMF entity, and a structural hash
for definitions. It is follow-up S5.

**Laziness, and the deviation.** The format is lazy-ready: a per-record
offset table and a lookup table sorted by (context, name). The 2a reader
nevertheless materialises every record when the unit begins (100% of the
records), a deliberate deviation from "the top-level lookup table is
lazy":

- sema's name lookups take `&self`, and the parser classifies peeked
  identifiers through them, so a lookup miss cannot build declarations;
- the token stream reaches sema only at declaration starts (module events
  are flushed there), so no point before a lookup knows the names it
  will need.

Laziness needs a materialisation hook with `&mut` access on the lookup
path: a pending-name table that the parser drains before classifying a
token, or a lookup miss that queues the name and retries. That is
follow-up S-lazy. Since S2 the eager load also builds every carried
body; it still costs one record per node, and the replay's lexing,
parsing and checking are gone (measured in "Measurements": 0.11 s to 0.03 s for 4800
records).

**Templates as patterns (S4, WP-1066).** A template is carried as its
pattern, never as its instantiations, so the importer instantiates it
exactly as if it had parsed it:

- *Records.* Three record kinds join the table: a template type
  parameter (kind 15), a non-type template parameter (kind 16) and a
  template (kind 17). A template's parameters and its pattern precede
  it, in the order the parser created them (parameters, then the
  pattern, then the template), so the "refers only to lower indices"
  rule holds unchanged. The template record names the pattern record,
  its parameter records in order, the parameter list's depth and the
  `template`, `<` and `>` locations. The pattern is an ordinary record
  (a function for a function template) whose header carries
  `DEPENDENT_CTX`; its body, default arguments and locals are ordinary
  body records whose types may be dependent (type tag 15 names a type
  parameter record) and whose expressions carry their dependence bits
  (the `deps` byte of a v4 expression record). Unresolved names in the
  pattern are carried as their unresolved-lookup form (kinds
  `UnresolvedLookupExpr`, `DependentScopeDeclRefExpr`,
  `CXXUnresolvedConstructExpr`: the name and the candidate set found at
  definition time, [temp.dep.candidate]), so the instantiation's second
  phase sees the same first-phase result. (Not in the first slice: a
  pattern body holding any of these falls back with "a template
  expression".)
- *Rebuilding.* The reader replays the parser's sequence through the
  same builders: it opens a parameter scope (`dependent_depth`), builds
  each parameter with `template_type_parm` / `non_type_template_parm`,
  marks the next declaration as a pattern (`mark_pattern_next`, so the
  pattern gets no member-list entry and no lookup), builds the pattern
  and its body, then builds the parameter list and the template with
  `template_param_list` and `template_decl`, which links the pattern
  (`TemplLink::Pattern`) and registers the template's name. Nothing
  else differs from a parsed template: instantiation goes through the
  existing entry points (`get_function_spec`, `find_spec`) and the
  existing substitution, which only reads the pattern's AST.
  Parameters and patterns are not in the lookup table (they are not
  found by name), like locals; their names are in `pnames`.
- *Instantiations made in the interface* are not carried. The writer
  skips every implicit instantiation (a declaration with an
  `instantiated_from` link or an implicit-instantiation
  `spec_info`), with its parameters, locals and body. The importer's
  specialization table therefore starts empty for an image-built
  template, and every use, in the interface's carried bodies or in the
  importer, instantiates through `find_spec` keyed by (template,
  canonical arguments): the merge is the table's own uniqueness, and
  arguments made of image types are remapped by construction (they are
  the importer's types). A carried body that names a specialization (a
  call `add(2, 3)` resolved in the interface) needs a specialization
  reference record, (template record, argument list), resolved by the
  reader through `get_function_spec`; until that lands (follow-up) such
  a body makes the unit fall back. Constants carried for instantiations
  (WP-1046, the `-fkiln-bmi-image`-independent constant section) key on
  the template's entity key, which is DeclId-free (kind, name, position),
  so an image-built template matches the same keys as a replayed one and
  keeps them.
- *What falls back* (per declaration, with a `-v` reason; the unit then
  replays): packs, default template arguments, template template
  parameters, constraints and requires-clauses, concepts, variable and
  alias templates, deduction guides, redeclared templates, explicit and
  partial specializations, explicit instantiations (of class templates
  carried since WP-1307), members of class
  templates and class templates themselves (first slice), and any
  pattern node or side table the schema does not carry (template
  argument lists in expressions, dependent member access, dependent
  access checks, folds).

*First slice (WP-1066).* Carried: namespace-scope function templates
(depth 0) whose parameters are type and non-type parameters without
packs, defaults or constraints, whose pattern is neither a member nor
redeclared, and whose body uses only the carried expression kinds with
dependent types (a dependent call through an unresolved name, a
dependent construction `T()` and a dependent member access are "a
template expression"). A pattern's parameters and locals carry
`DEPENDENT_CTX` like the pattern; the reader raises `dependent_depth`
while it builds a record whose header has the bit (the arena's flags
are monotone, so the bit cannot be set afterwards). The validator
requires every `DEPENDENT_CTX` record to be claimed by exactly one
template record (as its pattern, one of its parameters, or a local or
parameter of its pattern), a template's parameters to be type or
non-type parameter records of its context in index order at its depth,
and its pattern an earlier unclaimed dependent function of the same
name, context and owner. An expression's `deps` byte may hold only the
type, value and instantiation bits (an unexpanded pack or an error
falls back). Implicit instantiations made in the interface are skipped
by the writer (`spec_info` kind implicit instantiation or undeclared);
a carried body or initializer that refers to one ("a body referring to
a declaration outside the image") makes the unit fall back. Every
other template kind falls back with the reasons tested in
`kind2_declaration_image_fallback`. Follow-ups, in order: class
templates and their members (records with dependent bases and
`instantiated_from` links), member function templates, specialization
reference records (bodies that call a template), unresolved-lookup and
dependent-member expression kinds, defaults and packs, then explicit
and partial specializations.

*Second slice (WP-1139): specialization references.* A carried body,
type or initializer may name a specialization of a carried template
that the unit made implicitly. The writer still skips the
specialization itself (and every member, parameter and local of it),
and writes in its place a *specialization reference record* (kind 18)
the first time something names it: the template record (an earlier
kind-17 record), a byte that is 1 when the unit completed the
specialization (a class specialization whose definition was
instantiated), and the template arguments in the converted, sugared
form the specialization keeps (`SpecInfo.args`), one per parameter: `0
qref` a type, `1 qref value:i128` an integral or `bool` value of that
type (an enumeration value, a pointer, a member pointer, a template,
a pack or any other argument falls back with "a template argument the
image does not carry"). The record has no name, context, lexical
context or previous declaration, so it is in no member list and no
lookup table; its location is the point of instantiation and its
flags the specialization's `USED` / `REFERENCED`. It is written where
it is first needed, so it may lie inside a class definition (it is not
a member: the validator and the class nesting skip it), and always
after its template and the types of its arguments. A *member
reference record* (kind 19) names a member of a class specialization:
the kind-18 record of the specialization and the pattern's member
record (`instantiated_from` for a templatable member, the
`instantiated_from_map` entry for a field or nested type); an
implicitly declared special member of a specialization (the default
constructor `A<int> a;` declares) has no pattern member and falls back
("an implicit member of a class template specialization"). A type naming a specialization is
type tag 16, `tst(template:u32, n, targ*, under:qref)`: the
`TemplateSpecializationType` as written (the template record, the
written arguments, and the underlying type (a written non-type
argument is an expression, not a value, so it falls back with "a
template argument the image does not carry"), a record type naming a
kind-18 record, or 0 for a dependent one written in a pattern, `X<T>`),
and type tag 17, `injected(template:u32)`, is the injected-class-name
type of a class template's pattern (`X<T>` inside `X`, the pointee of
`this`), and type tag 18, `subst(repl:qref, template:u32, index:u32,
pack:u32)`, is a substituted template type parameter in a
specialization's signature or member type: the replacement, the
template record whose parameter it replaced, the parameter index and
the pack element plus one (0 when not a pack element). A template name other than the template itself (qualified,
dependent, a template template parameter) falls back.

The importer rebuilds a reference by the entry points a use in source
would call, so it either finds the specialization (its own use, or the
instantiation another reference already made: `find_spec` keyed on the
canonical arguments, which an image-built template shares with a
replayed one) or makes it exactly as replay does: a function
specialization through `get_function_spec` (signature only), a class
specialization through `get_class_spec`, completed with
`require_complete` at the record when its byte says so (the unit
required it complete there or later; replay instantiates it at the
first such use, which the record precedes). A member reference is the
specialization's member made from the pattern member (`find_member`,
the specialization's `member_map`). Definitions are not carried: once
the bodies are built, each referenced function specialization or
member function marked `USED` is marked used again at its location
(`mark_used_at`), which instantiates a `constexpr` definition at once
and queues any other for the end of the importer's translation unit,
as replay's own use does. These replayed marks are the importer's
odr-use records of kind `Imported` (spec/ast.md §29.6.6). An entity the
image owns has no other record: it answers `Used` when the importer
odr-uses it and `Unknown(not-recorded)` otherwise, never `NotUsed`. The
image carries no odr-use records (spec/ast.md §29.6.11). Constants the unit computed for
specializations stay in the constant section (WP-1046), so
initializers evaluated in the interface are not evaluated again.

The importer forms and completes a specialization while it reads the
records, before the constexpr functions its signature calls have bodies.
The value of an element of a braced-init-list there may then be unknown
(`auto g(int) -> decltype(char{f<sizeof(T)>()}, 1)`): the interface
formed the same specialization and checked the list, so the narrowing
check is not repeated for it (`BmiState::reforming_spec`,
[dcl.init.list]/7). No specialization is formed for the first time
there: a record names a specialization the interface formed, with every
template argument written, it is completed only where the interface
completed it, and completing it needs the same bases, member types and
default arguments as it did there (a different answer would be
ill-formed, [temp.point]/7). The check is made under a substitution
whose failure is no error, and for a specialization that only the
importer forms, which is formed after the bodies are read, also when
the interface named it without completing it. A constant-expression there whose value
the type needs, such as a template argument, is still an error in the
importer (`auto g(int) -> K<f<sizeof(T)>()> *`). Tests:
tests/conformance/temp.inst/braced-constant-signature-module-image*.cpp
(WP-5599).

The importer completes a specialization while it reads the records,
before the pattern's expressions (initializers, bit-field widths,
default member initializers) are set with the bodies (WP-1300). So:
a complete class specialization whose pattern has a bit-field or a
default member initializer is not carried ("a specialization of a
class template with a bit-field or a default member initializer"; it
would lose them); once the bodies and initializers are in, each
static data member of a complete class specialization still without
the in-class initializer its pattern now has is instantiated from it,
not made `inline` (`static const int w = sizeof(T);`, eager at the
class's instantiation, [temp.inst]/3); and each static data member or
member referenced or used is referenced again (`note_var_referenced`,
unevaluated when the unit only referenced it), so a constant one is
instantiated at once even when the unit's body only names it without
odr-using it (`B<2>::v`, [basic.def.odr]/4), as replay's reference
does.

A static data member of a class template pattern (a partial
specialization's, a class nested in one, a member class template's)
whose initializer is not an expression section (a lambda-expression, a
requires-expression with parameters: it comes with the bodies) has no
initializer while the records are read. A unit that instantiated such
a member is not carried ("a specialization of a class template with an
instantiated static data member initializer the image carries in its
bodies", WP-5041) when the importer would instantiate the initializer
while it builds the image: the pattern member's type contains a
placeholder or is a class template placeholder (`static constexpr
auto lam = [](auto x) {...};`, `static constexpr W w = W([]...)`: the
member cannot be declared without its initializer, and what is
instantiated with the class sees that: an alias `decltype(lam)`, an
enumerator `lam(3)`, another template's array bound, a derived class),
or the instantiated member may be usable in constant expressions
(`might_be_constant_var`) and the unit instantiated its initializer
or named it (`USED`, `REFERENCED`): the pass above instantiates it
again, from the bodies, where the replay instantiated it with the
class (a row keyed to the member rather than the class, an extra
token-less conversion row, an array bound of the class rejected). The
writer notes those pattern members (`var_payload`) and, once every
record exists (after `spec_implicit_members`), looks them up in the
unit's instantiated members (`member_insts`, so a base or a nested
class completed without a record of its own counts); a unit with no
noted member pays nothing. Still carried: a member the unit never
named (the importer's own use instantiates it after the image is
built, as after a replay), a non-constant `static inline` member
(queued to the end of the importer's unit), a pattern the unit never
instantiated, a class that is not a template, a member variable
template, and a section initializer (WP-1344). No format change. Tests:
`image_lambda_members` (kiln_driver: the design's matrix,
docs/design/wp-5041-image-static-member-inits.md §4, at
`-fclang-compat=19` and `22`, written references on, with keys and
off, the importer's dump byte-equal to the replay's),
`kind2_declaration_image_fallback` (`modules_bmi`), corpus
`written_refs/lambda-member-module-{image,replay}.cpp` (one golden: the
image variant replays) and `module.interface/image-lambda-members-run.cpp`.

*Second slice (WP-1139): class templates.* Template kind 1 is a class
template. The parser's order is kept: the template parameters, the
pattern (a class record with `DEPENDENT_CTX`, rebuilt after
`mark_pattern_next` as a function pattern is), then the template
record *immediately after the pattern record* (the class head creates
the template before the members are parsed, so the injected-class-name
and `X<T>` resolve inside the body), then the members up to the
pattern's end. The template record is the one record inside a class
definition that is not its member: its context is the pattern's.
Members of the pattern (fields, member functions defined in the class
or declared there and defined out of line, static data members and
their out-of-line definitions, typedefs and alias declarations, nested
classes and enumerations) are ordinary records carrying
`DEPENDENT_CTX`; a member function's body is always carried, as a
function pattern's is (it is instantiated, never emitted, so the
"non-inline body is braces only" rule does not apply). The validator
claims them through their class: a dependent record whose context is a
dependent class is claimed by that class, which must itself be claimed
(as a template's pattern, or as a member of a claimed class). An
out-of-line member definition (`template<class T> int X<T>::f() {}`)
carries the parameters of its own template-head as dependent
parameter records immediately before it, at depth 0 in index order;
the run's context is the definition's lexical context (the namespace
the definition is written in, or none at file scope), and the
definition claims it (there is no template record: sema
keeps no list for an out-of-line head, the body names the parameters
directly, and substitution maps them by depth and index). Since
WP-1307 the class may also be a partial specialization
(`template<class R, class... A> R F<R(A...)>::call(A... a) const`);
a member of a class nested in a template ("an out-of-line member of a
class nested in a template") still falls back. A parameter whose
late-parsed default argument ([class.mem]/7) was parsed is written as
an ordinary one (without `DEFAULT_ARG_PENDING`, which instantiation
drops too). Tests: `image-partial-member-run.cpp`. Dependent
base specifiers (a type parameter, `B<T>`) are base records whose
type is dependent; the validator accepts them in a dependent class
only. The injected-class-name is not a record: lookup finds it through
the pattern (`injected_class_for`), and type tag 17 rebuilds its type
with `injected_type_of`. A default type template argument (`class U =
W<T>`) is carried in the type parameter's record and rebuilt with the
parameter, before the pattern.

Two dependent expression kinds are carried (appended to the schema's
kind table): a dependent construction `T(a, b)`
(`CXXUnresolvedConstructExpr`; its written type and argument list, aux
1 for a list-initialization; a braced argument `T(a, {b})` falls
back) and a dependent member access `this->x`, `t.f`
(`CXXDependentScopeMemberExpr`; the base expression and the member
name, an index into `pnames` since a dependent member name is no
declaration of the image and is not gated; bits 1 for `->`, and the
operator location as cold annotation 16). Mem-initializers of a
constructor of a class template are the `Ast` record
`templates.pattern_mem_inits` (spec/ast.md §8.6; a Sema side table
before WP-3026), which the image carries since WP-1310 (see
"Pattern mem-initializers" below; before, such a constructor fell back,
since instantiating it without them would silently default-initialize
its bases and members). A non-template class's
`Base` ctor-initializer names its base by the type as written (`B<int>`,
an alias), which the writer matches canonically against the base list.

Still falling back after the second slice: member templates and
templates nested in templates (depth above 0), explicit and partial
specializations (of a class or a member), friend declarations in a
class template, dependent array bounds and other types holding an
expression, non-type template arguments written in a type, default
non-type template arguments, packs, mem-initializers of class
template constructors (carried since WP-1310), implicit special members of specializations,
variable templates, unresolved-lookup expressions (a dependent call
`g(t)`), a qualified or `template`-keyword dependent member access
(`B<T>::x`, `t.T::f()`, `t.template get<int>()`), pseudo-destructor
calls, and every construct the first slice lists.

*Third slice (WP-1279): packs, defaults, alias and variable templates,
unresolved names.* Carried since the third slice:

- *Packs.* A template parameter record's flag byte has bit 1 for a
  pack (a type parameter's byte keeps bit 0 for `typename`; a
  non-type parameter's record gains a flag byte after its index, bit 0
  a pack). A function parameter pack of a pattern is a parameter
  record whose `ParamData::PACK` bit the validator accepts in a
  `DEPENDENT_CTX` record only. A pack expansion type `Ts...` is type
  tag 19, `pack(pattern:qref)` (one with a known expansion count is
  WP-1300's, "Expressions in types"); `sizeof...(Ts)` (`SizeOfPackExpr`, the pack's parameter
  record, which must be a pack), `PackExpansionExpr` (its pattern) and
  a fold `(0 + ... + f(xs))` (`CXXFoldExpr`: both optional operands,
  the operator in aux as for a binary operator, the `...`
  location as cold annotation 64) are appended to the kind table. An
  unexpanded pack in an expression's `deps` byte is accepted.
- *Placeholder types in patterns.* A dependent `auto` or
  `decltype(auto)` (a return type deduced at instantiation) is type
  tag 20, `auto(k:u8)`: bit 0 for `decltype(auto)`, bit 1 when the
  placeholder was deduced to the dependent type. A constrained
  placeholder, `__auto_type` and a deduced non-dependent placeholder
  fall back.
- *Default arguments of non-type parameters.* The non-type parameter
  record's flag byte has bit 1 when the default carries a canonical
  profile, followed by `default:u32`, an expression record (or none).
  The expression is a body root of the parameter, written with the
  bodies and patched into the record; the reader builds the parameter
  without it and, once the bodies are built, gives it the expression
  through `set_template_default`, recomputing the profile with
  `profile_expr` when the bit says the writer's argument had one (as
  `act_on_template_default` stores it). A default inherited from an
  earlier declaration is not written again: the reader merges it as
  sema does (below, "Member templates (WP-1292)").
- *Alias templates.* Template kind 2: the pattern is the dependent
  alias record (a `Typedef` record with its alias bit) immediately
  before the template record; the template record carries the `using`
  location as a fifth location word (`using`, 0 for the other kinds),
  so errors in an alias's substitution and "template is declared
  here" point where replay puts them. A type naming an alias
  specialization is type tag 16 whose template is a kind-2 record and
  whose underlying type is the substituted pattern (an alias
  specialization is no declaration, so there is no kind-18 record).
- *Variable templates.* Template kind 3: the pattern is the dependent
  variable record immediately before the template record, its
  initializer an ordinary initializer root; the importer instantiates
  it as after a replay.
- *Named class specializations.* A specialization reference record
  may name a class specialization of `SpecKind::Undeclared` (only
  named, `using B = X<int>;`), which the importer names the same way.
- *Unresolved names.* A dependent call or reference through an
  unqualified, qualified or template-id name (`f(t)`, `iu::f(t)`,
  `g<T>(t)`, `size<T>`, `a + b` resolved to a namespace-scope
  operator function) is `UnresolvedLookupExpr`, appended to the kind
  table: the name (a `pnames` index, or `N_OP + op` for an
  operator-function-id), the candidate set found at definition time
  ([temp.dep.candidate]; each candidate a function, function template
  or variable template record, which the validator checks), and aux 1
  when argument-dependent lookup applies. Cold annotation 128 carries,
  for any expression, the written qualifier (`expr_nns`) and the
  explicit template argument list (`expr_targs`): the qualifier as an
  `Nns` field, the list as `0` for none or `1 + n` then three words per
  argument, `0 qref quals` a type or `1 expr profile` an expression
  record (with its profile bit); other argument kinds fall back with
  "a template argument the image does not carry". Cold annotation 256
  (WP-1284) is the location of the `template` keyword in a qualified
  dependent name (`T::template get<3>`, the templates' `template_kw`,
  [temp.names]/3); in a dependent member access (`t.template get<1>`)
  the keyword is `CXXDependentScopeMemberExpr` aux bit 2 (bit 1 is
  `->`), and the decoder rejects any other aux bit. Instantiation
  redoes lookup exactly as after replay, so argument-dependent lookup
  at the point of instantiation finds the importer's own functions.
  A name whose candidates include a class member, or one sema keeps
  extra state for (a using-shadow or naming class, `ule_found`; an
  implicit member reference, `member_refs`), falls back with "a
  template expression (...)", the form named in the parentheses
  (WP-1314).

The census separates the "a declaration in a template" reason: a
partial specialization ("an explicit or partial specialization"), a
member of a class the image does not carry ("a member of a class
outside the image", a cascade of that class's own reason), and the
rest. Still falling back after the third slice: concepts, constrained
parameters and templates, requires-clauses and requires-expressions,
template template parameters, deduction guides (member templates,
templates in templates, redeclared templates and inherited defaults are
carried since WP-1292, and explicit and partial specializations since
WP-1283, below), non-dependent references
with written template arguments (`size<int>`, `sq<3>`: "a template
argument list"), `DependentScopeDeclRefExpr` (`T::v`),
`UnresolvedMemberExpr`, the `template` keyword in a dependent name,
and dependent array bounds (pack expansions in base specifiers and
friends of classes are carried since WP-1292, below).
WP-1284 carries concepts, constraints, requires-expressions, dependent
names and types, `DependentScopeDeclRefExpr` and deduction guides (see
"Constraints", "Dependent types and names" and "Deduction guides"
below).

**Class template specializations (WP-1283).** `bmi_image/classtempl.rs`
carries a unit's explicit and partial class template specializations
([temp.expl.spec], [temp.spec.partial]). Each one is an ordinary
`Record` record with the template's name and context, listed in a
section after the scopes (record, template record, an optional
template-head, arguments), ascending by record. Neither is in the
lookup table: lookup finds the template.

- *Partial specializations* carry their template-head (the parameter
  records, which precede the record, and the `template`, `<` and `>`
  locations) and their converted arguments, which are types, values,
  or the head's non-type parameters (alone or expanded). The reader
  builds each with `class_partial_spec`, the builder the parser uses,
  so matching ([temp.spec.partial.match]) and partial ordering see the
  same partial specializations in the same order as after a replay.
  The injected-class-name of a partial specialization is a type record
  (tag `Injected` naming the partial's record).
- *Explicit specializations* carry their arguments as written; the
  reader finds or makes the specialization through `get_class_spec`,
  as a use in source does, and declares it explicit there (what
  `act_on_explicit_class_spec` does after its checks). One declared
  and never defined (`template <> struct B<void>;`) stays incomplete.
- A specialization may be declared in a reopened namespace or by a
  qualified name (`template <class T> struct N::A<T, 1>`): its lexical
  context is a namespace record before it (or the translation unit,
  `LEX_TU`), and its head's parameters are in that context.
- A written argument that is a `bool` or integer literal of the
  parameter's type is carried as its converted value (`integral_constant<bool,
  true>`): the two print and compare identically.

**Explicit instantiations (WP-1307).** `extern template struct
X<int>;` and `template struct X<int>;` of a carried class template's
primary pattern, at namespace scope or by a qualified name, make no
record: the writer skips the specialization and its instantiated
members as it skips an implicit instantiation, and writes an entry in
an image section of their own (after the local externs): the
template record, the arguments as written (`ArgRec`s), the
template-name's location, the lexical scope (a namespace record, or
`u32::MAX` for the translation unit) and a byte of owner bits (bit 0
purview, bit 1 exported) with bit 2 set for a definition. A Spec
reference to an explicitly instantiated class is written as an
implicit one's (its importer-side kind comes from the rerun). The
reader reruns each entry in order through `act_on_explicit_class_inst`
(the parser's action), in its lexical scope and with the recorded
owner, once every record and body is built and before the used
specializations are marked used; the members a definition instantiates
are then the replay's. Running at the end of the unit instead of at the
directive changes nothing a valid unit observes ([temp.spec.partial.general]/1,
[temp.expl.spec]/7, [temp.point]/7). The validator checks each entry
names a class template record, a namespace record or `u32::MAX`, and
valid argument types. Still falling back: attributes on the directive
(the attributed reason), an instantiation of a partial specialization
or member template ("an explicit instantiation of a partial
specialization"), of a constrained template, with an argument the
image does not carry ("an explicit instantiation argument the image
does not carry"), in a class or other scope ("an explicit
instantiation in an unsupported scope"; in a namespace that is itself
not carried, the cascade "an explicit instantiation in a namespace
outside the image"), and explicit instantiations of
function and variable templates ("a template specialization").

**Pattern mem-initializers (WP-1310).** A constructor definition in a
class template (or a constructor template's pattern) keeps its
mem-initializers as written (`Ast::pattern_mem_inits`, spec/ast.md
§8.6), not as `CtorInit`s: each instantiation substitutes into them and checks the
result as the parser's action would ([temp.inst]/4,
[class.base.init]). A section of their own (after the explicit
instantiations) lists, per such constructor record in ascending order
(every one since WP-3200, image version 94: a definition without a
ctor-initializer is a row with no mem-initializers),
the `:` location (`NONE` when no ctor-initializer is written) and each mem-initializer: its mem-initializer-id
(since WP-3026, image version 89: tag 0 an unresolved identifier, an
index into `pnames`; 1 a type as resolved; 2 a member by its name,
looked up again in the importing class (a field or an anonymous
union's member; an identifier if lookup finds none); 3 a type written
as an identifier, the type and the name), its first and last token,
whether it is a pack expansion (`B(args)...`) and its initializer (tag
1 a parenthesized list with its parentheses, tag 2 a braced-init-list,
nested at most 64 deep, rebuilt as the type-`void` `InitListExpr` the
parser builds). The expressions are records of the bodies section. The
validator requires a constructor record, valid expression slots,
names and types; the reader installs the list on the constructor once
the bodies are built, before anything can instantiate it. Still
falling back: a mem-initializer whose definition-time check failed
("a mem-initializer that failed its definition-time check", already
diagnosed) and a designated braced-init-list ("a designated
initializer in a mem-initializer"). A constructor template's
function-template record is named `N_CTOR`, as its pattern. A pattern
record's used/referenced flags are applied after its template record
is built (they are monotone, and the template copies its pattern's),
so a referenced pattern does not mark the template. Tests:
`pch-pattern-inits-run.cpp`, `image-pattern-inits-run.cpp` and their
`-errors` pairs, `kind2_declaration_image_pattern_inits`.

**Forms carried by WP-1314 (libc++).** The census reason "a template
expression" is split by form: "a template expression (an unresolved
member reference)", "(a substituted parameter pack)", "(pack
indexing)", "(an expansion statement's element)", "(a name found
through a using-declaration)", "(an implicit member
reference)", "(a name that found a class member)" and "(a name that
found something other than a function or a function or variable
template)"; "a local declaration the image does not carry" names a
local class or enumeration, typedef or alias, using-declaration or
structured binding on its own. Carried:

- *Explicit template arguments of a resolved name* (`e_v<double>`,
  `pick<int>(3)`, [temp.arg.explicit]/1): the `DeclRef` side gains a
  third field, the written argument list as a cold-annotation-128
  `TA` field (`0` for none); the importer puts it on the name's
  `DeclRefExtra` as the parser does.
- *Block-scope static assertions* ([dcl.pre]/10; libc++'s
  `static_assert` in `std::declval`, `__constexpr_wmemchr`,
  `__countl_zero`): a local record with the `Assert` payload (no name,
  no previous declaration, its context the function), the condition
  and message expression records patched in as for a member assertion.
  The unit checked a non-dependent one; a pattern's is checked again by
  each instantiation of its function, so a failing one is diagnosed at
  that instantiation exactly as after replay. A failed one is invalid
  and falls back ("an invalid local declaration").
- *Block-scope typedef and alias declarations* ([dcl.typedef]; 350 of
  libc++'s refused declarations, `using _Ip = ...;` in a body): a local
  record with the `Typedef` payload (its name a `pnames` index, no
  previous declaration, its underlying type written before the record);
  the importer builds it in its function as the parser does, and an
  instantiation substitutes it from the pattern's. A local alias
  template falls back ("a local alias template").
- *Unresolved names that found class members* ([temp.dep.candidate],
  [class.member.lookup]; libc++'s `__test<_Tp>(0)` in
  `__is_referenceable_impl`, `__invoke`'s and `pointer_traits`'
  detection idioms): an `UnresolvedLookupExpr` whose lookup found
  member functions or member function or variable templates is carried
  as one that found namespace members. Its naming class, when the
  lookup recorded one (`holder::pick(t)`), is the new cold annotation
  1024 `NAMING`, an `OD(Ctx)` field valid only on that kind; the
  importer records the found set and naming class as the parser does,
  so access is checked against the same class at each instantiation.
  A lookup through a using-declaration (the found set differs from the
  name's declarations) still falls back ("a template expression (a
  name found through a using-declaration)"), as does an implicit
  member reference.
- *Dependent `decltype` bases* (`struct is_ref : decltype(f<T>(0))`):
  a dependent `decltype` type is a valid dependent base of a pattern.
- *A class sema completed from its first declaration across a
  reopened namespace* (`template <> struct traits<char>;` in one
  namespace block, its definition in the next): the definition's
  record sits at the first declaration, so the writer keeps the class
  open across the reopened namespace's record (a `Namespace` with a
  previous declaration, while members are still to come), which the
  validator accepts inside an open class. Any other declaration between
  the first declaration and the members still closes the class ("a
  class member outside its class definition"; libc++'s
  `char_traits<char>`, whose `<__fwd/string.h>` declares the other
  specializations in between).

**Defaulted comparisons (WP-1314).** A comparison operator defaulted on
its first declaration (`friend constexpr bool operator==(partial_ordering,
partial_ordering) noexcept = default;`, a member `operator==`, one in a
class template; [class.compare.default]) is an ordinary function record:
its type, `constexpr`, deletedness and deferred exception specification
are what the unit's class-completion check left. The `defcmps` section
carries what sema keeps beside it: the `default` keyword's location
(`special.cmp.default_loc`, where the synthesized body goes and its
notes point) and the unqualified operator lookups captured at the
`= default` (`special.cmp.lookups`, records; `NONE` when the unit
captured none). The importer puts both back as soon as the comparison's
record is declared, so a use defines the body as after a replay, and a
deferred exception specification resolves the same way. An
instantiation reads the lookups of its pattern whenever it needs them
(`Sema::cmp_lookups_of`), and that can be while the records are still
read: completing a specialization the unit made evaluates the comparison
when an array bound, a template argument, an exception specification or
the initializer of a member of placeholder type depends on its value
(`template <class T> struct Y { int a[I<T>{{1}} == I<T>{{1}} ? 2 : 3]; };
inline Y<E> y;`, WP-5557; with the lookups restored after all the
records, the importer rejected the program). Every record a lookup names
therefore comes before the comparison's; the decoder rejects an image
where one does not, as it does entries that are not in ascending order
(`validate_defaulted_cmps`). The section's layout is unchanged, but what
a unit stores is not: a kiln before WP-5557 evaluated a template's
comparison, and wrote its bodies and rows, with the operators
argument-dependent lookup alone finds. So the image version became 231 and
that of the carried constants 12 (see their encoding above): an importer
replays the source of a module file with an older image and computes the
constants of an older section again.
Completing the specialization also checks its comparisons and records
their `defaulted-cmp-member` rows (spec/ast.md §18.15), without the
routes of the lookups, which the section does not have. The unit's own
rows have them: at the end of the import `Sema::drop_repeated_cmp_rows`
drops a row of the import, recorded before or after the unit's (a
specialization named before its template is defined can be completed
last), that one of the unit's repeats in everything but the routes. (The
unit's has no cause when the image does not carry the comparison, which
the unit did not use; it takes the dropped row's.) A comparison the image
carries a row of thus has that one row, complete, as after a replay. A specialization the image does not carry is the importer's own
and keeps `routes=incomplete` (spec/ast.md §18.16.4).
Falls back:
an invalid one, a deduced return type ("a defaulted comparison with a
deduced return type"), a `<=>` that declared an implicit `operator==`,
and a captured lookup through a using-declaration or of a declaration
outside the image. The old reason "a defaulted comparison or an
out-of-line defaulted function" is now "an out-of-line defaulted
function". Tests: `pch-defaulted-cmp-*.cpp`,
`image-defaulted-cmp-run.cpp`,
`image-defaulted-cmp-template-{run,replay-run}.cpp`,
`crates/kiln_driver/tests/image_defaulted_cmp.rs` (against a replay,
with the rows), and `defcmp::tests` for damaged sections.

Tests: `pch-local-static-assert-*.cpp`, `pch-local-typedef-*.cpp`,
`pch-member-names-*.cpp`, `image-member-names-run.cpp`,
`pch-reopened-spec-run.cpp`, `image-reopened-spec-run.cpp`,
`image-local-static-assert-*.cpp`, `image-local-typedef-run.cpp`,
`local_static_asserts_and_explicit_args_cross`.

**Smaller forms carried by WP-1310.** Attributes on block-scope
declarations (libstdc++'s `void __terminate() noexcept
__attribute__((__noreturn__))` redeclared in a body) are carried as a
namespace-scope declaration's are, for the attribute kinds the table
lists; an invalid local declaration falls back with "an invalid local
declaration", a local with another flag with "a local declaration with
flags the image does not carry". A class an elaborated-type-specifier
in a member declaration introduces (`struct S { struct D *p; };`,
[dcl.type.elab]/3; `<__locale_t.h>`) is a record of the enclosing
namespace that falls between the class's members: it closes no open
class, and the validator accepts a class declaration with no lexical
context inside a class definition. Parameters of an adjusted type (`<cstdio>`'s `char[L_tmpnam]`,
`<csetjmp>`'s `struct __jmp_buf_tag __env[1]`) carry the type as
written (see the function payload; a requires-expression's parameter
still falls back, its section has no field for it). A builtin function's record
(declared lazily at its first use) may fall among the members of the
class whose member function first used it; the validator accepts it
anywhere (before, the writer's own check refused such an image as "an
internal image inconsistency", `<typeinfo>`, `<limits>`). Enumerations in class templates
(`template <class T> struct is_integral { enum { value = 0 }; };`) carry
their enumerators as dependent (see the enumerator payload). The type
tags for `__int128_t`, `__uint128_t` and `__builtin_va_list`, `aligned`
attributes and locations in the predefined buffers are described under
"Types", "Attributes" and "File table". Tests: `pch-local-attrs-run.cpp`,
`pch-predef-aligned-*.cpp`, `image-predef-aligned-*.cpp`,
`pch-member-enums-*.cpp`, `image-member-enums-*.cpp`,
`pch-builtin-in-class-run.cpp`, `image-builtin-in-class-run.cpp`,
`local_attributes_and_pattern_inits_are_carried`.

**Forms carried by WP-1320.** A redeclaration of a replaceable global
allocation or deallocation function (`void *operator new(std::size_t)`
in libstdc++'s `<new>`, [new.delete]/2) has the implicit declaration sema
makes as its previous declaration; the writer gives it no previous record,
and the reader passes every non-dependent global `operator new` /
`operator delete` record without one through
`act_on_global_new_delete_decl`, as the parser does, which declares the
implicit functions at the same point and finds the one it redeclares. A
variable of a dependent type directly initialized (`fpos __pos(*this);`
in `<bits/postypes.h>`, [dcl.init.general]/16) keeps its `ParenListExpr`
(expression kind 59, its expressions and end location; a braced argument
still falls back). Tests: `pch-global-new-paren-*.cpp`,
`image-paren-init-run.cpp`, `global_new_delete_and_paren_inits_are_carried`.
A non-type template parameter's default argument is carried as an
expression section (`Nttp` flag bit 2, `sect`; its `default` is then the
section) whenever the section can carry it, else as before; the reader
builds it before the records that need it and sets it with its profile.
That lets an explicit specialization that takes the default (`template<>
struct __promote<double>` in `<ext/type_traits.h>`, whose `bool =
__is_integer<_Tp>::__value`, [temp.arg.general]/1) be carried: the
reader rebuilds the default when it converts the arguments. The writer
still refuses ("an explicit specialization using a non-type default
argument") when the default is inherited from an earlier declaration, is
not a section, or instantiated anything at the specialization or inside
the default's text that is not a class without static data members and
member functions (those would be completed only with the bodies, after
the records). Tests: `pch-nttp-default-spec-*.cpp`,
`image-nttp-default-spec-run.cpp`, `nttp_default_explicit_specs_are_carried`.
A dependent class template specialization written with fewer arguments
than parameters (`__is_signed_helper<_Tp>` in `<type_traits>`) has as
its underlying type the dependent specialization completed with the
defaults (`__is_signed_helper<_Tp, is_arithmetic<_Tp>::value>`,
`dependent_spec_canon`, [temp.arg.general]/9); the writer carries that
`TyRec::Tst` (of the same template, itself without an underlying type)
as `under`, and the reader accepts it there. A dependent member type
(`typename X<T>::type`, a `DepTy::Name` or `DepTy::Tmpl`) is a valid
dependent base class. The remaining refusals of the old reason name
their form ("a specialization type: ..."). Tests:
`pch-dependent-default-tst-*.cpp`, `image-dependent-default-tst-run.cpp`,
`dependent_default_specializations_are_carried`.
Explicit class instantiations are listed after the walk, in source
order, not where the walk meets their declaration: that declaration is
the specialization's, made where it was first named (`typedef
basic_ios<char> ios;` in `<iosfwd>`), usually before the namespace block
the instantiation is written in (`extern template class
basic_ios<char>;` in `<bits/basic_ios.tcc>`), which was then not yet
recorded ("an explicit instantiation in a namespace outside the image").
The reader runs the list in order after the bodies, as before. Tests:
`pch-reopened-extern-template-*.cpp`, `image-reopened-explinst-run.cpp`.
A pseudo-destructor call keeps its `CXXPseudoDestructorExpr` (expression
kind 60: the object, the destroyed type, `->` and qualified in aux;
`noexcept(declval<_Tp&>().~_Tp())` in `<type_traits>`). A new-expression
keeps its `CXXNewExpr` (kind 61, with a side record of the allocated
type, array bound, initializer, placement arguments, allocation and
deallocation functions and type location; the initialization style in
aux, `::`, array form and written array in the bits). One of the
implicitly declared global allocation and deallocation functions
([basic.stc.dynamic.general]/2) that a body names is an `Implicit` record
of kind 7 (`GLOBAL_OP_KIND`), unnamed and at global scope, listed in the
scope section's allocation function list with its operator and its
position among the implicit `operator` functions of that name sema
declares (`declare_global_new_delete`, in declaration order); the
importer declares them as a new-expression would and takes the one at
that position. A declaration reference's side record also carries its
explicit template arguments (`std::declval<void*>()`, an `F::TA` token;
none is a zero count), which were refused as "a template argument list".
Tests: `pch-new-dtor-targs-*.cpp`, `image-new-dtor-targs-run.cpp`,
`global_op_records`.
A block-scope `static_assert`, typedef or alias declaration
(`declval`'s assertion and `__call_is_nt`'s `using _Up = ...` in
`<type_traits>`, [dcl.pre]/10, [dcl.typedef]/2) is a local record like a
variable: its context is the function record, it is named from the
private name table and its `DeclStmt` names it (`Dc::Local`). The
assertion's payload is the namespace-scope one, patched by the roots
walk; the alias records its underlying type before itself (its own type
names it). Validation accepts `Assert` and `Typedef` payloads among the
locals. Tests: `pch-local-decls-*.cpp`, `image-local-decls-run.cpp`,
`local_asserts_and_aliases_are_carried`.
A GNU complex type (`_Complex double`, `__complex__ float` in
`<complex>`) is a type record of tag 23 holding its element type; the
reader interns it with `complex`. Tests: `pch-complex-types-*.cpp`,
`image-complex-types-run.cpp`, `complex_types_are_carried`.
A canonical template type parameter type that no parameter declaration
names (the adjusted type of a dependent array parameter, `const T a[2]`,
[dcl.fct]/5) is a type record of tag 24 holding its depth, index (both
u32) and pack byte; the reader interns it with
`canon_template_type_parm`. Tests: `pch-dependent-array-params-*.cpp`,
`image-dependent-array-params-run.cpp`,
`dependent_array_parameters_are_carried`.
The §6 deduplication keys of a header loaded from the image are WP-1353's
(below).

**Forms carried by WP-1342 (template declarations).** The writer is
`bmi_image/tttp.rs` (template template parameters and template-name
arguments) plus additions to `classtempl.rs`, `constraints.rs`,
`deptypes.rs`, `spec.rs` and `body.rs`. The census reason "a template
parameter the image does not carry" is now "a template parameter outside
the image" (a parameter whose own record was refused for another
reason, counted as a cascade); "a template" no longer names a template
template parameter.

- *Template template parameters* ([temp.param]/1, [temp.arg.template]).
  A `TemplateTemplateParm` is a dependent record of kind 27 (`K_TTTP`),
  after the records of its own parameters (one level deeper, in the
  same context): u16 depth, u16 index, a flag byte (bit 0 pack, bit 1
  `typename` written, bits 2.. the parameter kind: 0 type, 1 variable,
  2 concept template, P2841), u32 first token (or `NONE`), u32
  `template`, `<` and `>` locations, u16 depth of its own head, a
  counted list of its parameter records, and its default as a record
  and a pack word (`NONE`, 0 for none). The validator claims its
  parameters (earlier, same context, depth = its head's depth, index =
  position) and checks the default names an earlier template or
  template template parameter record. The reader builds the head with
  `template_param_list`, the parameter with `template_template_parm` and
  `set_ttp_kind`, and the default with `template_name_for`. A template
  record's, a partial specialization head's and an enclosing
  parameter's lists may name it where they name `Ttp`/`Nttp` records.
  Refused, each under its own reason: a parameter written without
  `class` or `typename`, a constrained one, one whose own head has a
  requires-clause, and a default that is not a template name.
- *Template-name arguments.* An argument naming a template is
  `ArgRec::Template(record, pack)` (argument tag 3: u32 record, u32
  pack word: 0 plain, 1 `TT...`, k + 2 an expansion of k elements); the
  record is a class, alias, variable, function or concept template or
  a template template parameter. A dependent template name
  `nns::template name` (`__xref<_Tp>::template __apply`) is
  `ArgRec::DepTemplate(type, pack)` (tag 4): `type` is a dependent type
  record `nns::template name<>` (`DepTy::Tmpl` without arguments) that
  the writer adds for it, from whose `DependentTemplateSpecialization`
  the reader takes the qualifier and name back as
  `TemplateName::DependentIdentifier`. In the class specialization
  section the same arguments are tags 4 and 5; in a body's template
  argument list (`F::TA`) they are kinds 3 (record, pack) and 4 (type,
  pack), not inside an expression section. `TT<args>` of a template
  template parameter is a dependent `TyRec::Tst` naming the parameter's
  record, its arguments as written, no underlying type.
- *Constrained templates* ([temp.constr.decl]). A class or variable
  template whose parameters are constrained or whose head has a
  requires-clause, and every partial specialization with either, is
  carried: a partial specialization's requires-clause is a constraint
  record of kind `K_HEAD` (1) on the specialization's record, built
  into the specialization's parameter list by the reader. (Explicit
  specializations of a constrained template stay refused, "a
  specialization of a constrained template", WP-1344.)
- *Member partial specializations* ([temp.spec.partial.general]/7). A
  partial specialization of a member template, of a class or of a
  class template pattern at any depth, is listed in the class
  specialization section like a namespace-scope one; its head's depth
  is its template's (`Template` record `depth`), which the validator
  requires of each head parameter and the reader passes to
  `template_param_list`. Its parameters' context is the class.
- *Qualified and parameter class template deduction*
  ([dcl.type.class.deduct]). `DepTy::Deduced` (dependent type tag
  `T_DEDUCED`) gains, after the deduced type, a byte: 0 unqualified, 1
  qualified, 2 qualified with `template`, then (for 1 and 2) the
  qualifier's steps; the reader rebuilds `TemplateName::Qualified` over
  the template's name. Its template may also be a type template
  template parameter's record (unqualified), named with
  `template_name_for` (`decltype(_Cont(std::declval<_Rg>()))`).
- *Names found through using-declarations* ([namespace.udecl]/1). An
  unresolved name whose lookup found using-shadows (`using
  std::pow;` then `pow(x, y)` in a function template) carries what it
  found as the body cold annotation `COLD_FOUND` (bit 2048, after
  `COLD_NAMING`, which it requires): an `F::DL` of `Dc::Lookup` as long
  as the name's declarations, the shadow records (or the declaration
  where lookup found it directly). The reader restores sema's
  `ule_found` from it, so instantiation sees the same set.

Tests: `pch-template-template-parm-run.cpp`,
`pch-constrained-partial-spec-*.cpp`, `pch-member-partial-spec-*.cpp`,
`pch-using-shadow-call-*.cpp` (cpp.include, with `Inputs/` headers);
`template_template_parameters_are_carried`,
`constrained_partial_specializations_are_carried`,
`member_partial_specializations_are_carried`,
`using_shadow_calls_and_qualified_deduction_are_carried` (kiln_driver
`pch_decls`); `template_template_parameters_round_trip`,
`rejects_corrupt_template_template_parameters`, and the qualified
`Deduced` cases of `dependent_types_round_trip` /
`rejects_corrupt_dependent_types` (kiln_sema).

**Forms carried by WP-1343 (function bodies).** Each form below was a
census refusal of a function body or of a type in a declaration.
- *Parameters in types.* A function's parameters get their section
  numbers before its type is written, so a trailing return type or
  `noexcept` operand that names one (`-> decltype(__x + __y)`,
  [basic.scope.param]) is the parameter word `PARAM | k`. A type inside a
  requires-expression may name the requirement's own parameters
  (`requires (T& t) { typename decltype(t.f())::type; }`): those are
  `PARAM | REQP | k`, numbered in the scope section's requirement
  parameter list. A local declaration in a type stays refused ("an
  expression in a type naming a parameter or local declaration").
- *New expression kinds* (appended to `EXPR_KINDS`, 62-68):
  62 `CXXRewrittenBinaryOperator` (`[E, EL]`: the semantic form and the
  written operands; aux the written operator, [over.match.oper]/8); 63
  `CXXDeleteExpr` (`[E, OD(Value)]`: the operand and the deallocation
  function; aux whether it is passed the size and the alignment, at most
  3; `::` and `delete[]` in the flags); 64 `CXXTypeidExpr`
  (`[Qt, Z]` for a type operand, flag bit 4, else `[E, Z]`; aux is the
  potentially-evaluated bit); 65 `CXXDynamicCastExpr` and 66
  `BuiltinBitCastExpr` (casts: `[E, Path]`, aux the cast kind); 67
  `AtomicExpr` (`[EL, Z]`, aux a `__atomic_*` / `__c11_atomic_*` form
  `builtin::atomic::form` accepts); 68 `ArrayTypeTraitExpr` (`[Qt, Z]`,
  aux `__array_rank` or `__array_extent`).
- *New statement kinds* (`STMT_KINDS` 18-19): 18 `CXXTryStmt` (`[S, SL]`:
  the block and the handlers); 19 `CXXCatchStmt` (`[OD(Var), S]`: the
  exception declaration, none for `...`, and the handler). The exception
  variable is a local `Var` record with spec bit 11 (`exception_var`).
- *Cold annotations* (from the end of the bit set, after WP-1342's 2048 `COLD_FOUND`;
  `COLD_ALL` is 32767): 4096 `COLD_MEMBER` on a `MemberExpr` only: its qualifier, found
  declaration and explicit template arguments (`(Nns, OD(Found), TA)`,
  `this->Base::m()`); 8192 `COLD_ARRAY` on an `ArrayTypeTraitExpr` only:
  the dimension expression and the value's low and high words (`(OE, Raw,
  Raw)`); 16384 `COLD_PACK` on an `IntegerLiteral` only: the pack a
  `sizeof...` folded to it came from (`D(Pack)`). Each bit on any other
  kind is invalid.
- *Union initializers.* The `InitList` side record gains a third field,
  the initialized union member (`OD(Field)`, `U u{5}`, [dcl.init.aggr]/16).
- *Block-scope using family.* A using-declaration, its shadows, a
  using-directive, a using-enum-declaration and a namespace alias at block
  scope ([namespace.udecl], [enum.udecl], [namespace.alias]) are local
  records like a block-scope typedef: context the function record, name
  from the private table, `DeclStmt` naming them (`Dc::Local`). A shadow's
  target, a directive's namespace and an alias's namespace are earlier
  non-local records (a shadow's of the same name); a using-enum names an
  earlier defined enumeration. The importer never adds a block-scope
  directive to the function's own using-directive list.
  Since WP-6501 (`IMAGE_VERSION` 291) the record of a block-scope
  using-declaration or using-enum-declaration is followed by a record of
  each of its shadows, in introduction order. A shadow's `using` word names
  that declaration, and its `named` word the shadow the lookup found, as at
  namespace scope. Both are earlier records of the shadow's name, `using`
  one of the same function and `named` one of no function; the shadow of a
  using-enum-declaration is one of an enumerator instead. `prev` is none,
  also for a repeated using-declaration. An instantiation introduces
  these targets (sema-templates.md §5.5). When one of the shadows cannot be
  carried, none of them names its declaration: the importer then has no
  list, and an instantiation looks the name up. The body stays in the image.
  Such a lookup sees what the module declares after the template, so the
  outcome can depend on the route: the unresolved target of a
  `using_if_exists` has no record, and `export module m; export namespace n
  {} export template <class T> int f(T) { using n::later
  __attribute__((using_if_exists)); return 1; } export namespace n {
  namespace later {} }` with `f(1)` in the importer is an error from the
  image ("using declaration cannot refer to a namespace") and accepted from
  the replayed source, as in clang (WP-6610).
  An instantiation makes the shadows of a using-enum-declaration from the
  enumeration, with or without a list.
- *Structured bindings.* A block-scope decomposition is its `Var` record
  followed by one `Binding` record per name (decl tag 28, `K_BINDING`, after WP-1342's 27 `K_TTTP`: a
  flag byte and type, then the decomposition variable, the holding
  variable or `NONE`, and the binding expression set from the body's root
  list, `Root::Binding`); bindings are local only ("a structured binding
  outside a block" otherwise) and a binding pack stays refused. The
  importer groups consecutive bindings by decomposition and sets them
  with `set_decomposition` / `set_binding`.
- *Types.* Tag 25 `Placeholder` (a flag byte, bit 0 `decltype(auto)` and
  bit 1 pack, at most 3; the deduced type, `NONE` or the dependent mark
  `{ty: NONE, quals: 0}`; the type-constraint's concept record, `NONE` for
  none; its written arguments, none without a concept): a deduced or
  constrained `auto` (`std::integral auto`). Tag 26 `Atomic` (the value
  type): `_Atomic(T)`.
- *Constants.* A body constant may be tag 4, a pointer (its type; a base
  of byte 0 variable record, 1 function record, 2 lifetime-extended
  temporary record, 3 `type_info` type, 4 earlier aggregate constant; the
  byte offset as a `u64`; an optional designated type; the past-the-end
  byte), or tag 5, an aggregate as the Oven freezes it (its type, its
  bytes, then the pointer-like subobjects as (offset, earlier pointer or
  null constant), the padding ranges and the active union members as
  (offset, `Field` record)). A type's or argument's section carries
  neither when it names a declaration. A variable's evaluated value stays
  recomputed. `strong_ordering::less` and `source_location::current()`
  are such constants.

The forms still refused under this WP's reasons: lambda expressions and
local classes and enumerations (their records are classes whose context
is a function), a designated initializer ("an expression the image does
not carry yet (a designated initializer)"), a default argument used on a
call of a function template specialization ("a local declaration the
image does not carry (a specialization's parameter)"), and a dependent
vector type. Tests: `pch-body-forms-*.cpp`, `image-body-forms-run.cpp`,
`body_expression_forms_are_carried`,
`try_blocks_and_local_usings_are_carried`,
`structured_bindings_and_union_inits_are_carried`,
`constants_atomic_and_placeholder_types_are_carried`,
`specialization_default_argument_is_refused`.

**Forms carried by WP-1344 (specializations).** The writer's additions
are `bmi_image/constrspec.rs`, `specinit.rs`, `selfbase.rs` and
`builtintempl.rs`, plus `spec.rs`, `classtempl.rs`, `explinst.rs` and
`body.rs`. Census reasons that named one cause for several forms are
split by form (`<reason>: <form>`), so what remains says what it is.

- *Packs in a specialization's arguments* ([temp.arg.general]/9).
  A `Spec` record's converted argument list may hold
  `ArgRec::Pack(n)` (argument tag 5, u32 n): the next n arguments are
  the pack's elements, flat, only at the top level of the list
  (`_List<unsigned char, unsigned short, ...>`). The validator checks
  each element against the pack parameter's kind. The reader passes a
  class template's elements flat as written arguments to
  `get_class_spec` and a function template's as one
  `TemplateArg::pack`.
- *Values of enumeration type* ([temp.arg.nontype]). An
  `ArgRec::Value` (in a `Spec` record, an explicit specialization or
  an explicit instantiation) may have an enumeration type record as
  well as an unqualified builtin integral type (`mtx<multi>`,
  `rf<fmt::map, T>`).
- *Explicit specialization arguments as written*
  ([temp.expl.spec]). An explicit specialization's argument that is
  not a converted integer (`get<0>` for a `size_t` parameter,
  `gcd<0, 0>` for `long` ones) is an expression section: class
  specialization argument tag 6 (u32 section, u8 profile 0 or 1), also
  inside a partial specialization's pack. The validator requires its
  section's records and types before the specialization's record; the
  reader builds the section while it builds the record (its types
  first, as a section cannot be built while another is) and
  `get_class_spec` converts it again. Since WP-3100 that is only an
  argument whose converted value the image cannot hold as a value
  (a pointer, a class): see "Arguments as written" below.
- *Non-type parameter pack expansions in a partial specialization's
  arguments* (`__static_max<_I0, _I1, _In...>`): the same tag 6, a
  section holding the `PackExpansionExpr`.
- *Specializations of constrained templates* ([temp.names]/8). A
  specialization of a template whose constraints are its own (a
  requires-clause on its head, type-constraints on its parameters) is
  carried: the unit made it, so it satisfied them, and the reader's
  `get_class_spec` finds the same specialization before the
  constraints are patched in. A specialization the unit completed
  stays refused when its template has a constrained partial
  specialization or a constrained member (a trailing requires-clause,
  a member template's constrained head), at any depth of the pattern:
  the reader would complete it before those constraints exist
  ("a specialization of a constrained template: completed, with a
  constrained partial specialization" / "... with a constrained
  member").
- *Member typedefs of specializations*. A type naming a member
  typedef of a carried specialization is `TyRec::Typedef` of the
  member's `Member` record (whose pattern payload may be a `Typedef`),
  and a base naming one is checked as the specialization's
  (`__make_unsigned_selector`'s `using __type = ...` through a base).
- *Static data member initializers of class template patterns*
  ([class.static.data]/4). The in-class initializer of a static data
  member of a carried pattern is an expression section when one holds
  it: bit 31 (`INIT_SECT`) of the `Var` record's `spec` word, `init`
  then the section. The reader builds it with the record, so a
  specialization the reader completes while it builds the records
  (`template <class T, bool = (A<T>::n > 2)> struct B;` named in a
  completed class) sees the value. This fixes a pre-existing
  divergence (the default argument was converted without the
  initializer).
- *Self-referential pattern bases* (`__common_reference_impl`,
  `template <class T> struct chain : chain<T *> {};`). A class
  template's record is just after its pattern's, so a pattern base
  naming the template names a later record: the pattern's `RecDef`
  then has bit 63 (`BASES_AFTER`, above the `DefinitionBits`), the
  validator checks its bases as if they were record `i + 1`'s (that
  record must be the template, its pattern `i`), and the reader gives
  the class its bases right after it builds the template, before any
  member.
- *Builtin templates* (`__make_integer_seq`, `__type_pack_element`,
  and since WP-1740 `__builtin_common_type`). Every unit declares them,
  so a dependent specialization names the importer's: an `Implicit`
  record of kind 8, 9 or 12 (unnamed, at global
  scope, no flags or owner), named by a `TyRec::Tst` with no
  underlying type and its arguments as written. A non-dependent one
  stays refused ("a builtin template's specialization that is not
  dependent").
- *Exception specifications naming specializations*. The writer's
  `prescan` also writes a function's whole type, so a specialization
  its `noexcept` expression names is recorded before the function's
  record (`noexcept(noexcept(std::declval<const _Swap&>()(...)))`).
- *Order*: the specialization reference records a body's walk names
  are written in source order (they were last-first), as replay
  instantiates them.

Tests: `pack_arguments_are_carried`,
`member_typedefs_of_partial_specializations_are_carried`,
`specializations_of_constrained_templates_are_carried`,
`explicit_specialization_value_arguments_are_carried`,
`self_referential_pattern_bases_are_carried`,
`static_member_initializers_read_during_completion`,
`partial_specialization_pack_arguments_are_carried`,
`exception_specifications_naming_specializations_are_carried`,
`builtin_template_specializations_are_carried` (kiln_driver
`pch_decls`: census without refusals, image equals replay under
`check`, the program runs); `kind2_declaration_image_fallback`
(modules_bmi: a completed specialization with a constrained member is
refused); `self_bases_and_builtin_templates_round_trip`,
`rejects_corrupt_self_bases_and_builtin_templates` (kiln_sema).

**Forms carried by WP-1345 (declarations and class members).** Each
form below was a census refusal of a declaration or class member; new
tags come from the end of each enumeration.
- *Dependent using-declarations.* `using B<T>::f;` and `using typename
  B<T>::type;` in a class template ([namespace.udecl], [temp.dep.type])
  are decl kind 29 `K_DEP_USING`: a flag byte (bit 0 `typename`) and the
  qualifier's steps; the name is the header's (an identifier, an
  operator, or `N_CTOR` for an inheriting declarator `using B<T>::B;`,
  [class.inhctor.init], which the importer names again from the rebuilt
  qualifier's canonical type and does not enter in lookup). The typename
  form's type is dependent type tag 6 `T_USING` (the record). A class
  template pattern whose inherited constructors all come from such
  declarators keeps `HAS_INHERITED_CTOR` in its definition bits. A pack
  and a conversion-function name stay refused.
- *Attributes.* `preferred_name(T)` (attribute op `Type`: the attrs
  section gains a trailing vector of type references), `diagnose_if(cond,
  msg, kind)` and `enable_if(cond, msg)` (conditions in the body root
  list, like the other expression attributes).
- *`explicit(expr)`.* Constraint-patch kind 4 `K_EXPLICIT` on a function
  record: the operand, patched into `cold.explicit_expr` with the
  constraints ([dcl.fct.spec]/3).
- *Names.* A literal operator (`operator""_x`, [over.literal]) is name
  word `N_LIT | k` (`N_LIT` = `0x8000_0000`, `k` the suffix's identifier);
  a conversion function template is named by `N_CONV` like its pattern.
- *Invented template parameters.* An abbreviated function template's
  invented type parameters ([dcl.fct]/22) carry `IMPLICIT` in their
  record flags.
- *Defaulted members of patterns.* A member of a class template pattern
  defaulted on its first declaration is a function record like any
  other; its definition is made when an instantiation uses it.
- *Implicit members of specializations.* Each implicitly declared
  special member of a complete class template specialization reference
  is an `Implicit` record whose context is that reference, in member
  order (a body naming one writes the members sema declared before it
  first, so overload candidates are listed as in replay); the importer,
  which instantiated the class at that reference, declares each again as
  sema does lazily and defines it when it was used. A specialization
  whose members have `explicit(expr)` is carried like any other: the
  importer resolves the specifier when overload resolution asks, after
  the constraint patches.
- *Explicit specializations named before their declaration.* When a
  declaration names an explicit specialization of a class template
  before `template <> struct X<...>` declares it (sema makes it at the
  first name and specializes it in place), the writer visits the
  specialization just before its first member, where replay declares
  it; the declarations in between name it through an incomplete
  specialization reference.
- *Anonymous unions and structs* ([class.union.anon]). The unnamed
  member class keeps `ANONYMOUS` (definition bit `ANON_BIT`) on a record
  with name `NONE`; its unnamed object member is decl kind 30
  `K_ANON_OBJ` (the class record), and each name it injects is decl kind
  31 `K_INDIRECT` (the object record; the importer finds the indirect
  field the class definition made, by name). A constructor's member
  initializer may name a member of an anonymous member (`Field`, init
  kind 2) or an indirect field (init kind 3).
- *Using-enum in a class* ([enum.udecl]). A non-dependent class's
  `using enum E;` is its `UsingEnum` record and the enumerator shadows
  it introduces are `Shadow` records in the class, each with its access.
  Other class-scope using-declarations stay refused.
- *Conversion names in dependent member access.* The name word of a
  `CXXDependentScopeMemberExpr` naming `operator T` (`__d.operator
  basic_string_view<C, T>()` in a requires-expression) is `0x8000_0000
  | ty << 3 | quals` (the type index below `2^27`); the importer names
  the conversion to the rebuilt type's canonical type.
- *Out-of-line members of nested classes.* A member of a class nested
  in a class template or partial specialization defined outside it
  (`template <class C> basic_ostream<C>::sentry::sentry(...)`) is
  preceded by every enclosing template-head's parameters, as WP-1292's
  out-of-line member templates are. An out-of-line partial
  specialization of a member class template (`template <class R> struct
  fb::res<R&> { ... };`) is a class record whose context is the closed
  class, with lexical context the namespace and no previous
  declaration.
- *Explicit object member functions* ([dcl.fct]/6). Function specifier
  bit 20 (`explicit_object`); the first parameter's flags carry
  `ParamData::EXPLICIT_OBJECT`, which no other parameter may.
- *Block-scope function declarations in templates.* `extern T* f();`
  in a member of a class template (`polymorphic_allocator()`'s
  `get_default_resource`) is a local function record written in
  declaration order with its previous declaration; sema keeps it out of
  `local_externs`, and so does the image.
- *Attributes on explicit instantiations.* Plain-word attributes written
  on `template class` / `extern template class` (`visibility`, libc++'s
  `_LIBCPP_EXTERN_TEMPLATE_TYPE_VIS`) are a second trailing vector of the
  attrs section, keyed by the instantiation's index in the explicit
  instantiation section; the importer appends them to the
  specialization after running the instantiation. Attributes the
  specialization took from its template's declarations are made again
  by the instantiation.
- *File-scope `asm`* ([dcl.asm]). Decl kind 32 `K_ASM`: the string
  literal, a body-section expression patched in with the bodies (the
  importer declares a placeholder and sets the string with
  `set_file_scope_asm_string`).

Still refused in this bucket: a non-word attribute with arguments on an
explicit instantiation (`deprecated("...")`; the argument-less
`__attribute__((__deprecated__))` is WP-1353's), a dependent using pack
or conversion-function name. (A non-dependent using-declaration of a
base member in a class, an explicit specialization of a member class
template defined out of class and a non-template out-of-line defaulted
special member are WP-1353's.) Tests: `crates/kiln_driver/tests/pch_decls.rs` and the corpus
pairs `cpp.include/pch-decl-forms-run.cpp`,
`module.interface/image-decl-forms-run.cpp`.

**Arguments as written (WP-3100, WP-3102).** The importer builds the
records before any body (§11.11 "Laziness, measured"), so it cannot evaluate a
call of the module's functions while it builds them: before WP-3100 an
explicit specialization `template <> struct P<int, f(2)>` of a module
interface failed in the importer with "undefined function 'f' cannot be
used in a constant expression", because its argument was carried as the
expression written and converted again by `get_class_spec`. Decided: the
image carries the converted value and the importer never re-evaluates,
rather than carrying `f`'s body for the record phase. The value is what
the specialization is (its identity, matching and printing read only
the converted arguments, [temp.type]/2); the expression is only what a
client reads; and building bodies during the record phase would undo
their laziness and still fail for a function the unit only declared
there. So:

- an explicit class specialization's non-type argument whose converted
  value is an integer, `bool` or enumeration value (`ArgRec::Value`) is
  carried as that value, whatever was written (`f(2)`, `'a'`,
  `sizeof(int)`); the written defaults count and pack handling are
  unchanged (the list is still one argument per written one);
- one whose value the image cannot hold stays an expression section
  converted again, as WP-1344 made it, unless evaluating it calls a
  function other than a builtin (a call, an overloaded operator, a
  constructor that is not trivial, a user-defined literal, a default
  argument): the writer refuses it ("an explicit specialization argument
  the image does not carry: a call whose value is not an integer", the
  unit replays) instead of an importer that cannot evaluate it
  (`template <> struct Q<g()>` with `constexpr const int *g()`);
- partial specializations, variable specializations and explicit
  specializations of function templates already carried converted
  arguments.

Every entry of the specialization section (`cspecs`, class, variable and
function specializations alike) ends with its arguments as written
(spec/ast.md §8.3, WP-3102), the declaration's
`TemplateTables::args_as_written` row: a byte 0 (no row: a function
specialization whose arguments are all deduced, or a row with an
argument no section can hold), 1 (the row is the entry's argument list,
an explicit class specialization with no expression argument), or 2
then a count and the arguments, tags as for the entry's arguments
without head parameters (tag 2) or packs (tag 3): types, values,
templates, and every non-type argument as written an expression section
(tag 6), never its value. An explicit class specialization's
expression argument already carried as a section shares it. The
validator checks the sections as an explicit specialization's (records
and types before the entry's record). The importer builds the sections
when it builds the declaration and records the row
(`set_args_as_written`) without converting it: the row is read, never
evaluated. A partial specialization's row names its head's parameters
in its sections (dependent expressions with their profile flag).

A non-dependent written array bound (spec/types.md §7.2 "Written
bounds", WP-3015) is carried the same way (WP-3102): an expression type
record `WrittenArray` (tag 8: element, value, section), which the
importer builds as a constant array keeping the section's expression as
`size_expr`, unmarked; a bound no section can hold (one naming a later
declaration, a local) is written as the value alone, as before. An
adjusted array parameter's `Decayed` sugar (WP-3101) is the existing
`Decayed` record, now for every written bound. `IMAGE_VERSION` 95.
Tests: `crates/kiln_parse/tests/written_args_image.rs` (an importer and
a PCH snapshot read back the source unit's written arguments and
bounds), `tests/conformance/dcl.array/written-bound-module-run.cpp`,
`tests/conformance/temp.expl.spec/explicit-spec-call-argument-module-run.cpp`.

**Forms carried by WP-1352.** The writer's additions are
`bmi_image/latedef.rs`, `varspec.rs` and `fnspec.rs`, plus `spec.rs`,
`classtempl.rs` and `body.rs`. Four side sections follow `defcmps`, in
this order: `lheads`, `fexpl`, `fsuses` (the `cspecs` section gains
function entries).

- *Specializations declared, then defined* ([temp.expl.spec]/7,
  [temp.spec.partial]/1). Sema has one declaration for
  `template <> struct ch<char>;` and its later definition, so the walk
  meets it where it was declared, before the records its definition
  names. The listed record (`cspecs`) is then a declaration only; the
  definition is a second `Record` record with a definition and `prev`
  the listed record, written when the walk reaches the definition's
  first member. The validator requires the same name, the listed record
  without a definition, and a definition. A redeclared partial
  specialization (`tuple_element<I, tuple<T...>>`, `hash<bitset<N>>`)
  is the same, its definition's own template-head in `lheads`: `u32 n`,
  then per entry `u32 rec, tloc, langle, rangle`, `u32 k`, k parameter
  records (written just before `rec`, claimed by it). An explicit
  specialization's definition has no entry. The reader defines the
  specialization it made for the listed record, as the parser does.
  A specialization a declaration named before it was declared (what
  sema made in between comes first in the source) is WP-1345's
  instead: visited just before its first member, no late record.
- *Variable template specializations* ([temp.inst]/7). An implicit
  specialization of a carried variable template (`e_v<double>`) is a
  `Spec` record of template kind 3, never complete, its converted
  arguments as a class template's (packs flat). The reader declares it
  with `get_var_spec`; the initializer comes with the bodies and is
  instantiated in `image_mark_specs`, a constant one at once. A body's
  `DeclRefExpr` naming it names that record (`dc_ok` accepts template
  kind 3). (A template with partial specializations or constraints was
  refused until WP-1358: the selection is kept in `psels`.) Still
  refused (WP-5051), because `get_var_spec` deduces such a
  specialization's type from its initializer at once
  ([dcl.spec.auto.general]/11, [dcl.type.class.deduct]/1), while the
  reader reads the records, before the pattern's initializer comes with
  the bodies (it was rejected as not constant, or zero-initialized):
  - "a variable template specialization of a placeholder type": the
    pattern's declared type has a placeholder (`auto`, `auto&`,
    `const auto*`, `decltype(auto)`, a constrained `auto`; a static data
    member template's too), deduced by the pattern already or not (its
    canonical type is then no placeholder, but its `VarSpec` placeholder
    kind, which the specialization takes, is set), or the specialization's
    placeholder kind is set;
  - "a variable template specialization of a deduced class type": the
    pattern's declared type is a class template placeholder still to
    deduce or deduced as dependent (`template <class X> constexpr W v =
    W(X{});`). One the pattern deduced (`W(sizeof(X))`) is a class type,
    named as a written one, and carried.
  The pattern is the one the unit selected, as the reader's
  specialization takes its specifiers and type from that pattern (the
  image keeps the selection): a placeholder partial specialization makes
  only its own specializations refused, and one of a placeholder primary
  selected for a typed partial specialization is carried. An explicit
  specialization is a declaration of its own, deduced as any variable,
  and carried (`tests/conformance/module.interface/image-var-placeholder-run.cpp`,
  `modules_bmi.rs` `kind2_declaration_image_placeholder_var_specs`).
- *Declaration order*. Implicit variable and function template
  specializations at namespace scope are written where the walk meets
  them (`var_spec_at`), so the importer makes them in replay's order
  (a namespace's member list, a template's specialization list, losing
  overload candidates included). One the image cannot name is left to
  its users, as before.
- *Template arguments in type expressions*. A type expression section
  may hold template arguments of kinds 3 and 4 (a carried template, a
  dependent template name; `is_valid_expansion<_Templ, ...>`,
  `tuple:2933`), each naming its record.
- *Explicit instantiation declarations of function templates*
  ([temp.explicit]/11, `extern template ostream& __ostream_insert(...)`).
  The specialization is a `Spec` record of template kind 0 at its place
  in the walk, listed in `fexpl`: `u32 n`, n ascending record numbers.
  The reader sets its kind and point of instantiation (the record's
  location) as `act_on_explicit_function_inst` does. An explicit
  instantiation definition stays refused ("a template specialization:
  an explicit instantiation definition").
- *Explicit instantiation declarations of single members*
  ([temp.explicit]/3, `extern template basic_string<char>::basic_string(
  const basic_string &)`). There is no declaration for the directive:
  the walk writes the `Member` record of every member function so
  instantiated (used or not), its `loc` the directive's, listed in
  `fexpl`. The reader updates the member's `MemberSpecInfo` as
  `act_on_explicit_member_inst` does. A definition stays refused.
- *Explicit specializations of function templates*
  ([temp.expl.spec], `template <> double __do_strtod<double>(...)`).
  The written declaration is a `Function` record with no
  `prev`, listed in `cspecs` as a template kind 0 entry (no head,
  converted arguments, one per parameter, no pack). Bodies naming the
  specialization name that record. `fsuses` keeps what the unit's uses
  set on the specialization: `u32 n`, then per entry `u32 rec, u8
  bits` (bit 0 `USED`, bit 1 `REFERENCED`, nonzero), ascending, rec a
  listed function entry. The reader finds or makes the specialization
  with `get_function_spec`, marks it explicit, adopts it as the written
  declaration (WP-3996) and, after the bodies, applies `fsuses`.
  A written specialization's `Function` record carries no defaults.
  Once the primary template's expressions are available, the reader
  restores inherited `deprecated` and `nodiscard` messages and defers
  the specialization's inherited defaults. A carried `CXXDefaultArgExpr`
  can name a written-specialization parameter through a `PARAM` index.
  The reader instantiates the default for that use (image version 126).
  Still refused: one declared more than once, one with a pack
  argument, one not at namespace scope ("a template specialization:
  ...").
- *Substituted parameters of uncarried templates*. A
  `SubstTemplateTypeParm` whose template has no record (a variable or
  function template specialization's, an uncarried alias's) with an
  unqualified replacement is written as the replacement, which is how
  it prints (`optional:508`).

Tests: `declared_then_defined_explicit_specializations_are_carried`,
`redeclared_partial_specializations_are_carried`,
`variable_template_specializations_are_carried`,
`template_arguments_in_type_expressions_are_carried`,
`explicit_function_instantiation_declarations_are_carried`,
`explicit_function_specializations_are_carried`,
`explicit_member_instantiation_declarations_are_carried` (kiln_driver
`pch_decls`: census without refusals, image equals replay under
`check`, the program runs, diagnostics after the header as after a
replay); `kind2_declaration_image_wp1352_forms` (modules_bmi);
`late_definitions_round_trip`, `rejects_corrupt_late_definitions`,
`function_specializations_round_trip`,
`rejects_corrupt_function_specializations` (kiln_sema); corpus
`cpp.include/pch-declared-specializations-{run,errors}.cpp` and
`module.interface/image-declared-specializations-run.cpp`.

**Forms carried by WP-1353.** The writer's additions are in
`bmi_image/spec.rs`, `deptypes.rs`, `scope.rs`, `attrs.rs` and the new
`dedup.rs`, `classusing.rs`, `outerspec.rs`, `oodefault.rs` and
`diagif.rs`. One side section, `dedup`, follows `fsuses`.

- *A template named through a qualifier* ([temp.names]/3,
  `typename _OrImpl<...>::template _Result<...>` in libc++'s
  `<__iterator/iterator_traits.h>`, `typename holder::template box<T>`).
  A specialization whose template name is `TemplateName::Qualified` over
  a carried template is a dependent type record (type tag 21 `Dep`) of
  dependent tag 7 `QualTst`: `u8 kw` (0/1, the `template` keyword), the
  qualifier's steps as for a dependent name (`NnsRec`s), and a
  qualified reference to a plain `Tst` record of the same arguments
  (written just before it, quals 0). The validator requires a non-empty
  valid qualifier and that the reference is a `Tst`. The reader builds
  the plain specialization, wraps its template name in a `Qualified`
  name with the importer's qualifier and calls `template_specialization`
  again, which is what the parser makes. A base class written so
  (`: _OrImpl<...>::template _Result<...>`, also under `typename`) is a
  dependent base through it. The census now names the qualifier, the
  dependent qualifier, the template template parameter and the
  using-declaration forms of "a template named through a qualifier or
  parameter" apart; the last three stay refused.
- *A redeclaration of the implicit `std::align_val_t`* ([new.delete]/1,
  [cstddef.syn], libstdc++'s `<new>`). Sema declares `std::align_val_t`
  implicitly with the replaceable allocation functions, in the program's
  own `std` once one is declared (else an implicit one), at the first
  new-expression or `operator new` declaration. A header that uses `new`
  before its own `enum class align_val_t` redeclares that enumeration.
  The writer gives the enumeration no previous record, and a type naming
  the implicit enumeration is an `Implicit` record of kind 10
  (`ALIGN_VAL_T_KIND`; no owner, context, name or previous record, at
  most one per image). The reader finds the entity redeclared the way
  the parser does: it calls `declare_global_new_delete` (a no-op once
  the importer declared them) and takes `global_ops.align_val_t`; the
  header's enumeration record is an ordinary redeclaration of it
  (`image_enum_prev` looks in the importer's global `std`). Before, the
  enumeration's `prev` was the implicit declaration without a record
  ("a redeclaration of an entity outside the image", `new:94`).
- *An argument-less word attribute on an explicit instantiation*
  ([dcl.attr.deprecated], `extern template class
  __attribute__((__deprecated__)) codecvt_byname<...>` in libc++'s
  `<__locale>`). An `attrs.insts` entry may be an `Exprs` attribute with
  no expressions (start and end both 0), as a `Words` one; it carries
  the attribute as written.
- *§6 deduplication keys of a precompiled header* (the reason the
  importer re-declared a header's entities when a module's global module
  fragment included the header again; `module.global.frag/
  gmf-floatn-limits.cpp` under `--pch-diff check`). The producer's
  parser notes each namespace-scope declaration it parses outside a
  replay (not an empty declaration): its first and last tokens, its
  token count and the declarations made. The `dedup` section is `u32 n`,
  then per entry `u32 start, end, ntoks, lo, hi`: the two tokens as
  image locations, the count (nonzero), and the half-open range of the
  records made for the declaration (`lo <= hi <=` the record count;
  `lo == hi`: none), in parse order. An entry whose tokens have no image
  location is dropped. The reader maps each entry to the importer's
  locations and the declarations made for its records (stubs of the
  importer's own declarations, `Implicit` kinds 6 and up, are not part
  of it); the parser records them as replay's parse would have when its
  module state activates, so a later global module fragment's copy is
  skipped by position and the earlier declarations are made visible.
- *Using-declarations of base members in a class* ([namespace.udecl]/3,
  `using _RangeAdaptor<_Drop>::operator();` in libstdc++'s `<ranges>`;
  `bmi_image/classusing.rs`). In a class that is not dependent, a
  `Using` member record (kind as at namespace scope, its qualifier's
  steps, non-empty) and one `Shadow` member record per member it
  introduces, each with its access. A shadow's target is the base
  member's record: an ordinary member (a non-constructor member
  function, a field, variable, typedef, class, enumeration, enumerator,
  template or shadow of the same name) or a member reference record
  (`Member`) of a class template specialization, which the writer
  writes before the shadow (a member template of a specialization may
  now be a `Member` record's pattern). The reader declares them with
  `using_decl` and `using_shadow`. An inheriting declarator (`using
  B::B;`) stays refused ("a using-declaration in a class").
- *An explicit specialization of a member class template defined
  outside its class* ([temp.expl.spec]/2, `template <> struct
  __future_base::_Result<void>` in `<future>`; `outerspec.rs`). Written
  as WP-1345's out-of-class partial specialization: a `Record` record
  whose context is the (closed) class, its lexical context the
  namespace, no previous record; the validator accepts it at namespace
  scope when `cspecs` lists it as an explicit specialization.
- *A special member defaulted outside its class* ([dcl.fct.def.default]/5,
  `inline S::S() = default;`; `oodefault.rs`). A `Function`
  redeclaration of a non-dependent class's special member with the
  defaulted bit and no body. The importer runs `act_on_defaulted` on
  each such declaration once the bodies (and so the in-class
  initializers its definition uses) are built, which defines it as the
  parser's call after the declarator did. A class template's member
  defaulted out of class stays refused ("an out-of-line defaulted
  function").
- *`diagnose_if` rechecks* ([dcl.attr] extension, clang
  `diagnoseArgDependentDiagnoseIfAttrs`; `diagif.rs`). Nothing new is
  written: the importer fills `diagnose_if_recheck` from the bodies it
  built (every call naming a function with argument-dependent
  `diagnose_if` attributes, with no value-dependent argument), so an
  instantiation in the unit diagnoses a shared call as after a replay.

Tests: `qualified_template_names_are_carried`,
`implicit_align_val_t_redeclarations_are_carried`,
`deprecated_explicit_instantiations_are_carried`,
`class_using_declarations_are_carried`,
`out_of_line_defaulted_members_are_carried`,
`out_of_class_member_explicit_specializations_are_carried`,
`diagnose_if_rechecks_follow_the_image`,
`gmf_reinclusion_merges_with_restored_declarations` (kiln_driver
`pch_decls`); `kind2_declaration_image_wp1353_forms` (modules_bmi);
`dependent_types_round_trip`, `rejects_corrupt_dependent_types`,
`align_val_t_records`, `dedup_round_trip`, `rejects_corrupt_dedup`
(kiln_sema); corpus `cpp.include/pch-decl-followups-{run,errors}.cpp`
and `module.interface/image-decl-followups-run.cpp`.

**Forms carried by WP-1350 (lambdas, local classes, template forms).**
New tags and kinds come from the end of each enumeration.
- *Lazy tags.* A closure type ([expr.prim.lambda.closure]) and a class
  or enumeration whose context is a function ([class.local], [dcl.enum])
  are *lazy tags*: like a local variable, a lazy tag gets records only
  when something carried names it (its type, a member, its
  lambda-expression, its declaration statement). Then the tag and
  everything declared in it are written at once, in declaration order,
  as a namespace-scope class is: its members and nested classes, a
  generic call operator's template and the invented template parameters
  of its `auto` parameters (sema's context for them is the enclosing
  function; the image's is the closure record), and the implicit members
  sema declared (`Pass.implicit`). A lazy tag's record is a class or enum
  record whose context is the function record. Its overriders, key
  functions and member initializers are patched as a namespace-scope
  class's are, and its declaration locations are merged into the
  location table. While one tag is being written, a tag named by it falls back:
  a tag is never written inside another. `Scopes::anon_typedefs` is collected
  after `walk_roots` (WP-4263 Stage 3; no `IMAGE_VERSION` bump) so local
  unnamed classes and their `typedef` / `using` aliases inside function and
  template bodies carry `typedef_for_anon` into the importer before template
  instantiation runs.
- *Closure records.* A closure type is a class definition with
  `DefinitionBits::LAMBDA` (and `LAMBDA_CAPTURES` when it captures). The
  call operator, the conversion function to pointer to function
  ([expr.prim.lambda.closure]) and the static invoker are ordinary
  member records; the conversion and invoker keep `IMPLICIT` in their
  record flags, which is how the importer tells them apart from written
  members (`closure_thunk` / `closure_invoker`). A capture's member is
  an unnamed field record, exempt from the anonymous-member rules.
- *The lambdas section.* After WP-1353's `dedup` section (itself after
  `fsuses`): a count, then
  per lambda the words `closure`, `call_op` (a generic lambda's: its
  template's pattern; `NONE` for none), `default_loc`, `lbracket`,
  `rbracket`, `number`, `context`, `owner` (WP-2023: the declaration
  word of the closure's owner, spec/ast.md §5.9, when it is not the
  closure's context, else `NONE`; patched after the records as `context`
  is, and an owner outside the image is a fallback); the bytes `default` (0 none, 1 `=`,
  2 `&`) and `flags` (bit 0 a parameter clause was written, bit 1 a
  trailing return type, bit 2 `mutable`, bit 3 the capture initializers
  are set); the captures (count, then per capture the bytes `kind`
  (0 `this`, 1 `*this`, 2 by copy, 3 by reference) and `flags` (bit 0
  implicit, bit 1 an init-capture) and the words `var` (a declaration
  word, `NONE` for `this`), `field`, `loc`, `ellipsis`); the unexpanded
  packs the body names (declaration words); the capture initializers
  (body expressions).
- *Lambda-expressions.* `LambdaExpr` is expression kind 69. Its slot is
  `F::LB`, a lambda record's index, and its operands are the capture
  initializers. The importer builds every closure and lambda record
  before the bodies (`image_lambdas`), sets the initializers with the
  expression, and sets the call operator's body after the function
  bodies (`image_lambda_bodies`). `F::LB` is refused in a type's
  expression section.
- *How closures are numbered.* A closure type's identity is the
  replay's: the image carries the `LambdaMangling` number and context
  sema gave it, verbatim, so the `Ul…E[n]_` mangled names agree on both
  sides ([basic.def.odr]). A context that is a variable recorded
  after the closure (a namespace-scope initializer's lambda, written
  while the variable's type is prescanned) is patched once that
  variable's record exists. A closure without a number (`$_N`) gets its
  name when it is first mangled, as in replay. The importer does not
  restore `ManglingState.numbers`: every carried closure has its number,
  and a unit's own lambdas number in their own contexts.
- *Designated initializers* ([dcl.init.aggr]). `DesignatedInitExpr`
  (template patterns only) is expression kind 70, slot the initializer;
  its designators are cold bit 32768 `COLD_DESIG` (`F::Desig`: a
  count, then each `.name`'s name index and location). A pattern's
  semantic `InitListExpr` carries its written form (`syntactic_list`,
  which instantiation rebuilds from) in the `COLD_REWRITE` slot. An array
  or range designator (an extension) is refused.
- *Vectors.* A vector type of a value-dependent element count
  (`ext_vector_type(N)`, `vector_size(N * sizeof(T))`) is expression
  type tag 3 `DepVector` (element, expression section, `VectorKind`
  byte, canonical flag), like `DepArray`. `__builtin_convertvector` is
  expression kind 71 (slot the operand; its `)` is the end location).
- *Resugared typedefs.* A typedef type naming typedef record `d` with
  an underlying type other than `d`'s own (a member typedef named in a
  member alias template, its underlying type substituted again:
  libc++'s `unique_ptr::pointer` in `_EnableIfMoveConvertible`) is type
  tag 27 `TypedefAs` (the record, the underlying type).
- *A specialization's parameter.* A default argument use on a call of a
  function template specialization names the specialization's parameter,
  which has no record. The declaration word `PARAM | SPECP | spec << 8 |
  i` (`SPECP` = `0x2000_0000`, `spec` a function `Spec` record below
  `2^21`, `i` below 256) names its `i`-th parameter (`Dc::Param` only).
  The importer declares the specializations before their patterns'
  default arguments exist, so once the defaults are set it defers each
  specialization's defaults again as substitution does (`lazy_defaults`,
  [temp.inst]/12). It then instantiates the ones a body uses, as the
  replay's calls did (`image_spec_defaults`).

Still refused in this bucket:
- *A closure or local class named before its context is recorded.* A
  lambda in a requires-expression (its context is the requires body,
  which has no record) and a local class named by its function's deduced
  return type (named while the function's type is prescanned, before
  the function's record exists).
- *An expression in a type naming a parameter or local declaration.* A
  requires-expression in a type (`std_function.h`'s `__function_guide_t`,
  `requires (_Fn& __f) { ... }` as a template argument). A type's
  expression sections are built while the records are imported, before
  the requires-expression bodies, which declare its parameters.
- A lambda-expression or local class in a type's expression section
  (`decltype([]{})`), and a local class used before its definition.
- An array or range designator. (A member function of a local class
  in an imported module's inline function is the module unit's, §7
  "Local classes"; WP-1815.)

Two gaps outside the bucket, first reached once libstdc++'s `<compare>`
was carried, are closed with it: a dependent base named through a
qualifier (`: std::X<T, U>`, an `ElabQ` record over a dependent `Tst`)
passes the reader's base check (the writer already wrote it, and the
reader rejected its own writer's output as "an internal image
inconsistency"). The comparison category check (`cmp_category_type`)
folds a category value from its initializer when the image left it
unevaluated (an aggregate value is not carried). Before that fix, every
built-in `<=>` in a consumer of the image failed with "the type does not
have the expected form".

Tests: `crates/kiln_driver/tests/pch_decls.rs`, `modules_bmi.rs`
(`kind2_declaration_image_lambdas`,
`kind2_declaration_image_designators_and_spec_defaults`) and the corpus
pairs `cpp.include/pch-lambda-forms-{run,errors}.cpp`,
`cpp.include/pch-wp1350-forms-{run,errors}.cpp`,
`module.interface/image-lambda-forms-run.cpp`,
`module.interface/image-wp1350-forms-run.cpp`.

**Forms carried by WP-1360.** The writer's additions are in the new
`bmi_image/outside.rs` and in `selfbase.rs`, `body.rs`, `requires.rs`
and `exprs.rs`. No record tag, type tag or cold-annotation number is
new. The class definition bits gain bit 62.

- *The outside-image reasons, by kind.* "a body referring to a
  declaration outside the image" and "a type declared outside the
  image" were one reason each. The census now names the kind of
  declaration in parentheses. Each kind below says how a reader would
  find the entity, which is the shape a later wave carries it in:
  - *(a compiler builtin)*: a function sema declares lazily on first
    use (`__builtin_*`). The reader would find it by name, as the
    parser's lookup declares it. This would be an `Implicit` record
    whose kind names the builtin (the `GLOBAL_OP_KIND` shape, with the
    builtin id in place of the operator).
  - *(an implicit member)*: an implicitly declared special member of a
    class. It is carried below when the class is closed. Otherwise it
    stays refused.
  - *(an implicitly declared function)*, *(a predefined entity)* and
    the type kind *(a predefined type)*: entities every unit declares
    (the implicit allocation functions not yet seen, `__func__`, the
    target's predefined typedefs such as the SVE `__SVBool_t` types in
    `<bits/math-vector.h>`). The reader would find each in its own
    unit, as for `std::align_val_t` (kind 10): an `Implicit` record
    whose kind names the entity, which the importer looks up or
    declares.
  - *(a declaration of another unit)*: a declaration owned by an
    imported module or header unit. The reader would find it through
    that unit's own image, which is the import section's job (S6).
  - *(a refused declaration)*: a cascade. The census also prefixes it
    with "cascade:". It goes away with the first refusal.
  - *(a later member of its class)* and *(a declaration not
    recorded)*: a declaration of this unit that the walk records after
    the body that names it, or never. These are the order-dependent
    forms. The carried ones are below.
  - *(a record of another kind)*, *(a base of a class outside the
    image)*, *(a local declaration of another function)*, *(a parameter
    of another requires-expression)* and *(an explicit specialization)*:
    the uses that checked a declaration's record and found none of the
    kind they need. Before, these used the same words.
  - Type kinds: *(a closure type)* and *(a local class or enumeration)*
    are WP-1350's forms. *(a class named before its record)* is a class
    of this unit named in a type before the walk reaches its record,
    such as a member class of a specialization (`stor<8, 8>::type`).
- *A `noexcept` operand naming a later member* ([class.mem.general]/7:
  the operand is a complete-class context; `noexcept(noexcept(*cur))`
  before `T *cur;`). Writing the type's operand gives "an expression in
  a type naming a later class member". The function then goes through
  the `late` entry, as one whose operand names its parameters does,
  with the same layout. The importer marks each `late` entry's function
  as the parser marks a declarator it saved for the complete-class
  context: its type carries `ExcSpec::Deferred(f)`, listed in
  `unparsed_exc`. A specialization the importer instantiates before
  the bodies are built (a header's `counted<long>`) then defers its
  own specification ([temp.inst]/14) instead of copying a type with
  none. `image_late_nx` sets the specification with
  `set_member_exception_spec`.
- *A class named in its own base clause* ([class.pre]/2: the class is
  declared at its *class-head-name*; `struct derived : base<derived>`,
  the CRTP). A class that is not a template, at its first declaration,
  whose base-specifiers name it, has bit 62 (`BASES_SELF`) in its
  `RecDef` and no bases in the record. The writer pushes the record,
  then writes the bases. Their specialization records (`Spec`, and
  `Member` records under them) follow the class record. It then patches
  the base list into the record. A base type names the class through a
  pointer, reference or array type, or a template argument, to depth
  16. The validator checks the bases as if they were record `j - 1`'s,
  where `j` is the first record after `i` that is neither `Spec` nor
  `Member`. Bits 62 and 63 never appear together. The reader gives the
  class its bases right after it builds record `j - 1`, through the
  same path as `BASES_AFTER`.
- *An implicit special member named in a later type*
  ([class.default.ctor]/1, [class.copy.ctor]/6; `noexcept(cmp()(a,
  b))`, `-> decltype(ord(cmp()(a, b)))`). The walk writes implicit
  members after every declaration. A type section that names one whose
  class record is closed and not dependent writes its `Implicit` record
  (kind 0 to 5, the special kind, context the class) where it is first
  named. The end-of-walk pass skips it. The validator accepts an
  `Implicit` record whose context is a closed class, as well as a
  complete specialization at the top level.
- *A function template with a deduced return type declared before its
  definition and used in between* ([dcl.spec.auto.general]/13,
  `template <class T> auto f(T); ... template <class T> auto f(T t) {
  ... }`). `set_deduced_return` gives every redeclaration the
  definition's type, so the first declaration's type names the
  definition's template parameters. While it writes such a
  declaration's type (one listed in `declared_returns`), the writer maps
  a template parameter of another redeclaration of the same template to
  its own parameter of the same depth, index, pack-ness and kind
  ([temp.over.link]/6).
- *A data member in an unevaluated operand of a member's type*
  ([expr.prim.id.general]/4; `struct holder { void *p; raw<sizeof(p)>
  buf; }`). A declaration reference whose target is a `Field` record
  and whose context is a class is accepted where a value is named.
- *A requires-expression of a concept whose satisfaction was checked*
  (a `static_assert(testable<int>)` in the header). A substituted
  requires-expression keeps its pattern's body with new parameters, so
  the writer's map from body to requires record keeps the first
  record, the pattern's. Before, the substituted record's parameters
  were named from the pattern's body: "a parameter of another
  requires-expression".

- *A member function template of a specialization in a dependent
  call* ([temp.res.general]/1, [temp.dep.candidate];
  `std::_Destroy_aux<false>::__destroy(__first, __last)` in
  `bits/stl_construct.h`). The callee's lookup result is a `Member`
  record of the specialization whose pattern is the member template, a
  `Template` record of kind 0. The validator now accepts it where a
  lookup finds a declaration (`Dc::Lookup`, `Dc::Found`). Before, it
  was "(a record of another kind)".

Tests: `noexcept_naming_a_later_member_is_carried`,
`member_templates_of_specializations_in_dependent_calls_are_carried`,
`self_naming_bases_are_carried`,
`implicit_member_named_in_a_type_is_carried`,
`checked_concepts_sizeof_members_and_auto_redecls_are_carried`
(kiln_driver `pch_decls`); `kind2_declaration_image_wp1360_forms`
(modules_bmi); corpus `cpp.include/pch-outside-refs-{run,errors}.cpp`
and `module.interface/image-outside-refs-{run,errors}.cpp`.

**Forms carried by WP-1358 (specializations).** The writer's additions
are `bmi_image/psel.rs`, `mtspec.rs` and `named.rs`, plus
`constrspec.rs`, `spec.rs`, `classtempl.rs`, `latedef.rs` and
`body.rs`. One side section follows `lambdas` (WP-1350): `psels`.

- *Partial specialization selections* ([temp.spec.partial.match]/2).
  The importer completes a specialization while it reads the records,
  before loading concept definitions, constraints, and bodies. Substitution
  into an unconstrained partial's arguments can also need those definitions.
  `psels` keeps the producer's result (WP-4650). After `u32 n`, each entry
  holds `u32 spec`, `u32 partial`, and the deduced argument list in the
  converted-argument encoding, in ascending `spec` order. The primary
  template has `partial = NONE` and an empty argument list. An entry names
  a complete `Spec` of a class template (kind 1) or any `Spec` of a variable
  template (kind 3) with partial specializations. A selected partial
  belongs to that template, precedes the specialization record, and supplies
  the parameter list for the encoded deduction result. The reader uses this
  selection and arguments when completing or declaring the specialization.
  A class whose completion
  completes others (bases, data member classes at any depth) that need
  a selection has their references written first (`pre_record_sels`),
  so they are completed first, each with its selection. Variable
  templates with partial specializations or constraints are carried
  this way (`numbers:139`'s `e_v<double>`). A constrained variable
  template's constraints held for the unit's specialization
  ([temp.names]/7).
- *Constrained members of completed specializations* ([temp.mem.func]/1,
  [over.over]). The completion copies a member function's trailing
  requires-clause (`member_constraints`), which is not in yet at record
  time. After `image_constraints`, the reader gives every function
  member of a complete class specialization that lacks one the
  trailing requires-clause of the member it was instantiated from,
  with the specialization's arguments. A member template gets what the
  completion copies from its pattern's head (`Substituter::param_list`):
  its parameters' type-constraints and its requires-clause,
  unsubstituted, and its `member_constraints` entry. Before WP-1358 a
  member template of a carried specialization had none, so a
  consumer's specializations of it mangled without them (`Tk`/`Q`).
  Still refused ("a specialization of a constrained template:
  completed, with a constrained member"): of a constrained class
  template, a member with a trailing requires-clause in a nested
  class, or one whose name another member shares (overloads differing
  only in their constraints, [basic.scope.scope]/4), a special
  member's (its constraints decide which is eligible, [special]/6),
  and any constrained member template (WP-1344). Of any class
  template, a constrained member function template with the name and
  function type of another member function template of its class
  ([temp.over.link]/7: the completion, without the constraints, would
  declare it as that one; such a specialization was wrongly carried
  before). A specialization of a constrained member template that the
  header itself makes is refused as "a specialization of a constrained
  member template of a class specialization": it is made at record
  time, before the constraints, and would mangle without them.
- *Specializations of partial specializations*. A partial
  specialization declared before it is defined (`template <class T>
  struct traits<T *>;`, `<bits/iterator_concepts.h>`), or defined just
  before the declaration naming its specialization: `spec_rec` takes
  the definition's record as `from`. `one` closes the open classes a
  declaration is no member of before its specialization references
  are written (`close_before`), so the importer completes the
  specialization after the partial specialization's definition ends.
- *Specializations named while their user is recorded*. What `prescan`
  does not reach (`ptag<1>()` in a trailing return type's `decltype`,
  whose implicit default constructor the record adds) is dropped with
  the record's numbering, written first in the order the record named
  it, and the record written again (`record_after_named`). A record
  that still names a new reference, or names anything but a `Spec`,
  `Member` or `Implicit` record, is refused ("a specialization named
  while its user is recorded"). `late_split` ignores implicit special
  members, which sema declares when they are first needed.
- *Member function template specializations* ([temp.mem]/1,
  `chrono::hours(__h)`). The template of a specialization of a member
  template of a class specialization is that class's `Member` record
  (S4b) whose pattern is the member template's `Template` record (kind
  0). The specialization is a `Spec` with that template. The reader
  finds the member template in its class specialization and makes the
  specialization with the same arguments. `mt_spec_at` writes these
  where the walk meets them (losing overload candidates included, as
  `var_spec_at`), and writes the class specialization first when only a
  body named it before (`dur<long>(h)`). A substituted type parameter
  whose template is such a member template names that `Member` record.
  A body's `DeclRefExpr` may name such a `Member` record.
- *Dependent expressions as partial specialization arguments*
  (`segmented_iterator.h:72`, `has<T, sizeof(T) * 0>`). A non-type
  argument of a partial specialization that is a dependent expression
  other than a parameter reference is a type expression argument
  (`ArgRec::Expr`). One without a profile is refused ("a partial
  specialization argument the image does not carry").
- *Value and pack template arguments in bodies* (`chrono`'s literal
  operator templates). A body's explicit template argument token is 3
  words per argument. Kind 5 is a value `[5, type, constant index]`.
  Kind 6 is a pack `[6, n, 0]`, followed by its n elements (no nested
  pack).

Tests: `constrained_partial_specialization_selections_are_carried`,
`specializations_named_while_recorded_are_carried`,
`member_template_specializations_are_carried`,
`member_template_specializations_of_body_named_classes_are_carried`,
`specializations_of_partial_specializations_are_carried`,
`variable_template_partial_selections_are_carried`,
`partial_specialization_argument_expressions_are_carried`,
`value_and_pack_template_arguments_in_bodies_are_carried`,
`constrained_members_of_completed_specializations` (kiln_driver
`pch_decls`). `record_time_completion_concept_id_matches_replay` and
`record_time_completion_variable_template_matches_replay` are ignored
repros of pre-existing bugs (a record-time completion evaluates a
concept-id or a variable template before its constraint or initializer
is in). `kind2_declaration_image_fallback` (modules_bmi);
`partial_selections_round_trip` (kiln_sema). Corpus:
`cpp.include/pch-spec-forms-{run,errors}.cpp` and
`module.interface/image-spec-forms-{run,errors}.cpp`.

**Forms carried by WP-1368 (overloaded member accesses).** The
writer's and reader's additions are in the new `bmi_image/ovlmember.rs`,
with a dispatch line in `body.rs`. One expression record kind is new:
kind byte 72, a second `MemberExpr` entry at the end of `EXPR_KINDS`. No
cold-annotation bit, type tag or declaration bit is new.

- *An overloaded member access in a dependent call* ([expr.ref]/7,
  [over.match.call]/2, [over.match.funcs]/4; `operator()(r.begin(),
  r.end())` through an implicit `this`, `this->gen(f, t, g, p)`, `o.f(t)`
  and `p->f(t)` on an object that is not dependent, `o.g<int>(t)`).
  Lookup found several member functions, a member function template or
  a static data member template, and the call's arguments are
  dependent, so the pattern keeps kiln's `UnresolvedMemberExpr`: a
  `MemberExpr` of overloaded type naming the first candidate, its set in
  Sema's `ovl.members` side table. The instantiation rebuilds the access
  from it: the table entry forces the rebuild, and gives the explicit
  template arguments, the qualifier and whether a static candidate
  leaves the implicit `this` unused. WP-1360 refused the form ("a
  template expression (an overloaded member access)"). Before that, the
  image kept the first candidate only, and every instantiation failed.
  - *Record.* Kind 72 has the `MemberExpr` bits, aux and cold
    annotations. Its slots are the object expression (a pointer for
    `->`, `this` for the implicit form) and the first candidate as a
    lookup result (`Dc::Lookup`: a member function, a member function
    or variable template, or a member of a specialization). After the
    cold annotations come nine fields:
    1. the candidates in declaration order, a `DL` of `Dc::Lookup`;
    2. what lookup found for each, a `DL` of `Dc::Lookup` of the same
       length. This is the using-declaration's shadow for a base member
       a `using` brings in ([namespace.udecl]/14), not the member it
       names, else the candidate itself;
    3. the naming class ([class.access.base]/5), `D` of `Dc::Ctx`;
    4. the object's class, `D` of `Dc::Ctx`;
    5. the object type, `Qt`;
    6. the member name, `Name`;
    7. the qualifier (`x.B::f`), `Nns`;
    8. whether the object is an implicit `this`, `Bool`;
    9. the explicit template arguments, `TA`.
  - *Validation.* There is at least one candidate, as many found
    declarations as candidates, and the first candidate is the slot's.
  - *Reader.* It builds the `MemberExpr` as for kind 40 and inserts the
    set into `ovl.members` under the new expression, and fields 3, 7 and
    9 into the `Ast`'s `cold.member_overload` (spec/ast.md §5.10,
    WP-2020: the same record as a source build's, so the record format
    is unchanged). The arrow is the record's `ARROW` bit.
  - *Members hidden or joined.* The set is lookup's result at the
    definition ([class.member.lookup]): a base member hidden by the
    derived class's is not in it, and one a using-declaration brings in
    is (its shadow in field 2). Access is checked when the call chooses
    a candidate, against the naming class, as replay does.
  - *Dependent base.* A member found only in a dependent base has no
    set at the definition. That access is a
    `CXXDependentScopeMemberExpr` (its name only, S4), never kind 72,
    so a kind-72 record never has an empty set. "Not carried" is a
    refusal of the whole body.
  - *Still refused, named.* A candidate (or a found shadow, naming
    class or object class) with no record refuses the body under
    WP-1360's outside-the-image reason for its kind. A set that does
    not match its expression (object, first candidate or `->` other
    than the node's, or no candidates) is "an overloaded member access
    whose set does not match its expression". A name that is neither an
    identifier, an operator nor a conversion keeps "a dependent name not
    named by an identifier".
  - *An address-of-member overload set* (`&C::f` naming several
    members) is an `UnresolvedLookupExpr` with a naming class. It does
    not share this record and was already carried (`COLD_NAMING`,
    WP-1314).

- *A partial specialization defined in a reopened namespace* (a
  pre-existing validator bug of WP-1352's late definitions, met once the
  overloaded member accesses no longer stop libstdc++ `<optional>`;
  `template <class T> struct it<T *>;` in one `namespace n {}`, its
  definition in another; libstdc++ `iterator_traits<_Tp*>`). The
  definition's head parameters have the second block's namespace record
  as their context, while the definition record keeps the listed
  record's. The validator now accepts a parameter context that is the
  scope or another block of the same namespace (same name, same
  parent). Before, the image failed its own decode ("an internal image
  inconsistency", invisible to the census) and the header was replayed.
- *A class completed from its first declaration across a reopened
  nested namespace* (a pre-existing validator bug of WP-1314, met in
  libc++ `<compare>`, `<utility>`, `<tuple>` and `<typeindex>` once
  WP-1358 carried their specializations: `namespace s { inline
  namespace v { template <> struct tr<char>; } }`, the definition in a
  second such block). The inner namespace's reopening record, written
  while the class is open, has the reopened outer block as its lexical
  context; the validator accepted that record only without one. It now
  accepts a lexical context that is a namespace (or the translation
  unit).

Tests: `overloaded_member_accesses_are_carried`,
`overloaded_member_access_errors_match_replay`,
`partial_specialization_defined_in_a_reopened_namespace_is_carried`,
`specialization_defined_in_a_reopened_nested_namespace_is_carried`
(kiln_driver `pch_decls`); `kind2_declaration_image_wp1368_forms` (modules_bmi);
corpus `cpp.include/pch-ovl-members-{run,errors}.cpp` and
`module.interface/image-ovl-members-{run,errors}.cpp`.

**Definition-context operator sets (WP-2021).** A dependent unary,
binary or compound-assignment operator expression in a carried body
keeps the non-member operator functions the unqualified lookup at the
template's definition found ([temp.dep.candidate]/1; spec/ast.md §8.5).
Before, the image did not carry them, and the importer's instantiation,
finding no set, looked the operator up again: it saw the module's
operators declared after the definition (`a - 1` chose a later, better
`operator-(S, int)`), and an operator the definition's lookup did not find
at all was found too (an invalid program accepted). Replay was correct.
The expression record's cold-annotation mask widens from 16 to 32 bits
(all 16 were taken), and bit 16, `COLD_OPER`, after `COLD_DESIG`, carries
the set as two `DL`s of `Dc::Lookup` of one length: the functions, and
what lookup found for each (the shadow of a `using N::operator+;`). An
empty set is carried too (an instantiation with ADL only); a missing one
means "not a dependent operator expression". Only on `UnaryOperator`,
`BinaryOperator`, `CompoundAssignOperator`, and `CXXFoldExpr` (the fold's
operator, since WP-2625, `IMAGE_VERSION` 85) records (validation); since
WP-3706 the validator permits `COLD_OPER` on `DependentCoawaitExpr`, though
coroutine bodies are still refused and replayed. A candidate with no record
refuses the body under WP-1360's outside-the-image reason, as a candidate of
an overloaded member access does. The reader interns the set (equal sets of
one image share one) and records it on the new expression. Dependent
`CXXForRangeStmt` statements similarly carry their definition-context
operator lookup sets (`OperLookups::by_stmt`, WP-3706) in the body
section's trailing `stmt_opers` table (`(stmt:u32, decls:DL, found:DL)*`
in strictly ascending `stmt` order, validated on `CXXForRangeStmt`
records with equal lengths and `Dc::Lookup` elements). `IMAGE_VERSION` 56
(`COLD_OPER`), 85 (`CXXFoldExpr`), 110 since WP-3706: body sections end
with `stmt_opers`. Test: `module.interface/image-oper-lookup-run.cpp` and
`range_for_stmt_oper_lookup_survives_module_image`.

WP-3400 (spec/ast.md §8.8): bit 17 of the mask, `COLD_SHADOWS`, after
`COLD_OPER`, carries what lookup found for each declaration of an
`UnresolvedLookupExpr` when one was found through a using-declaration
(the templates' `unresolved_found`): one `DL` of `Dc::Lookup`, parallel
to the node's declarations (a shadow, else the declaration). Only on
`UnresolvedLookupExpr` records (validation). It is independent of
`COLD_FOUND`, sema's call-resolution copy, which needs a naming class: a
namespace-scope `legacy::forward<T>` in an exported template has no
naming class, so before it the importer read no shadow at all. The
reader records it with `Ast::note_unresolved_found`, which checks each
element against the node's declaration again. `IMAGE_VERSION` 96. Test:
`crates/kiln_parse/tests/unresolved_found.rs`
(`the_shadow_found_survives_the_module_image`).

WP-3582 (spec/sema-templates.md §7.4): bit 18 of the mask,
`COLD_PACK_INDEX`, after `COLD_SHADOWS`, carries the substituted index of
the pack-index expression an element was selected by (the templates'
`pack_index_written`): one `E`, on any kind. The reader records it on
the new expression. No unit with a pack-index pattern is carried by its
image yet (`PackIndexingExpr` is "a template expression (pack
indexing)"), so such a unit is replayed and rebuilds the map.
`IMAGE_VERSION` 99.

**Forms carried by WP-1369.** The writer's additions are
`bmi_image/fnsugar.rs`, `predef.rs` and `specbase.rs`, plus `exprs.rs`
(a type form) and `body.rs`. Two side sections follow `psels`
(WP-1358): `fsugar`, then `mclasses`.

- *Functions declared through a typedef* ([dcl.fct]/13: `typedef int
  F(int); F f;`, the member `struct S { F m; };`, through an alias
  template, `decltype(k)` or `__typeof(k)`, glibc's `extern "C"
  __typeof(uselocale) __uselocale;`). Sema gives the declaration the
  type as written and one unnamed parameter per parameter type
  (`typedef_fn_params`). The record is an ordinary function record
  whose type is the first function type under the sugar (each step
  unqualified), so its parameters match its type as every function
  record's do. `fsugar` keeps the written type: `u32 n`, then per entry
  `u32 rec, QRef ty`, ascending by `rec`. An entry names a `Function`
  record, once; its type is unqualified and names only records before
  it. The reader builds the declaration with the written type when it is
  the same type as the record's (else the record's). A later
  redeclaration, a default argument it adds, and a later or out-of-line
  definition are their own records, as for any function. Still refused
  under the same reason: a written type whose exception specification
  is deferred or names the function's parameters (`late_noexcept`), and
  a conversion function so declared.
- *`typeof`* (a GNU extension). A non-dependent `typeof(e)` /
  `typeof_unqual(e)` is `ExTy` tag 4 `[u32 e, QRef ty, u8 unqual]`, `e`
  the expression section and `ty` its computed type; `typeof(type)` is
  the same tag with `e` = `NONE` and `ty` the operand. A dependent one
  (a profile) is not carried ("a type the image does not carry").
- *Predefined target types* (`predef.rs`). `TyRec::Sugar` numbers past
  the six of `image_sugar`: 6 is the class `__builtin_va_list` names
  (`std::__va_list` on `AArch64`, `__va_list_tag` on x86-64), and
  `7 + j` the predefined typedef of the `j`-th SVE ACLE sizeless type in
  `BuiltinType::ALL` order (`__SVFloat32_t`, `__SVBool_t`, ...,
  `__clang_svint8x2_t`, ...; declared on `AArch64` only, glibc's
  `math-vector.h:166`). The importer names its own: the class of its
  `__builtin_va_list`, or its implicit typedef of that name looked up
  in the translation unit (the builtin type itself when it declares
  none). An image of another target has none of them; a precompiled
  header is only used for its own target (§11.4). The implicit special
  members of the `va_list` class that sema declared on use (its copy
  constructor, `vsnprintf(s, n, f, v)` passing a `va_list` by value on
  `AArch64`) are `Implicit` records of their special kind whose context
  is an `Implicit` record of kind 11, the image's only one, at global
  scope with no name, standing for that class; the reader resolves the
  stub to its own class and declares the member there.
- *Base paths through implicit instantiations* ([conv.ptr]/3,
  [expr.ref]: `a.fetch_sub(u)` with `a` an `atomic<long>` whose
  `fetch_sub` is its base template's). A path element may name a
  complete `Spec` of a class template (template kind 1) with the
  position of the base-specifier in its definition; the reader takes
  the base-specifier at that position in its own instantiation (whose
  bases come in the pattern's order, [temp.inst]/2). Such a position is
  not checked against a base count, which the image does not have.
- *Member classes of implicit instantiations* ([temp.inst]/3:
  `aligned_storage<sizeof(p), alignof(void *)>::type`, `any:93`). A
  class type naming a member class of a carried class template's
  implicit instantiation is `TyRec::Record` of its `Member` reference
  (S4b), whose pattern is the member class's `Record`. When the unit
  completed the member class, `mclasses` lists the reference: `u32 n`,
  then `u32 rec` per entry, ascending, each a `Member` whose pattern is
  a `Record`. The reader completes those after the attributes'
  expressions are in (a member class's `alignas(A)` is substituted when
  it is instantiated), not while it reads the records.

- *`alignas` operands instantiated while the image is read*
  (`alignfix.rs`; pre-existing, found here). The reader fills an
  attribute's operand expressions in only after the bodies, but a class
  specialization the unit completed is completed with its record, which
  instantiates its pattern's attributes ([dcl.align]/1): a data member's
  `alignas(alignof(T))`, or one of a member class its fields complete,
  had no operand yet and took the strictest alignment. The reader now
  notes each `aligned` attribute whose operand is pending; an
  instantiation of one is a placeholder `aligned` attribute, kept with
  the substitution's arguments and pattern/specialization pairs, whose
  operand is substituted (a pack's strictest element) once the operands
  are in. The record layouts computed in between are then dropped. No
  format change.
- *A using-directive in a function template's body* (pre-existing,
  found here). Sema declares it without `DEPENDENT_CTX`
  (`Sema::using_directive`); the reader accepts that for a local
  `UsingDir` of a dependent function, where it required the function's
  flag of every local.

Tests: `functions_declared_through_a_typedef_are_carried`,
`predefined_sve_typedefs_are_carried` (both targets),
`va_list_class_is_carried` (both targets),
`bases_and_member_classes_of_specializations_are_carried`,
`record_time_completion_alignas_matches_replay`,
`local_using_directive_in_a_template_is_carried` (pch_decls);
`kind2_declaration_image_wp1369_forms` (modules_bmi);
`function_sugars_round_trip`, `ex_types_round_trip` (kiln_sema). Corpus:
`cpp.include/pch-typedef-fns-{run,errors}.cpp` and
`module.interface/image-typedef-fns-{run,errors}.cpp`.

**Forms carried by WP-1923 (floating-point pragma states).** Sema keeps
the FP pragma state in effect (`kiln_ast::fp::FpOverride`, relative to
the command line; [cfenv.syn], C23 7.6.2, `#pragma clang fp`) in two
places, and the image carries both (`bmi_image/fpstate.rs`). Before,
either made the declaration fall back ("a block under a floating-point
pragma", and the cold-field gate for `init_fp`).

- *A block's state.* A `CompoundStmt`'s `aux` names its state in the
  AST's override table. In a record it is an index into its body
  section's own table, `fp`, which follows the section's statements:
  `u32 n`, then `n` states; `aux` 0 is none and `i` is entry `i - 1`.
  The validator requires a block's `aux` to be at most `n`; the reader
  interns each entry into its own table (`StmtArena::intern_fp`).
- *`init_fp`* (`ColdDeclData::init_fp`): the state of a constructor's
  mem-initializers and of a field's default member initializer
  (WP-1904), and of a parameter's default argument (WP-1919). A side
  section after `mclasses`, `fp_inits`: `u32 n`, then per row `u32
  rec, u32 param` and a state, ascending by `(rec, param)`. A row names
  a `Function` record, with `param` the parameter's position or `NONE`
  (a constructor), or a `Field` record with `param` `NONE`. A
  parameter's row is under the record of the function declaration that
  owns it, since each declaration has its own parameters. The reader
  enters the rows once the records and default arguments are built.

A state is 9 bytes: the override mask (`u16`); the flags (`u16`, from
bit 0: reassoc, arcp, nnan, ninf, nsz, afn, math-errno, FENV_ACCESS,
rounding-math, strict function); then one byte each for the
contraction (off, on, fast), the rounding mode (dynamic, to nearest,
upward, downward, toward zero, to nearest away), the exception
behavior (0 none, then ignore, may-trap, strict), the evaluation method
(source, double, extended) and `CX_LIMITED_RANGE` (0 none, 1 off, 2
on). Any other value is rejected. Codegen reads the restored states as
it reads replay's, so the importer's constrained operations carry the
same rounding and exception metadata.

```
body    += fp:u32 state*    WP-1923, after stmts (n = 0 in a texprs section)
fp_inits := n:u32 (rec:u32 param:u32 state)*   after mclasses
state   := mask:u16 flags:u16 contract:u8 round:u8 except:u8 eval:u8 cx:u8
```

Tests: `image_carries_fp_pragma_states` (modules_image_fp: an interface
under `FENV_ROUND` with inline constructors, a block with its own
pragma, a class template and default arguments is imported from its
image, and its IR is the replay's and, mangling aside, the non-module
build's); `states_round_trip`, `bad_states_are_rejected` (kiln_sema).

**Forms carried by WP-5040 (default arguments of instantiated
members).** A function record's default arguments are expressions the
reader attaches only once the bodies are built (`set_default_arg`
after `image_bodies`), but a class specialization the unit
instantiated (`G<int>`, by naming `G<int>::touch`) is instantiated
again with its `Spec` record, before them. Its member functions'
declarations defer their defaults ([temp.inst]/12,
`defer_default_args`), and found none on the pattern: the importer's
`G<int>::g()` was "too few arguments", where replay and clang accept.
Every kind of member declared with the class lost them: static and
non-static members, constructors (and the deduction guides made from
them while the image is read), operators, member templates, members
defined out of line (the default is on the in-class declaration),
members of a nested class the image completes, members of a base
specialization, and defaults depending on the arguments, holding a
lambda or naming an overload set's specialization (`= m<X>`, whose
`spec=G<int>::g` row the importer's written-reference dump then lacked).
Function template specializations named by `Spec` records were already
repaired after the bodies (`image_spec_defaults_and_messages`,
WP-1350).

The reader now notes each parameter whose record has a default as
pending (`TexprState::pending_defaults`, `protoparams.rs`) until the
default-argument pass attaches it. `defer_default_args` treats a
pending pattern parameter as one with a default, as it does one the
parser has not reached: the instantiated parameter is
`DEFAULT_ARG_PENDING` with a lazy default naming the pattern's
parameter, and the importer's call instantiates it, as replay's does.
No format change: the image carried the defaults already.

Still not carried (each a census reason, unchanged): a carried body's
use of such a default (`G<int>::g()` in an inline function, a
variable's `G<int> gv;` with a defaulted constructor parameter): "a
local declaration the image does not carry (a specialization's
parameter)"; a member of a nested class of a specialization named by a
carried body; an explicitly specialized member (`template <> int
G<long>::g(int)`). A class template partial specialization with member
functions falls back as "an internal image inconsistency", default
arguments or not (pre-existing, found here).

Tests: `image_member_defaults` (kiln_driver: per member kind, at
`-fclang-compat=19` and `22`, the image import is accepted and its
written-reference dump, with and without substitution keys, is
replay's; an image made without the table is accepted). Corpus:
`written_refs/spec-member-default-module-{image,replay}.cpp` (one
golden), `temp.inst/spec-member-defaults-module{,-image}-run.cpp`.

**Declaration extents (WP-2090, WP-2091).** When the module unit is
compiled with the declaration-extent table on (`-fkiln-decl-extents`,
spec/ast.md §19), the last section but two, `extents`, carries the rows
of the records written and of each function record's parameters: `u32
n`, then per row `u32 rec, u32 param` (the parameter's position, or
`NONE` for the record's own row), its eleven locations in `DeclExtent`
field order (`full`, `own`, `name` as two each, `qual`, `body` as two,
`specs_end`, `locus` (WP-3930, `IMAGE_VERSION` 185); `NONE` for an invalid
one) and its end (`u8`: 0 other, 1
`;`, 2 `}`), ascending by `(rec, param)`. A declaration written more
than once under one id (spec/ast.md §19.1; WP-2470) has a row per
writing, in source order: each later one repeats the `(rec, param)` of
the row before it and sets bit 7 of its end byte, and the reader gives
it a new row of the declaration (`DeclExtents::redeclare`), a template
sharing its pattern's later rows as it shares the first. The records include the
declarations inside the carried bodies (locals, lambdas' parameters and
locals, block-scope classes and enumerations and their members,
structured bindings, init-statements' and conditions' variables), which
get their records when a body names them, so the rows of an inline
function's, an inline variable initializer's or a template pattern's
inner declarations are the parse's. A requires-expression's parameter
has no record: its row has `rec = NONE - 1` and `param` its index among
the requires section's parameters (WP-2091), after every record's.
Bit 31 of `n` (WP-2091) says the module declaration's row follows the
rows: its fourteen locations (the seven spans of `ModuleDeclExtent` in
field order: `full`, `export`, `keyword`, `name`, `partition`, `attrs`,
`semi`), present only in an image without a preamble, whose importer does not
preprocess the module declaration (an importer that replays the
preamble records the rows of its module and import declarations by
preprocessing it). A location the image cannot carry fails the record
like any other of its locations (the image, for a requires-expression
parameter or the module declaration). The validator checks the
records, positions, order and ends (a later row only after a row of its
declaration), and that a module row comes with no
preamble; the section's locations join the offset check. The reader
gives each built declaration the row mapped to its own locations when
its own table is on, and a template whose pattern got the same row
shares it; the requires-expression parameters get theirs once they are
built, and the module declaration's row is recorded where the image
enters its unit. A body the image does not carry (a non-inline
function's) has no rows in the importer. The rows' written attributes
(an explicit instantiation's, spec/ast.md §19.2; WP-2541) end the
section: `u32 m`, then per attribute `u32 row` (the index of its row
among the section's rows), `u32 kind | syntax << 16` (`AttrKind`,
`AttrSyntax`) and its span's two locations, ascending by row and a
row's in source order. The validator checks that each names a row that
is not a requires-expression parameter's, a known syntax, and two
locations; the reader adds them to the declaration's row it just gave
(`DeclExtents::add_attr`), and none to a row a template shares with its
pattern. Then the namespace opening records' headers (spec/ast.md
§19.4; WP-3850, WP-3875): `u32 h`, then per record that has one `u32 rec`,
the `namespace` keyword's location, the written `inline`'s (`NONE` for
none), the closing `}`'s (`NONE` when none) and `u8 flags`, ascending by
record; the validator checks that each names a namespace record, once,
with a keyword and known flags, and the reader gives the built namespace
its header (`DeclExtents::set_namespace_head`). With the table off the
section is `n = 0, m = 0, h = 0`.

```
extents := n:u32 (rec:u32 param:u32 loc:u32*10 end:u8 verdict)* loc:u32*14? m:u32 (row:u32 kind:u32 loc:u32*2)* h:u32 (rec:u32 ns:u32 inline:u32 rbrace:u32 flags:u8)*   after fp_inits; verdict := 0 file:u32 start:u32 end:u32 | 1..4 | 5 | 6..7 (5 = OkSameAsFull, 6 = Imported, 7 = StaleFile); the 14 when bit 31 of n
```

Tests: `tests/conformance/decl_extents/module-image.cpp` (an importer
built from an image without a preamble) has the golden of
`module-replay.cpp` (built by replay); `module-bodies-image.cpp`
(images of a partition and of a primary interface with a preamble, and
a header unit, whose bodies declare locals, lambdas, block-scope
classes, structured bindings, init-statements and requires-expression
parameters) has the golden of `module-bodies-replay.cpp`, both compared
unordered (spec/harness.md; the `--bmi-image` lane builds the replay
test's modules as images as well).

**Split `>` tokens (WP-2542).** The next section, `splits`, carries the
locations of `Ast::split_greaters` (the first `>` of a `>>`, `>=` or
`>>=` that closed a template argument list, spec/ast.md §21.2) that the
image carries anyway: a location in the main file, or in an expansion
another section's location already names, so the section adds no
location records of its own. `u32 n`, then the image locations,
strictly ascending; the validator checks the length and the order, the
locations join the offset check, and the reader adds the mapped valid
ones to its unit's set, so a token-end query over an imported body
measures a split `>` as one character, as in the module's own compile.
With nothing split the section is `n = 0`.

```
splits := n:u32 loc:u32*n   after extents, before refs; ascending
```

**Preprocessing record (WP-2113).** An image carries no
preprocessing record, and IMAGE_VERSION is unchanged. An importer that
records (spec/pp.md "Preprocessing record", stage 4) does not
preprocess an image's purview: it records the import as an
`ImageUnit` (the module, the import's module name, the image's file
table), answers every location of the image's declarations, all in
those files, with `IncContext::Imported` (`Origin::Imported` at a macro
location), and sets `IMPORTED`; the preamble it replays is recorded as
source. What stays imported is the purview's own preprocessing (its
definitions, expansions, conditionals and inclusions): a client joins
the record of the module interface's compile, recorded with the same
`file:offset` keys. A per-image record would cost every image about
130 bytes per expansion of its interface whether or not any importer
records, for rows of a preprocessing the importer never does; the
`ImageUnit` answer leaves no imported location without an origin or an
explicit "not recorded". Unlike a PCH (whose record carries the prefix's
fate logs, spec/pch.md version 306), an image carries none of the
purview's macro records (fates, written ranges, carried fates, body
tokens, WP-5043): an importer never preprocesses the purview, so no
expansion of it is the importer's to answer, and a client reads the
interface compile's record, whose rows a replay of the capsule
reproduces key for key. A module whose capsule is replayed (no image,
or an image that falls back) is recorded as source. Header units have
no image; their exported macros keep the unit's keys (§11.13 "Header
units").

**Written references (WP-1934).** When the module unit is compiled
with the written-reference table on (`-fkiln-written-refs` or
`-fkiln-dump-written-refs`, spec/ast.md §18.10.2), the last section,
`refs`, carries the entries of the names written in the unit's own
sources after its preamble (the importer records the preamble's names
replaying it), their provenance, the per-specialization rows whose
specialization and declarations are records (each with its
using-directive, `NONE` for none), the pattern nodes of the dependent
entries (tag 0 an expression of a body, 1 a type with its location, 2
since WP-2220 a declaration: the `UnresolvedUsing*` member of a
using-declarator with a dependent qualifier, a declaration word), and the using-directive each pattern entry's candidate was
found through (entry, declaration, directive; spec/ast.md §18.9.1), and
since WP-2326 the leading tokens outside an entry's range (spec/ast.md
§18.11.2: the location of a leading `::`, of a destructor name's
`~`, since WP-2828 of the first token of a `decltype(...)::` or splice
specifier and, since WP-2820, of the closing `]` or `)` of an
`operator` entry (spec/ast.md §18.13), five words a row, sorted by
entry; a `::` only on an entry whose qualifier is `::`, a specifier's
token only on one whose qualifier is the specifier, a closing token
only on an `operator` entry), and since WP-3144, last, the declarator
groups that its shared entries (flag `REF_GROUP`, spec/ast.md §18.3.1)
name, each its declarations in order (two or more; the first is the
shared entries' `enclosing`): a group with a declaration the image
cannot carry fails the image ("a declarator group of a declaration the
image does not carry"), and the validator checks that every shared
entry's `enclosing` is a group's first declaration. Since WP-3540 the
section ends with the substitution keys (spec/ast.md §18.14.5): a byte,
whether the unit recorded keys (1 only for a unit with keys on and no
unrecorded source); the keys, each its kind and outcome bytes, its
template's record word, its canonical arguments (the specialization
argument encoding, a pack as its count and elements), a `DefaultArg`'s
parameter record word (else 0), a presence byte and a `PartialMatch`'s
deduced list, its row count and (since WP-3541) its root: a slot count
and the slots, each a tag byte (0 `NotReached`, 1 `Failed`, 2 `Expr` and
a template-expression word, 3 `Type` and a type reference, 4 `Args` and
an argument list written as a declaration's written arguments); the
keyed rows, each the words
`entry, entity, found, adl, udir`, a flags byte and a lookup byte; and
two words, the keys left out and their rows. A key is carried whole or
left out and counted, never failing the image. The validator checks
kinds and outcomes (`Unsatisfied` on a satisfaction key only), the
template and parameter words, every argument, every root slot (a known
tag, its expression, type and arguments in range, and on a `PartialMatch`
key the slot order of spec/ast.md §18.14.5), that the row counts sum
to the rows, that every row's entry is a dependent entry of the section,
and that a unit without keys carries no key and no count. An importer
that records keys commits each key it can map (an identity it has is
kept; the matches it re-runs while building the image's declarations
commit none, and since WP-5006 any `alias_cache` entry populated during
image build whose `Alias` key was neither carried nor trivial is evicted
once import finishes so a later use records its key), and lists
`ModuleKeys` for a unit without keys and `ModuleKeysLeftOut` for the
keys left out or not mapped. Since WP-5006, key serialization emits
carryable implicit specializations and specialization members on demand
before per-specialization rows are collected, so substitution keys whose
rows reference specialization members not otherwise named by module
declarations are carried whole without bumping `IMAGE_VERSION`. The
importer builds a complete class specialization the image carries while
it reads the records, before the unit's written references are in, so it
takes that specialization's per-specialization rows from the image; it
makes the rows of the others again itself (a function specialization's
when it instantiates the body, a variable's when it instantiates the
initializer). For each such class specialization, the declarations its
rows name (entity, found declaration, naming class, ADL set and route
members) are emitted on demand the same way, each specialization visited
once and one emitted for a row visited in turn, so a row is not dropped
for a declaration no other record of the unit names. A row of such a
specialization that names a declaration the image cannot carry even on
demand (a member of a class specialization the image refuses, such as
one with a default member initializer) is written as a miss of that
specialization at the pattern entry's location (frame `instantiation`,
spec/ast.md §18.9.4), so the importer still accounts for the name; a row
of any other specialization the image cannot carry is left out, as the
importer makes it again. The format is unchanged.
Since WP-4998
(`IMAGE_VERSION = 197`), bit 7 (`0x80`, `DELEG_LINKED`) of each carried
delegation record's kind byte records whether that delegation was linked
in the producer (`WrittenRefs::is_delegation_linked`, valid for every
`SubstKind` and outcome rather than only failed or rejected attempts).
After importing all keys of an image, the importer reconciles each newly
committed numeric-account key's `unaccounted` count against the current
`is_delegation_linked` state of its delegations (`+1` when a previously
linked target was left out or is unlinked, `-1` when a previously
unlinked target is already linked in the importer) and registers each
still-unlinked edge in `WrittenRefs` so a later commit of that target
identity with a numeric account reverses the `+1` charge in place (the
same waiter map is rebuilt on PCH snapshot restore without changing the
snapshot wire schema). Since WP-4509
(`IMAGE_VERSION = 143`), a `Satisfaction` key or delegation can carry a hole
in a top-level canonical argument slot. This is argument tag 6 followed
by a reserved zero `u32`. The importer restores `TemplateArg::NULL` at
that position, preserving the other arguments and their order. A failed
pack occupies one hole at the pack's position. The reader rejects holes
inside a pack, in a root or deduced list, and in every other argument
list. A `Satisfaction` key or delegation's extra word is zero.
Root slot tag 0 (`NotReached`) is followed by a `u32` lookup count.
Nonzero counts describe short-circuited constraint atoms and are allowed
only on `Satisfaction` keys. An ordinary unreached slot has count zero.
Since WP-3706
(`IMAGE_VERSION = 112`), the `refs` section ends with the token-less
selection rows (`token_less`, spec/ast.md §18.15): a count followed by
36-byte `TokenLessRec` records carrying `cause_kind:u8` (0 `None`, 1
`Expr`, 2 `Stmt`, 3 `Decl`), eight `u32` words `[cause, loc, spec,
entity, found, udir, adl, index]`, and three trailing bytes `role:u8`,
`how:u8`, `flags:u8`. Causes whose AST node is not
carried by the image (for example, expressions or statements inside a
non-inline function body) map to `None` while preserving `loc`, and
uncarried declarations map to `NONE`. On import, live rows
repopulate the pattern/enclosing-specialization deduplication index so a
selection already resolved in a template pattern is not recorded again
per specialization. The importer makes some of the unit's
specializations again while it builds the image (a static data
member's or variable template's initializer, a function template
specialization's default argument: `static constexpr int touch =
sizeof(X);` for `G<int>::touch`, `vt<X> + vt<X*>` for `vt2<int>`). It
does so after it appends these rows, the unit's entries, pattern nodes
and designators (`image_refs` runs before `image_spec_defaults_and_messages`
and `image_mark_specs`, WP-5044), as replay instantiates with the
pattern's rows recorded: an instantiation then finds the pattern's
token-less row and records none of its own (the `size_t` to `int`
conversion has one row, of the pattern; the extra
`spec=G<int>::touch` row WP-5042 dropped once the rows were appended,
by `drop_shadowed_token_less`, is no longer recorded). One
instantiation still comes before these rows: a section initializer of
placeholder type, instantiated to declare the member while the
records are read (`static constexpr auto k = sizeof(X) + 1;` in a
completed `G<int>`); a token-less row it records that one of the
unit's rows shadows is dropped once they are appended
(`drop_shadowed_token_less` over the rows recorded before
`image_refs`; WP-5042, kept by WP-5050 after WP-5044 had removed it:
the importer's extra `spec=G<int>::k` row); the defaulted comparisons
of a completed specialization are checked then too, and their rows give
way to the unit's (`drop_repeated_cmp_rows`, WP-5557, "Defaulted
comparisons" above). A
specialization the image does not carry that such an instantiation
reaches, at any depth, has its rows made again (`vt<int>`'s and
`vt<int *>`'s `typename T<X>::type`; before WP-5044 they found no
pattern node and were lost, and the carried `vt2<int>`'s `+` gave a
`spec-miss ... frame=instantiation` replay never records). A dependent
designator of such an instantiation (`P<X>{.a = 1}`) has its row too
(the `image_builds` guard of `note_written_spec_designator` is gone).
A row the instantiation makes again for a carried specialization is the
carried row (`push_spec` merges equal rows). The keys stay the image's:
a scope opened while the image is built records nothing (§18.14.5), so
a key whose rows name a specialization the image does not carry (an
alias template's `alias:AT<int>` or a concept's `sat:C<int>` inside
`vt<int>`) is left out and declared (`unrecorded  module ... keys left
out`), as before. Static data members and default member initializers
of class templates that name such a specialization make no image ("a
dependent written name outside the image's bodies", "a specialization
of a class template with a bit-field or a default member initializer"). The default
arguments that pass instantiates are read in a reader frame of their
specialization (spec/ast.md §4.3.3: with `-fkiln-decl-extents` a
`sizeof(X)` default's layout answer had no frame, an internal error in
a debug build). Tests: `image_spec_conversions` (kiln_driver: static
data members, variable templates, a base specialization, an explicit
instantiation, default arguments, and integral, boolean, enumeration,
pointer and floating-integral conversions, at `-fclang-compat=19` and
`22`, with and without keys); `image_nested_specs` (kiln_driver,
WP-5044: variable templates one to three levels deep, static data
members and variable templates in initializers and default arguments,
calls, member variable templates, designators and alias templates, the
same matrix, no `spec-miss`; the class-member declines); corpus
`written_refs/spec-conversion-module-{image,replay}.cpp` and
`written_refs/nested-spec-module-{image,replay}.cpp`
(one golden). A declaration is a word as in a body: a record,
`LEX_TU` or `PARAM | g` (a parameter of a function record by its
global index). Entries are in the unit's recording order; a qualifier
names an earlier entry (`NONE - 1`: `::`; `NONE - 2`: a `decltype(...)::`
or splice specifier, WP-2828); a set lists its namespaces,
classes and enumerations. A name whose declaration, location, qualifier
or pattern node the image cannot carry fails the image ("a written name
of a declaration the image does not carry", "a written name the image
cannot locate", "a dependent written name outside the image's
bodies"), as does a unit table with unrecorded rows. The validator
checks every word, order, role and lookup kind; the section's
locations join the offset check. An importer that records appends the
entries to its own table after the records, bodies and types are built
(merged, as a replay records them; spec/ast.md §18.10.2 says why), and
notes the unit as unrecorded when the section is empty; one that does
not record skips the section by its length without decoding it. With
the table off the section is `len = 0`.

Since WP-4004 (`IMAGE_VERSION = 127`), two tables follow the
per-specialization misses. The first carries independent directive paths
by entry index. The second carries definition-time paths by entry and
candidate declaration word. A missing row represents an absent path.
Each present path has tag 0 for fail-closed, tag 1 followed by a single
directive's declaration word, or tag 2 followed by a chain index in
the shared `route_chains` pool. The tables are sorted by key and each
key is unique. Complete paths contain only using-directive declarations
with no repeated declaration. A complete path that the image cannot
carry in full requires replay.

Since WP-4142 (`IMAGE_VERSION = 132`), a namespace lookup route can
carry both inline-namespace entries and using-directive steps. The
`route_qual_paths` pool follows `route_chains`. Each path is a nonempty
counted sequence of `(tag:u8, declaration:u32)` pairs. Tag 0 names a
using-directive and tag 1 names an inline namespace. Paths are interned
and a step can appear only once in a path. Route items end in a
`path:u32` index into this pool, with `NONE` for an empty path. A new
route item tag 4 represents a qualified namespace lookup. Its `a` word
is the alias-resolved namespace or the translation unit for `::`, and
its `b` word is `NONE`. An ordinary route's `b` word carries its
directive or directive-chain index. It may also name a complete namespace
path. ADL routes have no path.
If a step's declaration is unavailable, the writer follows the same
replay or omission rules as for the rest of its route.
The `leads` row ends with the optional namespace named by a splice
qualifier. It uses a namespace record, `LEX_TU` for the translation
unit, or `NONE`. A namespace requires a specifier token. The route
flags include `ROUTES_AMBIGUOUS` so recovery declarations cannot
pick routes from an ambiguous set after import.

Since WP-4537 (`IMAGE_VERSION = 145`), route item tag 5 represents
class member lookup through a type-valued specifier. Its `a` word
names a class carried as a record, a class-template specialization, or
an instantiated member class. The `b` and `path` words are `NONE`.
The entry flag `REF_PACK_INDEX_QUALIFIER` marks the written pack name
of a pack-index qualifier.

Since WP-4215 (`IMAGE_VERSION = 134`), `declared` follows the directive
paths. Each row pairs an index into `entries` with the declaration
record of its written declaration. The entry must have role `redecl`,
`spec-target` or `elaborated`, and the entry indices are strictly
increasing. The writer requires replay when it cannot carry the exact
declaration. The reader attaches each link to its imported entry.

Since WP-5450 (`IMAGE_VERSION = 224`), `formed` follows `declared` (and precedes
`proto_params`): the formed-type record of class and alias template-id
entries (spec/ast.md §18.12.10, "Formed types"), one `(entry, kind,
decl)` row per marked entry, strictly increasing by entry. `kind` is `0`
a class or enumeration, `decl` its declaration record; `1` dependent, `2`
no class, `3` failed, each with `decl == NONE`. A formed class the image
does not carry as a record is written `1` (dependent, fail closed). The
reader validates the order, the kind, `decl` in range for kind `0`, and
an entry whose role carries a template-id (`RefRole::supports_formed`),
and records each row on its imported entry (`WrittenRefs::note_formed`).

Since WP-4702 (`IMAGE_VERSION = 170`), `proto_params` follows `declared`.
Each record carries a function-prototype `ParmVar` of the unit
(`ctx`, canonical non-`ParmVar`/non-scope text `owner`, `loc`, optional
`name` index into `route_strings`, `ty`, `index`, `flags`); entries,
token-less rows, and other `refs` declaration words reference it via
`PROTO_PARAM | idx` (`0x1000_0000`, disjoint from `PARAM`, `LEX_TU`, and
`NONE`). `ctx` must be a non-parameter declaration word (`LEX_TU` or a
record) and `owner` must be a non-parameter, non-scope declaration record
(never `LEX_TU`, `Namespace`, or `Export`), guaranteeing neither scope
owners nor prototype-to-prototype chains or cycles on import.

Since WP-4790 (`IMAGE_VERSION = 188`), `nodes` also carries pattern-place tags
`5 = DeclType(decl)`, `6 = ExprType(expr)`, `7 = Base(owner, loc)`,
`8 = MemInit(ctor, loc)`, and `9 = ExprRow(expr)` (remapped on import), and
`place_attempts` plus `place_incomplete` follow `known_divergences` when
substitution keys are on (`keys_on == true`). Each `place_attempts` record
links a live selection place (`0 = Written(entry)`, `1 = Spec(spec_row)`,
`2 = TokenLess(tl_row)`, `3 = Subst(subst_key)`, or
`4 = SpecEntry { spec: decl_word, entry }`) to a carried key — a
`Deduction` or `PartialMatch` key, and since WP-4981 (`IMAGE_VERSION = 190`)
a key of any kind (spec/ast.md §18.14.12). Each `place_incomplete` record is a
`(key_idx:u32, reason:u8)` pair (`0 = Unplaced`, `1 = UnsweptTypeHead`,
`2 = UnsweptSpecReplay`, `3 = UnsweptHook`, `4 = UnsweptAmbient`,
`5 = UnrecordedSelection`, `6 = ConstEval`, `7 = DeductionGuide`,
`8 = ClassDefinition` since version 190; any unknown reason byte fails closed
to `Unplaced`), for a key of any kind since version 190.
The reader validates bounds, non-empty `keys_on`, strictly increasing sorted
order with no duplicates, a key index in range (before version 190 an attempt
key kind, `Deduction`/`PartialMatch`), and
absence of self-links (`place_kind == 3 && place_idx == key_idx`), and remaps
indices (merging into any already-committed key in the importer). `refs`
also carries `pattern_heads` alongside `nodes`
and `written` carries `Key::NnsHead` (tag `4`) for dependent NNS component
token locations (`Templates::nns_component_locs`).

```
refs := len:u32 payload?                                  after extents; len 0: the table was off
payload := sets:n (ns:u32 cls:u32 m:u32 decl:u32*m)*
           entries:n (lo hi entity found enclosing qual udir adl: u32*8, role:u8 flags:u8 how:u8)*
           specs:n (entry spec entity found adl: u32*5, flags:u8 how:u8)*
           nodes:n (0 entry:u32 expr:u32 | 1 entry:u32 ty:qref loc:u32 | 2 entry:u32 decl:u32 | ... | 5 entry:u32 decl:u32 | 6 entry:u32 expr:u32 | 7 entry:u32 owner:u32 loc:u32 | 8 entry:u32 ctor:u32 loc:u32 | 9 entry:u32 expr:u32)*
           udirs:n (entry decl udir: u32*3)*
           leads:n (entry colon tilde spec close langle rangle expr spec_namespace: u32*9)*   tokens and namespace NONE when absent
           (found sets and rows, WP-2472)
           groups:n (m:u32 decl:u32*m)*                         since WP-3144: the declarator groups of the shared entries
           (substitution keys and rows, WP-3540 / WP-3541)
           token_less:n (cause_kind:u8, cause loc spec entity found udir adl index: u32*8, role:u8 how:u8 flags:u8)*  since WP-3706 (IMAGE_VERSION 112)
           (friend template-head ranges, operator searches, and per-specialization misses)
           ref_paths:n (entry:u32 path)*
           pattern_paths:n (entry:u32 candidate:u32 path)*
           declared:n (entry:u32 declaration:u32)*
           formed:n (entry:u32 kind:u8 decl:u32)*                since WP-5450 (IMAGE_VERSION 224)
           proto_params:n (ctx owner loc name: u32*4, ty:qref, index:u16 flags:u16)*  since WP-4702 (IMAGE_VERSION 170)
           (dtor_companions)
           elaborated_tags:n entry:u32*                         since WP-5689 (IMAGE_VERSION 288)
           pseudo_dtors:n (expr:u32 component:u32 name:u32)*    since WP-5579 (IMAGE_VERSION 259)
           reflect_operands:n entry:u32*                        since WP-5560 (IMAGE_VERSION 290)
           (stmt_ord_routes, stmt_udirs, stmt_pattern_origins, known_divergences)
           place_attempts:n (place_kind:u8, place_idx:u32, [spec:u32 if kind==4], key_idx:u32)*  since WP-4790 (IMAGE_VERSION 188; any key kind since 190)
           place_incomplete:n (key_idx:u32, reason:u8)*         since WP-4790 (IMAGE_VERSION 188; any key kind and tag 8 since 190)
           inst_caller_events:n (entity:u32 reach:u8 events:n (0xFF:u8 | kind:u8 template:u32 args extra:u32)*)*  since WP-4987 (IMAGE_VERSION 192)
           extent_miss:n decl:u32*                              since WP-5026 (IMAGE_VERSION 194)
           exc_spec_miss:n decl:u32*                            since WP-5033 (IMAGE_VERSION 195)
           made_by:n (tag:u8 row:u32 kind:u8 unkeyed:u8 keys:n key:u32*)*  since WP-5087 (IMAGE_VERSION 198)
           member_extent_miss:n (class:u32 pattern:u32)*        since WP-5068 (IMAGE_VERSION 199)
           body_miss:n decl:u32*                                since WP-5075 (IMAGE_VERSION 200)
           judged_checks:n (template:u32 args)*                 since WP-6214 (IMAGE_VERSION 287); written after the failed regions of the keys
path :=    0:u8 | 1:u8 directive:u32 | 2:u8 chain:u32
```

Tests: `tests/conformance/written_refs/module-image.cpp` (an importer
built from the image) has the golden of `module-replay.cpp` (built by
replay); `bmi_image/refs.rs` (round trip, the off section, skipping,
validation); `crates/kiln_driver/tests/written_refs_carry.rs` (a unit
compiled without the table is unrecorded in a recording importer).

**Static assertions in class templates (WP-1307).** A
`static_assert` in a class template, a member class of one or a
partial specialization (dependent: `DEPENDENT_CTX`) is a member record
(kind 26) in its class's member order; its condition and message are
body expressions walked like a default member initializer. A
non-dependent one makes no record (it was checked when the unit was
compiled), and one in a function template's body is a local
declaration ("a static assertion in a template" until local
declarations of templates are carried). The validator requires the
record in a class definition, dependent, in a dependent class, unnamed.
The reader builds the declaration with a placeholder `true` condition
and sets the expressions after the bodies: a specialization the unit
completed, and so already checked, may be instantiated while the
records are built. Tests: `image-static-assert-run.cpp`,
`kind2_declaration_image_static_assert_in_template` (the importer's
failing instantiations report what a replay reports).

**Specializations named before the definition (WP-1307).** A Spec
reference the unit completed is completed by the reader at its record
only when the template's pattern is defined by then; one named before
the definition (`template <class T> struct X; using XI = X<int>;`) is
completed at the first member reference to it, or after the bodies, as
a replay completes it at its first use after the definition. A member
reference's pattern may be a member of any declaration of the
template's chain. Test: `module.unit/alias-forward-template.cpp`.

Still falling back: a partial specialization declared before it is defined
("a redeclared partial specialization"), partial specializations in a
class or of a member template ("a member template or a template in a
template"), constrained ones ("a constrained template", WP-1284),
arguments that are dependent expressions ("a partial specialization
argument the image does not carry"), and explicit specializations
whose template has a non-type parameter with a default argument ("an
explicit specialization using a non-type default argument"). Member
templates, templates in templates and redeclared templates are carried
since WP-1292 (below).

**Variable template specializations (WP-1307).** A partial or
explicit specialization of a carried variable template is a `Var`
record listed in the same specialization section, with a template
record of kind 3: a partial one with its head and converted
arguments, an explicit one with its printed arguments (sema keeps no
written ones for a variable; the converted less the trailing defaults
convert and print the same). The validator accepts a `Var` record for
a kind-3 template where it accepts a `Record` for kind 1. The reader
builds a partial one with `var_partial_spec` and an explicit one with
`find_or_create_var_spec`, marked explicit and declared in its lexical
scope, as `act_on_var_spec_declarator` does; its initializer follows
as any variable's. Uses of a variable template specialization in a
non-dependent body (`kind<char **>`) still fall back ("a template
argument list"). Tests: `image-var-spec-run.cpp`,
`image-var-spec-errors.cpp`.

*Static assertions in templates.* A `static_assert` in a class template
(or a partial specialization) is checked again by each instantiation
([temp.inst]/3). Before WP-1283 the image silently left it out, and an
importer accepted ill-formed instantiations; WP-1283 refused it ("a
static assertion in a template"), and since WP-1307 it is carried
("Static assertions in class templates" above). A non-dependent
`static_assert` was checked when the module was compiled and is still
not carried.

*Declarator locations.* Sema keeps, beside each declaration of
dependent type, where its first type-specifier, its outermost
`&`/`&&` and its innermost `*`/`[` were written (`type_spec_locs`,
`ref_locs`, `inner_chunk_locs`); an instantiation that forms an invalid
type is diagnosed there (`T arr[2]` with `T = void`, at the `[`). The
`declocs` section (`bmi_image/declocs.rs`, after the specializations)
lists them as (record, kind, location) triples, ascending, for every
carried record, so an imported pattern's instantiation reports what
replay reports. Before WP-1283 they were missing and such errors
pointed at the declaration's type-specifier. A function parameter's
entries are not carried yet (parameters are not records).

**Member templates (WP-1292).** `bmi_image/membertempl.rs` carries
member function and class templates ([temp.mem]) of classes and class
templates, at any depth, and their out-of-line definitions.

- *Depth.* A template-head declared in a class has the depth of the
  number of class templates and partial specializations enclosing it;
  its parameter records carry that depth. The validator computes the
  depth from the context chain and checks it. A generic lambda's call
  operator template (and the conversion function and static invoker
  templates that share its head) also counts the function and
  variable templates enclosing its closure (WP-3410,
  [expr.prim.lambda.closure]/3): `template <class T> auto f(T t) {
  return [](auto x) { return x; }(t); }` puts the call operator's head
  at depth 1. The walk goes from the closure to its function; a closure
  whose context is not its owner (a lambda in a variable template's
  initializer or in a default argument, whose context is the
  namespace) continues at its owner (the lambdas section's `owner`
  word; a parameter word names its function). The conversion and
  invoker templates and their patterns are declared by sema outside
  the template scope, so in a dependent closure they are the only
  members without the dependent-context flag; the validator accepts
  them there (they are claimed with the call operator's head).
- *Out-of-line definitions.* `template <class T> template <class U> T
  S<T>::mul(U)` and `template <class T> template <class V> struct
  S<T>::Out { ... }` are preceded by one parameter record per parameter
  of each enclosing template-head, outermost first, then by the
  definition's own head's parameters, all in its lexical context. The
  definition claims the enclosing heads' parameters, its template
  record claims its own. The pattern's context is the class, its
  lexical context the namespace, and its `prev` the in-class pattern.
- *Claims.* Every dependent record belongs to exactly one template: a
  member of a class template's pattern is claimed by the class, except
  a member template's pattern and parameters (its template record's)
  and an out-of-line definition's enclosing heads (the definition's).
- *Redeclared templates.* Template declarations have no redeclaration
  link of their own. The writer's `prev` of a template record is the
  template described by its pattern's previous declaration
  (`described_template(prev(pattern))`), the declaration sema replaced
  in lookup, and the reader passes the same `prev` to `template_decl`.
- *Inherited defaults* ([temp.param]/12). A redeclaration's parameters
  carry only their own defaults. After the bodies are built, the reader
  runs, for each redeclared template, what `finish_template_pattern`
  runs: `merge_template_defaults` and `record_inherited_defaults`
  against the earlier declaration's head, so `D<>` and `scaled(4)`
  resolve as after a replay.

Tests: `image-member-template-run.cpp`, `image-member-template-errors.cpp`
and `kind2_declaration_image_member_templates` (an error inside an
imported member template's pattern is reported as after a replay);
generic lambdas in templates: `image-generic-lambda-templ-run.cpp` and
`kind2_declaration_image_generic_lambdas_in_templates` (WP-3410).

**Polymorphic class templates and pack bases (WP-1292).** A class
template's pattern with virtual functions, overriders, `final`, pure
virtual functions, virtual destructors and virtual bases is carried as a non-template
class's is ("Classes (S3)"): the pattern's `FnSpec` bits and definition
bits are the pattern's, and an instantiation computes its overridden
functions, key function and vtable as after a replay (the pattern's own
overridden sets are empty, as sema leaves them). A base-specifier's
flag byte has bit 0 `virtual` and bit 1 pack expansion
([temp.variadic]/5.2): a pack base `Ts...` carries its pattern `Ts`
as its type, only in a dependent class, where the validator checks it
as any dependent base. Test: `image-poly-template-run.cpp`. A dependent
base is a type parameter or a dependent specialization, also named
through a dependent alias template specialization the validator looks
through (`bc<!is_ptr<T>::value>`, WP-1300; test
`cpp.include/pch-expr-alias-base-run.cpp`).

**Friends (WP-1292).** `bmi_image/friend.rs` carries the friend
declarations ([class.friend]) of classes that are not templates:

- the befriended function, or the class an elaborated `friend struct
  H;` introduces, is an ordinary record before its `Friend` record,
  with context its namespace, lexical context the class, and its
  `FriendKind` in bits 2 and 3 of the owner byte (1 declared, 2
  undeclared). The reader sets `misc.friend()` from them, so its
  builder enters a hidden friend (`Undeclared`) with `ADL_ONLY` as
  sema's does ([namespace.memdef]/3, [basic.lookup.argdep]/4); a friend
  redeclaring an earlier function is `Declared` and its `prev` is that
  function;
- the `Friend` record (payload code 25) is a member of the class with
  no name: either `target`, an earlier befriended function record
  lexically in the class, or a type reference and `owned`, the
  befriended undefined class record or none (`friend class Other;`
  naming an existing class);
- the class definition's friend list, written after its bases, is the
  record indices of the first declarations sema listed at `}`
  (spec/sema-class.md §2.4); the reader sets it before
  `complete_record_definition`. A list entry outside the image is "a
  friend outside the image".

The validator checks that a `Friend` record is in a defined class that
is not dependent and names an earlier befriended record of that class,
that a record with friend bits is a function or undefined class in a
namespace whose lexical context is the open class, and that friend
list entries are earlier function or class records without adjacent
duplicates.

**Friend templates and friends of class templates (WP-1307).** A
friend function template or class template (`template <class U>
friend struct It;`, the `__wrap_iter` shape, where the friend is the
template's first declaration) is a Template record with friend bits
whose head and pattern carry the class as lexical context; its
`Friend` record is dependent (`DEP`), as sema marks it, even in a
non-template class. A friend in a class template (a hidden friend
defined in the class, or a declaration of a namespace function or
class) is carried when its befriended record's lexical class is a
carried dependent class: the befriended record is dependent, owned by
that class for the validator's dependent-record claims (its head
depth is the class's level), and a friend function's body is a pattern
body. The validator accepts a `Friend` record in any class
definition, dependent exactly when its class is or it names a
template, and Template records of kind 0 or 1 in friend lists. The
reader skips inherited-default recording for a dependent friend class
template as `finish_template_pattern` does. Still falling back:
befriended member functions ("a friend member function"), friend
specializations and friends that are members of class templates ("a
friend specialization or member of a class template"), friends
declared by a qualified name in a class template ("a friend declared
by a qualified name"), and other friends of class templates ("a friend
declaration in a class template"). Tests: `image-friend-run.cpp`,
`image-friend-errors.cpp`, `image-friend-template-run.cpp`,
`image-friend-template-errors.cpp`,
`kind2_declaration_image_polymorphic_templates_friends_and_implicit_members`,
`kind2_declaration_image_friend_templates_errors`; an xfail repro of a
pre-existing attachment check, `module.unit/friend-template-instantiated-attachment.cpp`.

**Context reasons (WP-1292).** A record whose semantic context is not
in the image is "a member of a class outside the image" when the
context is a class (a cascade of the class's own reason) and "a
declaration in an unsupported context" otherwise.

**Imports, partitions and using-declarations (S6, WP-1068).** S6
lets three new shapes produce an image: a unit with imports, a unit
that re-exports (`export import`), and a module partition. It also
carries the using family in the purview.

*Imports and re-exports: a replayed preamble.* An image does not
encode what a unit imports. The importer replays the unit's
*preamble* instead: the main file from byte 0 up to the end of the
unit's last top-level module or import directive. That covers the
module declaration and every `import`, `export import` and header-unit
import, with the replay's own preprocessor and parser. Each import
therefore runs through the importer's ordinary path: the module file
is found from the capsule's recorded imports (§11.2), and an image or
a replay of that module is used as for any other import. The import
declarations are made by sema as in a replay. As a result, the
following are those of the replay by construction:

- visibility ([module.import]/2, an `export import` making the
  imported unit's exports visible to importers of this one, §5);
- reachability ([module.reach], the interface dependency set);
- entity identity and cross-unit merging (§6, WP-460);
- the `import` tracking that `-fmodule-file-deps` and codegen read.

When the replay reaches the preamble's end, the preprocessor stops
lexing the main file. The parser then builds the records after it from
the image, with the unit (and its module directive) already entered.

The image header carries a `preamble` word after `name_loc`: the
main-file offset just past the newline ending the last module or
import directive. It is `u32::MAX` when the unit imports nothing. For
that case the S1–S5 path is unchanged: nothing is replayed, and the
reader applies the module directive itself. The writer takes the
offset from the preprocessor, which records where each module and
import directive of the main unit's own main file ends (include
depth 0, `ModuleDirective::end`). A directive in an included file or
in a macro expansion leaves no usable offset, and such a unit falls
back ("an import outside the module's main file, or code after its
`;`"). So does a directive followed on its line by anything but blanks
and a `//` comment (`import M; int x;`, which since WP-1198 declares
`x`): the preamble must end at a line start. Every record of an
image with a preamble must lie after it ("a declaration before the
module's last import").

The writer skips every declaration owned by another unit: imported
ones, and those of the units the preamble's imports replayed. A record
that refers to one of them falls back, with the existing reasons
(each pinned by `kind2_declaration_image_imports`):

- a body naming an imported declaration ("a body referring to a
  declaration outside the image");
- a qualifier naming an imported namespace ("a qualifier naming a
  namespace outside the image"), a type naming an imported class ("a
  type declared outside the image"), an alias or directive naming an
  imported namespace ("a using-directive or alias naming a namespace
  outside the image");
- a namespace reopened from an import, and an implicit member or
  instantiation of an imported class or template ("a declaration in an
  unsupported context").

S6 thus carries the declarations a unit adds on top of its imports, as
long as they do not refer to them. Referring to imported entities
needs an external-reference record (a module key and a source
position, like the AST capsule's position-keyed resolver,
`bmi_ast::value`), and that is a follow-up. A unit made only of
imports and re-exports (an umbrella `export module M; export import
A; export import :P;`) has an empty record list and is fully carried.

The name gate (Part 2a, "ODR merging") is checked twice. The first
check runs before the preamble is replayed. The second runs at its
end, because the preamble's imports may have made a gated name seen.
If the second check fails, or the stop lies inside an open `#if`, the
preprocessor does not stop. It goes on lexing the rest of the main
file and the unit replays, with the reason logged ("its image declares
'X', already seen", "its preamble ends in a conditional"). A preamble
past the end of the recorded main file, or off a character boundary,
replays from the start ("its image has a bad preamble").

Mechanics. `try_image_unit` enters the unit with the ordinary
`replay_capsule_unit` and then gives the unit's main-file frame a
lexer over bytes `0..preamble` and an `ImageStop`. At that lexer's end
of file, `image_stop_reached` decides: on success the frame pops as at
any end of file, and `Marker::UnitEnd` (and the parser's
`Event::UnitEnd`) carries the image, which the parser hands to
`Sema::load_module_image` (`after_preamble = true`) before
`act_on_unit_end`; otherwise the frame's lexer is replaced by one over
`preamble..len` and lexing goes on. The reader checks that
`after_preamble` matches the image (a preamble word iff a preamble
mode load) and that the unit sema entered has the image's key; either
mismatch is a corrupt file ("a preamble that does not match the
import", "a preamble that does not enter the image's unit"). The
writer's offset is `ModuleDirective::end`, which the parser passes to
`Sema::module_note_directive_end` after each module or import
directive of the main unit; a `None` there (an include or a macro
expansion) makes the unit fall back.

*Partitions.* An interface partition (`export module M:P;`) and an
implementation partition (`module M:P;`) produce images like a
primary interface. The image's `module` string is then the unit's key
(`M:P`). The partition's own module directive is part of its preamble,
so a partition always takes the preamble path, even without imports.
After the stop, the reader checks that the unit sema entered has the
image's key, and reports a mismatch as a corrupt file. The kind and
the partition name come from the replayed directive, so a primary that
imports its partitions (`export import :P;`, `import :Q;`) gets
module linkage across the partitions as the replay does. Every record
is owned by the partition's unit with its purview and export bits
(§5). A module implementation unit (`module M;`) and a private module
fragment still fall back ("a unit that is not a module interface or
partition", "a private module fragment").

*Using-declarations, using-directives, using-enum and namespace
aliases.* These are carried at namespace scope, including inside
`export` and `export namespace`. Each is a record whose owner byte
holds its purview and export bits. An importer's lookup finds an
exported shadow exactly as in the replay, and a non-exported one stays
invisible ([module.interface]/2, [basic.lookup]/4). There are five
kinds:

- kind 20, *using-declaration*: a named record whose payload is the
  qualifier, as steps (`::`, a namespace record of the image, a class
  type). It is not in the lookup table: the declaration itself is
  found through its shadows.
- kind 21, *using-shadow*: the payload is the target, an earlier
  record of a declaration (a function, variable, class, enumeration,
  enumerator, typedef, alias, template or shadow). Its name is the
  target's. Its `prev` is the earlier shadow of the same target in the
  same scope that it replaces in lookup (a repeated using-declarator).
  The reader rebuilds each one with `AstBuilder::using_shadow`, so the
  shadow set of a using-declarator is the records that follow it. A
  second word (WP-2025, `IMAGE_VERSION` 61) is the record of the
  using-declaration or using-enum-declaration that introduced the
  shadow, an earlier record of the same context, or `NONE`: the reader
  links each using-declaration to its shadows in record order
  (`AstBuilder::set_using_shadows`, so `Ast::using_shadows` and
  `Ast::shadow_using` answer as in the replay). The writer
  (`shadow_usings`) refuses a carried using-declaration one of whose
  shadows has no record after it in introduction order (a fallback,
  never a shorter list). A third word (WP-3145, `IMAGE_VERSION` 92) is
  the record of the member of the shadow's class that hides it
  ([namespace.udecl]/14, `DeclArena::hidden_shadow`), a record of the
  same context before or after it, or `NONE`: the reader marks the
  shadow once every record is read, so either declaration order (and
  an implicit assignment operator declared at the class's `}`, whose
  re-declaration from its implicit record marks it too) imports as the
  replay has it. The writer (`shadow_hiders`) refuses a hidden shadow
  whose member has no record. A fourth word (WP-3401, `IMAGE_VERSION` 97) is
  the record of the shadow the using-declarator's lookup found for the
  target, when it found one (`Ast::shadow_named`), another shadow
  record before or after it, or `NONE`; the reader records it once every
  record is read. The writer (`shadow_nameds`) refuses a shadow whose
  named shadow has no record (a fallback, never a dropped link).
- kind 22, *using-directive*: an unnamed record whose payload is the
  nominated namespace's first record. The reader adds the directive to
  the lookup tables of its context's namespace (or the translation
  unit) as `using_directive` does. As in the replay, an imported
  directive is then seen by later lookups of that namespace.
- kind 23, *namespace alias*: a named record whose payload is the
  target, a namespace or alias record. Its `prev` is the earlier alias
  of the same namespace that it redeclares.
- kind 24, *using-enum*: a named (the enumeration's name) unlisted
  record whose payload is the complete enumeration's definition record.
  Its enumerators' shadows follow it.

Qualifier step 3 (`3 alias:u32`) names a namespace alias record. It
is used in a type's or body's nested-name-specifier and in a
using-declaration. The importer rebuilds it as `Nns::NamespaceAlias`
over the alias's namespace.

The importer rebuilds the exported `using std::X;` shape of `std.cppm`
from these records once the target is in the image or reachable
through an external reference. Until S5 and the external-reference
follow-up land, a using-declaration whose target lies outside the
image falls back ("a using-declaration naming a declaration outside
the image"), and so does a directive or alias naming a namespace
outside it ("a using-directive or alias naming a namespace outside the
image").

The following still fall back:

- using-declarations in a class: member shadows, access, hiding, and
  inheriting constructors ("a using-declaration in a class");
- dependent and pack using-declarations (`UnresolvedUsing*`,
  `UsingPack`);
- block-scope using-declarations and directives in bodies.

*S6, measured* (WP-1068; harness profile, aarch64, `/usr/bin/time -v`,
median of 5 interleaved). An ad hoc project: two interface partitions
and an implementation partition of 400 classes, 400 `constexpr`
functions and 400 aliases each (about 2400 records), a primary of 1600
records that re-exports the first two and imports the third, a module
that re-exports the primary, and a consumer that uses all of them in a
`static_assert` and `main`.

- Import, `-fsyntax-only`: 0.11 s and 20.3 MiB replayed, 0.04 s and
  15.0 MiB from the images (clang 19: 0.01 s, 85.5 MiB). `-c`: 0.12 s
  to 0.05 s, peak RSS unchanged at 60.0 MiB (LLVM's).
- Precompiling the primary and the re-exporting module, whose imports
  now come from images: 0.12 s to 0.07 s and 0.10 s to 0.04 s, peak
  RSS 19.8 to 15.4 MiB and 20.3 to 14.3 MiB. A partition's own
  precompile, which imports nothing, grows from 0.04 s and 13.9 MiB to
  0.05 to 0.07 s and 16.6 MiB (writing about 2400 records), and its
  module file from 78 KiB to 461 KiB (about 160 B per record).
- On/off equivalence: identical LLVM IR and identical visibility errors
  (`kind2_declaration_image_imports`, `image-part-run.cpp`,
  `image-part-hidden.cpp`).

**Locations (S7, WP-1070).** Before S7 every carried location had to be
in the unit's main file, so a purview that #included a header, or any
declaration a macro produced, replayed. S7 carries the locations of the
module's source manager (spec/source.md) that the image uses, in an
image location space of its own:

- **File table.** One `file` per buffer the image's locations are in:
  its spelled name (as diagnostics print it), its absolute path when the
  module file was built (empty for an in-memory buffer), the decoded
  text's length, its content hash (FNV-1a 64, `kiln_source::hash`, the
  hash module files share) and whether it was entered as a system
  header. An in-memory buffer (`<scratch space>`, which token pasting
  and `_Pragma` write) carries its text inline. Since WP-1310 so do
  the predefined buffers (`<built-in>`, `<command line>`: a predefined
  macro such as `__CHAR_BIT__` expanded in a template), with their line
  markers and `#line` directives as `(offset, presumed line, presumed
  name or none)` triples (file flag 4), which the reader adds to the
  buffer again so a note in it prints the same presumed position; a
  predefined buffer is entered at its own range, never from a
  precompiled header's root. A file on disk with `#line` directives
  still falls back. Entry 0 is the unit's main file.
- **Location records.** One `sloc` per inclusion range or macro
  expansion entry of the module's source manager that a carried
  location is in, or that such a range or entry names: an inclusion
  (`file`, the image location of the `#include` that entered it or
  `u32::MAX` for the buffer's own range, and its file-kind marks, so
  `# 1 "x" 3` and `#pragma GCC system_header` survive), the expansion of
  a macro's body (spelling, length, the invocation's range, the macro
  name's range) or a macro argument's (spelling, length, the
  parameter's range), or an `#embed` directive's bytes (spelling in the
  scratch buffer, length, the directive's `#`; WP-2544, tag 3, under
  `IMAGE_VERSION` 84). Record `k` covers image locations `[base_k,
  base_k + len_k]` with `base_0 = 0` and `base_{k+1} = base_k + len_k +
  1`, where `len_k` is the file's length or the expansion's; a record
  names only earlier records (the source manager allocates every
  dependency before what names it), and expansion records are made once
  per entry, so every declaration in one expansion shares them. Record
  0 is the main file's own range: a main-file location is its offset,
  as before S7.
- **Writing.** A location is carried by carrying its range or entry,
  dependencies first (an explicit stack, no recursion). It falls back
  with the reasons listed under "Bodies" (a predefined buffer, `#line`,
  invalid UTF-8) or when the image's space (below the reserved words)
  is used up.
- **Reading.** The reader checks the records against each other and
  the file table (every record names earlier records, a spelled range
  stays in one record, record 0 is the main file's range, an in-memory
  text matches its hash), then recreates them in order with
  `add_inclusion` and `add_expansion`, so an imported declaration's
  location is an ordinary location of the importer: its caret, its
  include stack ("In file included from m.cppm:3:") and its macro notes
  ("expanded from macro") are the replay's, byte for byte
  (`kind2_image_header_locations`). The main file is the module file's
  recorded copy, as for replay. Every other file is added with
  `add_lazy_file`: it is stat'ed and identified but not read, so a file
  the importer later `#include`s is the same buffer; its text is read
  only when a diagnostic needs a line or a column.
- **Changed files.** A header whose size differs from its record, or
  that is missing, makes the unit replay ("'./h.h' changed since the
  module file was built", "'./h.h' is missing"); replay uses the module
  file's recorded copies, so the carets are the replay's. A file
  already loaded with other text replays the same way. A file of the
  recorded size whose text then fails the hash uses the module file's
  recorded copy (`-v`: "note: './h.h' changed since its module file was
  built; its recorded text is shown"), and failing that prints no line
  or column at all ("its text is not available"). Either way no
  diagnostic points at a wrong position (`kind2_image_edited_header`).

**Attributes (WP-1278).** Every attribute node of a carried declaration
is one record of the `attrs` section (`bmi_image/attrs.rs`): the node's
kind, syntax, flags and location, its two argument words, and the
written scope and name sema keeps for diagnostics. One table, keyed by
kind, says how a kind's words travel, and it is the whole format:

- plain words with a bound per word (flag-only kinds hold `0, 0`;
  `visibility` and `type_visibility` 0 to 2; `format` and
  `no_sanitize` any);
- a `Symbol` (`abi_tag`, `no_builtin`; `builtin_alias` and
  `target_clones` with a word `b` of 0 or 1), written as text;
- an ordinary string literal (`section`, `target`, `weakref`,
  `omp::assume`, `#pragma clang section` with its section kind in `b`),
  written as text and interned again as an ordinary literal (WP-1806);
- a literal and a location (`alias`, `ifunc`, `target_version`: `b` is
  one past the `)`), written as text and an image location;
- a function and a location (`cleanup`): `a` is an earlier record (the
  cleanup function is declared before the variable), `b` a location; a
  function outside the image falls back with "a cleanup function the
  image does not carry";
- an expression list (`annotate`): `a` the first expression, the
  others a run of `xexprs`;
- a raw list (`callback`): its words, a run of `words`;
- expressions (`deprecated`, `nodiscard`, `unavailable`, `alloc_size`,
  `alloc_align`): expression records of the bodies section, built after
  the bodies and attached then;
- a builtin id (`BuiltinAttr`), written with its spelling, which must
  name the same id in the importer's table;
- `nonnull`'s parameter indices: a run of `size_t` integer literals
  (value and location), empty for every parameter;
- an asm label, written as its text. A written label (flag 2 clear)
  also names the first declaration's symbol, as the parser
  records it; an inherited one (flag 2) must match that symbol. The
  label may be written on a later declaration than the first (glibc's
  `__REDIRECT` redeclares a prototype with one, WP-1310): the first
  declaration's symbol is carried by that declaration's record, which
  is in the image because a redeclaration of an entity outside it is
  refused (`pch-redirect-label-run.cpp`).

A function's builtin identity (the `builtin_id`, `lib_builtin` and
`gnu_lib_twin` side tables) travels as (record, map, id, spelling), the
spelling checked like a builtin attribute's. The importer attaches the
nodes right after it builds the declaration, in the unit's order, so its
consumers (codegen visibility and linkage, mangling, the use-site
warnings with their notes in the header, sanitizer checks) see the
replayed declaration's attributes. A kind the table does not list, or
a node whose words fall outside its row, falls back with "an attribute
the image does not carry yet", and the census lists the kind by name:
a wrong attribute on an imported declaration is a miscompile, so the
image never guesses. `aligned` and `alignas` with an expression or no
argument are carried since WP-1310 (row `ExprA`: `a` the expression or
none, the target's biggest alignment; the layout reads the attribute).
Every kind in `kiln_ast/src/attr.rs` is either in the table or in its
exemption list (WP-1806): a unit test (`every_kind_is_carried_or_exempt`)
fails when a kind is added without one of the two. Exempt, never
attached to a declaration node: `annotation` (moved into the
annotations table), `common`, `cpu_dispatch`, `cpu_specific`, the
statement attributes (`assume`, `fallthrough`, `likely`, `unlikely`,
`musttail`, the loop hints, `code_align`: carried by the bodies
section's statement attributes or the body falls back), and the kinds a
type consumes (vector and function-type attributes, carried in the
type). A Swift parameter ABI is a function type's `abis` list. A
`constructor` or `destructor` priority that depends on a template
parameter falls back. Not carried, and so falling back: `preferred_name`
(a type argument), `diagnose_if` and `enable_if` (conditions evaluated
at the call), `alignas(type-id)` (a type in `b`), `gsl::Owner` and
`gsl::Pointer` with a type argument.

```
attrs   := strs:u32 str*
           recs:u32 arec*            ascending by record
           builtins:u32 (decl:u32 map:u8 id:u32 name:u32)*
           ints:u32 (value:u32 loc:u32)*
           params:u32 (pos:u32 arec)*  WP-1314: parameter attributes,
                                     `decl` the function, ascending
           xexprs:u32 expr:u32*      WP-1806: `annotate` arguments
           words:u32 word:u32*       WP-1806: `callback` lists
arec    := decl:u32 kind:u16 syntax:u8 flags:u8 loc:u32 a:u32 b:u32
           s:u32 scope:u32 name:u32  s, scope, name: strs indices
```

`syntax` is 0 C++11, 1 GNU, 2 keyword, 3 `__declspec`, 4 pragma. For
an expression kind `a` and `b` are expression records or none, for
`nonnull` the start and length of its run in `ints`, for a `Symbol`,
builtin or label kind `s` is the text and `a` is 0.

A function parameter's attributes (WP-1314: `[[clang::lifetimebound]]`
on libc++'s `std::move`, `std::forward`, `std::min`; `noescape`,
`maybe_unused`) are `params` records: the function's record, the
parameter's position and the node, attached to the parameter as the
importer builds it. Only plain-word kinds travel there; a parameter
with another kind falls back with "an attribute the image does not
carry yet" (`pch-param-attrs-*.cpp`, `image-param-attrs-*.cpp`).

**Scopes and reserved names (WP-1278).** `bmi_image/scope.rs` carries
the scopes and names beyond named namespaces and export blocks:

- a linkage specification is an `Export` record (unnamed and
  transparent) listed with its language and whether it is braceless;
  the importer builds the `LinkageSpec`. A C one in a namespace falls
  back in a module: [dcl.link]/6 makes its functions and variables the
  same entities as the global ones of their names, which a module's
  reader does not record. A precompiled header carries it (WP-1310):
  the header's own links are redeclaration chains, and the reader
  records the header's C-linkage entities, namespaced ones included, in
  the consumer's extern C context (libc++ `<cxxabi.h>`;
  `pch-extern-c-namespace-run.cpp`, `-errors.cpp`);
- an inline namespace is a `Namespace` record listed as inline;
- an unnamed namespace is a `Namespace` record with no name. The
  importer extends the unnamed namespace its scope already has
  ([namespace.unnamed]/1, as the parser does) or declares it with its
  implicit using-directive, which the writer leaves out;
- the namespace `std` is carried. The importer extends the hidden one
  sema declared (around `std::align_val_t`, for a new-expression) if it
  has one, as the parser's first `namespace std {` does;
- reserved names are carried. Sema declares two kinds of global-scope
  names by itself, which the gate cannot see: builtins and the hidden
  namespace `std`. A declaration at global scope named `main`, with a
  builtin's name, or with a name sema predeclares there falls back;
- a builtin function sema declared while compiling the unit (an
  implicit `Function` in an implicit `extern "C"` linkage
  specification at global scope) is an `Implicit` record of kind 6,
  unnamed and at global scope, listed with its builtin id and spelling;
  its linkage specification has no record. The importer uses the
  builtin it has declared already or declares it as its own lookup
  would, so bodies call the importer's declaration. An image naming a
  builtin the importer does not declare (another table or target) is
  corrupt; one whose type names `FILE` falls back;
- an unnamed class or enumeration that a typedef names for linkage
  purposes ([dcl.typedef]/9) is listed with that typedef; the importer
  links them when it builds the typedef, so linkage and mangling use the
  typedef name. One that no typedef names (`enum { FE_INVALID = 1 };`,
  [dcl.enum]/2) is carried unnamed (WP-1284; the reader used to reject
  it, so the writer's self-check made such a header "an internal image
  inconsistency").

```
scopes  := inline:u32 u32*           ascending records
           links:u32 (rec:u32 lang:u8 braceless:u8)*
           builtins:u32 (rec:u32 id:u32 spelling:str)*
           anon:u32 (tag:u32 typedef:u32)*   ascending by typedef
```

**Constraints (WP-1284).** `bmi_image/constraints.rs` and
`bmi_image/requires.rs` carry constrained templates, concepts and
requires-expressions as patterns ([temp.constr], [expr.prim.req]):

- a concept is a `Template` record of kind 4 with no pattern. Every
  constraint is a body expression listed in the `cons` section with
  the record it belongs to and its kind: 0 a template parameter's
  immediately-declared constraint ([temp.param]/4), 1 a template head's
  requires-clause, 2 a function's trailing requires-clause, 3 a
  concept's constraint-expression. Each record has at most one of each
  kind, a kind-1 one is on a template, a kind-2 one on a function, and
  every concept has its kind 3. The importer patches them in after the
  bodies, as the parser attaches them;
- a specialization reference to a constrained template (or to a class
  template with a constrained member) falls back with "a specialization
  of a constrained template": the importer would check its constraints
  while it builds the records, before they are in. So does a concept
  merged with another unit's, and a type-constraint naming a concept
  template parameter;
- satisfaction is never carried. A concept-id the unit checked falls
  back; a dependent one is carried unchecked and checked by the
  importer's instantiations exactly as after a replay, with the same
  notes in the module;
- a dependent requires-expression is a body expression whose body is a
  record of the `reqs` section (its context, location, flags,
  parameters and the invented `expr-type` parameters of its
  return-type requirements, [expr.prim.req.compound]/1). The importer
  declares them before it builds the bodies. A non-dependent one (the
  unit evaluated it) and one whose access checks wait for an
  instantiation fall back.

**Dependent types and names (WP-1284).** `bmi_image/deptypes.rs`
carries the dependent types a pattern names as type tag 21: a
dependent name (`typename T::type`, `T::inner::type`), a dependent
template specialization (`T::template rebind<U>`), a type-trait
transform (`__remove_cv(T)`), a member pointer whose class or pointee
is dependent, a vector of dependent element type, and a deduced class
template placeholder ([dcl.type.class.deduct]: the type of a variable
written `Wrap w(x)`, with its deduced type once known). A qualifier may
have a dependent-identifier step (`T::inner::`, step 4). The importer
builds each with the type context's constructors, so canonical types
are the replay's. A placeholder whose template is named through a
qualifier or a parameter, and a vector of value-dependent size, fall
back; the other expression-bearing types are "Expressions in types"
below.

*Written locations.* A dependent type or qualifier component has no
location of its own; the parser records where each was written
(`templ.written_locs`, spec/sema-templates.md §5.8) and substitution
reports a failure there. The `written` section carries the entries
whose key the image carries (a type of the type table, a qualifier all
of whose components are carried), so an error substituting an
imported pattern has the replay's position and caret.
Since WP-4231, the `written` section also carries each function's
nonempty list of leading return type occurrences, keyed by the
function's declaration record. Its locations stay in parser order,
including distinct tokens from the same macro invocation. Each
function has at most one list. If the image carries the function and
cannot carry every location in the list, the unit falls back to replay.
The `nested` section (WP-1859, right after `written`) carries the
written parameters of function types inside other declarators
(`templ.nested_params`, spec/sema-templates.md §5.8.1) whose parameter
type the type table carries: per key (type, parameter index) each
parameter's location, its Swift parameter ABI attribute's (`NONE` when
absent) and whether it was declared as an array. Substituting an
imported pattern checks them again, as after a replay: an address space
on a parameter of `void (*)(int __attribute__((address_space(N))))` or a
Swift-ABI parameter's type, made invalid by the template argument, is
an error (a deduction failure where one is).

**Deduction guides (WP-1284).** The implicit guides
([over.match.class.deduct]/1) are not carried: the importer forms them
on first use from the class template's constructors, as after a
replay, so a deduction's candidates and notes are the same. An explicit
guide is a `Function` record of kind 5 named by the special name word
`0xFFFF_FF03`, at namespace scope, alone or as a function template's
pattern; the importer builds it with `deduction_guide`, naming the
class template its return type specializes. A guide whose return type
is not written as `C<args>` (an alias or a qualifier), a member guide
("a member deduction guide": since WP-1292 carries member class
templates, the writer refuses it by name rather than leaving it to the
validator), and one with an `explicit(expr)` specifier fall back.

```
cons    := n:u32 (kind:u8 decl:u32 expr:u32)*
reqs    := n:u32 (ctx:u32 loc:u32 flags:u8
                  np:u32 (name:u32 loc:u32 ty:qref pflags:u16 flags:u8)*
                  ni:u32 (depth:u16 loc:u32)*)*
written := n:u32 (key wn:u32 loc:u32*)*   by first location
key     := 0 qref | 1 n:u32 step* | 2 carrier_type:u32 | 3 function_rec:u32
type    += 21 dep                    WP-1284
dep     := 0 keyword:u8 n:u32 step* name:u32          dependent name
         | 1 keyword:u8 n:u32 step* name:u32 n:u32 targ*
         | 2 kind:u8 base:qref result:qref            transform
         | 3 pointee:qref class:qref                  member pointer
         | 4 elem:qref count:u32 kind:u8              vector
         | 5 template:u32 deduced:qref                deduced placeholder
step    += 4 name:u32                dependent identifier
```

**Expressions in types (WP-1300).** `bmi_image/exprs.rs` carries the
types and template arguments that hold an expression. Each expression
is an *expression section* of `texprs`: a body arena of its own
(constants, strings, expressions, no statements) whose last
expression is the root. The forms:

- `decltype(e)` ([dcl.type.decltype]), type tag 22 kind 0: the
  section, the computed type (the `Dependent` builtin for a
  type-dependent operand) and flags (bit 0 instantiation-dependent,
  bit 1 canonical). `decltype(nullptr)`, `std::nullptr_t`, is the
  first of these (`<bits/c++config.h>`, `<stddef.h>`);
- a value-dependent array bound `T[e]` ([temp.dep.constexpr]), kind 1;
- a pack expansion `P...` of a known expansion count
  ([temp.variadic]), kind 2;
- `noexcept(e)` on a function type whose operand is not a `bool`
  literal ([except.spec]/2): exception bytes 7 (`noexcept(e)` false), 8
  (true) and 9 (value-dependent), followed by the section;
- a template argument written as an expression ([temp.arg.nontype]),
  in a written specialization (an alias template's arguments, a class
  template's when they are not a literal of the converted value, a
  dependent template specialization's): `targ` 2 with the section and
  whether the argument has a profile.

The canonical forms (`DependentDecltype`, a dependent array of a
profile bound) are written through the profile's first expression
with the canonical bit, and the importer takes the canonical type of
what it builds, so both share replay's profile and canonical type. The
importer builds a section with the first type naming it, before any
declaration record uses the type and before the image's bodies. It
recomputes each profile as replay does: `dependent_profile` for a
type's operand and `profile_expr` for an argument's. The validator
requires each type's sections to name only records its record bound
allows, and each section to be named by at least one type.

A section may not name a function or requires-expression parameter
or a local declaration, because the importer builds types first. The
writer refuses such a type with "an expression in a type naming a
parameter or local declaration". There is one exception: a function's
own `noexcept(e)` whose operand names its parameters, such as
`noexcept(noexcept(x.swap(y)))`. That function's type is carried with
no exception specification. A `late` entry gives the function record,
the exception byte and the operand's expression in the image's
bodies, and the importer sets the specification once the bodies are
built, as the declarator did. A trailing `decltype` naming
parameters still falls back. `SubstNonTypeTemplateParmExpr` (the
parameter record and its replacement), which an alias
specialization's substituted underlying type holds, is appended to
the kind table.

```
texprs  := n:u32 (consts strings exprs stmts)*   stmts empty
           late:u32 (rec:u32 exc:u8 expr:u32)*
type    += 22 ex                     WP-1300
ex      := 0 sect:u32 under:qref flags:u8        decltype(e)
         | 1 elem:qref sect:u32 canon:u8         dependent array
         | 2 pattern:qref n:u32                  counted pack
targ    += 2 sect:u32 profile:u8                 an expression
```

**Fallback census (WP-1070).** `-fkiln-bmi-image-census` (hidden, with
`--precompile` or `-fmodule-output`) builds the image a second time in
census mode and prints on stderr, after the compile's diagnostics, how
much of the unit it carries: "image census for '<module>': N top-level
declarations, C carried, R not", then one line per fallback reason with
its count and the first example in source order (`file:line:col`, or
the declaration's kind and name when it has no location), most frequent
first, then the attributes of the declarations refused for their
attributes, by name (a kind with no name as `(kind N)`). A top-level
declaration is one whose lexical parent is the translation unit, a
namespace, an export or a linkage specification (a member, a parameter or a template's pattern counts as
its outermost such declaration; carried scopes are not counted
themselves). The census records the *first* reason of each, rolls the
declaration back and goes on; a failing namespace is kept as a
placeholder so its members are counted on their own. A reason that is
the consequence of an earlier refusal ("... outside the image") is
prefixed `cascade: `. The module file written is the one without the
flag, byte for byte, and the image's own `-v` fallback reason is
unchanged (`kind2_image_census`). A unit with no image for a
unit-level reason prints "image census for '<module>': no image:
<reason>", and a non-module TU "image census: not a module unit".
`-fkiln-bmi-image-census=all` (WP-1320) also prints, last, one line per
refused top-level declaration in source order, "refused: <example>:
<reason>", for per-header tables.

**Versioning and the fingerprint.** Version 301 (WP-6864) carries a
`CXXPseudoDestructorExpr`'s recorded first type-name when it agrees with
the destroyed type ignoring top-level cv and the expression has no
`expr_begin` (spec/ast.md §5.10). Other recorded first type-names still
require replay. Expression bit 27
(`COLD_DTOR_FIRST`) adds a qualified type reference and a location.
A resolved destructor member uses the existing lookup and begin fields.

Version 299 (WP-6865) carries the places
an argument-dependent lookup left unsearched, beside its candidates
(spec/ast.md §18.13.11). An older image has the mark alone, which would read
as "anywhere". A place the image does not carry or the importer cannot map
empties the list.

Version 297 (WP-5751) has the layout of
version 294 and requires a friend declaration to redeclare the function an
earlier block-scope declaration declared (spec/sema.md, block-scope `extern`
declarations): an older image can hold the friend without the attributes of
that declaration (`tests/modules_bmi.rs`
`kind2_image_with_older_redeclaration_chains_replays_capsule`).

Version 295 (WP-5584) has the layout of
version 294; an inline variable's stored value changed, and with it the
start-up word an importer gives the variable (the word itself is not stored).
The value is decided at the declaration (spec/ast.md §25.1), so a variable
whose initializer uses something defined later in the unit is not
constant-initialized. An older image holds the value computed at the end of the
unit, which an importer would emit.

Version 294 (WP-6345) has the layout of
version 293. An older image can hold values and template arguments computed
from an `offsetof` that rounded up the size of an array of an enumeration
aligned later.
Version 293 (WP-6254) carries the places
of a key's counted misses after its skipped places, with five more reason
values (spec/ast.md §18.14.15).
Version 292 (WP-5770) carries the
qualifiers after `.` and `->` whose first name a specialization looks up in
the object's class (`object_sites` in `refs`, spec/ast.md §18.16.10).
Version 291 (WP-6501) has the layout of
version 290. Each shadow of a block-scope using-declaration has a record that
names it, unless one of them cannot be carried. An older image has no such
record, and an instantiation from it would look the name up again
("Block-scope using family").
Version 290 (WP-5560) carries the
marks of the entries that name the operand of a `^^` (`reflect_operands`,
after `pseudo_dtors`) in `refs` (spec/ast.md §18.4.1). A previous image
has neither the marks nor the entries of operands that are no type-id.
Version 289 (WP-6249) carries, with the
skipped places of a key, the failed requirements they stand behind
(spec/ast.md §18.14.15).
Version 288 (WP-5689) carries the names of
elaborated-type-specifiers without a route set (`elaborated_tags`, after
`dtor_companions`) in `refs` (spec/ast.md §18.16.1).
Version 285 (WP-5944) has the layout of
version 284. An older image can hold a wrong value for an enumerator whose value
names its own enumeration in an instantiation, and what was computed from it.
Version 284 (WP-5906) adds a word to the
`sizeof` and `alignof` records of version 283, the second word of a
`UnaryExprOrTypeTraitExpr`: the alignment an `alignof` keeps
(`ExprArena::fixed_alignof`). An older image can hold values, class layouts and
template arguments computed from the size 0 of an array whose element was
completed after its first use, the alignment 1 of an array of unknown bound, or
an atomic type laid out before its class.
Version 283 (WP-5792) has the layout of
version 277. It requires the written qualifier of a destructor name
(`x.N::B::~B()`) in `expr_nns`, and the lookup of a member access's qualifier
in the object's class at the instantiation. An older image has no qualifier for
such a destructor call, so an importer would destroy the subobject the
definition found, and its stored bodies and values can hold the definition's
answer.
Version 277 (WP-5674) has the layout of
version 276. A static data member template declared as an array of unknown
bound and used before its definition has the bound of the definition
(spec/sema-templates.md §4.11); an older image can hold the bound 1 in the
types, constants and bodies that read it.
Version 276 (WP-6087) keeps the layout:
`T{y}` with a prvalue `y` of the class is a marked cast over `y`
(spec/ast.md §21.2), where an older image holds `y` alone and so gives
another expression and another mangled name.
Version 273 (WP-5645, WP-5685) requires that
the requires-clause of a lambda has a constraint region of its own. In a
previous image it is part of the declaration around the lambda, whose names
would read as covered while the lambda's satisfaction key is open (spec/ast.md
§18.19).
Version 264 (WP-5819) has the layout of
version 263. The choice of a completion that no type names has a place in it
(spec/ast.md §18.14.12); an older image can hold the key of valid code without
one, which the self-check of a dump rejects. Version 263 (WP-5763) carries the
candidates each resolved call and operator had (spec/ast.md §18.13.11); an
older image has none, which would read as "not recorded", so its interface
is replayed.
Version 260 (WP-5693) keeps the layout:
the `order_dependent` flag of a key's spelling record compares template
parameters by identity and not by name (spec/ast.md §18.14.13), and an older
image can lack the flag for two parameters of one name.
Version 259 (WP-5579) carries the
written qualifiers of pseudo-destructors (`pseudo_dtors`, after
`dtor_companions`) in `refs` (spec/ast.md §18.11.1): the expression, the
last component before the `::~` (an entry, or the specifier word) and the
destroyed type's name (an entry or `NONE`). With written references on, a
unit has no image when one it holds is not in the image's bodies, and the
importer replays its text. So a unit with one in a type or a template
argument has none, also where the image would only drop a written form (an
array bound, the written arguments of a specialization), and whatever else
made it drop that form (a lambda or a concept-id before it). One in a body
the image leaves out (that of a function that is not inline, with its
constructor initializers) has the same effect: what such a body holds can
reach the importer another way, in a deduced return type or in the
arguments of a specialization first named there. Only one in the preamble
does not count, because the importer replays the preamble. A copy an
instantiation made counts as the expression it was made from.
Version 256 (WP-5556) has the layout
of version 242: the constants an older image holds can come from the
start of a macro invocation, where a source-location builtin now gives
its last token (spec/ast.md §5.8 "Position"). Version 242 (WP-5603) reads `failed`
for every failed root slot of a failed partial match, also before an
argument slot, and carries the `->` row of a failed member access
(spec/ast.md §18.14.10 and §18.14.12); an older image holds the earlier
roots, so its interface is replayed. Version 231 (WP-5557) requires a template's defaulted comparisons to use
the operators unqualified lookup finds at the `= default`, with the layout
of version 225 ("Defaulted comparisons" above). Version 224 (WP-5450) carries the
formed-type record of class and alias template-id rows (`formed`, after
`declared`) in `refs` (spec/ast.md §18.12.10). Version 223 (WP-5379) carries the
written-attribute flags in bits 26 (`written_attrs`) and 27
(`other_written_attrs`) of each function's specifiers. A previous image cannot
distinguish a discarded or non-exempt written attribute from an unannotated
declaration, so it cannot prove a stringized argument safe to respell.
Version 222 (WP-5084) carries lambda
body evidence and misses from required evaluations inside constexpr
bodies in `body_miss` (spec/ast.md §18.14.11). Provisional versions 219 and
220 can lack the latter evidence.
If a declaration image header names a different version, the preprocessor
replays the source capsule before the parser receives the image.
Version 216 (WP-5111) requires written-reference evidence for reads of enum
size, alignment, underlying and promoted types in the existing extent and
key records (spec/ast.md §18.14.11).
Version 215 (WP-5232) carries
function-template deduction-input provenance (`deduction_inputs`) after
`place_attempts` in `refs` when `keys_on`: for each live deduction attempt at a
carried selection place, its place, template declaration word, optional key
index, optional specialization declaration word, completeness flag, and
per-parameter `(kind, operand expr words)` list (operands from uncarried bodies
fail closed by degrading `Deduced` to `Other` and setting `complete = 0`;
spec/ast.md §18.14.12). Version 286 (WP-5691) carries the region parts of
a class head that an out-of-class member declaration repeats
(`EnclosingNttpType`, `EnclosingTtpParams`, `EnclosingConstraint`,
`EnclosingArgs`) and `AbbreviatedConstraint` parts in `refs`. A copy whose entries the image does not carry is written as an
empty span, so the class's answer in the importer is
`incomplete(open-group)` (spec/ast.md §18.19). Version 214 (WP-5165) carries the
unit's quiet-window count (`suspended_instantiations`), parsed template
argument-list spans (`arg_lists`), and the selection-coverage region
parts (`DeclType`, `EnumBase`, `Contract`, `Body`, `Members`,
`FunctionDefault`) in `refs` (spec/ast.md §18.19). Version 213 (WP-5243)
carries keys-only written template-id recognition records (`template_ids`)
in `refs` (spec/ast.md §18.18). Version 212 (WP-5249) carries
the ADL reach of a dependent pattern entry in two bits of the
`refs` entry's `extra_flags` byte. The reader validates the dependent
lookup state and drops the reach for a consumer with keys off
(spec/ast.md §18.12.8).

Version 192 (WP-4987) carries
`inst_caller_events` at the end of `refs`: per carried instantiation (its
record word, `entity`, never `LEX_TU`) and reach (`0 = Definition`,
`1 = Initializer`, `2 = Body`), strictly sorted by `(entity, reach)`, its
non-empty list of caller events in the order given, a miss as `0xFF`, an
edge as a delegation (kind, template word, arguments, payload, validated as
a key's delegations); only with `keys_on`. An instantiation with an event
the writer or the importer cannot map is left out whole (spec/ast.md
§18.9.3, §18.10.2).
Version 188 (WP-4790) carries
bidirectional selection-place attempt links (`place_attempts`, including
`SpecEntry { spec, entry }`), `place_incomplete` flags (`Unplaced` = 0,
`UnsweptTypeHead`, `UnsweptSpecReplay`, `UnsweptHook`, `UnsweptAmbient`,
`UnrecordedSelection` = 1–5, `ConstEval` = 6, `DeductionGuide` = 7; unknown
bytes fail closed to `Unplaced`), pattern-place nodes (`DeclType`, `ExprType`,
`Base`, `MemInit`, `ExprRow`) and `pattern_heads` in `refs`, `Key::NnsHead`
(tag 4) in `written` for `Templates::nns_component_locs`, and
`TokenLessRole::{DeclInit, LambdaCapture, DecltypeScope}` (tags 29–31) and
`TokenLessRole::{ReturnInit, TypeQuery, ThrowInit, NewInit}` (tags 32–35) for
declarator-id, per-capture closure-field, `decltype(e)::` / splice NNS,
`return` / GNU statement-expression result, expression-operand `sizeof` /
`alignof` / `typeid` and type-less type query, `throw`, and placeholder `new`
selection places (spec/ast.md §18.14.12, §18.15.2).
Version 190 (WP-4981) carries `place_attempts` links and `place_incomplete`
flags for keys of every kind (`Alias`, `DefaultArg`, `Satisfaction` and
`NttpType` as well as attempts) and adds `place_incomplete` tag 8
(`ClassDefinition`).
Version 187 (WP-4927) adds
`COLD_PATTERN_CONST_EVAL` (bit 26, flag only, no payload words, permitted only
on `CallExpr`, `CXXOperatorCallExpr`, and `CXXMemberCallExpr`) carrying
`ImmState::pattern_const_eval_calls`. Version 186 (WP-4869) adds
`COLD_DEP_MEMBER_FOUND` (bit 25, `F::DL(Dc::Lookup)`,
`CXXDependentScopeMemberExpr` only, with `Dc::Lookup` accepting
`Payload::DepUsing { typename: false, .. }`) carrying
`TemplateTables::dependent_member_found` (spec/ast.md §8.10). Version 185 (WP-3930) carries
`DeclExtent::locus` as the 11th location of each `extents` record.
Version 184 (WP-4833) carries
`VarData::local_index` (`u32`, `NONE` for non-locals) on `Payload::Var`
(spec/ast.md §4.2). Version 183 (WP-4822) adds
`COLD_TEMPLATE_ID_REF` (bit 24, `F::E`, resolved `DeclRefExpr` / `MemberExpr`
only, never `OVL_MEMBER`, validated to point to an earlier
`UnresolvedLookupExpr`) carrying `OverloadState::template_id_refs`, the
`[over.over]` overload set of an early-resolved function template-id. Version 182 (WP-4786) carries
dependent range-for definition-context ordinary routes (`stmt_ord_routes`),
using-directives (`stmt_udirs`), still-dependent pattern origins
(`stmt_pattern_origins`), `TOKEN_LESS_DEPENDENT` flags, and unit-level
`known_divergences` in `refs` (spec/ast.md §18.15). Version 181 (WP-4788) carries
`frame: u8` (`SpecMissFrame`, validated against `SpecMissFrame::from_u8`) on
each `spec_misses` record in `refs` (`(spec, loc, frame)`, 9 bytes,
spec/ast.md §18.9.4). Version 180 (WP-4773) adds
`COLD_USING_OWNER` (bit 23) carrying `TemplateTables::dependent_using_owner`
(spec/ast.md §8.9). Version 179 (WP-4687) carries
`USING_BEGIN` (`ColdDeclData::begin_loc`) in `declocs`, the qualifier start
locations of using-declarations. Version 178 (WP-4742) carries function
template `Deduction` region spans (`ReturnType`, `ParamType`, `Noexcept`,
`Explicit`) in `refs` (spec/ast.md §18.14.11, §18.14.12). Version 177 (WP-4734) carries
`ExprDeps::LOCAL` (bit 5, value 32) on expression records that reference
non-dependent template-local variables, parameters, structured bindings,
or contract result bindings instead of setting `ExprDeps::INSTANTIATION`
(spec/ast.md §5.1). Version 176 (WP-4720) carries
`SubstKind::NttpType` keys and delegations (including argument holes for
partial concept-id mappings) in `refs` (spec/ast.md §18.14). Version 175
(WP-4704) adds `COLD_CONV_WRITTEN` carrying `ColdExprData::conv_written_type`.
Version 174 (WP-4696, WP-4712)
exempts pure dependent initializers and pure dependent base specifiers
from dependent-value misses (spec/ast.md §18.14.11). Version 173 (WP-4670) records
failed and rejected function template deductions in the written-reference
keys (spec/ast.md §18.14.12). Version 172 (WP-4721) carries typed
destructor-companion links (`dtor_companions`) in `refs` linking each
companion destructor `RefRole::Type` row to its primary `Member`/`Expr`
destructor row (spec/ast.md §18.4, §18.10.2). Version 171 (WP-4670) records
failed alias and default-argument substitution attempts in the
written-reference keys (spec/ast.md §18.14.12). Version 170 (WP-4702) carries
function-prototype `ParmVar`s and their canonical text-owning declarations
in `refs` (`proto_params` and `PROTO_PARAM` words, spec/ast.md §18.3.2).
Version 169 (WP-4668) records
written destructor type names (`RefRole::Type` companion rows) and
`COLD_DTOR_WRITTEN` on explicit destructor `MemberExpr`s when written
references are enabled (spec/ast.md §5.11, §18.4). Version 168 (WP-4670)
records failed partial specialization matches. Version 167 (WP-4658) keys settled
dependent aliases and preserves the first written region for repeated
alias declarations. Version 166 (WP-4670) carries failed attempts in
the written-reference keys. Version 165 (WP-4655) requires the
lexical-namespace lookup rule for block-scope using-directives in stored
bodies and their written-reference routes (spec/ast.md §18.16.4).
Capsule replay recomputes the result. Version 164 (WP-4651, WP-4658)
requires coverage of fully bound definition-time defaults, preserves
coverage gaps in repeated or delegated defaults, and requires marks for
unkeyed dependent alias bindings. Version 163 (WP-4646) requires partial
specialization argument bounds in every recording mode (spec/ast.md §18.14.3).
Version 162 (WP-4647) requires Satisfaction
accounts to include default member initializers reached through implicit
subobject construction (spec/ast.md §18.14.11). Version 161 (WP-4629) links Satisfaction
keys through direct variable template concept initializers and records misses
for value-dependent variable template initializers without a Satisfaction link
or pure trait proof (spec/ast.md §18.14.11). Version 160 (WP-4636) requires lookup
accounts for dependent value use in accepted partial matches and defaults,
including accepted member partials and function defaults that depend on a
selected partial (spec/ast.md §18.14.11). Version 159 (WP-4635) requires
Satisfaction accounts to include misses for dependent enumerator values,
constexpr bodies, dependent construction, default member initializers and
dependent-base lookup during constraint evaluation (spec/ast.md §18.14.11).
Version 158 (WP-4651) keys inherited
template defaults by their written parameter. Version 157 (WP-4650) carries the
deduced arguments of selected partial specializations. Since WP-4530, version 156 requires
written-reference occurrence misses and caller key accounts for failed
partial matches and function deductions (spec/ast.md §18.9.3). Capsule
replay recomputes that evidence. Version 155 requires Satisfaction
accounts to include misses for resolved variables read through
value-dependent initializers (WP-4618, spec/ast.md §18.14.11). Version 154
requires Satisfaction accounts to include would-be-dependent constraint
entries (WP-4529, spec/ast.md §18.14.11). Since WP-4626, version 153 carries
the written-reference pattern flag for deferred type member lookup
(spec/ast.md §18.9.1). Capsule replay recomputes the classification.
Version 152 (WP-4548) carries
explicitly defaulted declarator ends for special-member body extents.
Version 151 requires the producer
to validate each decltype operand for objectless member function uses
(WP-4549, spec/sema-class.md §2.5). The image reader refuses older
versions. Capsule replay checks the source with the current rules.
Version 150 requires the substituted
non-type parameter type checks for array bounds and partial specialization
matches (WP-4562; version 149, since WP-4563, requires them for partial
matches only). An older capsule can be replayed to recompute overload
selection and partial matches.
Since WP-4540, version 148 requires
the NTTP type coverage policy, including omitted defaults, with the
version 147 wire layout.
Since WP-4560, version 147 carries
the friend binding deferral flag (spec/ast.md §23.7). Since WP-4533, version 146 reserves
attribute placement bits in the namespace header flags. Since WP-4537,
version 145 carries
class-member route tag 5 and the flag for pack-index qualifier entries
(spec/ast.md §18.16.4). Since WP-4550, version 144 requires
normalized parameter-index attribute flags with the version 143 layout.
Since WP-4509, version 143 carries
holes in Satisfaction key and delegation arguments and short-circuit
lookup counts on Satisfaction roots (spec/ast.md §18.14). Since
WP-4516, version 142 requires the current declaration use marks
(spec/sema.md §5.2). A producer of an earlier image may have stored different `USED` bits. Capsule replay
recomputes the marks from source. The section starts with its own
format word (`IMAGE_VERSION = 210` since WP-5123, which carries the AST/token `head: u32` location on `NodeRec::Oper` in `refs` — `pattern_head(PatternNode::Oper(e, slot))`, `NONE` when absent, matching `DeclType`/`ExprType`/`ExprRow`/`Base`/`MemInit` — so dependent operator heads such as fold-expression operator tokens and still-dependent rebuilt calls survive module declaration images; 209 since WP-5197, which adds the `alias_converted` section after `deferred_default_uses` — `(ty, written, args)` rows in ascending image type-index order carrying the sparse `TypeContext::alias_converted` entries (`AliasConvertedArgs`) for carried substituted alias template specialization types (non-dependent and dependent), validated: `ty` names an alias `TyRec::Tst { under: Some(_), .. }` or a `DepTy::QualTst` wrapping one, `args` encodes valid top-level arguments and `ArgRec::Pack(n)` runs, and `written` is at most the logical argument count; an entry the producer cannot encode or the importer cannot rebuild is left out alone; 208 since WP-4977, which adds the `deferred_default_uses` section after `pattern_friend_class_firsts` — `(expr_idx, [(decl_rec, loc), ...])` rows in ascending `expr_idx` order carrying `InstState::deferred_default_uses` for carried default arguments and default member initializers, validated: `expr_idx < bodies.exprs.len()`, non-empty use list, each `decl_rec` passes `dc_ok(..., Dc::Value)` without `PARAM`, each `loc` in the module's location space; 207 since WP-5013, adding `TokenLessRole::SelectedCtor` tag 36 in `refs`; 206 since WP-5134, which adds the `pattern_friend_links` section after `dependent_member_specs` — `(friend_rec, prev_rec)` rows in ascending friend order, each a friend of a templated class linked off the chain of the entity it redeclares (`Ast::link_pattern_friend`, spec/ast.md §4.4), whose own record's `prev` is `NONE` (`prev_rec` may itself be a friend of a templated class that keys its entity), validated: `prev_rec < friend_rec`, both function or both class records, then the `pattern_friend_firsts` section in the same format — `(decl_rec, friend_rec)` rows in ascending declaration order, each a written declaration outside any templated class (at namespace scope, or a friend of a non-templated class) keyed by a friend of a templated class that declared its entity first (`Ast::link_after_pattern_friend`, a side relation of the arena that changes no redeclaration group, spec/ast.md §4.4), which the importer records again, validated likewise: `friend_rec < decl_rec`, the declaration's `prev` `NONE`, then the `pattern_friend_class_firsts` section — the class records, ascending, of the patterns of friend class templates of templated classes still the first declaration of their entity (`Sema::pattern_friend_class_firsts`), which the importer lists again so that a later class template of their namespace in the importing unit is keyed by them, validated: a friend class record with `prev` `NONE`; 204 since WP-5142, carrying `TemplState::selection_miss` in `refs`; 203 since WP-5121, carrying `TemplState::late` in `refs`; 202 since WP-5118, carrying a key's spelling record in `refs` (spec/ast.md §18.14); 201 since WP-5114, whose `refs` entries may carry the dependent-call record (`REF_DEPENDENT_CALL`, `REF_CALL_HELD` in `extra_flags`, validated: the held bit only with the call bit, the call bit only on a `REF_DEPENDENT` entry with `entity == NONE`, spec/ast.md §18.12.8); 200 since WP-5075, carrying `TemplState::body_miss` declaration words in `refs` (the `constexpr` functions whose body read an unproved part, spec/ast.md §18.14.11); 199 since WP-5068, carrying `member_extent_miss` in `refs`; 198 since WP-5087, carrying the made-by links of template-keyed rows `made_by` in `refs` (tag `1` a `specs()` row, `2` a token-less row; a maker left out of the image or not imported marks the row `unkeyed`) and `place_incomplete` tag 9 (`ParentOmitted`, set on a key whose `Subst` parent is left out or does not import, spec/ast.md §18.14.12); 197 since WP-4998, generalizing bit 7 (`0x80`, `DELEG_LINKED`) of carried delegation records in `refs` to record `WrittenRefs::is_delegation_linked` for every `SubstKind` and outcome so importers reconcile unlinked or newly linked delegations and reverse charges on later commit; 196 since WP-5001, carrying the passed `Deduction` step identities `key_passes` and the failed keys' regions `key_fail_regions` in `refs`; 195 since WP-5033, carrying `TemplState::exc_spec_miss` declaration words in `refs`; 194 since WP-5026, carrying `TemplState::extent_miss` declaration words in `refs`; 193 since WP-4999, carrying `Inst` links (tag `0xFE`) in the instantiations' caller events in `refs`; 192 since WP-4987, carrying the instantiations' caller events `inst_caller_events` in `refs`; 191 since WP-4996, carrying `SubstKind::{VarInit, ConstexprBody}` keys, delegations, and `RegionPart::{VarInit, ConstexprBody}` spans in `refs`; 190 since WP-4981, carrying `place_attempts` and `place_incomplete` for every key kind and `place_incomplete` tag 8 (`ClassDefinition`); 189 since WP-4986, carrying `SubstKind::BaseClause` keys, delegations, and `RegionPart::BaseClause` spans in `refs`; 188 since WP-4790, carrying `place_attempts`, `place_incomplete` (`Unswept*`, `UnrecordedSelection`, `ConstEval`, `DeductionGuide`), pattern-place nodes including `ExprRow`, and `pattern_heads` in `refs`, `Key::NnsHead` tag 4 in `written`, and adding `TokenLessRole::{DeclInit, LambdaCapture, DecltypeScope, ReturnInit, TypeQuery, ThrowInit, NewInit}` (tags 29–35); 187 since WP-4927, adding `COLD_PATTERN_CONST_EVAL` (bit 26, flag only, `CallExpr` / `CXXOperatorCallExpr` / `CXXMemberCallExpr` only) carrying `ImmState::pattern_const_eval_calls`; 186 since WP-4869, adding `COLD_DEP_MEMBER_FOUND` (bit 25, `F::DL(Dc::Lookup)`, `CXXDependentScopeMemberExpr` only, with `Dc::Lookup` accepting `Payload::DepUsing { typename: false, .. }`) carrying `TemplateTables::dependent_member_found` (spec/ast.md §8.10); 185 since WP-3930, carrying `DeclExtent::locus` in `extents`; 184 since WP-4833, carrying `VarData::local_index` on `Payload::Var`; 183 since WP-4822, adding `COLD_TEMPLATE_ID_REF` (bit 24, `F::E`, resolved `DeclRefExpr` / `MemberExpr` only) carrying `OverloadState::template_id_refs`; 182 since WP-4786, carrying dependent range-for ordinary routes/udirs/pattern origins, `TOKEN_LESS_DEPENDENT` flags, and `known_divergences` in `refs`; 181 since WP-4788, carrying `frame: u8` (`SpecMissFrame`) on `spec_misses` in `refs`; 180 since WP-4773, which adds `COLD_USING_OWNER` (bit 23, `F::D(Dc::Ctx)`, `CXXDependentScopeMemberExpr` only) carrying `TemplateTables::dependent_using_owner`; 179 since WP-4687, carrying `USING_BEGIN` (`ColdDeclData::begin_loc`) in `declocs`; 178 since WP-4742, carrying function template `Deduction` region spans in `refs`; 177 since WP-4734, which carries `ExprDeps::LOCAL` (bit 5, value 32) on template-local references instead of `ExprDeps::INSTANTIATION`; 176 since WP-4720, which carries `SubstKind::NttpType` keys and delegations in `refs`; 175 since WP-4704, which adds `COLD_CONV_WRITTEN` (bit 22, `F::Qt`) carrying `ColdExprData::conv_written_type` while keeping `DeclNameView::Conversion` canonical; 174 since WP-4696 and WP-4712, which exempt pure dependent initializers and pure dependent base specifiers from dependent-value misses; 173 since WP-4670, which records failed and rejected function template deductions; 172 since WP-4721, carrying typed destructor-companion links in `refs`; 171 since WP-4670, which records failed alias and default-argument attempts; 170 since WP-4702, carrying function-prototype `ParmVar`s and their canonical text owners in `refs`; 169 since WP-4668, which records written destructor type names and `COLD_DTOR_WRITTEN` when written references are enabled; 168 since WP-4670, which records failed partial specialization matches; 167 since WP-4658, which keys settled dependent aliases and preserves their first written regions; 166 since WP-4670, which carries failed attempts in the written-reference keys; 165 since WP-4655, which requires the lexical-namespace lookup rule for block-scope using-directives; 164 since WP-4651(c) and WP-4658, which require coverage of fully bound definition-time defaults and marks for unkeyed dependent alias bindings; 163 since WP-4646, whose partial specialization records carry available argument bounds in every recording mode (spec/ast.md §18.14.3); 162 since WP-4647; 161 since WP-4629; 160 since WP-4636; 159 since WP-4635; 158 since WP-4651; 157 since WP-4650, carrying deduced arguments in `psels`; 156 since WP-4530; 155 since WP-4618; 154 since WP-4529; 153 since WP-4626, which requires the dependent type member lookup flag in `refs`; 152 since WP-4548; 151 since WP-4549; 150 since WP-4562; 149 since WP-4563; 148 since WP-4540, whose `refs` section carries written NTTP type regions and the corresponding coverage accounts, including omitted defaults, with the version 147 wire layout; 147 since WP-4560, which carries the friend binding deferral flag (spec/ast.md §23.7); 146 since WP-4533, reserving attribute placement bits in the namespace header flags; 145 since WP-4537, whose `refs` section carries class-member route tag 5 and the flag for pack-index qualifier entries; 144 since WP-4550, requiring normalized parameter-index attribute flags with the version 143 layout; 143 since WP-4509, whose `refs` section carries holes in Satisfaction key and delegation arguments and short-circuit lookup counts on Satisfaction roots; 142 since WP-4516; 141 since WP-4282, which requires the written qualifier patterns for member-pointer class types (spec/ast.md §18.9.4); 140 since WP-4246, whose `refs` section carries the non-type parameter type slots of partial match roots (spec/ast.md §18.14.10); 139 since WP-4480, whose `refs` section carries unkeyed specialization-row marks (spec/ast.md §18.14.8); 138 since WP-4231, whose `written` section adds tag 3 for the ordered leading return type locations of a function record (spec/ast.md §18.9.4); 137 since WP-4306, whose attribute section carries `availability` attributes — the platform as the record's string, the twelve `kiln_ast::availability` words as a `words` run whose message and replacement words are string indices; 136 since WP-4290, whose `AnonObj` payload records whether a namespace-scope anonymous union object was declared `static`; 135 since WP-4245, whose `refs` section carries substitution-key completeness accounts (per-key `unaccounted` counts, parse-time region spans, member-partial `outer_bound` records and delegation records, spec/ast.md §18.14.11); 134 since WP-4215, whose `refs` section carries `declared` links to exact declaration records; 133 since WP-4193, whose class and variable partial specialization records include the written template-id's closing angle location, or `NONE` when unrecorded (spec/ast.md §18.14.3); 132 since WP-4142, whose `refs` section carries qualified lookup route items with tag 4 and an optional namespace-step path index on each route item, backed by the `route_qual_paths` pool, and adds a splice qualifier namespace to the lead record, spec/ast.md §18.16.4; 131 since WP-4058, whose `Friend` payload adds row tag 2 for an unqualified dependent function friend, followed by its definition lookup candidate count and earlier declaration record indices (spec/ast.md §23.5); 130 since WP-3933, whose `refs` section's `EntryRec` adds a 1-byte `extra_flags` field (`ENTRY_BYTES = 9 * 4 + 4`, carrying `REF_WOULD_BE_DEPENDENT`, validated against `REF_EXTRA_MASK` and rejecting entries with `REF_DEPENDENT` set or `entity == NONE`), spec/ast.md §18.9.1; 129 since WP-3861, which adds the `dependent_member_specs` section after the eval-rejected one — `(function_rec, member_template_rec)` rows in ascending function order carrying `TemplState::dependent_member_specs`, the class-scope constructor or `operator=` specializations a class template's pattern declares as plain members and each instantiation matches (spec/sema-templates.md §2.5); a carried function whose member template has no record is a fallback; 128 since WP-4004, whose `refs` section ends with separate tables for independent using-directive paths of written entries and dependent candidates, sharing the directive-chain pool with ordinary lookup routes, spec/ast.md §18.16.4; 127 since WP-4003, whose `Friend` payload starts with a rule byte (bit 7 means `introduces`) and optional bound and using-declaration records (`NONE` if absent), spec/ast.md §23.7; 126 since WP-3996, whose written specialization `Function` records carry no defaults and whose carried `CXXDefaultArgExpr` can name a written-specialization parameter through `PARAM`; 125 since WP-3919, whose `refs` section ends with the per-specialization misses — `(spec, loc)` word pairs in recording order, a miss of a specialization the image does not carry left out, and whose pattern nodes gain tag 4, `PatternNode::Template` (entry, carrier type, location), and written-location keys tag 2, a dependent template name's carrier type `nns::template name<>` (WP-1342), spec/ast.md §18.9.4, and which adds the `conv_written` section after `written_decls`, in its format — `(record, type)` rows in ascending record order of function records, `TemplState::conv_written_ret`, the target an out-of-line conversion function definition wrote, spec/ast.md §18.9.1; 124 since WP-3957, whose `refs` section's token-less selection rows (`TokenLessRec`) end with a tenth word, the row's holder (spec/ast.md §18.15.1); 123 since WP-3961, whose `refs` section carries `route_chains` — the directive chains of `Ordinary` routes found through two or more using-directives, each a count and two or more declaration words — after `route_strings`, and route items with tag 3 (`Ordinary` with `b` an index into `route_chains`), spec/ast.md §18.16.4; 122 since WP-3866, whose `refs` section's lead rows are eight words, the last the expression's location of an entry whose range was mapped into one location space, spec/ast.md §18.2.1, §18.11.2; 121 since WP-3875, which adds each namespace opening's closing `}` token location to the `extents` namespace-header entries and carries each extent row's pre-computed file-range verdict — 1-byte `OkSameAsFull` when `Ok` matches the row's carried raw `full` span, explicit `Ok` file-table index and byte range otherwise, or 1-byte `FileRangeError` tag — spec/ast.md §19.4, §19.10; 120 since WP-3885, whose `refs` section carries `AdlSetRec` bringers, `route_strings`, `route_sets`, `spec_ord_routes`, and per-row `routes` indices (spec/ast.md §18.16); 119 since WP-3869, whose pointer constants (`ConstRec::Ptr`) are written in the canonical designator form: a pointer one past the end of a union member keeps its union path, and `past` is false at the end of the complete object (spec/ast.md §9.1 "Designators"); 118 since WP-3849, which carries the operator name searches of the written-reference table (spec/ast.md §18.13.10); 117 since WP-3850, whose `extents` section ends with the namespace opening records' headers, spec/ast.md §19.4; 116 since WP-3782, which adds optional `class_row` metadata on `Payload::Friend` carrying `FriendFormKind::Class` rows with their own template-head and `K_HEAD` requires-clause — so non-template classes with qualified or enclosing-member friend class templates stay declaration images whether `written_refs` is on or off — plus `RefsRec::friend_head_refs` carrying `[friend_rec, head_idx, start, len]` per-head written-reference ranges, spec/ast.md §23.4, §23.5, §18.10.2; 115 since WP-3784, which adds the `explicit_inst_types` section carrying `TemplateTables::explicit_inst_types` rows — `(record, [(loc, type)...])` in ascending record order — adds `ExTy::WrittenBitInt` (tag 10) and `ExTy::WrittenVector` (tag 11) for non-dependent `_BitInt` and vector written size expressions, adds `COLD_DTOR_WRITTEN` (bit 21, `F::Qt`, `MemberExpr` only) for `ColdExprData::dtor_written_type`, and permits `Payload::Friend` records in `written_decls`, spec/ast.md §5.11, spec/types.md §8.4; 114 since WP-3772, whose expression records may carry checked-fold reliance bits (`COLD_EVAL_REJECTED`, bit 20, `F::Raw`) and which carries `Ast::eval_rejected.decls`, spec/oven.md "Checked silent folds"; 113 since WP-3766, which adds the `spec_written_args` section carrying overflow `TemplateTables::spec_written_args` rows — `(record, [(loc, args)...])` in ascending record order — for carried declarations and `ExplInst::written_args` for explicit class template instantiations, spec/ast.md §8.3; 112 since WP-3706: body sections end with `stmt_opers` carrying `OperLookups::by_stmt` for dependent `CXXForRangeStmt` records — `(stmt:u32, decls:DL, found:DL)*` in ascending `stmt` order — the validator permits `COLD_OPER` on `DependentCoawaitExpr` while coroutine bodies are still refused and replayed, and the `refs` section ends with the token-less selection rows `TokenLessRec` — `cause_kind:u8`, 8 words `[cause, loc, spec, entity, found, udir, adl, index]`, `role:u8`, `how:u8`, `flags:u8` — spec/ast.md §18.15; 111 since WP-3716, whose `StringLiteral` expression records carry source-order token locations of concatenated literals via `COLD_STR_TOKS` (bit 19, `F::LocL`, validated length `>= 2`), spec/ast.md §5.3; 110 since WP-3740; 109 since WP-3736; 108 since WP-3732; 107 since WP-3703; 106 since WP-3721; 105 since WP-3702; 104 since WP-3695 follow-ups; 103 since WP-3695, whose `refs` section's per-specialization rows (`SpecRec`, 7 words) and keyed rows (`KeyRowRec`, 6 words) carry `naming_class`, the lookup-context class word or `NONE`, spec/ast.md §18.9.1; 102 since WP-3640, which adds the `written_decls` section carrying `ColdDeclData::written_decl_type` — `(record, type)` rows in ascending record order for deduced-placeholder variables and deduced-return functions whose written form holds expressions, spec/types.md §8.4; 101 since WP-3583, whose variable records carry the placeholder kind of a deduced type (bits 14-15 of the specifier bits, `VarSpec::placeholder`, spec/types.md §8.4); 100 for WP-3541, whose `refs` section's keys carry their roots (spec/ast.md §18.14.10: per key a slot count and the slots, each a tag and its argument list, expression or type); 99 for WP-3582, whose expression records may carry the substituted index of a pack-index expression's selected element (`COLD_PACK_INDEX`, bit 18); 98 for WP-3540, whose `refs` section ends with the substitution keys (spec/ast.md §18.14.5: `keys_on`, the keys and their rows, the counts of the keys left out); 97 for WP-3401, whose shadow records carry the record of the shadow lookup found (a fourth word, `named`, `NONE` for none; `Ast::shadow_named`); 96 for WP-3400, whose `UnresolvedLookupExpr` records may carry the using-shadows lookup found (`COLD_SHADOWS`, bit 17); 95 for WP-3100 and WP-3102, whose specialization entries end with their arguments as written and whose expression type records carry a non-dependent written bound, `WrittenArray`; 94 for WP-3200, whose pattern mem-initializer section has a row for every pattern constructor definition, a `NONE` `:` for one without a ctor-initializer; 93 for WP-3144, whose `refs` section ends with the declarator groups its shared entries name, each a list of declaration words (spec/ast.md §18.3.1); 92 for WP-3145, whose shadow records carry the record of the member that hides a class-scope shadow (a third word, `hidden`, `NONE` for none; `DeclArena::hidden_shadow`); 91 for WP-2910, whose `refs` section's pattern nodes gain tag 3, `PatternNode::Oper` (the operator token of a dependent operator expression: the entry, the expression, the slot of a binary fold's second token; validated: slot below 2), spec/ast.md §18.13.6; 90 for WP-3008, whose `refs` section's lead rows are seven words, the last two the `<` and `>` of a friend specialization's written template argument list (spec/ast.md §18.11.2); 89 for WP-3026, whose pattern mem-initializer section tags each mem-initializer-id (an identifier, a resolved type, a member by name, a type written as an identifier); 88 for WP-2820, whose `refs` section carries the `operator` and `ud-suffix` entries (two new role bytes, two new flag bits) and a fifth word per lead, the closing token of a subscript or call operator entry (spec/ast.md §18.13); 87 for WP-2823 and WP-2828, whose `PredefinedExpr` records carry the named function (an optional context declaration) and whose `refs` section carries a `decltype(...)::` or splice qualifier (`Q_SPEC`) and four-word lead rows (the specifier's first token, spec/ast.md §18.11.2); 86 for WP-2720, whose expression type records carry a constant array's kept bound (`KeptArray`) and `Decayed` parameter sugar (spec/types.md §7.2 "Kept bounds"); 85 for WP-2625, whose `CXXFoldExpr` records may carry `COLD_OPER`; 84 for WP-2542, which adds the `splits` section of split `>` locations (spec/ast.md §21.2), and WP-2541, whose `extents` section ends with the rows' written attributes (spec/ast.md §19.2); 83 for WP-2505, whose function specifier bits carry whether the exception specification was computed (bit 25, `FnSpec::exc_spec_computed`, spec/ast.md §4.2); 82 for WP-2472, whose `refs` section carries the found sets of dependent entries (spec/ast.md §18.12); 81 for WP-2470, whose `extents` section carries every row of a declaration written more than once under one id: a later row repeats the record and position of the row before it, with bit 7 of its end byte set (spec/ast.md §19.1); 80 for WP-2326, whose `refs` section carries the leading tokens of entries (a leading `::` and a destructor name's `~`, spec/ast.md §18.11.2); 79 for WP-2091, whose `extents` section carries the rows of requires-expression parameters and, in an image without a preamble, of the module declaration; 78 for WP-2220, whose `refs` section carries the using-directive of each per-specialization row and of each pattern entry's candidates; 77 for WP-1934, which adds the `refs` section of written references; 74 for WP-2200, whose pointer constants (`ConstRec::Ptr`) end with their union path: a count and the field records of the union members it enters, outermost first (spec/ast.md §9.1 "Union paths"); 62 for WP-2090, which adds the `extents` section of declaration extents; 61 for WP-2025, whose shadow records carry the record of the using-declaration that introduced them (the `using` word, `NONE` for none; `Ast::using_shadows`); 58 for WP-2023, whose lambda records carry the closure's owner (an eighth word, `NONE` when it is the closure's context); 56 for WP-2021, whose expression records widen the cold-annotation mask to 32 bits and carry a dependent operator expression's definition-context lookup set (`COLD_OPER`); 52 for WP-1923, which carries floating-point pragma states (a body section's `fp` table and the `fp_inits` section); 51 for WP-1791, whose predefined builtin types grow to 95 with the FP8 types; 48 for WP-1863, whose `no_sanitize` attribute words carry the `coverage` bit (bit 31); 47 for WP-1859, which adds the `nested` section of written function-type parameters; 46 for WP-1824, whose variable records carry thread storage duration (bits 3-4 of the specifier bits); 45 for WP-1806, whose attribute section gains the `xexprs` and `words` runs and whose function types carry Swift parameter ABIs; 44 for WP-1811, whose type records carry an address space (`ExtQual`) and a value-dependent one; 43 for WP-1740, whose builtin template stub kind 12 is `__builtin_common_type`; 42 before it; 41 for WP-1667 (its commit names the bump, not what it covers), 40 for WP-1630 and WP-1631, whose template state records `spec_own_header` and `ctad_class_params`, 39 for WP-1590, WP-1594 and WP-1573, a new expression flag and the Oven snapshot's table, 38 for WP-1517, whose variable specifier bits carry whether `inline` is implied (bit 13), 37 for WP-1505, whose splice expressions record a written `template` keyword, 36 for WP-1426, whose function type bits widen to u32, 35 for WP-1369, 34 for WP-1368, 33 for WP-1358, 32 for WP-1360, 31 for WP-1350, 30 for WP-1353, 29 for WP-1352, 28 for WP-1345, 27 for WP-1344, 26 for WP-1343, 25 for WP-1342, 24 for WP-1314, 23 for WP-1320, 22 for WP-1310, 21 for WP-1307, 20 for WP-1300, 19 for WP-1292, 18 for WP-1293, 16 for WP-1284, 15 for WP-1283, 14 for WP-1278, 13 for WP-1279, 12 for WP-1070 (S7), 11 for WP-1068 (S6), 10 for WP-1132, 9 for WP-1120, 8 for the first WP-1132 slice, 7 for WP-1162, 6 for WP-1166, 5 for WP-1139, 4 for the first S4
slice, 3 for S3, 2 for S2; rejected if different). The file
header's kiln version and the flags fingerprint (§11.4) already reject a
file made by another kiln or under other flags. `-fkiln-bmi-image` is
not part of the fingerprint: a file with an image can be used by an
importer with the flag off (it replays) and vice versa.

**Encoding** (little-endian `u32`s; every count is checked against the
bytes left before anything is allocated):

```
image   := version:u32 main_path:str module:str kw:u32 name_loc:u32
           preamble:u32              S6: end of the replayed preamble
                                     (u32::MAX: none)
           names:u32 str*            declared names
           gated:u32 u32*            ascending indices into names: the
                                     global-scope names (the pp's gate)
           files:u32 file*           S7: the file table (0: main file)
           slocs:u32 sloc*           S7: the location records
           pnames:u32 str*           parameter and local names (not gated)
           types:u32 type*
           decls:u32 offset:u32*decls blob_len:u32 decl*
           lookup:u32 (ctx:u32 name:u32 decl:u32)*   sorted
           consts:u32 const*         S2 bodies (empty arenas if none)
           strings:u32 (enc:u8 len:u32 byte*)*
           exprs:u32 offset:u32*exprs blob_len:u32 expr*
           stmts:u32 offset:u32*stmts blob_len:u32 stmt*
           attrs                     WP-1278 ("Attributes")
           scopes                    WP-1278 ("Scopes and reserved names")
           cspecs:u32 cspec*         WP-1283 ("Class template specializations")
           declocs:u32 (rec:u32 kind:u8 loc:u32)*   WP-1283, ascending
                                     (kind 0 type-spec, 1 `&`, 2 `*`/`[`,
                                      3 explicitly defaulted declarator end)
           cons reqs                 WP-1284 ("Constraints")
           written                   WP-1284 ("Dependent types and names")
           nested:u32 (ty:qref index:u16 n:u32 (loc:u32 abi:u32 array:u8)*n)*
                                     WP-1859 ("Written locations")
           lexterns:u32 u32*         WP-1293: block-scope declaration
                                     records, in `local_externs` order
           texprs                    WP-1300 ("Expressions in types")
           defcmps:u32 (rec:u32 kw:u32 (NONE | n:u32 u32*n))*
                                     WP-1314 ("Defaulted comparisons"),
                                     ascending by rec
cspec   := rec:u32 template:u32 (0 | 1 tloc:u32 langle:u32 rangle:u32
           params:u32 u32*) args:u32 carg*      ascending by rec
carg    := 0 qref | 1 qref value:i128   a type, a value
         | 2 parm:u32                   a head parameter record
         | 3 n:u32 carg*                a pack (top level only)
const   := 0 qref signed:u8 width:u32 u64*   integer (ceil(width/64) words)
         | 1 qref value:u8                   bool
         | 2 qref kind:u8 bits:u128          floating
         | 3 qref kind:u8                    null pointer / member
expr    := kind:u8 bits:u8 aux:u8 cold:u16 deps:u8 ty:qref loc:u32
           n:u32 word*n          deps: ExprDeps bits (S4; 1 type,
                                     2 value, 4 instantiation,
                                     8 unexpanded pack, 32 local)
stmt    := kind:u8 aux:u16 loc:u32 n:u32 word*n
str     := len:u32 utf8*
qref    := type:u32 quals:u8         0 = none, 1..=95 builtin, else 96+i
type    := tag:u8 payload            1 pointer(qref), 2 lref(qref),
                                     3 rref(qref), 4 carray(qref, size:u64),
                                     5 iarray(qref), 6 paren(qref),
                                     7 elab(keyword:u8, qref),
                                     8 function(ret:qref, n:u32, qref*,
                                       info:u32, exc:u8 [sect:u32]),
                                     9 enum(decl:u32),
                                     10 typedef(decl:u32),
                                     11 qarray(cv:u8, qref),
                                     12 sugar(k:u8),
                                     13 record(decl:u32),
                                     14 elabq(keyword:u8, n:u32,
                                       step*n, qref),
                                     15 ttp(decl:u32)   S4
                                     16 tst(template:u32, n:u32,
                                       targ*n, under:qref)   S4b
                                     17 injected(template:u32)   S4b
                                     18 subst(repl:qref, template:u32,
                                       index:u32, pack:u32)   S4b
targ    := 0 qref | 1 qref value:i128   a type, an integral value
step    := 0 | 1 decl:u32 | 2 qref template:u8   `::`, namespace, type
         | 3 decl:u32                namespace alias (S6)
decl    := kind:u8 flags:u8 owner:u8 access:u8 name:u32 ctx:u32
           lexical:u32 loc:u32 prev:u32 payload
file    := name:str path:str len:u32 hash:u64 flags:u8 [text:str]
                                     flags: 1 system, 2 text follows
sloc    := 0 file:u32 from:u32 marks:u32 (off:u32 kind:u8)*   inclusion
         | 1 spelling:u32 len:u32 exp_lo:u32 exp_hi:u32
             name_lo:u32 name_hi:u32                          macro body
         | 2 spelling:u32 len:u32 exp_lo:u32 exp_hi:u32       macro arg
         | 3 spelling:u32 len:u32 exp_lo:u32 exp_hi:u32       #embed bytes (WP-2544)
```

Every `loc` word above (and in the body records) is an image location
(S7, "Locations" below); `u32::MAX` is none.

In a record, `u32::MAX` means none (for `ctx`, the translation unit),
and `lexical` is `u32::MAX` when it equals `ctx` and `u32::MAX - 1` for
the translation unit. Tag 11 is a cv-qualified array spelled through a
typedef, parentheses or an elaborated name (`const Quad&` where `Quad`
names an array type): the reader rebuilds it with the type context's
`qualify`, which pushes the qualifiers onto the element type as
[dcl.array]/6 and [basic.type.qualifier]/3 require. Tag 7 is an
unqualified elaborated type; tag 14 (S3) one with a nested-name-specifier,
whose steps are `::` (first only), a namespace record of the image, or a
type (a class of the image, through any carried type) with its
`template` keyword bit; a namespace step counts as a dependency in the
type table's order. The exception byte is 0 (none), 1
(`noexcept`), 2 (`throw()`), 3 (canonical non-throwing), and since
WP-1278 4 (`__attribute__((nothrow))`), 5 (`noexcept(true)`) and 6
(`noexcept(false)`), both written as a `bool`
literal, as the C library's `__THROW` expands; the importer builds the
constant expression again). Since WP-1300, 7 to 9 are `noexcept(e)`
of any other operand, followed by its expression section ("Expressions
in types").

The owner byte holds bit 0 = in the purview and bit 1 = exported (the
`ModuleTable` owner point of the record). The access byte (S3) is a
class member's `Access` (1 public, 2 protected, 3 private) and 0
elsewhere. A name word at or above `0xFFFF_FE00` is a special name
(S3): `0xFFFF_FF00` constructor, `0xFFFF_FF01` destructor,
`0xFFFF_FF02` conversion function, `0xFFFF_FE00 + op` `operator@`; the
importer recomputes the name from the class or type. The kind byte is
1 namespace, 2 export, 3 function, 4 variable, 5 enumeration, 6
enumerator, 7 typedef, 8 alias, 9 label, 10 lifetime-extended
temporary, 11 class, 12 field, 13 access specifier, 14 implicit
special member, 15 template type parameter, 16 non-type template
parameter, 17 template (S4), 18 specialization reference and 19 member
reference (S4b, WP-1139), and since S6 (WP-1068) 20 using-declaration,
21 using-shadow, 22 using-directive, 23 namespace alias and 24
using-enum, 25 friend (WP-1292) and 26 static assertion (WP-1307). The flags byte may hold `DEPENDENT_CTX`
(64) on parameters and patterns of templates and on the members of a
class template's pattern (S4). The payloads are:

- function: the declaration kind (0 function, 1 member function, 2
  constructor, 3 destructor, 4 conversion function; 0 exactly when the
  context is not a class), type, `FnSpec` bits (u32), a byte that is 1
  when the exception specification is deferred to the function (an
  implicitly `noexcept` destructor, or an explicitly defaulted special
  member whose specification the unit left unevaluated; the type is
  written without one; a referenced defaulted member whose byte is 1 is
  not evaluated by the importer, since a reference from a template
  definition left it unevaluated in the unit too, WP-1300),
  the parameters (n, then per
  parameter: name index into `pnames` or none, location, type, the
  parameter flags u16, the storage flags u8, the default argument, an
  expression index or `u32::MAX`, and since WP-1310 a byte, 1 when the
  type as written follows (an array or function type the declaration
  adjusted, [dcl.fct]/5: `char[20]`, `int (*)(int)` written `int(int)`;
  instantiating a function template's pattern substitutes into it)),
  then the body: 0 (none), 1 and the
  offsets of its braces (a dropped non-inline body), or 2 and a
  statement index (a carried body, S2), then the ctor-initializers (S3;
  n, then per initializer: `CtorInitKind` u8, target u32, written
  index u8, the initializer's expression index, location). A `Base`
  initializer's target is the base's position in the class's base
  list; a `VirtualBase` one's (WP-1120) is the virtual base's type
  (an unqualified type index, a class the constructor's class has as a
  direct or indirect base); a `Field` initializer's is a field record
  of the same class (which may follow the constructor); a `Delegating`
  one's is 0. Only a constructor with a carried body has initializers;
  then the functions it overrides (WP-1120; n, then each a record: a
  first declaration of a member function, destructor or conversion
  function, or an implicit destructor or assignment operator record,
  never itself). Only a first declaration of a member function,
  destructor or conversion function lists any; a redeclaration takes
  its first declaration's list;
- variable: type, `VarSpec` bits (u32: storage 0-2, thread storage
  duration 3-4 as `TlsKind` since WP-1824, initialization style 5-6,
  `constexpr` 7, `constinit` 8, `inline` 9, NRVO 10, exception
  variable 11, range-`for` 12, `inline` implied 13, the placeholder
  kind of a deduced type 14-15 since WP-3583 (`VarSpec::placeholder`;
  before, a variable with it was refused and its interface replayed);
  storage `register` and thread kind 3 are refused), the initializer (an expression
  index or `u32::MAX`), the evaluation state (`u32::MAX` not
  evaluated, `u32::MAX - 1` not a constant, else a constant index), and
  the block-scope local index (`u32`, `u32::MAX` for non-locals; WP-4833);
- label (S2, local only): nothing;
- lifetime-extended temporary (S2, local only): type, the extending
  variable (an earlier local variable record of the same function) and
  the temporary's index;
- enumeration: scoped, the fixed underlying and promotion types (or 0),
  and when complete the computed ones;
- enumerator: its type, a byte (1: a value follows, 16 bytes,
  little-endian `i128`; 0: none) and the initializer (`u32`, an
  expression or `u32::MAX`); the type may be sugared (an enumeration
  whose fixed underlying type is a typedef) and the value a `bool` (as
  0 or 1), since WP-1307; a qualified type falls back. Since WP-1310 an
  enumerator of a dependent enumeration (a member of a class template
  or of its member class) has no value and keeps its initializer as
  written, which each instantiation of the class substitutes; a value
  with an initializer, or no value outside a dependent context, is
  malformed;
- typedef and alias: the underlying type;
- namespace and export: nothing;
- class (S3): the `TagKind` byte, then 0 (a declaration) or 1 and the
  definition: its `DefinitionBits` (u64, without `COMPLETE` and
  `BEING_DEFINED`), the end (the first record after its members), the
  key function (WP-1120; `u32::MAX`, or a member function, destructor
  or conversion function record declared inside the class) and the
  base-specifiers (n, then per base: type, location, access, and a
  byte that is 1 for a virtual base, 0 otherwise);
- field (S3): type, the carried `FieldData` flags (`mutable`, the
  initializer style, has a default member initializer), the bit-field
  width and the default member initializer (expression indices or
  `u32::MAX`);
- access specifier (S3): nothing (its access is the header's);
- static assertion (WP-1307): the condition and the message (expression
  indices; the message `u32::MAX` when there is none);
- implicit special member (S3): the `SpecialKind` (0 default
  constructor, 1 copy and 2 move constructor, 3 copy and 4 move
  assignment, 5 destructor); its context is a complete class that
  precedes it, and the record lies after that class's end;
- template type parameter (S4): depth u16, index u16, a byte that is 1
  for `typename` (0 for `class`), the location of that keyword
  (`u32::MAX` when none) and the default argument, a `qref` (type 0
  for none, S4b); its name is a `pnames` index or none;
- non-type template parameter (S4): type, depth u16, index u16;
- template (S4): the template kind (0 a function template, 1 a class
  template, S4b), the pattern record, the `template`, `<` and `>`
  locations, the depth u16 and the parameter records (n, then each);
- specialization reference (S4b): the template record, the completed
  byte and the arguments (n, then `targ`s);
- member reference (S4b): the specialization reference record and the
  pattern member record.
- using-declaration (S6): the qualifier (n, then `step`s);
- using-shadow (S6): the target record, then the using-declaration's
  record or `NONE` (WP-2025);
- namespace alias and using-enum (S6): the target record;
- using-directive (S6): the nominated namespace's first record.

**Bodies (S2, WP-1064).** The four body sections follow the lookup
table. Every expression and statement record is the AST node's header
plus its two payload slots, written as the fields a per-kind schema
names (`expr_shape`, `stmt_shape` in `kiln_sema::bmi_image::body`). The
writer, the decoder's validator and the reader walk the same schema, so
there is no second encoding. A field is one of: a raw word, a bool, an
expression or statement index (or an optional one, `u32::MAX` for
none), a declaration reference of a given class, a constant or string
index, a location, a type (`qref`, two words), a counted list of
expressions, statements, declarations or types, a cast's base path (0
none, else 1 + the number of steps, then each step's class record and
base position, S3), a nested-name-specifier (a count, then components:
0 `::`, 1 namespace and record, 2 type and `qref` and bool), a
statement's attribute list, and a `_Generic`'s operand list (WP-1132:
the association count n, the control, then n associations of four
words: the type as a `qref`, `u32::MAX` and 0 for `default`, the
type's or `default`'s location and the expression; the control is an
expression index and a location, or with bits 16, the type-name form,
a `qref` and its location). A declaration reference is a record index,
`0x8000_0000 | i` for the image's i-th parameter (counting the
parameters of the function records in order), or `u32::MAX - 1` for the
translation unit. The expression record's `cold` mask (a byte until
WP-1284 widened it to `u16`) says which cold annotations follow the
slots: 1 end location, 2 written type, 4
operator location, 8 begin location, 16 member-access operator
location (S4b), 32 the copy of a default argument or default member
initializer rebuilt for a lifetime-extending use (an expression index,
written before the `CXXDefaultArgExpr` or `CXXDefaultInitExpr` it belongs
to and rejected on any other kind; spec/sema.md §7.6a, WP-1166, WP-1177:
without it an importer gave the copy's temporaries full-expression
lifetime). A `CXXDefaultInitExpr` copy uses the same field, so the format
word did not change for it. Bit 512 (WP-1310) is a `CXXDefaultArgExpr` or
`CXXDefaultInitExpr` use whose initializer holds a source-location
builtin: the location and context its values are for and a `bool`, the
`__impl` object too (rejected on any other kind).

An ordinary carried `CXXDefaultArgExpr` names the parameter and the
context of the use. Import instantiates the default from the template
pattern and assigns the inline function's closure numbers (WP-4050,
spec/abi.md §8.9). A carried call in an older image also instantiates
its default with the current numbering. WP-4050 leaves the image
format unchanged.

The carried kinds (`EXPR_KINDS`, `STMT_KINDS`; append-only tables, the
record's kind byte is the index):

- expressions: integer, floating, character, string, `bool`,
  `nullptr` and `__null` literals; declaration references; predefined
  names (`__func__`); unary, binary, compound-assignment and conditional
  operators; `__builtin_choose_expr` (the condition, both arms, aux 1
  or 2 for the chosen arm, 0 while the condition is dependent);
  `_Generic` (WP-1132; clang's `GenericSelectionExpr`: the operand list
  above and the selected association's expression, `u32::MAX` while
  the selection is result-dependent; the decoder rejects a selection
  that is not one of the associations' expressions and a second
  `default`; the value category, type and dependence are the header's,
  copied from the selected expression when the selection was made);
  subscripts; parentheses; calls and
  operator calls; implicit, C-style, functional, `static_cast`,
  `const_cast` and `reinterpret_cast` casts; initializer lists, implicit
  value initialization and `T()`; `sizeof`/`alignof`, type traits and
  `noexcept`; constant expressions; materialized temporaries,
  expressions with cleanups and opaque values; GNU statement
  expressions; `throw`; default arguments; `&&label`; array init loops
  and their index; since S3 member access, `this`, member calls,
  constructions (`CXXConstructExpr`, `T(args)`), default member
  initializers, bound temporaries (the destructor to run) and
  derived-to-base casts with their path; since WP-1310 the
  source-location builtins (`__builtin_LINE()` and the rest, aux the
  `SourceLocKind`, slot a the context the call was written in). Their
  values are not carried: once the image's declarations and bodies are
  built the importer computes them again, at the call's own location
  and context, and at each default argument or member initializer use
  at the bit-512 location and context, as sema computed them at the
  producer (`__builtin_source_location()` finds and checks
  `std::source_location::__impl` first). A consteval
  `std::source_location::current()` called in a header body still
  falls back, its result being a pointer constant ("a constant the
  image does not carry"). Tests: `pch-source-loc-run.cpp`,
  `image-source-loc-run.cpp`;
- statements: compound, declaration, expression, null, `if`, `switch`,
  `case`, `default`, `break`, `continue`, `while`, `do`, `for`,
  range-`for`, `return`, label, `goto`, and attributed statements whose
  attributes take no arguments (`[[fallthrough]]`, `[[likely]]`,
  `[[unlikely]]`, in C++11 or GNU syntax);
- local declarations: variables (including `static` locals and
  range-`for` variables), labels and lifetime-extended temporaries
  (`const int& r = 4;`). A local is a declaration record whose context
  is a function record; it is not in the lookup table. In a PCH, a
  block-scope `extern` variable or function declaration (WP-1293) is a
  local `Var` or `Function` record (kind 0, no body) written in
  declaration order, not on first use, and its `prev` may name an
  earlier record at namespace or block scope, so a later namespace-scope
  declaration of the header links to it ([basic.link]/6). `lexterns`
  lists them in Sema's `local_externs` order; the reader pushes each
  with its enclosing namespace, so the consumer's declarations find
  them as replay's do.

Records are in post order, so every operand and sub-statement has a
lower index. The one edge from an expression to a statement, a GNU
statement expression, is checked to point below the expression, so a
decoded image is acyclic. Decoding validates each record against its
schema (kind in range, value-category bits, `aux`, cold mask, every
index and reference of the right class) before anything is built. Each
type that a builtin spells through sugar (`__size_t`,
`__signed_size_t`, `__ptrdiff_t`, the types of `sizeof` and pointer
differences) is type tag 12, which the reader maps to its own sugar
node; since WP-1310 so are the implicit typedefs `__int128_t` (3),
`__uint128_t` (4) and `__builtin_va_list` (5), which the importer
declares too (a specialization for `__int128_t`, `<cstdarg>`'s
`__gnuc_va_list`).

The reader builds the records through `AstBuilder` in order, after the
declarations they refer to: parameters and locals first, then the
expressions and statements, then it attaches each function's body, each
parameter's default argument and each variable's initializer. A carried
constant value is restored as the variable's evaluated state (scalar
values only; an aggregate is recomputed by the importer on first use).
The importer's constant evaluator and codegen then see the same tree as
the replay's, so `static_assert`, constant evaluation and inlining
behave identically.

Falls back (each with its `-v` reason):

- `new`/`delete` ("a new or delete expression": the global allocation
  functions are implicit declarations the image does not carry),
  `typeid` and `dynamic_cast` ("a typeid or dynamic_cast expression"),
  `std::initializer_list` construction, inherited constructors,
  pseudo-destructor calls: follow-ups of S3 (WP-1065 in the backlog);
- lambdas ("a lambda expression"; a closure is a local class): S3
  follow-up;
- template expressions, requires-expressions and concepts: S4 (in a
  pattern, the dependent kinds other than those the slices carry are
  "a template expression (...)", see "Templates as patterns");
- `try` blocks and function-try-blocks, coroutines, expansion
  statements, `asm`, contract assertions, computed `goto`, and
  attributes with arguments (`[[assume(...)]]`): follow-ups under
  WP-1064 in the backlog;
- a lifetime-extended temporary with a constant value (bound to a
  `static` or `constexpr` reference) or at namespace scope;
- a location in a predefined buffer that is not in memory ("a
  location in a predefined buffer (<built-in>, <command line>)"; the
  in-memory ones are carried since WP-1310), in a file on disk with
  `#line` directives or line markers, whose presumed file is not one of
  the file table's ("a file with #line directives or line markers"), or
  in a file that was not valid UTF-8 (S7, see "Locations").

**Classes (S3, WP-1065).** A class (`struct`, `class` or `union`) is
a class record; its members are the records between it and its end:
fields, access specifiers, member functions, constructors, the
destructor and conversion functions, static data members, nested
classes, member enumerations and member typedefs, each with its access
byte. A member function defined outside its class is a later record
whose context is the class and whose lexical context is the enclosing
namespace, after the class's end, with the in-class declaration as
`prev`. What is carried and what is recomputed:

- carried: the `DefinitionBits` of the definition (triviality, both
  bits per special-member kind: `TRIVIAL_*` and WP-1109's
  `NONTRIVIAL_*`, bits 57-61, [special]/6; the implicit members'
  constexpr-ness and parameter shapes, empty/standard layout, ...) and
  each member function's `FnSpec`, including `not_selected` (an
  ineligible special member or a prospective destructor that was not
  selected, [special]/6, [class.dtor]/4; WP-1119), frozen as sema computed them at the closing brace, so
  the importer does not redo [class.prop] or [class.default.ctor]
  analysis; the base-specifiers; every field with its default member
  initializer and bit-field width; every member function's body as for
  S2 (an inline member body is carried, a non-inline one is braces only,
  [class.mfct]/1, because the module's object file defines it); a
  constructor's ctor-initializers;
- carried for polymorphic classes (WP-1120): the `POLYMORPHIC`,
  `ABSTRACT` and `HAS_VIRTUAL_BASES` definition bits; the `FnSpec`
  bits `virtual` (semantic and as written), `pure`, `override` and
  `final` ([class.virtual], [class.abstract]; a `final` class is its
  `final` attribute); each first declaration's overridden functions,
  the set sema computed at the declaration ([class.virtual]/2; the
  importer installs it, a redeclaration shares it), so final-overrider
  and vtable layout inputs are the replay's; the class's key function
  (the cold `key_function` map, Itanium ABI §5.2.3), so the importer
  emits a vtable, VTT, RTTI and thunks with the same symbols and
  linkage as a replay or a kind-1 import (the vtable of a
  module-attached class belongs to the unit); a base-specifier's
  `virtual` and a constructor's `VirtualBase` initializers ([class.mi]/4,
  [class.base.init]/7). A carried destructor body re-runs the
  destructor's `operator delete` lookup ([class.dtor]/16) so a virtual
  destructor's deleting variant is the replay's;
- recomputed: the implicit special members. The record says only which
  ones sema had declared (sema declares them lazily, [class.copy.ctor]/6
  and peers, plus whatever the module's own bodies used); the importer
  calls the same `declare_implicit` on the completed class, so their
  signatures, `noexcept` and `constexpr` come from the carried bits and
  match the replay's, and any other one is declared on demand as
  usual. The ones sema declared eagerly at `}` because they need
  overload resolution over a member's or base's special members (a
  non-trivial, deleted, inaccessible or non-`const`-parameter one,
  `finish_special_members`), or because the class is dynamic, are among
  the carried records, so the importer declares the same set as the
  replay, each computed (deleted or not) from the completed class as
  there (WP-1292; before it such a class fell
  back, "a class whose implicit special members need overload
  resolution"). Declaring one may declare another first, as a derived class's
  default constructor declares its base's: that record then takes the
  member already declared. An implicit destructor or assignment
  operator recomputes the functions it overrides and its `virtual`
  bit. Their definitions are synthesized on first ODR-use as for a
  replayed class. Layout, the record's size and the field offsets are
  recomputed by the importer's codegen and constant evaluator from the
  members; special names are recomputed from the class.

The importer builds each class with `begin_record_definition`, its
members in order, and closes it with `complete_record_definition` and
the carried bits; it then builds the bodies and attaches the fields'
initializers and widths, the ctor-initializers (a base by its position
in the built class's base list, a field by its record) and the bodies.
The decoder checks, before anything is built, that members lie inside
their class, that an out-of-line member and an implicit member name a
complete earlier class, that a class is defined once and its end lies
inside its parent's, that bases are earlier complete classes (not
itself), that access bytes are 1 to 3 exactly on class members, that
function kinds match their context, that only constructors have
ctor-initializers, and every initializer's target; since WP-1120 also
that a key function is a member function, destructor or conversion
function record inside its class ("bad key function"), that overridden
functions are first declarations of member functions (or implicit
destructor or assignment operator records) other than the function
itself and only a first declaration lists any ("bad overridden
functions"), and that a base's flag byte is 0 to 3 (bit 0 `virtual`,
bit 1 a pack expansion, WP-1292).

A class falls back (with its `-v` reason) when it declares a destroying `operator delete` ("a destroying
operator delete"), redeclares a virtual function with other overridden
functions than its first declaration's, overrides a function outside
the image ("an override of a function outside the image"; S6), has a
key function outside the image, inherits constructors or assignment operators, is an
anonymous union or struct (or a member of one, or names one through a
typedef), is a template or a closure type, is incomplete,
befriends a member function or a specialization (friends of other
classes are carried since WP-1292, friend templates and friends in class
templates since WP-1307), a
class-specific allocation function, an out-of-line defaulted function
(a defaulted comparison is carried since WP-1314, "Defaulted
comparisons"), a `[[no_unique_address]]` field, any
other side data sema keeps in its member maps ("a declaration with
side data the image does not carry", for example a member named
through a qualified name), or any `DefinitionBits` outside
`DEF_BITS`. A function declared through a typedef of a function type,
a conversion function named through a typedef, and an implicit
declaration that is not a carried special member (a builtin such as
`__builtin_printf` that a body names declares a library function, "a
builtin or library function") fall back too. A qualified type whose
qualifier names a namespace that is not in the image ("a qualifier
naming a namespace outside the image"), a namespace alias, a dependent
name or a splice falls back.

**The reader.** When the module's `UnitBegin` event carries an image, the
parser calls `act_on_unit_begin` and then the image load. The load
decodes the whole section first: decoding is total, and every
cross-reference (an earlier type or record, of the right kind) is checked
there. Only then does it apply the module directive and build each
record, setting the owner point first. A decoding error is the existing
corrupt-module-file fatal error, and no declaration is built.

**What the preprocessor does.** It reads the image only when its own flag
is on and the gate passes. It then moves the section out of the capsule
(the file is never held twice), maps the main file, and queues
`UnitBegin` (carrying the image) and `UnitEnd` back to back. No capsule
file is lexed. The unit's exported macros are none (a named module), so
nothing else is lost.

**Precompiled headers (WP-1036, retired by WP-1397).** kiln 1.1's PCH
could carry a declaration image (`-fkiln-pch-image`). WP-1397 removed
it: a PCH now carries the whole-front-end snapshot (spec/pch.md), and
the option is accepted and ignored. This paragraph and the PCH remarks in
the rest of §11.11 describe that image, which shared the module image's
writer, as history; the `cpp.include/pch-*.cpp` tests named in them now
compare the snapshot and the replay with the plain build under
`--pch-diff` (spec/harness.md "PCH differential"). The image was the same
format with one difference: the module name is
empty and the module keyword, name and preamble words are `NONE`. A
module name is never empty, so neither reader accepts the other's
image. The producer writes the header's declarations as if the header
were the purview of a unit: every top-level declaration of the
translation unit in a real file, owned by no module. Every function
body is carried, not just the inline ones, because a consumer emits
the header's definitions as textual inclusion does. The writer runs in
`pch` mode. The first declaration it refuses means no image at all,
never a partial one. `-fkiln-bmi-image-census` on the producer counts
the header's reasons. The consumer (`Sema::load_pch_image`) decodes and
checks the image when the driver chooses the path, before
preprocessing. It loads the image's file table into the source manager
and builds the records before the unit's first token, in the global
module (owner byte 0, the unit's own), so the unit may redeclare,
define, specialize and instantiate them. `install_pragma_state` sets
the header's Sema pragma stacks from the record (§11.13). The section
layout is the module image's; `lexterns` (WP-1293) is empty in a module
image. The consumer also records the header's namespace-scope functions
and variables with C language linkage in its "extern C context"
(`Sema::extern_c`, [dcl.link]/6-7) as replay does, so its own C-linkage
declarations in other namespaces redeclare or conflict with them
(WP-1293).

#### Part 2a coverage and follow-ups

2a's image covers modules made only of the node kinds above. Every other
module replays, and that includes `std` (it has a global module fragment,
classes and templates). The follow-ups, in priority order:

1. S2: expression and statement records, and inline, `constexpr` and
   `consteval` functions. **Done (WP-1064)**, see "Bodies"; bodies are
   loaded eagerly, but every record stays addressable by index for
   S-lazy (WP-1069);
2. S3: classes (fields, methods, bases, special members). **Done for
   non-template classes (WP-1065), polymorphic ones with virtual
   functions, key functions and virtual bases since WP-1120**, see
   "Classes (S3)". Its follow-ups: `dynamic_cast`/`typeid` in bodies
   (polymorphic class templates and friends of classes are carried
   since WP-1292, and so are classes whose implicit members need
   overload resolution; friend templates and friends in class templates
   since WP-1307), anonymous unions and structs,
   inherited constructors, out-of-line defaulted functions (defaulted
   comparisons since WP-1314), class-specific allocation functions,
   `[[no_unique_address]]`, the member side maps (qualified member
   names), and in bodies `new`/`delete` (the implicit global allocation
   functions), `typeid`/`dynamic_cast`, `std::initializer_list` and
   lambdas;
3. S4: templates as patterns. **First slice landed: namespace-scope
   function templates (WP-1066)**; **second slice landed:
   specialization references and class templates (WP-1139)**;
   **third slice landed: packs, non-type defaults, alias and variable
   templates, unresolved names (WP-1279)**, see "Templates as
   patterns" and its follow-ups;
4. S5: global module fragments with ODR merging (replacing the name
   gate);
5. S6: imports, re-exports and partitions. **Landed (WP-1068)**, see
   "Imports, partitions and using-declarations (S6)"; its follow-ups:
   external references to imported entities (and with them
   using-declarations of imported or global-module-fragment entities),
   namespaces reopened across units, class-scope using-declarations;
6. S-lazy: the lazy lookup hook (see above);
7. S7: locations in other files and in macro expansions. **Done
   (WP-1070)**, see "Locations (S7)"; its follow-ups: `#line` and line
   markers in files on disk (a presumed-file table; the predefines
   buffer's are carried since WP-1310), and reading the
   file table at `import` time only for the files a diagnostic needs
   (today every non-main file is stat'ed when the image is read).

**What `import std;` still needs after S3.** libc++'s `std.cppm` falls
back on its first node, the global module fragment (S5): every header is
included there, and the purview is only `export namespace std { using
std::...; }`. With S3 in, the constructs between `std` and the image
are, by stage:

- S3 follow-ups: classes are carried since WP-1065 and polymorphic
  ones with virtual bases since WP-1120 (`exception`, `ios_base`,
  `locale::facet`, `memory_resource`, `error_category`; the class
  templates among them, `basic_istream` and `basic_ostream` over
  `basic_ios`, wait for S4), friends (granted across
  libc++, `__wrap_iter`'s for one; those of non-template classes are
  carried since WP-1292), anonymous unions (`optional`,
  `variant`, `string`'s representation), `[[no_unique_address]]` (allocators,
  `unique_ptr`'s deleter through `_LIBCPP_COMPRESSED_PAIR`), and in bodies
  `new`/`delete` and lambdas; every one of these is inside a template
  in libc++ and so also waits for S4;
- S4: templates, concepts and requires-expressions, which are most of
  the headers;
- S5: the global module fragment itself, and entity merging with other
  imports;
- S6: the purview's using-declarations are carried since WP-1068, but
  `std`'s name entities of its global module fragment ("a
  using-declaration naming a declaration outside the image"), so they
  wait for S5 and the external-reference follow-up;
- S7: locations in the headers (other files) and in macro expansions
  (`_LIBCPP_*`) are carried since WP-1070; the fallback census of a
  purview that #includes every libc++ header (docs/status/pch-image-census.md)
  puts its remaining location fallbacks at two declarations (a
  `<built-in>` location) out of about 25 thousand, behind attributes,
  reserved names and templates;
- follow-ups under WP-1064: attributes with arguments
  (`__attribute__((__visibility__(...), __abi_tag__(...)))` through
  `_LIBCPP_HIDE_FROM_ABI`, `[[__assume__]]`), `try`/`catch` (in
  `<ios>`, `<locale>`, `<future>`), and `asm`.

### 11.12 `import std;` module files: the cache and CMake (WP-984)

`import std;` and `import std.compat;` worked from the start (§8): with
nothing on the command line naming the module, kiln builds libc++'s
`std.cppm` in-process. WP-984 gives that path a module file. It is the
same file `kiln++ --precompile std.cppm` writes, cached per toolchain
configuration. The two-step and build-system routes are also covered:
`-fmodule-file=std=` with a kiln-built `std.pcm`, and CMake's
`CXX_MODULE_STD`.

**Where the cache applies.** Only at lookup step 4 (spec/driver.md
"Modules"): `std` or `std.compat` not supplied by `-fmodule-file=`, a
prebuilt path or a replayed module file. `kiln_pp` asks the hook
`ModuleOptions::std_cache` (`StdModuleCache`, a `StdModuleLookup` the
driver builds in `module_cache::for_job`) with the module's name and libc++
source. A returned path is imported as a module file; `None` means
building from source, unchanged (part A). A module file records the
source path of `std` it imports, never the cache path. So an importer of
a cached `std.compat` looks `std` up in the cache again and does not
depend on where an earlier compile put it. The cache is off during
dependency scanning, which imports nothing.

**Key.** The entry directory is a 128-bit hash, as 32 hex digits. It is
two FNV-1a-64 variants, and it covers everything that decides the
module file's bytes:

- kiln's version and the executable's path, not its build: a rebuilt kiln
  at one path finds the entry of the build it replaced, sees in the stamp
  that another build wrote it, and writes its own over it, so the cache
  does not grow with every build (WP-5749). Without a build identity
  (spec/driver.md "Build identity") the cache is off;
- the §11.4 fingerprint pairs;
- the predefines text (every `-D`, `-U`, `-include` and target macro);
- the header search list (the `-v` text);
- the libc++ module directory and the bytes of `std.cppm` and
  `std.compat.cppm`.

Every write ends with a separator, and the variable-length fields are
length-prefixed, so no two configurations collide by concatenation.
`-std=` and `-fno-exceptions` change the key through the fingerprint.
`-O` changes it through the predefines (`__OPTIMIZE__`), so `-O0` and
`-O2` builds have separate entries. `-g`, `-fPIC` and warnings do not
change it.

**Stamp.** Beside `<name>.pcm`, `<name>.stamp` holds a magic line
(`kiln-module-cache-stamp 3`), then `build <identity>` for the build of
kiln that wrote the entry, then `<size> <checksum> <path>` for the
module file, where `<checksum>` is its trailing §11.3 checksum in hex,
then one `<size> <mtime> <path>` line for every file the build read.
These are the dependency list of an `-MD` with system headers, plus the
source. A hit needs the stamp valid, its build this one, the module
file's size and checksum the stamp's, every other file unchanged, and the
module file's first bytes kiln's magic. So a libc++ header edited in place
is a miss, and so is a module file whose size or recorded checksum (its
last 8 bytes) is not the stamp's, as a truncated one's. This is clang's
module-cache validation (size and mtime, not content) for the inputs; the
module file itself is named by its content, because racing compiles each
rename their own copy of it into place (see "Concurrency"). A lookup does
not compute the checksum over the whole file: damage that leaves the size
and the recorded checksum as they were is found when the importer reads the file ("An entry that cannot be read").

**Miss.** The driver runs `--precompile` of the libc++ source in-process
on its own thread, with the importer's stack size and stack guard. The
nested job copies the importer's arguments and changes only these:

- the action becomes `--precompile`, writing to `<name>.pcm` in the
  entry;
- inputs, module files and prebuilt paths are cleared;
- dependency output, `-verify`, dumps, statistics and `-v` are off.

`std.compat` imports `std` through the same hook, so the first
`import std.compat;` fills both entries. Diagnostics of the nested
build go to a buffer. A build with errors removes its empty entry and
falls back to part A, which reports the module's errors in the
importer's context, as before WP-984.

**Concurrency** (WP-1074). Parallel builds (`make -j`, ninja) start
many compiles that miss the same entry at once. The rules:

- **A hit takes no lock.** It reads the stamp, then the module file.
  Each is replaced only by a rename of a complete temporary file, so
  neither is ever torn, and the stamp names the module file by its
  content. A module file renamed into place after the stamp was read
  either has the same bytes (the writer is deterministic: every compile
  of one key by one build writes the same file) or fails the stamp and is
  a miss. What was looked up can still be another file when it is read:
  one that another build of kiln, of this module file format or another,
  renamed into place, or none, when a pruner took the entry.
- **An entry that cannot be read** (WP-5749): one that does not pass the
  check of §11.4 when it is read, for whatever reason (damaged, another
  build, version or format, gone), is no error and no warning. The compile
  that finds it repairs it (`StdModuleLookup::refused`): it takes the
  entry's lock, waiting as a miss does, removes the stamp, and looks the
  entry up again, which is then a miss and builds it. So this compile reads
  the new module file, and the next one is a hit. The stamp is removed only
  while the entry is locked, so never beside a compile that writes it, and
  only when it still vouches for the very file that could not be read, so
  what another compile published meanwhile stays and is used. A compile
  that has read the stamp before it goes finds it gone when it notes its
  use, and is a miss; one that is reading the module file reads on, because
  the new one is renamed over it. Where locks do not exclude, a stamp
  written at that moment can be lost, which costs one more build. When the
  entry cannot be repaired (the directory cannot be written, the wait ran
  out, or the file just built cannot be read either), the importer builds
  the module from its source (part A), and the dependency output names that
  source and not the entry. `-v` says why the file cannot be read, then
  `building '<name>' into '<pcm>'` or why the entry cannot be repaired; it
  says `using '<pcm>' for '<name>'` only for a file that was read. This is
  for the cache's entries only. A module file the user names
  (`-fmodule-file=`, a prebuilt path) stays the fatal error of §11.4.
- **A miss takes the entry lock.** `<name>.lock` in the entry, an
  advisory exclusive lock (`flock`, `File::try_lock`, polled with a
  back-off of 1 to 50 ms). The kernel releases it when its holder exits,
  a SIGKILL included. Holding it, the compile checks the entry again: a
  compile that waited finds what the holder published and uses it. So
  one compile per entry builds and the others wait, instead of every one
  of them building.
- **The holder clears and publishes.** Only a holder writes the
  temporary files of `<name>` (`<name>.pcm.tmp.*`, written by
  `--precompile`, and `<name>.stamp.tmp.*`), so any it finds were left by
  a killed holder, and it removes them. It then builds into
  `<name>.pcm` (renamed into place) and writes the stamp (renamed into
  place) last. A failed build removes the entry directory when nothing
  else is in it.
- **The lock file does not outlive its holder.** The holder removes
  `<name>.lock` while it still holds the lock, then releases it. A
  waiter that then gets the lock checks that its descriptor still names
  the file at the path. On Unix, a live regular descriptor with matching
  device and inode establishes identity. On Linux, an inode mismatch can
  also be resolved by checking the descriptor's live name in
  `/proc/self/fd` after canonicalizing the candidate path (WP-4125).
  Deleted descriptors and ones held under a different name fail that
  check. When identity is unresolved, the waiter reopens the path within
  its original deadline. A lock file left by a killed holder is removed
  by the next compile that takes it, or by the next hit when no one holds
  it. A settled entry holds exactly `<name>.pcm` and `<name>.stamp`.
- **Waiting is bounded.** A waiter gives up after 120 seconds
  (`KILN_MODULE_CACHE_WAIT_MS` replaces the limit, in milliseconds; for
  kiln's tests) and builds the module from its source (part A), leaving
  the entry alone. So a stuck compile delays the others, never fails
  them. An error taking the lock (a file system without locks, an
  unwritable entry) also falls back to part A.
- **Where locks do not exclude.** Some file systems accept `flock` but
  do not enforce it between processes (a macOS directory mounted into a
  Linux container). There every racer builds, renames and writes its
  stamp, as before WP-1074. The content-named stamp keeps that correct:
  whichever module file and stamp are renamed last, they match. A
  temporary file removed by another racer's clean-up only fails that
  racer's build, which falls back to part A.
- `std.compat` is built under its own lock and imports `std` through
  the cache, taking `std`'s lock inside it. Locks are always taken in
  that order and held only for one lookup, so two compiles cannot
  deadlock.

Before WP-1074 there was no lock and the stamp named the module file by
its modification time. The module file and the stamp renamed into place
last could then come from different racers, and the entry left behind
was a miss, rebuilt by the next compile (1 in 100 races of 4 compiles,
about 1 in 12 of 16).

**Pruning** (WP-1050). The key covers kiln's identity, so every rebuilt
kiln, like every other configuration, starts new entries of about 9 MiB
each. The cache is pruned as clang prunes its implicit module cache
(`maybePruneImpl` in clang/lib/Serialization/ModuleCache.cpp, clang 22;
`pruneModuleCache` in clang/lib/Frontend/CompilerInstance.cpp, clang
19; the rules are the same in both):

- **When.** After a compile's first lookup in the cache, hit or miss, it
  looks at `<root>/modules.timestamp` (clang's name). Missing: it is
  created and nothing more happens, so the first pruning comes one
  interval after the cache's first use. Modified no longer ago than
  `-fmodules-prune-interval=` (default 604800 s, 7 days): nothing.
  Otherwise its modification time is set to now and the cache is pruned.
  An interval or a prune-after of 0 turns pruning off. The values are
  clang's `unsigned` seconds: decimal, `0x` hex or `0` octal, up to
  4294967295, else clang's "invalid integral value" error.
- **One pruner per interval.** clang rewrites the timestamp and lets two
  compiles that noticed it at once both prune ("a benign race"). kiln
  takes an advisory lock on the timestamp file, never waiting, checks
  its age again under the lock, and only then updates it. A timestamp
  that cannot be updated (a cache another user owns) means no pruning,
  not pruning on every compile.
- **What.** Only directories of the root named as keys (32 lowercase hex
  digits), found with `lstat`: a link is never followed, and anything
  else in the root (clang's own cache, if the root is shared) is left
  alone. The compile's own entry is skipped. clang walks every
  subdirectory and removes `.pcm`, `.timestamp` and `modules.idx` files
  one by one; kiln removes whole entries.
- **Last use.** An entry is unused when the newest modification time of
  its files (lock files aside) is older than `-fmodules-prune-after=`
  (default 2678400 s, 31 days). clang reads each module file's access
  time instead. kiln does not, because `noatime` mounts never update it,
  `relatime` ones only once a day, and anything that reads the files (a
  backup, an indexer) would keep them forever. Instead a hit sets its
  stamp's modification time to now when it is older than a day (or than
  half the prune-after, when that is shorter), so a used entry writes at
  most once a day. The module file is never touched: importers'
  dependency files list it, and a newer time would rebuild them.
- **Safety.** The pruner takes the entry locks (`std.lock`,
  `std.compat.lock`, and the lock of any other module the entry has
  files for) without waiting. A lock another compile holds, because it
  builds or waits to, keeps the entry, as does a file of a module it did
  not lock. Holding the locks, it renames each `<name>.stamp` to
  `<name>.stamp.pruning` and checks the last use again. A hit notes its
  use through a handle it opened on the stamp and then checks that the
  file is still at the stamp's path. So a hit either touched the stamp
  before that second check, which keeps the entry (the stamps are
  renamed back), or finds its stamp gone and is a miss, which waits for
  the locks and rebuilds. Then the pruner removes every file of the
  entry (links as links; it never descends into a directory), releases
  the locks, which removes their files, and removes the directory. A
  miss that creates its lock file there once the locks are released
  keeps the directory; one whose directory was removed between its
  `mkdir` and its lock makes the directory again. A holder of an entry lock removes a
  `<name>.stamp.pruning` a killed pruner left.
- **Failure is silent.** A removal that fails is said under `-v` (`cannot
  remove '<path>': <reason>`) and otherwise ignored; so is a cache that
  cannot be read. `-v` also says `pruning '<root>'` and `removed unused
  '<entry>'`.

**Read only** (WP-2120). Under the front-end library entry (spec/driver.md
"Front-end library entry") the cache is read and never written: a hit is
a valid entry (stamp, then module file) and takes no lock and notes no
use; a miss, or an entry that cannot be read, builds the module in
process, as when the cache cannot be written, and stores nothing; there is no pruning and no stale lock is
removed. The key's executable is the program that calls the entry, so
`kiln++`'s entries are not that program's. `-v` says `using '<pcm>' for
'<name>'` or `no entry in '<entry>' for '<name>'; building it from its
source`.

**Dependency output** (WP-1051). The hook returns the module file and
the files its build read, as the stamp lists them (on a miss, the list
the new stamp is written from). `kiln_pp` reports the read through
`PpCallbacks::module_file_read` and brackets every unit read from a
module file with `PpCallbacks::module_unit`, so the dependency list
skips what a capsule replay enters (an image reads no file at all). An
importer's `-MD`/`-MMD` rule therefore lists the entry's `<name>.pcm`
(absolute) and, under `-MD`, the stamped inputs as system files: the
same bytes on a hit and on a miss, and for both kinds of module file
(spec/driver.md "Dependency output"). The nested build passes
`-fno-module-file-deps`, so `std.compat`'s stamp lists `std`'s inputs
but not `std.pcm`, whose modification time changes whenever a racing
compile renames the same bytes into place.

**Fallback.** An unwritable root (a read-only directory, a path through
a regular file), a failed build, or a failed stamp write is never an
error. The compile builds the module in-process (part A) and says so in
one `-v` line (spec/driver.md "Module cache").

**Cost** (aarch64, `harness` profile, `/usr/bin/time -v`, median of
three). The program is `import std;` plus a `main` using `vector`,
`accumulate` and `println`, compiled with `-std=c++23 -stdlib=libc++ -c`:

| route | wall | peak RSS |
|---|---|---|
| cold cache (builds `std.pcm`, 8.6 MiB, then imports it) | 2.45 s | 139 MB |
| warm cache | 1.49 s | 98 MB |
| part A (`-fno-kiln-module-cache`) | 1.52 s | 95 MB |
| kiln two-step: `--precompile std.cppm` / importer `-c` | 1.02 s / 1.49 s | 102 / 98 MB |
| clang++-22 two-step: `--precompile std.cppm` / importer `-c` | 1.62 s / 0.47 s | 302 / 178 MB |

A warm hit costs what part A costs, because a source capsule is replayed
(§11.8). The cache becomes a speed-up with the serialised-AST format
(kind 2, §11.10), which the cache stores unchanged since it stores
whatever `--precompile` writes. Its value today is the build-system
surface: one `std.pcm` per configuration, and the hook kind 2 needs.

**CMake.** `CXX_MODULE_STD` (CMake 3.30+) reads
`<compiler> -print-file-name=libc++.modules.json`. kiln answers with the
manifest of the libc++ that `-stdlib=libc++` selects. It takes
`<prefix>/include/c++/v1`, then looks for
`<prefix>/lib/<triple>/libc++.modules.json`, then
`<prefix>/lib/libc++.modules.json`. libc++ 19 here is
`/usr/lib/llvm-19/lib/libc++.modules.json`, whose `source-path` entries
are relative to it (`../share/libc++/v1/std.cppm`). CMake then builds
`std.cppm` as a module of a synthesized target, scanned by
`kiln-scan-deps` and compiled by kiln like any other interface.

Three things are needed:

- CMake's experimental gate, set before `project()`, a per-release UUID:
  - 3.30 and 3.31: `0e5b6991-d74f-4b3d-a41c-cf096e0b2508`
  - 4.0: `a9e1cf81-9932-4810-974b-6eccaf14e457`
  - 4.1 and 4.2: `d0edc3af-4c50-42ea-a356-e2862fe7a444`
- `-stdlib=libc++`;
- `CXX_STANDARD 23` or later.

Tested with CMake 3.31.6 and Ninja 1.12.1:
`scripts/oss/fixtures/modules` `stdapp` runs, and touching the
interface or `stdapp`'s source never rebuilds the std module.

**Not done.**

- Pruning (WP-1050, above) runs only when some compile uses the cache,
  as in clang: a cache no compile touches again is never pruned, and
  its entries (about 9 MiB each) stay until removed by hand.

### 11.13 The preprocessor-state record (WP-1280)

The preprocessor state a header leaves behind, as a module-file section
(`SECTION_PP` = 3, `kiln_pp::state`). Header units' exported macros go
through it. Loading it replaces reading the header for everything the
preprocessor keeps. It was also the first piece of kiln 1.1's PCH image
(`-fkiln-pch-image`, WP-1280), which WP-1397 retired: a PCH now carries
the snapshot (spec/pch.md) and writes no record.

**What it holds.** The difference between the state where the header
begins (the *baseline*: the predefines and the command line read, no
`-include` yet) and the state at its end (spec/pp.md
"Preprocessor-state record" defines the points):

- **Macros.** Every definition made or replaced, by name, with its
  locations (the name's range, where the definition starts and its
  length), its parameters, its flags (function-like, variadic, named
  variadic, used, allowed to be redefined) and its body as compact
  tokens. A builtin macro's definition (`__LINE__`, `__COUNTER__`, ...,
  as a `push_macro` stack holds it) is its builtin index. **Undefs**:
  the baseline macros no longer defined (`#undef __GNUC_MINOR__`).
- **Include guards and `#pragma once`.** Each guarded file with its
  guard macro, and each once file, as file-table entries; at the end of
  the header, the header's own guard counts, as it would once included.
  In-memory buffers are left out (they cannot be included again).
- **`push_macro` stacks** that changed (an entry is a definition or
  "undefined") and **poisoned identifiers** with the poisoning
  pragma's range.
- **`__COUNTER__`**, the number of `#pragma clang diagnostic push`es not
  popped, and the attribute macros the header defined (WP-1065; their
  definition and end locations and token text).
- **The `#pragma clang|GCC diagnostic` state**: every mapping state the
  header made (diagnostic name, severity, the user/no-`-Werror`/no-fatal
  bits), the state in effect and the push stack (`kiln_diag`
  `PragmaSnapshot`); installed as the state at the point the record is
  loaded, so a diagnostic after it sees the header's mappings and
  `pop` returns to the state before.
- **Sema pragma state** (the inventory; not compared by `check`). Only
  the retired PCH image wrote and installed it; the field is kept so the
  layout and every module file's bytes are unchanged, and a header unit's
  record holds the default (no pack, no stacks, no override):
  the `#pragma pack` value and push stack (label, value), `#pragma
  ms_struct`, the `#pragma GCC visibility` stack (default, hidden,
  protected, or an attribute push, with its location) and the FP pragma
  override and `float_control(push)` stack (`kiln_sema::fp_bits`).
  The rest of the inventory:
  - `once`, `push_macro`/`pop_macro`, `GCC poison` and `clang|GCC
    diagnostic` are the preprocessor state above;
  - `message`, `warning`, `error`, `GCC system_header`, `GCC
    dependency`, `region`/`endregion` and `mark` act where they appear
    and leave no state;
  - `clang deprecated`, `final` and `restrict_expansion` keep no state
    yet (spec/pp.md deviation 3);
  - every other pragma reaches Sema as tokens. A PCH's snapshot carries
    Sema's pragma state, a pending `#pragma weak` included. The
    `#pragma GCC visibility` stack (`AmbientState::vis_stack`) is
    snapshotted too, but it is empty there: `Parser::end_prefix` clears
    it before the snapshot is written, and replay clears it at
    `Event::EndPchPrefix`, so no push crosses a PCH boundary (WP-4099;
    spec/pch.md "Consumer").

**Compact tokens; no lexing on load.** A body token is its kind (a tag
and a payload: the identifier's name index, the literal's encoding, the
punctuator's index, the character of an `other` token), its lexer and
preprocessor flags and its offsets in the definition's range. Nothing is
lexed when the record is read: a token's spelling is read from its file
only when something prints it (`-E`, `#`, `##`, a diagnostic), through a
lazy buffer (spec/source.md `add_lazy_file`).

**Layout** (little-endian `u32`s; a string is its length then UTF-8):

```
u32 VERSION (1)
file table and location records      §11.11 "File table" / "Location records"
u32 n, n names                       every identifier the record uses
u32 n, n definitions                 0 user | 1 builtin, see above
u32 n, n definition indexes          macros
u32 n, n name indexes                undefs
u32 n, n (name, u32 k, k definition indexes or u32::MAX)   push stacks
u32 n, n (name, lo, hi)              poisoned
u32 n, n (file index, name)          guards
u32 n, n file indexes                once
u32 counter, u32 diagnostic pushes
u32 n, n (name, def, end, tokens)    attribute macros
u32 n, n mapping states, u32 current, u32 n, n state indexes   diagnostics
u32 pack, u32 n, n (u8 has-label, [label], u32 value), u8 ms_struct
u32 n, n (u8 present, [u32 code, location])               visibility
u64 fp, u32 n, n u64                 FP override and stack
```

The file table's entry 0 is the header (the main file of the producer).
Unlike a declaration image's, the table also carries the predefined
buffers (`<built-in>`, `<command line>`) inline and files with `#line`
(a macro defined by `-D` or by a producer's `-include` keeps its
definition location). The reader is total: every truncation and byte
change decodes to an error or to a well-formed record
(`record_is_total`). Materializing ties the record to an importer's
source manager: a file it already has with the recorded length and hash
is reused, any other is added lazily; a missing file, or one whose size
changed, is an error, and a same-size edit is found when its text is
first read (the driver then reports the record unusable).

**In a precompiled header.** The section block of a kind-2 file
(§11.3: the count, each section's tag and bytes) followed by its
`bmi::block_checksum` (`bmi::write_sections`), after the `KILNPCH` text
(spec/pch.md "File layout"; since WP-1397 it holds only the snapshot
section). That checksum is word-wise (four lanes of
8-byte words, each step a bijection of the lane and of the word, the
tail bytes through FNV-1a, the lanes folded in one at a time), so any
one changed byte still changes it, at memory speed: a PCH snapshot
section is tens of megabytes, where FNV-1a's byte-at-a-time multiply
took 96 ms per pass (WP-1392). Module files keep FNV-1a, their format
unchanged. `bmi::read_sections` checks the checksum once, before it
decodes the block.

**Header units.** A header unit's exported macros are written to a
record with the unit's file as entry 0, read back and materialized,
and the importer sees the materialized definitions (`end_unit`,
`unit_round_trip`); a unit the record cannot carry keeps its in-process
definitions. `ModuleOptions::no_unit_record` turns the round trip off. A recording importer's preprocessing record keeps
each materialized definition as an alias of the one it saw made in the
unit, so the exports keep the unit's keys (spec/pp.md "Preprocessing
record", stage 4; WP-2113).
The header-unit tests (`tests/conformance/module.import/`,
`header-unit*.cpp`) pass with it on.

**Tests.** `crates/kiln_pp/tests/pp_state.rs`: macros and undefs,
redefinition diagnostics pointing into the header, `push_macro` and
poison, `__COUNTER__`, the diagnostic stack, totality, and the pp
torture corpus (`tests/differential/pp/torture/*.cpp` each as the
header, every `Inputs/` header included again after it), each comparing
`-E`, `-dM -E` and diagnostics of replay with the installed record.

**Measured** (kiln 1.1's PCH record, retired by WP-1397; harness build,
aarch64, WP-1280; median of 5;
`-std=c++26`, the PCH built with `-fkiln-pch-image`, then `-E -P` of a
small TU with `-include-pch`):

- `<bits/stdc++.h>` (libstdc++ 14): a 465 KB record (549 KB PCH)
  for 4964 macros. Replay takes 0.23 s and 31 MB; loading the record
  takes 0.01 s and 8.9 MB (0.02 s with `-fno-validate-pch`).
- Every libc++ public header (106 `#include`s): a 542 KB record
  (679 KB PCH) for 4569 macros. Replay takes 0.24 s and 45 MB; the
  record, 0.02 s and 9.2 MB.
- For reference, clang++-19 builds its PCH of `<bits/stdc++.h>` in
  1.45 s and 282 MB. A `-fsyntax-only` with that PCH takes 0.32 s and
  162 MB, and `-E` of the header takes 0.13 s and 94 MB. clang's PCH
  carries the AST as well, so the numbers do not compare one-to-one.

The -E and -dM -E outputs after the header are identical, as are the
diagnostics. The `-fkiln-pch-image=check` mode is clean on both, in
`-E` and in `-fsyntax-only`.

## Tests

- `tests/conformance/module.unit/`, `module.global.frag/`,
  `module.private.frag/`, `module.interface/`, `basic.link/module-*`,
  `cpp.module/`: preamble, export and attachment diagnostics
  (strict-diags, clang 22 wording; single-file tests run under clang too,
  `requires: clang>=22` where clang 19's wording differs).
- `module.reach/missing-import.cpp` (+ kiln_driver
  `module_missing_import_notes` for its notes): the missing-import
  errors (§5), identical to clang 22's output;
  `module.reach/missing-include.cpp`: the header named in
  `missing '#include <h>'` (guarded, nested, `#pragma once`, unguarded
  and system headers), `module.reach/missing-include-dirs.cpp`
  (relative and absolute `-I`, a macro-written `#include`), and
  `module.import/import-std-hidden.cpp`
  (`<__memory/pointer_traits.h>` through `import std;`).
- `module.interface/export-run.cpp`, `visibility.cpp`,
  `module.unit/partitions-run.cpp`, `module.private.frag/private-run.cpp`,
  `module.import/export-import-run.cpp`: multi-unit programs whose module
  sources are in `Inputs/`, named by `module:` (and `unit:`) lines
  (spec/harness.md "Directives"). The `run` tests are two-step under
  kiln and clang alike (§11.7); the compile tests give kiln the sources
  (part A) and clang module files. All run under clang 19 and 22 as the
  compiler (WP-986; `visibility.cpp` and `module.reach/missing-import.cpp`
  are `requires: clang>=22`: clang 19 reports a module-linkage name as
  "must be imported" where clang 22 and kiln say "undeclared").
- `module.unit/single-invocation-run.cpp`: part A's single `kiln++`
  invocation over the module sources (kiln only, WP-986).
- Coverage note (WP-986): no module test is `skip(clang)` for a harness
  limit any more. The remaining `skip(clang)` module tests are
  deliberate deviations or kiln-only forms: `basic.lookup.argdep/
  module-enum*.cpp` (deviation 10), `basic.stc.thread/module-tls-run.cpp`
  (deviation 9), `module.global.frag/gmf-dup-run.cpp` (deviation 7),
  `module.import/import-std-vector.cpp` (kiln's implicit `std` lookup,
  §11.12), `single-invocation-run.cpp`, and
  `module.import/import-identifier-type.cpp` (clang treats a line-initial
  `import` identifier as a directive). `cpp.module/p3034-probe.cpp` is
  `xfail(clang)` (clang accepts macro module names).
- `module.global.frag/gmf-merge-importer.cpp` (+ `Inputs/gmi-*.cppm`):
  entities declared in both an importer's and an imported unit's GMF
  merge (§6, "Merging by entity"; WP-460), compared with clang.
- `module.global.frag/gmf-spec-merge.cpp` (+ `Inputs/gmf-spec-merge.cppm`,
  WP-1156): a class and a class template's explicit and partial
  specializations defined by an importer before its `import` and after
  it merge with the imported unit's GMF definitions.
  `gmf-floatn-limits.cpp` and `gmf-floatn-limits-run.cpp` (+
  `Inputs/gmf-floatn-*.cppm`): libstdc++'s `numeric_limits<_Float32>`/
  `<_Float64>` specializations across the module boundary, with `<math.h>`
  before and after `<limits>` on each side.
- `module.import/header-unit*.cpp`: header units (macros visible): kiln
  builds them in-process, clang through the harness's `header-unit:`
  lines (`-fmodule-header`, WP-986).
- `module.import/import-std-{vector,format,ranges,compat,hidden}.cpp`:
  `import std;` / `import std.compat;` under C++20, 23 and 26
  (self-checking `run` tests). Since WP-984, all but `vector` name
  libc++'s sources with `module: std=%{libcxx_modules}/std.cppm` (and
  `std.compat`), so they run two-step under clang too (spec/harness.md
  "Modules"). `vector` stays the test of kiln's implicit lookup (§11.12)
  and is `skip(clang)`.
- `module.import/import-std-two-step.cpp` (WP-984): `import std;` with
  `std.pcm` built by a separate `--precompile`, under kiln and clang 22.
- `crates/kiln_driver/tests/module_cache.rs` (WP-984): the cache of
  §11.12 against a miniature libc++ sysroot. It covers:
  - a miss then a hit;
  - `std.compat` filling both entries;
  - invalidation by a header edit, a damaged module file, a new
    `std.cppm`, `-D` and `-fno-exceptions`;
  - four racing misses, and (WP-1074) sixteen that build once, racers
    with one killed (SIGKILL) at three points, a miss waiting on a held
    entry lock and clearing a killed holder's temporary files, a stuck
    holder's waiter falling back to part A, and a hit removing a stale
    lock file (the lock tests skip where `flock` does not exclude, after
    trying the system's temporary directory);
  - an unwritable root;
  - (WP-1050) pruning: the timestamp created on first use, no scan
    within the interval, an unused entry removed, a young one, a locked
    one, a non-entry directory, a link's target and the compile's own
    entry kept, a hit refreshing its stamp and not its module file, and
    the flags (0 turns pruning off, short values, an invalid value,
    `--help`);
  - location and switches;
  - `-print-file-name=libc++.modules.json`.
- `scripts/oss/selftest.sh` `cmake_modules`: `CXX_MODULE_STD` through
  CMake (§11.12).
- libc++'s `libcxx/selftest/modules/*.sh.cpp`: `format.py`'s module
  build (§8).
- `module.import/import-identifier*.cpp`, `import-not-found.cpp`,
  `import-order.cpp`: [cpp.pre] tokenisation and import rules.
- `tests/mangle/modules.cpp`, `module_partition.cpp`: `_ZW` names,
  differential against clang (spec/abi.md §8.19).
- `basic.start.dynamic/module-init-run.cpp`: four module units and an
  importer; the order and once-only property of their dynamic
  initialization ([basic.start.dynamic]/5, §7).
- `module.global.frag/gmf-dup-run.cpp`: an interface with GMF and
  purview definitions (a function, a variable, a key-function class,
  in-class non-inline members, a defaulted virtual destructor) linked
  with two importers that both use them: no duplicate symbol, one
  variable ([module.global.frag]/1, [class.mfct]/1, §7).
- `tests/codegen/module_gmf_vtable.cpp`: an importer of a GMF class
  with a key function (vtable declared `external`, deviation 7), a GMF
  class with inline virtuals (`linkonce_odr`) and a purview class.
- `tests/codegen/module_class_defs.cpp`: IR golden of a module
  interface's in-class definitions (order, strong linkage), its unused
  vtables and the global `operator delete` against clang 22.
- `tests/codegen/module_init_*.cpp`: IR goldens of the module
  initializers against clang 22 (interface, partition, empty, importer,
  import-only, implementation unit), using the IR-diff corpus's
  `//@ module:` two-step mode (spec/codegen.md §6).
- libc++'s `std/modules/` through `cargo xtask libcxx` (§8).
- Part B (WP-917), two-step `run` tests (each module unit compiled to a
  module file and an object, the importer and `unit:` files compiled
  separately, then linked; under kiln and clang 19/22):
  `module.interface/two-step-run.cpp` (non-inline function and variable
  defined once, exported inline variable, exported function and class
  templates instantiated by the importers, a static data member, two
  importers), `module.unit/partitions-run.cpp` (interface and
  implementation partitions, an implementation unit),
  `module.unit/two-step-impl-unit-run.cpp`,
  `basic.start.dynamic/module-init-run.cpp` (observable
  initialization order, once only), `module.global.frag/gmf-dup-run.cpp`
  (kiln only: clang emits the GMF class's vtable in every importer,
  deviation 7), and `module.interface/two-step-visibility.cpp` (the
  visibility diagnostics through a module file). WP-986 folded the
  duplicate `two-step-partitions-run`, `two-step-module-init-run` and
  `two-step-gmf-dup-run` into the converted originals.
- `crates/kiln_pp/src/bmi.rs` unit tests: round trip, foreign and
  version-mismatched files, every truncation and single-byte flip of a
  small capsule (a diagnostic, never a panic), a damaged body behind a
  valid checksum, the fingerprint comparison.
- `crates/kiln_driver/tests/modules_bmi.rs`: `--precompile` determinism
  and the three lookups (named, prebuilt path, nameless with its
  warning), `-fmodule-output` (default and explicit paths, same bytes as
  `--precompile`), `-c m.pcm` and a two-step link, the unused-argument
  warning and the `--precompile` error, the mismatch, missing,
  wrong-module and clang-file diagnostics, and 40 truncated or flipped
  module files through the driver (each a fatal error, exit code 1).
- `crates/kiln_parse/tests/module_buffers.rs` (WP-2824, §2 item 0):
  every file in memory, from C++20: a module, a partition and an
  implementation unit's interface given as buffers (unit kinds, keys,
  imports, owners); the same text named by `-fmodule-file` gives the
  same table and diagnostics but for file names; an error is reported
  in the buffer by its name; decoy `h.h`, `m.cppm`, `m-p.cppm` in the
  working directory (also a prebuilt path, and a header-unit module
  file named for its `h.h`) change nothing, with and without the
  image; a buffer named `.pcm` or starting with a module file's magic
  is a source; the refusal under `record`.
  `crates/kiln_pp/tests/header_unit_virtual.rs` (WP-2621, §11.6): the
  header-unit key of an in-memory header.
- Dependency scanning (WP-982, §11.9): `crates/kiln_driver/tests/scan_deps.rs`
  compares the P1689r5 document with clang-scan-deps 22's bytes for a
  primary interface importing its partitions (with a GMF `#include`
  and the dependency file), an interface and an implementation
  partition, an implementation unit, a consumer and a plain TU
  (`<stem>.o`), a skipped `#error`, the header-unit and missing-input
  failures (stderr, empty document, exit 1, no dependency file), `-o`,
  the default make format, the missing `--` and bad `-format` messages,
  through each scanner name; `kiln_driver::scan_deps` unit tests cover
  the names, option parsing and JSON quoting. `xtask/src/dist.rs`
  checks the links in the install layout and scans a unit with the
  installed `clang-scan-deps-22` in its smoke test.
- Compilation databases and the full format (WP-1148, §11.9):
  `crates/kiln_driver/tests/scan_deps.rs` `compilation_database_p1689`
  (per-entry `directory`, `arguments` over `command`, `output`, rule
  order, an import naming another entry's source; the empty database),
  `compilation_database_make` (database order, a failing entry beside
  good ones, clang 19's header under `clang-scan-deps-19`),
  `compilation_database_errors` (clang's messages for an unreadable,
  malformed or ill-shaped database and for both `--` and a database),
  `experimental_full_shapes` (the 22 and 19 shapes) and
  `differential_against_clang_scan_deps`: one module graph across
  directories through kiln and the real clang-scan-deps 19 and 22
  (where installed), P1689, make and full compared after the documented
  deviations; `kiln_driver::scan_deps_cdb` unit tests cover the database
  parser and shell splitting.
- CMake (WP-982): `scripts/oss/selftest.sh` `cmake_modules` builds
  `scripts/oss/fixtures/modules` (§11.9). WP-1148: the OSS harness rows
  `cmake_modules` (that fixture, `import std` under libc++) and
  `fmt_module` ({fmt} 12.1.0 with `FMT_MODULE=ON` and an importer) build
  with Ninja through kiln-scan-deps against a clang 19 control
  (docs/status/oss/{cmake_modules,fmt_module}.md);
  `module.global.frag/gmf-floatn-limits.cpp` reduces the `fmt_module`
  libstdc++ failure, fixed by WP-1156 (§6).
- Kind 2 (WP-985, §11.11): `crates/kiln_sema/src/bmi_ast.rs` unit
  tests (the section's round trip, no bytes without a carried entry,
  trailing bytes and an out-of-range path index rejected, and a fuzz
  test: every truncation rejected, then five flips of every byte, four
  `u32` values (large, zero) written at every offset and 4000
  deterministic random multi-byte mutations, each decoded without a
  panic); `crates/kiln_pp/src/bmi.rs` `kind2_*` (the framing round trip,
  every truncation and byte flip of a kind-2 file, an empty section list,
  tag 0, an unknown tag, a repeated tag, sections after a kind-1 body, an
  unknown kind);
  `crates/kiln_driver/tests/modules_bmi.rs` `kind2_carries_constant_results`
  (the `-v` notes, the kind byte, determinism, the importer's constexpr
  report showing no evaluation of the unit under kind 2 and its full
  re-evaluation under kind 1, linked programs and `-c m.pcm` under both
  kinds), `kind2_falls_back_to_kind1` (the fallback reason and the forced
  kind) and `kind2_damaged_files_are_diagnosed` (truncated and flipped
  kind-2 files are fatal errors, and 24 damaged sections behind a valid
  checksum give a diagnostic or a fallback evaluation, never a panic),
  `kind2_carries_pointer_and_reflection_values` (WP-1047: the importer
  of `module.interface/Inputs/cv.cppm` and `cr.cppm` re-evaluates none of
  their constant evaluations under kind 2 but the failed trial
  evaluations, and its IR is the same under both kinds; WP-1160 adds
  `cl.cppm` and `cx.cppm`, the `-v` reason beside a kind-2 count, and
  16 damaged sections of each behind a valid checksum);
  `crates/kiln_sema/src/bmi_ast.rs` `wire_*` and `fuzz_wire_values`
  (every value of tags 5-10, the version-4 pointer bases and reflection
  forms, and a key holding pointer and reflection arguments round-trip;
  their truncations, flips, out-of-range paths, flags and overlong
  varints are rejected without a panic); the `-run` tests
  `module.interface/carried-pointers-run.cpp` and
  `carried-reflections-run.cpp` (address and specialization identity
  across the two units, `&X<&g>::x`, `&Wrap<^^S>::x`, template parameter
  objects), `carried-literals-run.cpp` (string literals, temporaries and
  labels, WP-1160) and `carried-reflections-more-run.cpp` (alias template
  specializations, data member specifications and annotations, WP-1160);
  and every `module:` test under `cargo xtask test --bmi-kind 1` and
  `--bmi-kind 2` (spec/harness.md "Module-file kinds"), both in `ci`.
