# WP-5560 addendum: what the record of a reflection value carries

Compiler: kiln built from main 301d44dbb, x86_64. Reference: GCC 16.1 (clang has no `^^`). Report only, no code.
Flags: `-std=c++26 -freflection -fsyntax-only`, plus `-fkiln-dump-written-refs -fkiln-written-ref-keys` (rows, keys) or `-fdump-ast=ids`; symbols from `-S`.
**[run]** = copied from output. **[read]** = read in the source, not executed: this holds for every statement about a library accessor. **[estimate]** = my judgement.
Programs V1-V8 are in section 7. Both compilers accept V1-V7 (one kiln flag combination fails on V5, section 8); V8 was run with kiln only.

## 1. Answers

1. **Argument list.** The entity itself is recorded, not only a printed form. `Scalar::Reflection { id }` leads to a `Reflectee` that holds a `DeclId`, or a type or template that leads to one. A data-member spec and a plain value name no entity. The *dumps* are poorer than the record: `-fdump-ast=ids` prints no id for the entity.
2. **Keys.** The recorded key holds ids of this AST. Its dump text holds the entity's qualified name, so it changes when the namespace is moved or renamed; so does the mangled name. Cross-parse key bytes exist for *declarations* and can apply a rename, but there is no such call for a reflection itself.
3. **`constexpr info` variables.** The value is the same `Scalar::Reflection`, printed as `value=^^legacy::T`, in the same form at every scope.
4. **Metafunction results.** No difference from 1: `substitute`, `members_of`, `type_of`, `dealias` give the same identity as the direct `^^`. Entities that nobody wrote have a `DeclId` but no row to compare with.
5. **Across images.** A restored PCH and an importer gave the same answers in every probe. `same_const_value` covers all kinds, with three gaps where it fails closed.
6. **Verdict: no.** No single public accessor does this for every kind. Within one parse the data is all there and a client can write a `match` over 12 kinds. Missing: that function (2-3 days) and a cross-parse key for a reflection (3-4 days). No format step expected. Section 6.

## 2. Question 1: the argument, per kind

Path **[read]**: `Ast::spec_info(d)` (kiln_ast `templates.rs:1311`) -> `SpecInfo::args` -> `types.args(list)` (`types/args.rs:255`) -> `TemplateArg::view()` (`args.rs:113`) = `ArgView::Value { value, .. }` -> `consts.scalar(value)` (`consts/mod.rs:523`) = `Scalar::Reflection { id, .. }` -> `ast.reflections.get(id)` = `Reflectee` (`reflect.rs`). All public. Two reflections are equal exactly when their ids are.

A row's `entity` is the declaration the name denotes; a `Reflectee` holds the entity's *first* declaration. **Compare `ast.entity_key(a) == ast.entity_key(b)`** (`ast.rs:2184`), not raw ids. Kinds and "comparable" are [read]; the printed type is [run] (V1, `-fdump-ast=ids`).

| operand | `Reflectee` | comparable with a row's entity? | printed type |
|---|---|---|---|
| class, enum `^^legacy::T` | `Type(q)` | yes: `types.as_record(q)` / `as_enum(q)` | `Gen<^^legacy::T>` |
| `^^const legacy::T` | `Type(q)` | yes, for `T`; the `const` is in `q` | `Gen<^^const legacy::T>` |
| specialization `^^legacy::Tmpl<legacy::T>` | `Type(q)` | `as_record` gives the *specialization*; the row `Tmpl` names the *template*: take `spec_info(d).template` | `Gen<^^legacy::Tmpl<legacy::T>>` |
| alias `^^legacy::A` | `Type(q)`, alias kept | yes, for the alias: `types.view(q)` = `Typedef { decl }`; `as_record` gives `T` | `Gen<^^legacy::A>` |
| alias specialization `^^legacy::Ptr<legacy::T>` | `Type(q)`, alias kept | yes, for the alias template: `TemplateSpecialization { name, alias: true }` + `types.template_decl(name)` | `Gen<^^legacy::Ptr<legacy::T>>` |
| `^^int`, `^^T*` | `Type(q)` | no single entity; walk the type | not in V1 |
| function, variable, member, enumerator | `Decl(d)` | yes. For `^^ft<int>`, `d` is the specialization, as in a control row's entity | `Gen<^^legacy::on_open>` |
| namespace, `^^::` | `Namespace(d)` | yes (`^^::` is the unit itself; no name, no row) | `Gen<^^legacy::inner>`, `Gen<^^::>` |
| namespace alias | `NamespaceAlias(d)` | yes, for the alias, not its target | `Gen<^^al>` |
| template, concept | `Template(n)` | yes: `types.template_decl(n)` (`types/names.rs:319`) | `Gen<^^legacy::Tmpl>` |
| object | `Object(c)` | yes for a variable: `c` is a pointer with `base = PtrBase::Decl(d)`; an object without a declaration has none | `Gen<^^(object of type int)>` |
| value | `Value(c)` | none for `42`; a pointer or an `info` inside the value names one | `Gen<^^(value of type int)>` |
| base specifier | `BaseSpec(d, i)` | the *derived* class + index; the base class is one step further | `Gen<^^(base #0 of legacy::D)>` |
| function parameter | `FnParam(d, i)` | the *function* + index, not the parameter's own `DeclId` that a row for its name has | `Gen<^^(parameter #0 of legacy::T::mf)>` |
| annotation | `Annotation(a)` | owner only: `annots.get(a).decl`, the declaration it was written on | `Gen<^^(annotation #1)>` |
| data-member spec | `DataMemberSpec(m)` | none; its content: `reflections.dms(m)` (type, name, ...) | `Gen<^^(data member spec #1)>` |
| null `info{}` | `Null` | none | `Gen<std::meta::info()>` |

**What the dumps show [run].** The argument itself prints as ``TemplateArgument value 'std::meta::info'``: no entity. The entity appears only inside printed types and in rows:
```
|-VarDecl #d36283 g_type 'Gen<...>':'Gen<^^legacy::T>' callinit
21:14-21:18  expr  'hits' -> hits<^^legacy::on_open>@11:23 found=hits@11:23 in=use@21:6 adl-ns= routes=ord(::->hits@11:23)
```
**The printed type is not an identity [run]:** `g_ft` (`^^legacy::ft`, the template) and `g_fts` (`^^legacy::ft<int>`) both print `Gen<^^legacy::ft>`, though they are different types. Do not compare text.

**`template<info R> struct Gen { ... [:R:] ... }` [run, V2].** After instantiation the body names the spliced entity by its `DeclId`, without any reflection walk. The template has `CXXSpliceExpr`; the specializations have
```
DeclRefExpr #e38 'void ()' lvalue Function #d20 'on_open' 'void ()'       from  [:R:]();
MemberExpr #e44 'int' lvalue .m #d19                                      from  t.[:R:]
6:44-6:45  expr  'z' -> legacy::inner::z@2:89 spec=nsv<^^legacy::inner>@6:22     from  [:R:]::z
```
The splice itself has only the row `'R' -> R`, and no row per specialization. For `using X = typename [:R:]` the specialization has `TypeAliasDecl #d41 referenced X 'T'`.

## 3. Question 2: keys, symbols, ids under a move or rename

**The recorded key [read]** (`SubstKey`, kiln_ast `written_refs.rs:4013`) is kind + `template: DeclId` + `args: ArgListId` + a payload: ids of this AST, no name and no bytes. Comparing it between two parses is meaningless. **The text** printed by the dump holds names. V3 has `T` and `on_open` in `legacy`; its twin has them in `dest` (alias `A` stays) **[run]**:

| argument | key text, before -> after | symbol, before -> after |
|---|---|---|
| type | `sat:hits@7:43<^^legacy::T>` -> `<^^dest::T>` | `_Z4hitsILDmtyN6legacy1TEE..` -> `..N4dest1TEE..` |
| function | `<^^legacy::on_open()>` -> `<^^dest::on_open()>` | `LDmfnN6legacy7on_openEvE` -> `LDmfnN4dest7on_openEvE` |
| `^^Box<legacy::T>` | `<^^Box<legacy::T>>` -> `<^^Box<dest::T>>` | `LDmty3BoxIN6legacy1TEEE` -> `LDmty3BoxIN4dest1TEEE` |
| alias, not moved | `<^^legacy::A>`, **unchanged** | **changes**: `LDmta6legacy1A_NS0_1TEE` -> `LDmta6legacy1A_N4dest1TEE` (it also holds the underlying type) |

- A pure rename of the namespace (`legacy` -> `newer1`; members, aliases, templates, enumerators, `ft<int>`): the two dumps are equal after replacing the name in the text **[run]**. The key text also holds the *template's* own line and column (`@7:43`), so any edit above it changes the text too.
- **Annotations and data-member specs have unstable key text [run, V4]:** it is a counter of this unit. Removing an unrelated annotation turned `<^^(annotation #2)>` into `#1`; one earlier unrelated `data_member_spec` turned `<^^(data member spec #1)>` into `#2`. A rename does not change them: the text names no entity. The symbol of a data-member spec is by content (`LDmdsN6legacy1TE_1x___E`) and stable; the annotation's is a counter (`LDman0_E` -> `LDman_E`).
- The other V4 kinds hold the owner's name, in key and symbol: `<^^(base #0 of legacy::D)>`, `<^^(parameter #0 of legacy::T::mf)>`, `<^^(object of type int = &legacy::var)>`; `<^^(value of type int = 42)>` holds none.
- **`-fdump-ast=ids` [run]:** V3 and its twin, and the rename pair, have the same specialization ids; only the printed names differ. That is because the edits add no declaration: a `DeclId` is an index into one parse and no cross-parse identity.
- GCC 16.1 emits the same symbols as kiln for V3, V4 and V7, except the annotation's (section 8) **[run]**.

**Cross-parse bytes [read].** `decl_identity_key(ast, sm, d, rename)` (kiln_sema, also exported by kiln_driver) takes a `DeclId` and an optional namespace rename; `written_ref_keys` gives these keys per row. For the declaration `Gen<^^legacy::T>` the reflection is encoded *by entity* and the rename reaches it, so two parses across a rename are comparable; `DeclIdentityMove` does the same for a selective move. Limits for a reflection inside an argument:
- no key when it is an **annotation** or a **data-member spec**;
- no key when it is a declaration with **internal linkage** (outside C linkage), such as `^^cv` of a namespace-scope non-inline `constexpr int cv`, though `cv` itself has a key;
- the reason given is only the general `Unsupported`.

**Not run:** the bytes themselves. No flag prints them, so your question about bytes is answered by the key text (run) and by reading the encoder.

## 4. Questions 3 and 4: variables and metafunction results

**Variables.** The record **[read]** is `decls.var(d).eval.state()` = `VarEvalState::Value(c)`; then `consts.scalar(c)` as in section 2. The initializer is a `CXXReflectExpr`; `Ast::reflect_operand(e)` (`reflect.rs:511`) gives its `Reflectee` directly. Printed **[run, V6]**:
```
|-VarDecl #d36136 v_type 'const info':'const std::meta::info' constexpr cinit value=^^legacy::T
| `-VarDecl #d36149 sm 'const info':'const std::meta::info' static inline constexpr cinit value=^^legacy::T
    | `-VarDecl #d36164 loc 'const info':'const std::meta::info' constexpr cinit value=^^legacy::T
|-VarDecl #d36162 arr 'const info[2]' constexpr cinit value={^^legacy::T, ^^legacy::on_open}
```
- The alias stays an alias (`value=^^legacy::A`). A static member of a class template has no value in the pattern (`type dependent 'U'`) and has one in the specialization. A static local and a variable template specialization print the same form.
- The printed form loses content: `reflect_constant(42)` prints `^^(value of type int)`, `reflect_object(legacy::var)` prints `^^(object of type int)`. No entity id is printed, even with `=ids`. In an array or a class, the reflections are elements of the aggregate's image, so a client walks the image **[read]**.

**Metafunction results [run, V7].** All `static_assert`s hold in both compilers, and the keys are those of the direct operand:

| argument | key text | row to compare with |
|---|---|---|
| `substitute(^^legacy::Tmpl, {^^int})` | `<^^legacy::Tmpl<int>>` | only if somebody wrote `Tmpl<int>`; the template is always reachable |
| `substitute(^^legacy::ft, {^^int})` | `<^^legacy::ft<int>(type-parameter-0-0) -> void template<type-parameter-0-0>>` | as above |
| `members_of(^^legacy::S, uc)[0]` | `<^^legacy::S::a>` | yes, if `a` is written |
| `members_of(^^legacy::S, uc)[1]`, the implicit constructor | `<^^legacy::S::S()>` | **no written name**; `Decl(d)` with a real `DeclId`, owner `S` |
| `type_of(^^legacy::av)`, `dealias(^^legacy::A)` | `<^^legacy::S>`, one shared specialization | the class; **the alias is gone**, although `av` is declared as `A` |
| `members_of(^^Made, uc)[0]` after `define_aggregate` | `<^^Made::x>` | a real field with a `DeclId`; its name was never written as a declarator |

A client that searches rows for the use of an entity therefore misses these arguments: `hits<dealias(^^legacy::A)>` uses `S` while the source only writes `A`. The argument list is the place that shows it.

## 5. Question 5: across images

**Restored PCH and importer [run].** V8 as a header (text against restored PCH) and as a module interface with an importer; and a second set, not listed: the V4 expressions and one `substitute` as `inline constexpr info` constants of the image.
- All compile, and all `static_assert`s hold: a constant from the image equals the same `^^` written in the user file, and `Gen<hv>` is the same type as the image's `Gen<^^legacy::T>`.
- PCH, V8: rows, keys, AST with ids and IR are byte-equal to text. Second set: IR equal, reflection keys and printed types equal; the AST differs only in expression ids, and the row dump lacks 172 "discarded-only" lines, all of them, which a PCH is specified not to carry.
- Importer: same key texts and operand spellings. Different: `DeclId`s (`mg` is `#d70`, `#d60` in text), the file in the template's position, and the module attachment in symbols (`_ZW1M4hitsILDmtyN6legacyS_1TEE..`).

**`same_const_value` [read]** (kiln_ast `exact_map_equiv.rs:2579`, reflections from 2752; internal to the crate, reached only through the exact map). It compares two reflections of two parses under a declaration map:
- *Covered:* null; types (qualifiers; alias against alias only; alias specializations by template, arguments and underlying type); declarations, namespaces, namespace aliases, templates; values and objects by content; base specifiers and parameters by owner + index; annotations on a declaration by ordinal, owner, type and value; data-member specs by content.
- *Fails closed* (`ReferentUnmapped`): the entity is not in the map; an annotation on a base specifier, or one without a value or without an owner's list; a data-member spec whose content is not recorded; nesting over 48.
- A different kind, alias against non-alias, or a different carried alignment is "changed", not "unmapped".
- `spec/ast.md` says data-member specs are not recorded under `-fsyntax-only`. The parser now copies them after *every* parse (kiln_parse `lib.rs:905-924`), so for a finished parse that sentence looks out of date.

## 6. Question 6: verdict and what is missing

**No single accessor.** Within one parse, every identity is reachable by public calls (section 2), but by a different route per kind, with traps: alias against its target, specialization against template, `FnParam` against the parameter's declaration, first declaration against `entity_key`. Across parses, a client can key the `DeclId` it finds; it has no call for the reflection as a whole.

**Missing, proposed shape [estimate]:**
```
// kiln_ast: O(1), no allocation; `entity` compares with entity_key(row.entity)
pub fn reflected_entity(&self, id: ReflectionId) -> ReflectedEntity;
pub enum ReflectedEntity {
    Entity { entity: DeclId, template: Option<DeclId> },   // template: of a class, function, variable or alias specialization
    Part { owner: DeclId, part: ReflectedPart },           // Base(i) | Param(i) | Annotation(ordinal)
    CompoundType(QualType),                                // int, T*, const T: the client walks it
    Value(ConstValueId),                                   // no single entity
    MemberSpec(DmsId),  Null,
}
// kiln_sema, beside decl_identity_key: the same encoder, entered at the reflection
pub fn reflection_identity_key(ast, sm, id: ReflectionId, rename) -> Result<Box<[u8]>, UnkeyableReason>;
```
| part | size [estimate] | formats |
|---|---|---|
| A. `reflected_entity`, spec, a test per kind beside its row, as text, PCH and importer | 2-3 days | none: a query over tables both images already carry |
| B. `reflection_identity_key`, including annotation (owner + ordinal), data-member spec (content), internal-linkage declarations, each refusal with its own reason; tests under rename and move | 3-4 days | none: these bytes are not stored in PCH or image. Specializations that have no key today would get one |
| C. printed forms: parameter owner with signature, `ft<int>` in types, dump ids of the reflected entity, content instead of counters | 1-2 days | none; dump goldens change |

A should come after WP-5560's rows: only then do functions, variables, members, namespaces and templates written after `^^` have a row to compare with. B does not depend on them. **Decision needed for A:** for `const T`, should the answer be `CompoundType` (as above) or the entity `T` with a flag?

## 7. Programs

```
// V1: one specialization per kind (GCC and kiln accept)
#include <meta>
using std::meta::info;  constexpr auto uc = std::meta::access_context::unchecked();
namespace legacy {
  struct T { int m; void mf(int p); };  struct D : T { };  struct [[=42]] An { };
  using A = T;  template<class U> using Ptr = U*;  template<class U> struct Tmpl { };
  template<class U> void ft(U) { }  template<class U> concept Co = true;
  void on_open() { }  inline int var = 0;  enum E { e1 };  namespace inner { }
}
namespace al = legacy::inner;
template<info R> struct Gen { };
template<info R> void hits() { }
consteval info dm() { return data_member_spec(^^legacy::T, {.name = "x"}); }
Gen<^^legacy::T> g_type;           Gen<^^legacy::A> g_alias;       Gen<^^legacy::Ptr<legacy::T>> g_aspec;
Gen<^^const legacy::T> g_ctype;    Gen<^^legacy::Tmpl<legacy::T>> g_spec;
Gen<^^legacy::on_open> g_fn;       Gen<^^legacy::var> g_var;       Gen<^^legacy::T::m> g_mem;   Gen<^^legacy::e1> g_enum;
Gen<^^legacy::inner> g_ns;         Gen<^^al> g_nsal;               Gen<^^::> g_global;
Gen<^^legacy::Tmpl> g_ct;          Gen<^^legacy::ft> g_ft;         Gen<^^legacy::ft<int>> g_fts; Gen<^^legacy::Co> g_co;
Gen<std::meta::reflect_constant(42)> g_val;                Gen<std::meta::reflect_object(legacy::var)> g_obj;
Gen<bases_of(^^legacy::D, uc)[0]> g_base;                  Gen<parameters_of(^^legacy::T::mf)[0]> g_parm;
Gen<annotations_of(^^legacy::An)[0]> g_ann;                Gen<dm()> g_dms;                     Gen<info{}> g_null;
void use() { hits<^^legacy::on_open>(); hits<^^legacy::T>(); }
// V2: splicing the parameter
using info = decltype(^^int);
namespace legacy { struct T { int m; }; void on_open() { } namespace inner { inline int z = 0; } }
template<info R> struct Gen { using X = typename [:R:]; X x; };
template<info R> void call() { [:R:](); }
template<info R> int rd(legacy::T t) { return t.[:R:]; }
template<info R> int nsv() { return [:R:]::z; }
Gen<^^legacy::T> g;
int use() { call<^^legacy::on_open>(); return rd<^^legacy::T::m>({1}) + nsv<^^legacy::inner>(); }
// V3: the twin has `namespace legacy { }`, then T and on_open in `namespace dest`, and `^^dest::` in the first two calls
using info = decltype(^^int);
namespace dest { }
namespace legacy { struct T { int m; };
  void on_open(); }
namespace legacy { using namespace dest; using A = T; }
template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
template<class U> struct Box { }; 
void use() { hits<^^legacy::T>(); hits<^^legacy::on_open>(); hits<^^legacy::A>(); hits<^^Box<legacy::T>>(); }
// V4: twins: [[=9]] removed and `constexpr info early = other();` added; or legacy renamed to newer1
#include <meta>
using std::meta::info;  constexpr auto uc = std::meta::access_context::unchecked();
namespace legacy {
  struct [[=9]] Other { };
  struct T { int m; void mf(int p); };  struct D : T { };  struct [[=42]] An { };  inline int var = 0;
}
consteval info other() { return data_member_spec(^^char, {.name = "o"}); }
template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
void use() {
  hits<bases_of(^^legacy::D, uc)[0]>();  hits<parameters_of(^^legacy::T::mf)[0]>();
  hits<annotations_of(^^legacy::An)[0]>();  hits<data_member_spec(^^legacy::T, {.name = "x"})>();
  hits<std::meta::reflect_constant(42)>();  hits<std::meta::reflect_object(legacy::var)>();
}
// V5: valid, rejected by kiln when keys are recorded AND dumped (section 8)
#include <meta>
using std::meta::info;
namespace legacy { struct T { void mf(int p); void mf(long p); }; }
consteval info fpi(int i) { return parameters_of(members_of(^^legacy::T, std::meta::access_context::unchecked())[i])[0]; }
template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
void use() { hits<fpi(0)>(); hits<fpi(1)>(); }
// V6
#include <meta>
using std::meta::info;
namespace legacy { struct T { int m; };  using A = T;  void on_open();  inline int var = 0; }
constexpr info v_type = ^^legacy::T, v_alias = ^^legacy::A, v_fn = ^^legacy::on_open, v_mem = ^^legacy::T::m;
constexpr info v_val = std::meta::reflect_constant(42), v_obj = std::meta::reflect_object(legacy::var), v_null{};
struct Holder { static constexpr info sm = ^^legacy::T; };
template<class U> struct HT { static constexpr info sm = ^^U; };   constexpr info v_ht = HT<legacy::T>::sm;
template<info R> constexpr info vt = R;                            constexpr info v_vt = vt<^^legacy::on_open>;
constexpr info arr[2] = { ^^legacy::T, ^^legacy::on_open };
void f() { constexpr info loc = ^^legacy::T;  static constexpr info sloc = ^^legacy::on_open; }
// V7
#include <meta>
using std::meta::info;  constexpr auto uc = std::meta::access_context::unchecked();
namespace legacy {
  template<class U> struct Tmpl { U u; };  template<class U> void ft(U) { }
  struct S { int a; };  using A = S;  extern A av;
}
struct Made;
consteval { define_aggregate(^^Made, {data_member_spec(^^legacy::S, {.name = "x"})}); }
template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
static_assert(substitute(^^legacy::Tmpl, {^^int}) == (^^legacy::Tmpl<int>));
static_assert(substitute(^^legacy::ft, {^^int}) == (^^legacy::ft<int>));
static_assert(members_of(^^legacy::S, uc)[0] == (^^legacy::S::a));   static_assert(members_of(^^Made, uc)[0] == (^^Made::x));
static_assert(type_of(^^legacy::av) == (^^legacy::S));               static_assert(dealias(^^legacy::A) == (^^legacy::S));
static_assert(parent_of(^^legacy::S) == (^^legacy));                 static_assert(template_of(^^legacy::Tmpl<int>) == (^^legacy::Tmpl));
void use() {
  hits<substitute(^^legacy::Tmpl, {^^int})>();  hits<substitute(^^legacy::ft, {^^int})>();
  hits<members_of(^^legacy::S, uc)[0]>();       hits<members_of(^^legacy::S, uc)[1]>();  // [1]: implicit default constructor
  hits<type_of(^^legacy::av)>();  hits<dealias(^^legacy::A)>();  hits<members_of(^^Made, uc)[0]>();
}
// V8, header (as a module interface: the same declarations, exported)
using info = decltype(^^int);
namespace legacy {
  struct T { int m; }; void on_open(); void on_open(int); using A = T;
  template<class U> struct Tm { }; template<class U> void ft(U) { } namespace inner { }
}
namespace la = legacy::inner;
template<info R> concept NotNull = R != info{};
template<info R> struct Gen { using Y = int; };
template<info R> requires NotNull<R> inline void hits() { }
inline constexpr info hv = ^^legacy::T;
inline constexpr info hf = ^^legacy::ft<int>;
inline Gen<^^legacy::T> hg;
inline void hu() { hits<^^legacy::T>(); }
// V8, user file
void use() {
  hits<^^legacy::T>(); hits<^^legacy::T::m>(); hits<^^legacy::A>(); hits<^^legacy::inner>(); hits<^^la>();
  hits<^^legacy::Tm>(); hits<^^legacy::ft<int>>(); hits<hv>(); hits<hf>();
}
Gen<^^legacy::T> mg; Gen<hv> mh;
static_assert(hv == (^^legacy::T)); static_assert(hf == (^^legacy::ft<int>));
static_assert(__is_same(decltype(hg), decltype(mg))); static_assert(__is_same(decltype(hg), decltype(mh)));
```

## 8. Wrong behaviour met [run]

1. **A valid program is rejected when keys are recorded and dumped** (V5; each flag alone exits 0, and GCC accepts): two overloads' parameters share one key text, because the dump prints a parameter's owner without its signature (cause: [read]).
   `error: kiln internal check failed (written-reference ranges): distinct substitution keys share the header 'sat:hits@6:43<^^(parameter #0 of legacy::T::mf)>'`
   The keys themselves differ, as do the symbols (`..T2mfEiE..`, `..T2mfElE..`).
2. **Printed types are not injective:** `^^legacy::ft` and `^^legacy::ft<int>` both print `Gen<^^legacy::ft>` (section 2).
3. **Annotation and data-member-spec key texts are counters** that unrelated edits change (section 3).
4. **The annotation symbol differs from GCC's** in V4: kiln `_Z4hitsILDman0_E..`, GCC `_Z4hitsILDman_E..`. In kiln the function is `internal` and in GCC's output it has no `.weak`, so nothing links by that name.

## 9. Not run

- Library accessors, `decl_identity_key` bytes, `DeclIdentityMove` and `same_const_value`: they need a program built against the libraries. All statements on them are readings, and so are the "comparable" column and the missing keys of section 3.
- Any arm host; GCC on the module form of V8; an annotation on a base specifier; an `info` inside a class-type template argument.
