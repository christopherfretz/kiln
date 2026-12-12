# WP-5134 pattern-level friend identity: one context key, joining rules

Reviewed head: PR #1648 64f49ba5a, `64f49ba5a98a`. Probe patch: `probe.diff` in this directory
(uncommitted, three files in `crates/kiln_sema`, +181/-25). Nothing was committed or pushed.

## 1. Verdict

**REPOINT. Keep the side table for friend class templates; do not move the class form onto
namespace lookup.** The table is the right structure. What was wrong is narrower and is the same
thing each time: the *rule for which declarations join a first-declaration friend* was never
written down as one rule, so each linking site re-derived a piece of it. F6 is one instance (the
table key was built by hand instead of by the lookup table's own key function). The probes found
five more instances, three of them in the **function form too**, so "the function form keeps
working because it goes through lookup" is only true for context shapes. One of them is a
reject-valid regression against main.

Why not REDESIGN onto the function form's path:

- The class form is kept out of namespace lookup on purpose (WP-3781, `builder.rs`
  `dep_friend_class_template`): a hidden class template entry would have to be skipped by every
  tag, template-name and redeclaration consumer of `lookup_local`. The function form pays that
  price today (over 20 `is_dependent_friend_fn` checks against about 80 `lookup_local` call
  sites in `kiln_sema`) and still leaks: on main and on 64f49ba5a,
  `template <class T> class C { friend void fresh(int); }; int fresh;` is rejected
  ("redefinition of 'fresh' as different kind of symbol"; clang 19/22 accept). A second family of
  hidden entries would double that surface for no gain.
- Lookup would not have fixed any of the non-F6 gaps below. They are about *which events link*,
  not *where the candidate is found*: 64f49ba5a's function form has the same two-key answers there.
- With the key taken from one helper that is literally the lookup table's key
  (`primary_context(redecl_context(ctx))`), the table answers every context shape in the brief the
  way lookup does, in one TU, PCH (snapshot and replay), module image and module replay, at
  compat 19 and 22 (section 3). No image or snapshot format change was needed for that.

So: same design, one key function, one joining rule applied at every event in both forms.

## 2. What 64f49ba5a gets wrong (F6 plus what the probes found)

| # | Defect | Forms | Kind |
|---|---|---|---|
| F6 | Table key is `(redecl_context(ns), name)`, built separately at four sites; a reopened namespace block is another key. Affects **every** shape where friend and later declaration are in different blocks: reopened named, inline, unnamed, nested `a::b`, `extern "C++"`, partial specialization, member template, nested class, out-of-line member classes, redeclare-only block, importer units, PCH prefix vs TU. | class | two keys |
| N1 | A second first-declaration friend (another templated class, or the same class again) is joined to the first only when a namespace-scope declaration later arrives. With no later declaration: two (or three) keys. 64f49ba5a's own spec sentence ("the later one is linked to the first off the chain, which keys it") is not what the code does. | class + fn | two keys |
| N2 | A first-declaration friend of a **non-templated** class between the pattern friend and the namespace declaration declares the name in the namespace ([namespace.memdef]/3) but does not join; the namespace declaration then redeclares *it* through ordinary lookup and the pattern friend stays alone. | class + fn | two keys |
| N3 | Two pattern friends, the **second** class instantiated before the namespace declaration: the instantiated friend is not joined, the namespace declaration chains to it. | class + fn | two keys |
| N4 | Module attachment is not checked ([basic.link]/11, [module.unit]/7). A later declaration attached to a different module (non-module importer, another module's unit, `extern "C++"` in an implementation unit) is linked to a friend attached to the module. clang 22 and kiln itself reject the program once the class is instantiated ("declaration of 'fresh' in module pf follows declaration in the global module"), so these are two entities. 64f49ba5a links the function form always and the class form at TU scope (the class form only stays apart elsewhere by accident of F6). | class + fn | one key where two must stay |
| N5 | **Reject-valid regression vs main.** `friend void f(int) = delete;` in a templated class is a definition, but the "is a definition" test (`definition(x) == Some(x)`) is false for a deleted function, so a later namespace declaration joins it. `is_deleted_fn` reads the first declaration, so the namespace function becomes deleted: `namespace n { template <class T> struct D { friend void f(int) = delete; }; } namespace n { void f(int); } void g() { n::f(1); }` → "attempt to use a deleted function" (main, clang 19/22: accepted). Same shape with a later `void f(int) = delete;` → "redefinition of 'f'"; with instantiation after a later declaration the diagnostic changes from "deleted definition must be first declaration" to "redefinition". | fn | wrong answer |
| N6 | (latent in 64f49ba5a, becomes real with N2) `link_after_pattern_friend_fn` scans the whole `lookup_local` entry for every first declaration; the redeclaration index (`redecl_candidates`) exists to avoid exactly that. | fn | perf |

## 3. Shape table (64f49ba5a vs fixed)

Key counts are distinct `Ast::first` values over all declarations named `Fresh` (class form) and
`fresh` (function form), read through a local driver test (`probe_test.rs`), and cross-checked
on `-fkiln-dump-written-refs` rows for the F6, two-friend, non-templated-friend and
instantiated-second-friend cases. Every row is identical at `-fclang-compat=19` and `=22`. "clang"
is `clang++-19`/`clang++-22 -fsyntax-only` (both agree on every row).

### 3.1 One translation unit (55 shapes)

| case | 64f49ba5a class/fn keys | fixed class/fn keys | correct | clang 19/22 | source (`FR` = `template <class U> friend class Fresh; friend void fresh(int);`, `LT` = `template <class U> class Fresh {}; void fresh(int);`) |
|---|---|---|---|---|---|
| c01_same_block | 1/1 | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; ⏎ LT } ⏎ n::Fresh<int>* p; void g() { n::fresh(1); }` |
| c02_reopened_F6 | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p; void g() { n::fresh(1); }` |
| c03_block2_to_block4 | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { int a; } ⏎ namespace n { template <class T> class C { FR }; } ⏎ namespace n { int b; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c04_block2_same_block | 1/1 | 1/1 | 1/1 | ok | `namespace n { int a; } ⏎ namespace n { template <class T> class C { FR }; ⏎ LT } ⏎ n::Fresh<int>* p;` |
| c05_global | 1/1 | 1/1 | 1/1 | ok | `template <class T> class C { FR }; ⏎ namespace other { int x; } ⏎ LT ⏎ Fresh<int>* p;` |
| c06_inline_reopened | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { inline namespace v1 { template <class T> class C { FR }; } } ⏎ namespace n { inline namespace v1 { LT } } ⏎ n::Fresh<int>* p;` |
| c07_inline_reopened_plain | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { inline namespace v1 { template <class T> class C { FR }; } } ⏎ namespace n { namespace v1 { LT } } ⏎ n::Fresh<int>* p;` |
| c08_friend_in_inline_later_outer | 2/2 | 2/2 | 2/2 | ok | `namespace n { inline namespace v1 { template <class T> class C { FR }; } } ⏎ namespace n { LT }` |
| c09_friend_outer_later_inline | 2/2 | 2/2 | 2/2 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { inline namespace v1 { LT } } ⏎ n::Fresh<int>* p;` |
| c10_unnamed_reopened | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace { template <class T> class C { FR }; } ⏎ namespace { LT } ⏎ Fresh<int>* p;` |
| c11_tu_friend_later_unnamed | 2/2 | 2/2 | 2/2 | ok | `template <class T> class C { FR }; ⏎ namespace { LT }` |
| c12_nested_ab_then_a_b | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace a::b { template <class T> class C { FR }; } ⏎ namespace a { namespace b { LT } } ⏎ a::b::Fresh<int>* p;` |
| c13_a_b_then_nested_ab | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace a { namespace b { template <class T> class C { FR }; } } ⏎ namespace a::b { LT } ⏎ a::b::Fresh<int>* p;` |
| c14_externcpp_friend_outer | 2/1 **wrong** | 1/1 | 1/1 | ok | `extern "C++" { namespace n { template <class T> class C { FR }; } } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c15_externcpp_later_outer | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ extern "C++" { namespace n { LT } } ⏎ n::Fresh<int>* p;` |
| c16_externcpp_inner_both | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { extern "C++" { template <class T> class C { FR }; } } ⏎ namespace n { extern "C++" { LT } } ⏎ n::Fresh<int>* p;` |
| c16b_externcpp_tu | 1/1 | 1/1 | 1/1 | ok | `extern "C++" { template <class T> class C { FR }; } ⏎ extern "C++" { LT } ⏎ Fresh<int>* p;` |
| c17_partial_spec | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C; template <class T> class C<T*> { FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c18_member_template | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { struct M { template <class T> struct In { FR }; }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c19_nested_class | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> struct O { struct I { FR }; }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c20_two_templates_three_blocks | 3/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c21_two_templates_no_later | 2/2 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { FR }; }` |
| c21b_two_templates_no_later_same_block | 2/2 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; ⏎ template <class T> class C2 { FR }; }` |
| c22_different_namespace | 3/3 | 3/3 | 3/3 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace m { LT } ⏎ LT` |
| c23_redeclare_only_then_define | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { template <class U> class Fresh; void fresh(int); } ⏎ namespace n { template <class U> class Fresh {}; void fresh(int) {} } ⏎ n::Fresh<int>* p;` |
| c24_instantiated_between | 1/1 | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ n::C<int> c; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c24b_instantiated_between_same_block | 1/1 | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; ⏎ inline C<int> c; ⏎ LT } ⏎ n::Fresh<int>* p;` |
| c25_out_of_line_nested_class | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { int a; } ⏎ namespace n { template <class T> struct O { struct I; }; } ⏎ template <class T> struct n::O<T>::I { FR }; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c26_out_of_line_partial_spec | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { int a; } ⏎ namespace n { template <class T> class C; } ⏎ template <class T> class n::C<T*> { FR }; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c27_struct_vs_class | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { template <class U> struct Fresh {}; void fresh(int); } ⏎ n::Fresh<int>* p;` |
| c28_qualified_definition_first | ERR/ERR (errors) | ERR/ERR (errors) | ERR/ERR | err | `namespace n { template <class T> class C { FR }; } ⏎ template <class U> class n::Fresh {};` |
| c28b_qualified_fn_first | ERR/ERR (errors) | ERR/ERR (errors) | ERR/ERR | err | `namespace n { template <class T> class C { FR }; } ⏎ void n::fresh(int) {}` |
| c29_qualified_after_redecl | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { template <class U> class Fresh; void fresh(int); } ⏎ template <class U> class n::Fresh {}; ⏎ void n::fresh(int) {} ⏎ n::Fresh<int>* p;` |
| c30_using_directive_tu_later | 2/2 | 2/2 | 2/2 | ok | `namespace n { template <class T> class C { FR }; } ⏎ using namespace n; ⏎ LT` |
| c31_nested_unnamed_reopened | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { namespace { template <class T> class C { FR }; } } ⏎ namespace n { namespace { LT } } ⏎ n::Fresh<int>* p;` |
| c32_same_class_twice | 3/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C { FR FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c33_friend_after_later_decl | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { LT } ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ n::Fresh<int>* p;` |
| c34_nontemplate_class_friend_between | 2/2 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { struct D { FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c34b_nontemplate_class_friend_between_same_block | 2/2 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; ⏎ struct D { FR }; ⏎ LT } ⏎ n::Fresh<int>* p;` |
| c35_nontemplate_first_then_template | 1/1 | 1/1 | 1/1 | ok | `namespace n { struct D { FR }; } ⏎ namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c36_control_nontemplate_class | 1/1 | 1/1 | 1/1 | ok | `namespace n { struct D { FR }; } ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c37_later_other_kind | 2/1 | 2/1 | 2/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { class Fresh {}; }` |
| c38_union_vs_class | 2/1 | 2/1 | 2/1 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { template <class U> union Fresh {}; void fresh(int); }` |
| c39_head_mismatch | 2/2 **wrong** | 1/2 | 1/2 | ok | `namespace n { template <class T> class C { FR }; } ⏎ namespace n { template <class U, class V> class Fresh {}; void fresh(long); }` |
| c40_head_names_enclosing | 2/1 | 2/1 | 2/1 | ok | `namespace n { template <class T> class C { template <T v> friend struct Fresh; friend void fresh(int); }; } ⏎ namespace n { template <int v> struct Fresh {}; void fresh(int); }` |
| c42_member_of_class_template_out_of_line_ns | 2/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> struct O { template <class V> struct I; }; } ⏎ namespace n { int z; } ⏎ template <class T> template <class V> struct n::O<T>::I { FR }; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c43_friend_in_nested_ns_class_later_parent | 2/2 | 2/2 | 2/2 | ok | `namespace n { namespace in { template <class T> class C { FR }; } } ⏎ namespace n { LT }` |
| c44_two_friends_inst_between | 1/1 | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ n::C1<int> c1; ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ n::C2<int> c2; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c45_two_friends_inst_no_later | 1/1 | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ n::C1<int> c1; ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ n::C2<int> c2;` |
| c47_two_friends_second_instantiated | 2/2 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ n::C2<int> c2; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p;` |
| c48_two_friends_second_then_first_instantiated | 2/2 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ n::C2<int> c2; n::C1<int> c1; ⏎ namespace n { LT } ⏎ n::Fresh<int>* p; n::C1<long> d1;` |
| c49_qualified_friend_after_two_friends | 3/1 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { FR }; } ⏎ namespace n { LT } ⏎ template <class T> class Q { template <class U> friend class n::Fresh; friend void n::fresh(int); }; ⏎ void n::fresh(int) {} ⏎ Q<int> q; n::C1<int> c1; n::C2<int> c2;` |
| c50_friend_def_between | 3/2 **wrong** | 1/2 | 1/2 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int) {} }; } ⏎ namespace n { LT }` |
| c51_overloads_two_friends | 2/2 **wrong** | 1/2 | 1/2 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(long); }; }` |
| c52_three_friends_no_later | 3/3 **wrong** | 1/1 | 1/1 | ok | `namespace n { template <class T> class C1 { FR }; } ⏎ namespace n { template <class T> class C2 { FR }; template <class T> class C3 { FR }; } ⏎ n::C3<int> c3; n::C1<int> c1;` |

Reading of the "two keys must stay" rows: an inline namespace is its own namespace (c08, c09),
the unnamed namespace is not the TU (c11), another namespace is another entity (c22, c43), a
using-directive declares nothing (c30), another kind / class-key / head is another entity or
ill-formed on instantiation (c37, c38, c40), and a friend *definition* keeps its own key (c50).
c39 (a later class template with another template head) is linked by name and class-key in 64f49ba5a's
design too (one key when in one block); whether the head should be compared is noted in section 8.
A qualified first declaration (`template <class U> class n::Fresh {};`, `void n::fresh(int) {}`)
is an error in kiln and in clang (c28, c28b); after a namespace-scope declaration it is an
ordinary redeclaration (c29, c49).

### 3.2 Modules (image and replay) and PCH (snapshot, replay, `-include`)

Module cases: interface `pf.cppm`, then a second unit; kind 1 = replayed module file, kind 2 +
`-fkiln-bmi-image` = declaration image (the log line confirms "from its declaration image";
M4 and M5 fall back to replay on 64f49ba5a and fixed alike). PCH cases compare the dump of a restored
snapshot and of a replayed PCH with `-include` of the same header (dumps: written refs, friend
bindings, AST ids).

| case | 64f49ba5a (class/fn keys) | fixed (class/fn keys) |
|---|---|---|
| M1_iface_then_impl | replay: 2/1; image: 2/1 | replay: 1/1; image: 1/1 |
| M2_iface_two_blocks | replay: 2/1; image: 2/1 | replay: 1/1; image: 1/1 |
| M3_iface_tu_scope | replay: 1/1; image: 1/1 | replay: 1/1; image: 1/1 |
| M4_impl_with_gmf | replay: 2/1; image->replay fallback: 2/1 | replay: 1/1; image->replay fallback: 1/1 |
| M5_partition (interface unit) | replay: 2/1; image->replay fallback: 2/1 | replay: 1/1; image->replay fallback: 1/1 |
| M5_partition | replay: 2/1; image->replay fallback: 2/1 | replay: 1/1; image->replay fallback: 1/1 |
| M6_nonmodule_importer | replay: 2/1; image: 2/1 | replay: 2/2; image: 2/2 |
| M7_two_friends_then_impl | replay: 3/1; image: 3/1 | replay: 1/1; image: 1/1 |
| M8_linked_in_iface | replay: 2/1; image: 2/1 | replay: 1/1; image: 1/1 |
| M9_two_friends_iface_only | replay: 2/2; image: 2/2 | replay: 1/1; image: 1/1 |
| M10_friend_iface_second_friend_impl | replay: 3/1; image: 3/1 | replay: 1/1; image: 1/1 |
| M11_nontemplate_friend_in_impl | replay: 2/2; image: 2/2 | replay: 1/1; image: 1/1 |
| M12_inline_ns | replay: 2/1; image: 2/1 | replay: 1/1; image: 1/1 |
| M13_iface_instantiates | replay: 1/1; image: 1/1 | replay: 1/1; image: 1/1 |
| M14_externcpp_iface_nonmodule_importer | replay: 2/1; image: 2/1 | replay: 1/1; image: 1/1 |
| M15_impl_later_in_externcpp | replay: 2/1; image: 2/1 | replay: 2/2; image: 2/2 |
| M16_iface_later_exported | replay: 2/1; image: 2/1 | replay: 1/1; image: 1/1 |
| M17_other_module_importer | replay: 2/1; image: 2/1 | replay: 2/2; image: 2/2 |
| M18_nonmodule_importer_tu_scope | replay: 1/1; image: 1/1 | replay: 2/2; image: 2/2 |
| M19_nonmodule_importer_second_friend | replay: 2/2; image: 2/2 | replay: 2/2; image: 2/2 |
| M20_iface_nontemplate_friend | replay: 2/2; image: 2/2 | replay: 1/1; image: 1/1 |
| P1_header_then_tu | -include: 2/1; snapshot same / replay same vs -include | -include: 1/1; snapshot same / replay same vs -include |
| P2_header_block2 | -include: 2/1; snapshot same / replay same vs -include | -include: 1/1; snapshot same / replay same vs -include |
| P3_second_friend_in_tu | -include: 3/1; snapshot same / replay same vs -include | -include: 1/1; snapshot same / replay same vs -include |
| P4_header_instantiates | -include: 1/1; snapshot same / replay same vs -include | -include: 1/1; snapshot same / replay same vs -include |
| P5_two_friends_header_only | -include: 2/2; snapshot same / replay same vs -include | -include: 1/1; snapshot same / replay same vs -include |
| P6_nontemplate_friend_in_tu | -include: 2/2; snapshot same / replay same vs -include | -include: 1/1; snapshot same / replay same vs -include |

Module shapes, for the test author (all `export namespace n { template <class T> class C { FR }; }`
in the interface unless said):
M1 implementation unit declares `LT` in `namespace n`. M2 the interface has an earlier block of `n`.
M3 TU scope (`export { ... }`, later at TU scope). M4 implementation unit with a global module
fragment that opens `n`. M5 the class is in partition `pf:part`, the interface declares `LT`.
M6 a **non-module importer** declares `LT` (other attachment: must stay 2). M7 two friends in the
interface, `LT` in the implementation unit. M8 `LT` in the interface (not exported), importer
instantiates. M9 two friends, no later declaration. M10 second friend in the implementation unit,
then `LT`. M11 `struct D { FR };` in the implementation unit, then `LT`. M12 inline namespace
`n::v1` in both units. M13 the interface instantiates `C<int>`. M14 the class is inside
`extern "C++"` in the interface (global attachment), non-module importer declares `LT`: one entity.
M15 implementation unit declares `LT` inside `extern "C++"` (other attachment: 2). M16 `LT`
exported from the interface. M17 another module (`export module q; import pf;`) declares `LT` (2).
M18 as M6 at TU scope (2). M19 non-module importer adds a second friend (2). M20 `struct D { FR };`
in the interface, `LT` in the implementation unit.
One more, run by hand: namespace `n` first declared by an imported *other* module, friend in `pf`,
`LT` in pf's implementation unit — 64f49ba5a 2/1, fixed 1/1 (image and replay).
For M15 and M1 with `n::C<int> ci;` appended: clang 22 and kiln give the attachment error for M15
(64f49ba5a and fixed alike) and accept M1, which is what the 2-key / 1-key answers encode.

PCH shapes: P1 header has the class, TU has `LT`. P2 header and TU each have an earlier block of `n`.
P3 second friend in the TU. P4 the header instantiates. P5 two friends in the header, nothing later.
P6 `struct D { FR };` in the TU.

### 3.3 Definition-shaped friends (N5 and the guard the fix needs)

`D` = `template <class T> struct Del { friend void del_f(int) = delete; T x{}; };` in `namespace n`.

| shape | clang 19/22 | main | 64f49ba5a | fixed |
|---|---|---|---|---|
| `D` then `namespace n { void del_f(int) = delete; }` | ok | ok | **error: redefinition**, 1 key | ok, 2 keys |
| `D` then `namespace n { void del_f(int); } void g() { n::del_f(1); }` | ok | ok | **error: attempt to use a deleted function**, 1 key | ok, 2 keys |
| `D` then `namespace n { void del_f(int) {} }` | ok | ok | ok but 1 key (the definition reads as deleted) | ok, 2 keys |
| `D` then `namespace n { void del_f(int); } n::Del<int> d;` | error (deleted definition must be first declaration) | same wording | error, wording "redefinition" | error, clang's wording, 2 keys |
| `D` then `n::Del<int> d;` | ok | ok | ok | ok (regressed in probe v3, fixed by F below) |
| `D` then `struct E { friend void del_f(int) = delete; };` / a second `Del2` | ok | ok | ok, 2 keys | ok, 2 keys |
| `template <class T> struct C { friend void fresh(int) {} friend void fresh(int); };` | ok | ok | 2 keys | 2 keys (needs the pending-body marker, see F) |
| `C1 { friend void fresh(int) {} }`, `C2 { friend void fresh(int); }` | ok | ok | 2 keys | 2 keys |
| `C1 { friend void fresh(int); }`, `struct E { friend void fresh(int) {} };`, `C2 { friend void fresh(int); }`, `n::C1<int> c1;` | ok | — | 2 keys | 1 key |

## 4. Probe results

- Single TU: 55 shapes × 2 compat levels = 110 runs; 64f49ba5a differs from the correct answer on 34 shapes (33 plus c39), fixed correct on all
  (`p/r3b_single.log`, `p/fix6_single.log`).
- Modules: 20 shapes (+1 by hand) × image/replay × compat 19/22; PCH: 6 shapes × snapshot/replay/
  `-include` × compat 19/22: fixed correct on all, snapshot and replay dumps identical to
  `-include` (`p/r3b_multi.log`, `p/fix6_multi.log`). `bmi_image.rs`, `snap.rs`
  and the image/snapshot formats are untouched by the probe: the existing `pattern_friend_links`,
  `pattern_friend_firsts` and `pattern_friend_class_firsts` sections already carry the new links
  (a friend linked to a friend; a friend of a non-templated class linked after a friend).
- Existing tests on the patched tree: `kiln_parse` `pattern_friend_identity`,
  `friend_class_template_inst`, `friend_forms`, `friend_head_reach`, `friend_spec_canonical`,
  `local_friend_bindings` (72 tests); `kiln_driver` `pattern_friend_carry` (3),
  `friend_forms_carry` (20): all pass (`test-parse3.log`, `test-driver3.log`). The full
  `cargo xtask ci` was not run.
- Conformance subsets with `cargo xtask test --no-oracle --filter` (`temp.friend`, `class.friend`,
  `written_refs`, `temp.inst`, `namespace.udecl`, `basic.lookup.argdep`, `dcl.type.elab`,
  `dcl.fct.def`, `module.`): the failing set of the patched binary is identical to 64f49ba5a's
  (1 505 pass, the same 25 fail with both binaries; not investigated, most are `-19`/`clang19`
  rows, so probably artifacts of this `--no-oracle` invocation; `r3_fail.txt`,
  `fix6_fail.txt`). An intermediate probe
  version failed `temp.friend/friend-redefinition-namespace-scope.cpp` (the `del_f` block); that
  is what exposed N5 and is fixed by change F.
- Performance (debug builds, 16 000 classes each with a hidden `friend bool operator==`):
  64f49ba5a 2.2 s; fixed without change G 25.6 s; fixed with G 2.2 s. 16 000 namespace-scope overloads
  are about 50–60 s on main, 64f49ba5a and fixed alike (pre-existing, not this package).

## 5. Change list

All in `crates/kiln_sema` unless said. `probe.diff` shows each change working; it is a probe,
not a patch to apply blindly (comments, naming, tests, spec, versions are yours).

**A. One key function (fixes F6).** Add
`fn pattern_friend_class_key(&self, ctx: DeclId, n: Symbol) -> (DeclId, Symbol)` =
`(self.ast.primary_context(self.ast.redecl_context(ctx)), n)` and use it at every read and write of
`Sema::pattern_friend_class_firsts`: `list_pattern_friend_class_first`,
`link_after_pattern_friend_class`, `link_instantiated_pattern_friend_class` (which today compares
`ctx(inst) != Some(ns)` raw: compare keys), `list_imported_pattern_friend_class`, and the
`unlist_pattern_friend_classes` calls. No other construction of the key may remain; say in the
field's doc comment that the key is the lookup table's key (`Ast::lookup_local`).

**B. A later friend of a templated class joins the first when it is declared (N1).**
- Class: in `list_pattern_friend_class_first`, if the table already holds a valid first friend `x`
  under the key (not invalid, `first(x) == x`, class-key matches via `tag_matches`, same module
  attachment), `Ast::link_pattern_friend(t, x)` and do not list `t`; otherwise list it. Pass the
  class-key down from `link_pattern_friend_class_template`.
- Function: in `class/friend.rs` (final link block of the friend function path), when the friend
  is deferred, not a definition, unqualified, valid, `bound` is `None` and it is not a template,
  look for the earlier first-declaration friend it would redeclare (`earlier_pattern_friend_fn` in
  the probe: `redecl_candidates` filtered to dependent friends that are `first`, not definitions,
  valid, non-dependent type, no trailing requires-clause, same attachment; then
  `pick_prev_function` and `same_ignoring_exc_spec`) and `link_pattern_friend(target, p)`.
- The two places that hide a first-declaration friend from redeclaration lookup
  (`find_prev_function`: `found.retain(|&x| !is_dependent_friend_fn(x) || first(x) != x)`;
  `match_qualified_ns_friend`: `if is_dependent_friend_fn(x) && first(x) == x { continue; }`) must
  also hide a friend that joined a friend-only group, or the later namespace declaration takes it
  as `prev` and puts a friend on the chain (this broke
  `later_declarations_join_first_declaration_friends` in the first probe). Predicate in the probe:
  `is_undeclared_pattern_friend_fn(f)` = dependent friend and (`first(f) == f` or `first(f)` is a
  dependent friend with `latest(first) == first`).

**C. A first-declaration friend of a non-templated class joins like a namespace-scope declaration
(N2; it also covers the instantiated friend function, N3 function form).**
- Class: in `act_on_friend_class_template`, when the class is not templated and `prev` is `None`,
  call `link_after_pattern_friend_class(t, keyword)`.
- Function: in `class/friend.rs`, when the friend is not deferred, not in a local class,
  unqualified and valid, call `link_after_pattern_friend_fn(target)`. (An instantiated friend
  comes through here too, so `link_instantiated_pattern_friend` becomes a no-op for it; keep or
  remove, but keep one path.)

**D. Instantiated friend class template of a friend that joined an earlier one (N3 class form).**
In `link_instantiated_pattern_friend_class(inst, x)` resolve `x = self.ast.first(x)` before the
table membership test and the link, so the instantiated friend joins the keying friend's group.

**E. Module attachment (N4).** One helper (`same_pattern_friend_attachment(a, b)` in the probe:
`Ast::module_attachment` of each side, taking a pattern through `pattern_of` and an instantiated
declaration through `Ast::instantiated_from`, as `modules/mod.rs` does for its own check). Apply
it in `link_after_pattern_friends` (covers the namespace declaration, the non-templated-class
friend and the instantiated friend, both forms), in B's class lookup and in B's function lookup.

**F. A friend definition never keys or joins (N5).** One predicate
(`is_pattern_friend_fn_definition(x)` in the probe) that is true when the friend function has a
body, **or is deleted, or is explicitly defaulted**, and that is already true *from the friend's
declaration on* (the body of an in-class friend is attached only at the end of the class, so
`Ast::definition(x)` is not enough inside the class: the probe records `deferred && def` friends
in a set at declaration time; `def` is `templ.fn_def_next`, which the parser also sets for
`= delete`/`= default`). Use it in `link_after_pattern_friends` (replacing
`definition(x) != Some(x)`) and in B's function lookup. If the marker lives in a snapshotted
struct, bump the PCH snapshot version; it is not needed in the module image (classes are complete
there and the body/deleted/defaulted bits are carried).

**G. Use the redeclaration index (N6; required once C lands).** In `link_after_pattern_friend_fn`
take the candidates from `redecl_candidates(ns, name, &NewFn{..from d..})` instead of iterating
`lookup_local(ns, name)`.

**H. Spec, tests, hygiene.** Section 7 text into `spec/ast.md` §4.4; `spec/modules.md`: the
`pattern_friend_firsts` row description says "a written namespace-scope declaration" — widen to
"a written declaration outside any templated class (at namespace scope, or a friend of a
non-templated class)", and `pattern_friend_links` to say `prev_rec` may itself be a friend of a
templated class. Check `friend_row_ok` and the `rejects_bad_*` tests still describe what is
accepted (the probe needed no change there). Public text names the consumer only as "downstream
refactoring tooling".

Out of scope, unchanged: friend function templates that are first declarations (WP-5145).

## 6. Rows and tests to pin

Unit (`crates/kiln_parse/tests/pattern_friend_identity.rs`), each asserting key counts for both
forms plus `Ast::friend_entity` of every friend (`NewFriendOnly` for the keying friend,
`Redeclares(first)` for every joined friend) and that `Ast::redecls_of` never visits a pattern
friend:
1. F6 and every context shape: c02, c03, c06, c07, c10, c12, c13, c14–c16, c17, c18, c19, c23,
   c25, c26, c27, c29, c31, c42 (one table-driven test over the sources in 3.1).
2. Must-stay-apart: c08, c09, c11, c22, c30, c37, c38, c40, c43.
3. Friend-to-friend: c20, c21, c21b, c32, c33, c49, c51, c52.
4. Non-templated-class friend: c34, c34b, c35, c36, and the last row of 3.3.
5. Instantiation order: c24, c24b, c44, c45, c47, c48.
6. Definitions: c50, the `fresh(int) {}` rows of 3.3, and the deleted rows as key counts.

Driver (`crates/kiln_driver/tests/pattern_friend_carry.rs`), image and replay, compat 19 and 22:
M1, M2, M4, M5, M7, M9, M10, M11, M12, M14, M16, M20 → one key; M6, M15, M17, M18, M19 → two keys;
the namespace-from-another-module shape; P1, P2, P3, P5, P6 as snapshot == replay == `-include`
and one key.

Conformance:
- `tests/conformance/written_refs/`: the dump rows of the F6 repro (the later class template's
  `redecl 'Fresh' -> n::Fresh@<friend>` row and the use's `template 'Fresh' -> n::Fresh@<friend>`
  row), of c21 (second friend: `elaborated 'Fresh' -> n::Fresh@<first friend>` and the function
  twin), c34 and c47.
- `tests/conformance/temp.friend/`: the first three rows of 3.3 as compile-pass tests and the
  fourth as a diagnostic test with main's wording (these fail on 64f49ba5a today); keep
  `friend-redefinition-namespace-scope.cpp` green.
- `tests/conformance/module.*`: M15 and M1 with the instantiation appended (attachment error /
  accepted).
- A scaling guard for G if the suite has a place for one (many hidden friends of one name in
  non-templated classes).

## 7. spec/ast.md §4.4 — replacement for the "first declaration" bullet

Replace from "A friend of a templated class's pattern that is the **first declaration**" up to
(not including) "A friend function template that is the first declaration keeps two keys":

> - A friend of a templated class's pattern that is the **first declaration** of its entity (an
>   unqualified friend function whose type does not depend on the class's parameters, or friend
>   class template whose template head does not name them, found by no lookup) keys that entity
>   ([temp.friend]/1, [namespace.memdef]/3), unless it is a definition: a friend function followed
>   by a body, `= delete` or `= default` keeps a first declaration of its own from its declaration
>   on, and nothing below joins it.
>   The entity is identified by the friend's innermost enclosing namespace and its name (and, for
>   a function, its type). The namespace is the one lookup keys
>   (`Ast::primary_context(Ast::redecl_context(ctx))`): all blocks of a reopened namespace are one
>   namespace, `export` and linkage-specification blocks are transparent, and it is the same
>   namespace in an importing translation unit and after a precompiled prefix; an inline
>   namespace, an unnamed namespace and a nested namespace are namespaces of their own.
>   Every later declaration that introduces that name into that namespace, that the friend,
>   declared there, would redeclare (same name and type, or the same class-key kind), and that is
>   attached to the same module as the friend ([module.unit]/7, [basic.link]/11) declares the
>   friend's entity:
>   - The first declaration outside any templated class — at namespace scope, or an unqualified
>     friend of a non-templated class, which declares the name in the namespace too — joins the
>     friend's group *ahead of the chain* (`Ast::link_after_pattern_friend`). Its `Ast::prev` stays
>     `None`, `Ast::first` of it and of every later redeclaration is the friend, and it becomes the
>     group's latest declaration (and definition, when it is one), so `Ast::redecls_of` still never
>     visits the friend and lookup, overload resolution, instantiation and codegen see the
>     declarations outside the pattern as before; the friend stays invisible to ordinary lookup
>     until that declaration.
>   - A specialization of the class instantiated before such a declaration declares the entity
>     first in the namespace (its instantiated friend): that friend joins the group the same way,
>     and the later declaration then redeclares it.
>   - Another friend of a templated class's pattern (of another class, or of the same class again)
>     that would be a first declaration of the same entity is linked to the first one off the
>     chain (`Ast::link_pattern_friend`) when it is declared, whether or not a declaration outside
>     the patterns ever follows; `Ast::friend_entity` answers `Redeclares` of the first friend for
>     it, and its instantiated friend joins the first friend's group.
>   A declaration attached to another module declares another entity and keeps its own key (the
>   program is ill-formed only once a specialization's friend would redeclare it). A declaration
>   in another namespace (the enclosing namespace of an inline one, a namespace nominated by a
>   using-directive, the unnamed namespace) and one of another kind or class-key are not linked.
>   `Ast::pattern_friend_first(d)` names the friend a declaration was linked after (a template for
>   a template); `Ast::is_pattern_friend_link` holds for such a friend too.

In the carry paragraph of the same section, replace "lists a written namespace-scope declaration
linked after a friend" with "lists a written declaration linked after a friend (a namespace-scope
declaration or a friend of a non-templated class)".

## 8. Observations outside this package (candidate rows, nothing done)

- Pre-existing on main: `template <class T> class C { friend void fresh(int); }; int fresh;` is
  rejected ("redefinition of 'fresh' as different kind of symbol"); clang accepts until
  instantiation. A hidden friend function entry leaking into the other-kind check.
- A later class template with a different template head than the friend's
  (`template <class U> friend class Fresh;` then `template <class U, class V> class Fresh {};`) is
  linked by name and class-key only (c39: one key). The program is ill-formed once the class is
  instantiated; if the head should be compared before linking, that is a separate decision.
- 16 000 namespace-scope overloads of one name take about a minute in a debug build on main
  (hidden friends of the same count: 2 s); the namespace-scope path does not seem to benefit from
  the redeclaration index.
- Not probed: header units, the private module fragment.

