# WP-5663 step 1: `Ast::reflected_entity`

Source and binary: main 301d44dbb, x86_64. [run] = copied from output of that binary; [reading] = read in the source, not run; [estimate]. "GCC" is g++ 16.1. No product code was written and nothing was built, so every statement about what a library call returns is a reading.

## 1. Result

The ruled shape works for every kind except two, which need a variant each:

- **`Object` has no place.** `Reflectee::Object(c)` holds a pointer constant of type `T*`. As `Value(c)` it equals the answer for `reflect_constant(&v)`; as `Entity { v }` it equals the answer for `^^v`. All three are different reflections, and the first two give different specializations [run]:
  ```
  inline int v = 0;
  static_assert(std::meta::reflect_object(v) != std::meta::reflect_constant(&v));   // accepted, kiln and GCC
  static_assert(std::meta::reflect_object(v) != ^^v);                               // accepted, kiln and GCC
  o1 'Gen<std::meta::reflect_object(v)>':'Gen<^^(object of type int)>'
  o2 'Gen<std::meta::reflect_constant(&v)>':'Gen<^^(value of type int *)>'
  ```
  Built at `kiln_sema/src/meta/query/entity.rs:276-318` and `meta/value.rs:314-342`.
- **`Annotation(ordinal)` with an owner does not say where the annotation sits.** An annotation on a base specifier has the class as its `decl` and is kept in a second list, `of_base(class, i)` (`kiln_ast/src/annot.rs`), so ordinal 0 of the class and ordinal 0 of its base 0 would be the same answer. A parameter annotation's `decl` is one declaration's `ParmVar`.

**Three cases where `entity == entity_key(row.entity)` is not enough**, all in the spec text of section 5:

1. `&O::ua` for an anonymous-union member: the row's entity is the `IndirectField`, the reflection holds the `Field` (decision 6).
2. A class or alias template-id: the row names the template (decisions 1 and 3).
3. A parameter: each declaration has its own `ParmVar` (decision 2).

## 2. The eight decisions

**1. Types: a helper, `type_entity(QualType) -> Option<TypeEntity>`.** A second field would make `Type` answer two questions, and the helper also serves type arguments that are not reflections.

| type | `entity` | `template` | row of the written name [run] |
|---|---|---|---|
| class, enum, also unnamed | its declaration | None | `type 'N' -> Y<int>::N` |
| alias `A`, `IT`, `CS` | the alias, never its target | None | `type 'A' -> A` |
| alias specialization `AT<int>` | the alias template (the specialization has no declaration) | the same template | `template 'AT' -> AT` |
| `CT<int>`, `CT<char>` (explicit) | the specialization | the primary template | `template 'CT' -> CT` |
| `const S` | the class `S`; the qualifier stays readable in the type | as for `S` | `type 'S' -> S` |
| `int`, `S *`, `S &`, arrays, function types | none | none | |

   So a type name's row compares with `template.unwrap_or(entity)`. Source [reading]: `TypeView::Typedef { decl }` and `TemplateSpecialization { name, alias: true }` (`types/context.rs:156, 190`) must be tested before `as_record`/`as_enum` (`:1401, :1433`), which look through aliases.
   Not new, but a client must know it: `reflection_type` (`reflect.rs:478`) drops an alias under a qualifier of its own. `^^const TS` prints `Gen<^^const S>` and `^^const IT` prints `Gen<^^const int>` [run], while the row names `TS` and `IT`.

**2. `Param(i)` gives no `DeclId`.** There is no single one: every declaration has its own `ParmVar`s with no link between them. `FnParam` holds the first declaration of the function and a position (`meta/member.rs`, `parameters_of`); a row holds the parameter visible at the use, normally the definition's [run]: `void fp(int p); void fp(int q) { (void)q; }` gives `expr 'q' -> q@7:43`. To compare, go from the row to the part: `decls.param(p)?.index == i` and `entity_key(decls.get(p).ctx()) == owner`. The context is the function (`decl.rs`, `set_param_owner`). In an instance, `index` counts expanded pack elements (`templ/subst/decls.rs:782-789`), while a row in a template body names the pattern's parameter; the two are not comparable by index after a pack.
   `variable_of(...)` and `^^a` inside a function are different: they are `Entity { the ParmVar }` and compare with the rows of that body directly.

**3. `template`** is `spec_info(d).template` (`templates.rs:1311`), for functions and variables:

| reflectee | `entity` | `template` | row [run] |
|---|---|---|---|
| `^^ft<int>`, `^^vt<int>`, explicit `^^ft<char>` | the specialization | the template | `'ft' -> ft<char>@7:17 found=ft@6:24` |
| `^^vt<int*>` through a partial specialization | the specialization | the primary template | `'vt' -> vt@10:23 found=vt@8:23` |
| `^^ft`, `^^CT`, `^^AT`, a concept | the template | None | |
| `^^CT<int>::f`, `::m`, `::s` | the instance's member | None | `'f' -> CT<int>::f` |
| `^^CT<int>::mt<int>` | the member specialization | `CT<int>::mt` | `'mt' -> CT<int>::mt<int> found=CT<int>::mt` |

   `entity` compares with `row.entity`, `template` with `row.found`. The pattern member is one more public call, `member_spec_info(d).instantiated_from`. A partial specialization itself cannot be a reflectee: `^^` cannot name it, and `members_of` skips it (a namespace with three templates, two partial and two explicit specializations has 3 members, kiln and GCC [run]).

**4. Readable content [reading].** `Value(c)` and `Object(c)`: `ast.consts.get(c)`.
   - `Scalar`: integer (type, signedness, bits), bool, float (kind, bits), null (type, kind), pointer (type, base, offset, past-the-end, designated subobject), member pointer (member, path), reflection (id, alignment: recursive). `Aggregate`: a byte image with relocations.
   - A pointer base is a declaration, function, temporary, string literal, another constant, type-info, label or absolute address. The declaration ones go through `entity_key`; for a temporary or a label the client should refuse.
   - A class constant's object is a template parameter object: `templates.param_object_value(d)` gives its constant.

   `MemberSpec(m)`: `ast.reflections.dms(m)` gives `DmsDesc { ty, name, alignment, bit_width, nua, annotations }`, all public; `name: None` is an unnamed bit-field; annotations are reflections. `None` is the refusal: the content is not known, and the `DmsId` is a per-parse counter that must not be written.
   **The `-fsyntax-only` sentence is out of date.** `kiln_parse/src/lib.rs:905-924` copies the evaluator's table into every finished `ParsedTu`; there is no early return before it, so a unit with errors gets it too. A restored PCH and an importer intern into the same evaluator table (`kiln_oven/src/snap.rs`, `bmi_ast/value.rs:384-430`) and end in the same copy. `kiln_parse/tests/unit_queries.rs` (about :4500) already relies on it. The table is empty only DURING a parse, or after a caller replaces it. Not observed directly: no driver flag prints it.

**5. Odd cases.**

| case | answer |
|---|---|
| object without a declaration (array constant, string) | `Object(c)`; its base is a constant, not a declaration |
| annotation in no list (an explicit specialization cleared it) | `Annotation { ordinal: None }`: a refusal, not a guess |
| annotation on a base specifier or parameter | `Annotation { on: Base(i) }` / `{ on: Param(i) }` |
| one attribute on two declarators (`[[=5]] int sa, sb`) | one annotation (`==` holds, kiln and GCC [run]), owned by the first declarator |
| `^^::` | `Entity { the translation unit }`; no row |
| namespace alias | `Entity { the alias }`, not the namespace |
| using-declared function, variable, template, class | not a reflectee: kiln rejects `^^f` after `using n::f` [run]. GCC accepts the function form and rejects the variable, template and class forms |
| unnamed class or enum | `Type`, with `type_entity` = its declaration; no row |
| implicit member, constructor from `members_of` | `Entity { its declaration }`; no row of that name |
| result of `substitute` | the same answer as the written `^^vt<int>`: `Entity` or `Type`; no row |
| `type_of`, `dealias` | `Type` of the target, `Gen<^^n::S>` for an alias `n::A` [run] |

**6. The accessor returns `entity_key(d)`.** The table stores `first`. They differ when a friend in a class template declared the entity first, and a row may hold a third id [run]:
   ```
   template<class T> struct X { friend void ff(int); };      // #d24, the entity key
   void ff(int); void ff(int);                               // #d35 (first), #d37
   void ctl() { ff(1); }                                     // the row's entity is #d37
   ```
   The row side needs one step more: `&O::ua` has `DeclRefExpr IndirectField #d21`, `o.ua` has `MemberExpr .ua #d18` [run], and `^^O::ua` keys the `Field` (`reflect_operand.rs:491`). `indirect_field_leaf(d)` (`ast.rs:1155`) closes it.

**7. Cost and formats.** One table read, a `match`, and hash lookups; no allocation. Annotations are the exception to O(1): the ordinal is found by walking the owner's declarations, bases or parameters, linear in their number and without allocation. It is a query over tables that PCH and image already carry, so no field is added and neither format steps; the `format_record` test proves it. Nothing runs unless it is called.

**8. Test plan** is in section 6.

## 3. Signatures

`crates/kiln_ast/src/reflect.rs`, `impl Ast`. The two additions to the ruled shape are marked (+).

```rust
/// What a reflection designates, for a client that compares or writes it
/// (spec/ast.md §18.12.11). Every declaration is an entity key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReflectedEntity {
    /// A declaration, namespace, namespace alias, template or concept.
    Entity {
        /// The entity: for `^^ft<int>` the specialization, for a namespace
        /// alias the alias.
        entity: DeclId,
        /// The primary template when `entity` is a function or variable
        /// template specialization.
        template: Option<DeclId>,
    },
    /// Any type, a top-level alias kept ([`Ast::reflection_type`]).
    /// [`Ast::type_entity`] gives the class, enumeration or alias it names.
    Type(QualType),
    /// Something `owner` has that is no declaration of its own.
    Part { owner: DeclId, part: ReflectedPart },
    /// A value (`Ast::consts`).
    Value(ConstValueId),
    /// (+) An object: the pointer constant that designates it. Not the
    /// reflection of that pointer's value, nor of the variable.
    Object(ConstValueId),
    /// A data member description ([`ReflectionTable::dms`], `None` until
    /// the parse has finished: refuse then, the id is no identity).
    MemberSpec(DmsId),
    /// The null reflection, or an id the table did not hand out.
    Null,
}
/// A part of a [`ReflectedEntity::Part`]'s owner.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReflectedPart {
    /// The direct base-specifier at this position of the class.
    Base(u32),
    /// The parameter at this position of the function.
    Param(u32),
    /// An annotation, by its position among those at the same place over
    /// all declarations of the owner, first to latest. `None`: it is in no
    /// list any more, and has no identity.
    Annotation { on: AnnotatedPlace, ordinal: Option<u32> },
}
/// (+) Where on the owner an annotation is written.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AnnotatedPlace { Entity, Base(u32), Param(u32) }
/// The declaration a type names ([`Ast::type_entity`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TypeEntity {
    /// The class, enumeration, class template specialization or alias;
    /// for an alias template specialization the alias template.
    pub entity: DeclId,
    /// The template when the type is a specialization.
    pub template: Option<DeclId>,
}
/// What reflection `id` designates. No allocation; constant time except
/// for an annotation, which is searched for among its owner's.
pub fn reflected_entity(&self, id: ReflectionId) -> ReflectedEntity;
/// The declaration type `q` names, an alias as the alias and qualifiers
/// ignored. `None` for a builtin, compound or dependent type.
pub fn type_entity(&self, q: QualType) -> Option<TypeEntity>;
```

## 4. Corrected sentence, spec/ast.md:2976-2981

> ..., failing closed (`ReferentUnmapped`) only for base-specifier or unattached `Annotation` handles and for a `DataMemberSpec` whose description is not in `ReflectionTable::dms`. Every finished parse has them all, `-fsyntax-only`, units with errors, restored PCHs and importers included; the table is empty only while a parse runs, or when a caller replaced it.

The same correction is due in `exact_map_equiv.rs:2748` and `:2835`, `reflect.rs` (three doc comments that say codegen fills the table) and `spec/driver.md:2798`.

## 5. Spec section: §18.12.11 "The entity of a reflection value" (pointer from spec/reflection.md §2.3)

> `Ast::reflected_entity(id)` gives what a reflection value designates, as identities a client can compare with a row (§18.2). It reads finished tables, records nothing and has no format of its own.
>
> Every `DeclId` in the answer is an entity key (§4.4). Bring the row's side to the same form: `k(d) = entity_key(indirect_field_leaf(d).unwrap_or(d))`. Then:
> - `Entity`: `entity == k(row.entity)`, and for a specialization `template == k(row.found)`.
> - `Type(q)`: with `t = type_entity(q)`, `t.template.unwrap_or(t.entity) == k(row.entity)`. The arguments and qualifiers are in `q`. An alias answers the alias; one under a qualifier of its own is not kept (`^^const I` is `^^const int`).
> - `Part`: a row never names a part. A row whose entity is a parameter `p` names `Param(i)` of `f` when `param(p).index == i` and `entity_key(ctx(p)) == f`, for a function that is not an instance.
> - `Object(c)` is neither `Value(c)` nor the variable `c` points to.
>
> A row in a template's pattern names the pattern's entities, an argument of an instance the instance's. The entity key is for identity only: linkage, attachment and other properties are those of the redeclaration chain (`first`). Entities nobody wrote (`^^::`, unnamed types, implicit members, results of `substitute`) have an answer and no row.
>
> Refusals: `MemberSpec(m)` with `dms(m) == None`, and `Annotation` with ordinal `None`. No `ReflectionId`, `DmsId`, `ConstValueId` or `DeclId` is stable across parses.

## 6. Tests

New file `crates/kiln_driver/tests/reflected_entity.rs`, target pinned to x86_64, one source used as text, restored PCH and module importer. "Rows" = needs WP-5560's rows; "now" = can be written before.

| test | when |
|---|---|
| `types_match_their_rows`: class, enum, alias, class and alias specialization, `const S`; compound types give no entity | now |
| `declarations_match_their_rows`: function, variable, field, static member, enumerator, member function, binding | rows |
| `templates_and_specializations_match`: each template kind, concept, `ft<int>`, `vt<int*>`, explicit, `CT<int>::mt<int>` | rows |
| `namespaces_and_aliases_match`; `^^::` has an answer and no row | rows |
| `anonymous_union_member_matches_through_its_leaf` | rows |
| `first_declaration_trap`: the program of decision 6; asserts the three ids differ before it compares | now (control row `ff(1)`) |
| `parameters`: two overloads' parameters distinct; definition with other names; pack; `variable_of` | now |
| `annotations`: two redeclarations, class against its base, parameter, shared attribute: all answers distinct | now |
| `values_objects_and_variable_are_three` | now |
| `member_spec_content`: finished parse, a unit with an error, restored PCH, importer; emptied table gives `None` | now |
| `unwritten_entities`: `substitute`, `members_of`, `type_of`, `dealias`, implicit member, unnamed class | now |
| `look_alikes`: `^^ft` / `^^ft<int>`, alias / target, `^^CT` / `^^CT<int>` | now |
| `info_variables`: `constexpr info` at namespace, class and block scope | now |
| `distinct_reflections_have_distinct_answers`: every id of the source's table, pairwise | now |
| `move_maps_one_to_one`: below | now |
| `every_kind_from_a_restored_pch`, `every_kind_in_an_importer`: the row comparisons again | rows |

**The move test.** Two parses of `Gen<^^legacy::T> a; Gen<^^other::T> b;`, with `legacy` moved into `now` in the second. For `a` and `b` in both parses: argument to reflection to `type_entity`, and check that it equals the key of the row for `T`. Then map old to new by qualified name with the move applied, and require: `a` maps to `a`, `b` to `b`, neither to the other. `other::T` makes it non-vacuous: a comparison by last name would accept a swap. The two sources compile and print `Gen<^^legacy::T>` / `Gen<^^other::T>` and `Gen<^^now::legacy::T>` / `Gen<^^other::T>` [run, GCC accepts both].

**Gates:** `kiln_driver --lib` (`format_record`), `written_refs_carry`, `pch_snapshot`, `reflection_mangling`, `kiln_parse --test unit_queries`, `xtask` tests, `ci --step lints`. No conformance file or dump changes, so no census or keys-sweep line should move. aarch64 is covered by CI only.

**Size [estimate]:** about a quarter of a day of agent work: under an hour to write the code, tests and spec, the rest builds and gates, whose duration was not measured. Review rounds and the wait for WP-5560 are not included. This replaces the 2-3 days given earlier.

## 7. Open questions

1. **Add `Object(ConstValueId)`?** Recommended: yes. The alternative is a documented collision with `Value`.
2. **`Annotation { on, ordinal }` instead of `Annotation(ordinal)`?** Recommended: yes, with `None` as the refusal.
3. **Correct the `-fsyntax-only` sentence here or separately?** Recommended: here; it is text only and this spec section depends on it.
4. **Should WP-5560 keep the `IndirectField` as the row entity of `^^O::ua`?** Recommended: yes. Its rule is "the same row as `&O::ua`", and the one-step unwrapping covers both.
5. **Side finding, separate package:** a false warning. With `constexpr info d = data_member_spec(^^int, {.name = "a"})` and `template<info R> struct Gen { static int s; };`, a use of `Gen<d>::s` warns "has internal linkage but is not defined [-Wundefined-internal]"; `Gen<^^int>::s` does not [run]. GCC accepts the program without a warning. The reading: linkage is asked during the parse, when the table is empty, and `linkage.rs:1489` then answers internal. Recommended: a small package of its own.

## 8. Not run

The accessor and every library call; the content of `ReflectionTable::dms` under `-fsyntax-only`; an importer or PCH form of these probes, except that a data-member spec from a PCH gives the same symbol as from text (`_ZN3GenILDmdsi_1a_8__EE1sE`); a cleared annotation list; any arm host.
