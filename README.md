# Rows for the qualifier of a member access: 135 programs (WP-5661)

Each program in this directory has one access with a qualifier in a template and one instantiation of it. To see the entries and rows:

```
kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -fsyntax-only -fkiln-dump-written-refs T_object.absent.cpp
```

A row is a line of the dump with `spec=`. The contract is in `spec/ast.md` 18.9.1. In every program `D` is a class derived from `legacy::B`.

- `.absent`: `D` is used, and its class lacks the first name of the qualifier (`legacy`).
- `.same`: the qualifier is `B`, and the class finds `legacy::B` by it.
- `.other`: `E` is used, whose class has a member `legacy` of its own (`H::legacy`).
- `own_*`: `X` or `K` is declared by the template itself. `D` lacks it, `DX` has the same entity by it, `EX` another one.

In the table `routes` means that the row has its routes, `naming=C` that the name was found in class `C`, and `type` that the component is recorded as a type name. The two `B` of a destructor name `x.legacy::B::~B()` are type names.

**Before** is main at 391fc8439. **Now** is WP-5661 on top of WP-5792. A star marks the rows that WP-5661 did not have yet at f189b4d01, before it was merged with WP-5792.

kiln accepts every program. clang 22 rejects `dtor_T.absent`, `dtor_local.absent`, `dtor_member.absent`, `own_dtor_T.absent`, `own_dtor_T.same`, `own_dtor_T.other`: these are destructor names whose class lacks the first name (docs/status/deviations.md). clang 19 rejects `dtor_T.absent`, `dtor_T.other`, `dtor_local.absent`, `dtor_local.other`, `dtor_member.absent`, `dtor_member.other`, `dtor_scoped_T`, `dtor_scoped_local`, `own_dtor_T.absent`, `own_dtor_T.same`, `own_dtor_T.other`.

| Program | What it shows | Rows before | Rows now |
|---|---|---|---|
| `T_object.absent` | object of type `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `T_object.same` | object of type `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D |
| `T_object.other` | object of type `T`; the class has another entity by the name | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` |
| `T_arrow_pointer.absent` | `->` on a pointer of type `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `T_arrow_pointer.same` | `->` on a pointer of type `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D |
| `T_arrow_pointer.other` | `->` on a pointer of type `T`; the class has another entity by the name | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` |
| `T_operator_arrow.absent` | `operator->` of an object of type `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `T_operator_arrow.same` | `operator->` of an object of type `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D * |
| `T_operator_arrow.other` | `operator->` of an object of type `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `PT_operator_arrow.absent` | `operator->` of a `P<T>` that returns `T *`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `PT_operator_arrow.same` | `operator->` of a `P<T>` that returns `T *`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D * |
| `PT_operator_arrow.other` | `operator->` of a `P<T>` that returns `T *`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `T_array.absent` | `->` on an array of `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `T_array.same` | `->` on an array of `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D * |
| `T_array.other` | `->` on an array of `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `local_array.absent` | `->` on an array of a local class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `local_array.same` | `->` on an array of a local class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L * |
| `local_array.other` | `->` on an array of a local class with base `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `local_open_base.absent` | local class whose base is a member class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `local_open_base.same` | local class whose base is a member class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L |
| `local_open_base.other` | local class whose base is a member class with base `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `local_typedef.absent` | local class with a base that declares `B` as `legacy::B`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `local_typedef.same` | local class with a base that declares `B` as `legacy::B`; the class has the name for the same entity | none | `B` -> `Z::B` how=member naming=L * |
| `local_typedef.other` | local class with a base that declares `B` as `legacy::B`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `local_using.absent` | local class with a base that has `using typename T::B;`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `local_using.same` | local class with a base that has `using typename T::B;`; the class has the name for the same entity | `B` -> `legacy::B` | `B` -> `legacy::B` |
| `member_of_spec.absent` | object of type `typename A<T>::M` in another template; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `member_of_spec.same` | object of type `typename A<T>::M` in another template; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M |
| `member_of_spec.other` | object of type `typename A<T>::M` in another template; the class has another entity by the name | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` |
| `this_dep_base.absent` | `this->`, class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `this_dep_base.same` | `this->`, class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=C<D> |
| `this_dep_base.other` | `this->`, class with base `T`; the class has another entity by the name | none | `legacy` -> `legacy`; `B` -> `legacy::B` |
| `closed_local_args.absent` | local class without a dependent base, calls that depend on `T`; the class lacks the name | none | none |
| `closed_local_args.same` | local class without a dependent base, calls that depend on `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L; `B` -> `legacy::B` how=member naming=L |
| `closed_this_args.absent` | `this->`, class without a dependent base, calls that depend on `T`; the class lacks the name | none | none |
| `closed_this_args.same` | `this->`, class without a dependent base, calls that depend on `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=C<D>; `B` -> `legacy::B` how=member naming=C<D> |
| `closed_concrete_args.absent` | object of a non-dependent class, calls that depend on `T`; the class lacks the name | none | none |
| `closed_concrete_args.same` | object of a non-dependent class, calls that depend on `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D |
| `enum_first.absent` | object of type `T` whose class has a `using enum`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `enum_first.same` | object of type `T` whose class has a `using enum`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=DE |
| `this_nodep_base.absent` | `this->`, class without a dependent base; the class lacks the name | none | none |
| `this_nodep_base.same` | `this->`, class without a dependent base; the class has the name for the same entity | none | none |
| `own_object_dep_base.absent` | object of the current instantiation, class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `own_object_dep_base.same` | object of the current instantiation, class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=C<D> |
| `own_object_dep_base.other` | object of the current instantiation, class with base `T`; the class has another entity by the name | none | `legacy` -> `legacy`; `B` -> `legacy::B` |
| `member_dep_base.absent` | object of a member class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `member_dep_base.same` | object of a member class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M * |
| `member_dep_base.other` | object of a member class with base `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `member_nodep_base.absent` | object of a member class without a dependent base, explicitly specialized for `E`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `member_nodep_base.same` | object of a member class without a dependent base, explicitly specialized for `E`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M * |
| `member_nodep_base.other` | object of a member class without a dependent base, explicitly specialized for `E`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `member_incomplete.absent` | object of a member class that is defined later; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `member_incomplete.same` | object of a member class that is defined later; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M * |
| `member_incomplete.other` | object of a member class that is defined later; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `member_own_code.absent` | `this->` in a member class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `member_own_code.same` | `this->` in a member class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M |
| `member_own_code.other` | `this->` in a member class with base `T`; the class has another entity by the name | none | `legacy` -> `legacy`; `B` -> `legacy::B` |
| `data_member.absent` | data member of a member class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `data_member.same` | data member of a member class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M |
| `data_member.other` | data member of a member class with base `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `local_dep_base.absent` | object of a local class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `local_dep_base.same` | object of a local class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L |
| `local_dep_base.other` | object of a local class with base `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `local_nodep_base.absent` | object of a local class without a dependent base; the class lacks the name | none | none |
| `local_nodep_base.same` | object of a local class without a dependent base; the class has the name for the same entity | none | none |
| `local_own_code.absent` | `this->` in a local class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `local_own_code.same` | `this->` in a local class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L |
| `local_own_code.other` | `this->` in a local class with base `T`; the class has another entity by the name | none | `legacy` -> `legacy`; `B` -> `legacy::B` |
| `local_in_lambda.absent` | object of a local class, access in a generic lambda; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `local_in_lambda.same` | object of a local class, access in a generic lambda; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L |
| `local_in_lambda.other` | object of a local class, access in a generic lambda; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `generic_lambda.absent` | `auto` parameter of a generic lambda; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `generic_lambda.same` | `auto` parameter of a generic lambda; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D |
| `generic_lambda.other` | `auto` parameter of a generic lambda; the class has another entity by the name | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` |
| `friend_dep_base.absent` | friend function, object of the class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `friend_dep_base.same` | friend function, object of the class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D> |
| `friend_dep_base.other` | friend function, object of the class with base `T`; the class has another entity by the name | none | `legacy` -> `legacy`; `B` -> `legacy::B` |
| `friend_nodep_base.absent` | friend function, object of the class without a dependent base; the class lacks the name | none | none |
| `friend_nodep_base.same` | friend function, object of the class without a dependent base; the class has the name for the same entity | none | none |
| `friend_member_dep.absent` | friend function, object of a member class with base `T`; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `friend_member_dep.same` | friend function, object of a member class with base `T`; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M |
| `friend_member_dep.other` | friend function, object of a member class with base `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `declarator_scope.absent` | trailing return type of an out-of-line member of a member class; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `declarator_scope.same` | trailing return type of an out-of-line member of a member class; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=A<D>::M |
| `declarator_scope.other` | trailing return type of an out-of-line member of a member class; the class has another entity by the name | none | `legacy` -> `legacy`; `B` -> `legacy::B` |
| `template_arguments_T.absent` | object of type `T`, member template with explicit arguments; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes |
| `template_arguments_T.same` | object of type `T`, member template with explicit arguments; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=D |
| `template_arguments_T.other` | object of type `T`, member template with explicit arguments; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` |
| `template_arguments_local.absent` | object of a local class, member template with explicit arguments; the class lacks the name | none | `legacy` -> `legacy` routes; `B` -> `legacy::B` routes * |
| `template_arguments_local.same` | object of a local class, member template with explicit arguments; the class has the name for the same entity | none | `B` -> `legacy::B` how=member naming=L |
| `template_arguments_local.other` | object of a local class, member template with explicit arguments; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` * |
| `dtor_T.absent` | destructor name, object of type `T`; the class lacks the name | none | none |
| `dtor_T.same` | destructor name, object of type `T`; the class has the name for the same entity | none | none |
| `dtor_T.other` | destructor name, object of type `T`; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` (type); `B` -> `H::legacy::B` (type) * |
| `dtor_local.absent` | destructor name, object of a local class; the class lacks the name | none | none |
| `dtor_local.same` | destructor name, object of a local class; the class has the name for the same entity | none | none |
| `dtor_local.other` | destructor name, object of a local class; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` (type); `B` -> `H::legacy::B` (type) * |
| `dtor_member.absent` | destructor name, object of a member class; the class lacks the name | none | none |
| `dtor_member.same` | destructor name, object of a member class; the class has the name for the same entity | none | none |
| `dtor_member.other` | destructor name, object of a member class; the class has another entity by the name | none | `legacy` -> `H::legacy`; `B` -> `H::legacy::B` (type); `B` -> `H::legacy::B` (type) * |
| `dtor_own.absent` | destructor name on `this`; the class lacks the name | none | none |
| `dtor_own.same` | destructor name on `this`; the class has the name for the same entity | none | none |
| `dtor_own.other` | destructor name on `this`; the class has another entity by the name | none | none |
| `concrete_object.absent` | object of a non-dependent class; the class lacks the name | none | none |
| `concrete_object.same` | object of a non-dependent class; the class has the name for the same entity | none | none |
| `own_name_member` | the template's own class `K`, object of a member class | none | `K` -> `A<D>::K` * |
| `own_name_local` | the template's own local class `K`, object of a local class | none | `K` -> `K` * |
| `param_T` | template parameter `T` as the qualifier | none | none |
| `param_U` | template parameter `U` as the qualifier | none | none |
| `param_U_local` | template parameter `U`, object of a local class | none | none |
| `global` | `::` first, object of type `T` | none | none |
| `global_local` | `::` first, object of a local class | none | none |
| `template_first_T` | template-id first, object of type `T` | none | none |
| `template_first_local` | template-id first, object of a local class | none | none |
| `dtor_scoped_T` | destructor name `x.Q::B::~B()`, `Q` is a base of the class | none | `Q` -> `Q` how=member naming=DS * |
| `dtor_scoped_local` | the same, object of a local class | none | `Q` -> `Q` how=member naming=L * |
| `dtor_scoped_own` | the same on `this` | none | none |
| `alias_T` | type alias at namespace scope, object of type `T` | none | `AL` -> `AL` routes |
| `alias_local` | type alias at namespace scope, object of a local class | none | `AL` -> `AL` |
| `own_T.absent` | the template's own `X`, object of type `T`; the class lacks the name | none | none |
| `own_member.absent` | the template's own `X`, object of a member class; the class lacks the name | none | none |
| `own_this.absent` | the template's own `X`, `this->`; the class lacks the name | none | none |
| `own_local_this.absent` | the template's own `X`, `this->` in a local class; the class lacks the name | none | none |
| `own_dtor_T.absent` | destructor name `x.K::B::~B()` with the template's own `K`; the class lacks `K` | none | none |
| `own_T.same` | the template's own `X`, object of type `T`; the class has the name for the same entity | none | `X` -> `DX::X` how=member * |
| `own_member.same` | the template's own `X`, object of a member class; the class has the name for the same entity | none | `X` -> `DX::X` how=member naming=A<DX>::M * |
| `own_this.same` | the template's own `X`, `this->`; the class has the name for the same entity | none | none |
| `own_local_this.same` | the template's own `X`, `this->` in a local class; the class has the name for the same entity | none | none |
| `own_dtor_T.same` | destructor name `x.K::B::~B()` with the template's own `K`; the class lacks `K` | none | none |
| `own_T.other` | the template's own `X`, object of type `T`; the class has another entity by the name | `X` -> `EX::X` | `X` -> `EX::X` |
| `own_member.other` | the template's own `X`, object of a member class; the class has another entity by the name | none | `X` -> `EX::X` * |
| `own_this.other` | the template's own `X`, `this->`; the class has another entity by the name | none | none |
| `own_local_this.other` | the template's own `X`, `this->` in a local class; the class has another entity by the name | none | none |
| `own_dtor_T.other` | destructor name `x.K::B::~B()` with the template's own `K`; the class lacks `K` | none | none |
| `failed_T` | the substitution fails | none | none |
