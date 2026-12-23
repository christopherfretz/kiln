# WP-5557 step 1 report: defaulted comparison in an instantiation

Base: main 15068a2d8, x86_64 Linux host. Oracles clang 22, clang 19, g++ 14.2 (libstdc++ 14). kiln was run at both levels
(`-fclang-compat=22`, the default, and `=19`). Nothing here was run on aarch64 or macOS, with GCC 16, or with libc++ 19 headers.
kiln's own test suites have NOT been run on the throwaway change; that is phase 2.

## 1. Does one cause explain (1), (2) and (3)? Yes. Confirmed by a throwaway change.

* `defaulted_comparison` captures the unqualified operator lookups at `= default` only when `inst.stack` is empty, and
  `act_on_instantiated_defaulted` does not copy the pattern's capture. An instantiated defaulted comparison therefore has no
  stored lookup.
* The body is then built by `build_cmp_body`, which replaces the scope stack by one empty function scope. Its ordinary lookup finds
  nothing, so only argument-dependent lookup is left. If ADL finds nothing the program is rejected (forms 1 and 2); if ADL finds
  another viable operator it is selected silently (form 3).
* The earlier analysis (deletedness, constexpr) still walks the live scopes, so on main the two halves disagree: for row f03 the
  written-reference dump names `n::operator==` while the program calls the global template. That is also why an ill-formed or
  unsatisfied case is a hard error in the body on main (rows e02, k03) instead of a deleted function.
* It is not limited to form (3)'s block scope: a plain class template in the namespace of the operator selects wrongly too (row f01).
* Confirmation: the plain change of brief item (4) alone (capture guard + copy of `lookups` and `ord_routes`) corrects 60 of the 62
  rows that main gets wrong at level 22. The other two (g13, g14) need the block-scope mapping of section 3. The guard and the copy
  were not tried separately.

## 2. Table

Each program ends in `int main() { int r = <expr>; return r; }`; the table shows the exit code, REJ = rejected.
Flags: `<compiler> -std=c++20 -w <file> -o <exe>`; kiln adds `-fclang-compat=22` or `=19`. 7 = the operator found by ADL (or, in the
rows with only one operator, the correct comparison), 50 = the operator found by unqualified lookup, unless the row's comment says
otherwise. "fix" is the throwaway change in its present shape (section 3). The programs are in the appendix.

row                                | cl22 | cl19 | g++  | main22 main19 | fix22 fix19 | remark
--------------------------------------------------------------------------------------------------------------
a01_member_nondep                  | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
a02_member_dep                     | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
a03_friend_nondep                  | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
a04_friend_dep                     | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
a05_ctl_nontemplate                | 7    | 7    | 7    | 7      7      | 7     7     | 
a06_ctl_adl                        | 7    | 7    | 7    | 7      7      | 7     7     | 
a07_ne_from_eq                     | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
b01_spaceship_member               | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
b02_spaceship_implicit_eq          | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
b03_spaceship_friend               | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
b04_synth_three_way                | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
b05_synth_three_way_friend         | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
b06_spaceship_nondep               | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
c01_secondary_ne                   | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
c02_secondary_lt                   | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
c03_secondary_le                   | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
c04_secondary_gt                   | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
c05_secondary_ge                   | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
c06_secondary_ne_nonmember         | 7    | 7    | 7    | REJ    REJ    | 7     REJ   | main WRONG, rejects; level 19 still rejects: a separate defect, see 5
d01_base                           | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
d02_base_dep                       | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
d03_array                          | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
d04_array2                         | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
e01_enclosing_ns                   | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
e02_after_template                 | REJ  | REJ  | 7    | REJ    REJ    | REJ   REJ   | g++ differs, clang is the oracle
e03_after_template_nondep          | REJ  | REJ  | 7    | REJ    REJ    | REJ   REJ   | g++ differs, clang is the oracle
e04_after_friend                   | REJ  | REJ  | 7    | REJ    REJ    | REJ   REJ   | g++ differs, clang is the oracle
e05_after_sel                      | 7    | 7    | 50   | 7      7      | 7     7     | g++ differs, clang is the oracle
e06_hidden                         | REJ  | REJ  | REJ  | REJ    REJ    | REJ   REJ   | 
e07_hidden_sel                     | 7    | 7    | 7    | 7      7      | 7     7     | 
f01_ns_sel                         | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
f02_udecl_ns                       | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
f03_udir_ns                        | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
f04_udir_ns_after                  | 7    | 7    | 50   | 7      7      | 7     7     | g++ differs, clang is the oracle
f05_udir_ns_friend                 | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g01_local_udir_block               | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g02_local_udecl_block              | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g03_local_nontemplate              | 50   | 50   | 50   | 50     50     | 50    50    | 
g04_local_dep_member               | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g05_local_generic_lambda           | 50   | 50   | 7    | 7      7      | 50    50    | g++ differs, clang is the oracle; main WRONG, silent wrong answer
g06_local_plain_lambda             | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g07_generic_lambda_nontemplate_fn  | 50   | 50   | 7    | 7      7      | 50    50    | g++ differs, clang is the oracle; main WRONG, silent wrong answer
g08_local_in_memfn                 | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g09_local_in_memtmpl               | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g10_alias_lambda                   | 50   | 50   | REJ  | 7      7      | 50    50    | g++ differs, clang is the oracle; main WRONG, silent wrong answer
g11_var_template                   | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g12_dmi                            | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g13_block_fn_decl                  | 50   | 50   | 50   | REJ    REJ    | 50    50    | main WRONG, rejects
g14_block_fn_decl_dep              | 50   | 50   | 50   | REJ    REJ    | 50    50    | main WRONG, rejects
g15_local_nested_class             | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g16_local_friend                   | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g17_inner_block                    | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
g18_after_block                    | 7    | 7    | 7    | 7      7      | 7     7     | 
h01_member_class                   | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
h02_member_template                | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
h03_member_template_deep           | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
h04_member_template_friend         | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
h05_member_class_ool               | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
h06_member_template_ool            | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
i01_partial_spec                   | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
i02_explicit_spec                  | 50   | 50   | 50   | 50     50     | 50    50    | 
i03_partial_after                  | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
i04_member_tmpl_partial            | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
i05_explicit_inst                  | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
j01_ool_default                    | 7    | 7    | 50   | 50     50     | 50    50    | clang drops the lookup; g++ and main follow the text (ruling 1)
j02_ool_between                    | 7    | 7    | 50   | 50     50     | 50    50    | clang drops the lookup; g++ and main follow the text (ruling 1)
j03_ool_global                     | REJ  | REJ  | 7    | 7      7      | 7     7     | clang drops the lookup; g++ and main follow the text (ruling 1)
j04_ool_member_template            | 7    | 7    | 50   | 50     50     | 50    50    | clang drops the lookup; g++ and main follow the text (ruling 1)
j05_ool_spaceship                  | REJ  | REJ  | 7    | 7      7      | 7     7     | clang drops the lookup; g++ and main follow the text (ruling 1)
k01_requires                       | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
k02_equality_comparable            | 7    | 7    | 7    | 50     50     | 7     7     | main WRONG, silent wrong answer
k03_requires_after                 | 50   | 50   | 7    | REJ    REJ    | 50    50    | g++ differs, clang is the oracle; main WRONG, rejects
k04_noexcept                       | REJ  | REJ  | 1    | REJ    REJ    | REJ   REJ   | g++ differs, clang is the oracle
k05_noexcept_sel                   | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
k06_constexprness                  | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
l01_multi_inst                     | 15   | 15   | 15   | 3      3      | 15    15    | main WRONG, silent wrong answer
l02_nested_inst                    | 57   | 57   | 57   | 14     14     | 57    57    | main WRONG, silent wrong answer
l03_constrained                    | 50   | 50   | 50   | 7      7      | 50    50    | main WRONG, silent wrong answer
l04_template_op                    | 7    | 7    | 7    | REJ    REJ    | 7     7     | main WRONG, rejects
l05_explicit_object                | REJ  | REJ  | 7    | REJ    REJ    | REJ   REJ   | g++ differs, clang is the oracle
l06_ns_reopen_sel                  | 50   | 50   | REJ  | 7      7      | 50    50    | g++ differs, clang is the oracle; main WRONG, silent wrong answer
l07_adl_later                      | 7    | 7    | 7    | 7      7      | 7     7     | 
counts: {'hard': 27, 'main ok': 15, 'open19': 1, 'silent': 35, 'ool': 5}

rows where C++23 or the constexpr form (`constexpr int r = ...`) answers otherwise than the table, per compiler:
  clang22 c++23 rt: l05_explicit_object=7
  clang22 c++20 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ
  clang22 c++23 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ, l05_explicit_object=7
  clang19 c++23 rt: l05_explicit_object=7
  clang19 c++20 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ
  clang19 c++23 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ, l05_explicit_object=7
  gcc c++23 rt: none
  gcc c++20 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ
  gcc c++23 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ
  base22 c++23 rt: none
  base22 c++20 ce: k06_constexprness=REJ
  base22 c++23 ce: k06_constexprness=REJ
  base19 c++23 rt: none
  base19 c++20 ce: k06_constexprness=REJ
  base19 c++23 ce: k06_constexprness=REJ
  t3x22 c++23 rt: l05_explicit_object=7
  t3x22 c++20 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ
  t3x22 c++23 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ, l05_explicit_object=7
  t3x19 c++23 rt: l05_explicit_object=7
  t3x19 c++20 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ
  t3x19 c++23 ce: g14_block_fn_decl_dep=REJ, k06_constexprness=REJ, l05_explicit_object=7

Diagnostic text for the ill-formed rows (error and note lines, positions included, compared with clang at both levels): identical for
e02, e03, e06, k04 and k06 (constexpr form). Example, e02, all of clang 22, clang 19 and fixed kiln:
  8:35: error: object of type 'L<e::E>' cannot be compared because its 'operator==' is implicitly deleted
  3:41: note: explicitly defaulted function was implicitly deleted here
  3:33: note: defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'
Different: e04, the friend form. clang says "overload resolution selected deleted operator '=='" with candidate notes; kiln uses the
member wording above. This is an older wording gap already described in `cpp.include/pch-defaulted-cmp-errors.cpp`, not lookup.

The client's five programs (`-std=c++20` and `c++23`, `-fsyntax-only`): main is wrong on t50, ud50 and gl50 (rejects
valid code) and on t7 (accepts a `static_assert` that is false) and right on o50; with the change all five match clang 19 and 22 at
both levels. g++ rejects gl50.

All-headers units (every libstdc++ 14 header; every libc++ header, `-std=c++23 -fsyntax-only`): the diagnostics of main and of the fix
are identical, 0 errors.

Carriage: template in a header or an interface unit, instantiated in the consumer; 15 shapes; C++20; both levels gave the same output.
Columns: text / PCH / module kind 1 / kind 2 / kind 2 with image.
* main: 14 of the 15 shapes are wrong in all five columns; the 15th is `ool`, where main gives 50 and clang 7 (ruling 1).
* fix: 14 of the 15 match clang 22 (and 19) in all five columns; the 15th is `ool` (ruling 1).

## 3. The "yours to judge" items

* Sharing or a clone per instantiation. Peak RSS, `-std=c++23 -fsyntax-only -w`, 5 runs (2 to 4 with references recorded):
    all libstdc++ headers   main 103.9-104.4 MB   fix 103.6-104.4 MB
    all libc++ headers      main 112.0-112.6 MB   fix 112.0-112.5 MB
    all libstdc++ headers, `-fkiln-written-refs`   main 128.4-129.0 MB   fix 128.3-128.8 MB
    stress: 5100 instantiations of a defaulted `<=>` in namespace std after all headers   main 154-155 MB   fix 164 MB
    the same stress with `-fkiln-written-refs`     main 194 MB   fix 301 MB
  The clone does not show on real headers. `lookups` is small (about 2 KB per class in the stress unit); `ord_routes` is not (about
  19 KB per class). I would keep the clone of `lookups` and not clone `ord_routes`: its one consumer (written_refs_tokenless.rs:3059) can fall back to the
  pattern's entry (default.rs:712 also copies it, for an implicit `==`). That needs no new structure. NOT built yet.
* ADL at the instantiation is still added to the stored lookup: yes, rows a02, a06, l07.
* Pattern that is itself an instantiated member: works at two and three levels, for friends, member classes, out-of-class member
  definitions and member partial specializations: h01-h06, i04.
* Out-of-class `= default`: it does not go through the two places. `instantiate_out_of_line_defaulted` already copies `lookups`, so main
  finds the unqualified operator there (j01-j05), as g++ does. clang 19 and 22 do not: see ruling 1. It does not copy `ord_routes`: the
  written-reference row of j01 is `routes=incomplete` on main and with the change. One-line fix.
* PCH snapshot: both maps are in the snapshotted state already; nothing to change, all shapes right with `-include-pch`.
* Module image: `lookups` is carried (`defcmps` section), `ord_routes` is not (documented, fails closed). But the importer restores the
  section after the declaration loop, and that loop already completes the specializations the interface unit used. So with the plain
  change alone, a specialization that the interface unit itself instantiated still selected the wrong operator in the consumer, in
  image mode only (`inst_in_unit`, `used_in_unit`: 7 instead of 50). Restoring each entry when its record is declared corrects both.
  No format change: same bytes, read earlier. A lookup through a using-declaration is still not carried and falls back to replay.
* `<=>`: explicit, implicit `==`, synthesized from `<` and `==`, member and friend: b01-b06, c01-c05. All right with the change.
* Block-scope operator declarations: a plain copy names the PATTERN's block-scope function, and the program fails to link (g13, g14:
  undefined reference). clang maps each entry to the instantiation's declaration; the throwaway change does the same in
  `templ/subst/decls.rs`. A block-scope using-declaration's shadow must not be mapped: an earlier version of mine did and broke g02.

## 4. Changed written-reference output (needs golden review in phase 2)

* Block-scope using-declaration: the `defaulted-cmp-member` row's route changes from `ord(f<E>->operator==)` to `ord(f->operator==)`,
  the form main already prints for an operator expression in the same function template.
* Block-scope function declaration (g13, g14): the row goes from complete routes to `routes=incomplete`. That is a loss; the stored
  route key has to be mapped as well. To do in phase 2.
* spec/ast.md 18.16.4 says a specialization's comparison gets its routes from the walk inside the instantiation: to be rewritten.

## 5. Found beside it: a separate defect of main, not in templates

A defaulted secondary operator whose `==` or `<=>` is a NON-MEMBER found by ordinary lookup is wrongly deleted:
  struct L { int m; bool operator!=(const L&) const; };
  constexpr bool operator==(const L&, const L&) { return false; }
  bool L::operator!=(const L&) const = default;
  int main() { return L{} != L{} ? 7 : 50; }
clang 22, clang 19 and g++ exit 7. kiln main at both levels rejects: "defaulted 'operator!=' is implicitly deleted because this
non-rewritten comparison function would be the best match". The same for a forward-declared non-template, a friend `!=`, and `<` with a
non-member `<=>`. With a function-template `==`, level 22 accepts and level 19 rejects; that is row c06, the only row still open at
level 19. spec/ast.md 18.16.4 states that clang deletes the function in this case; the three compilers here accept it. I have not
looked for the cause.

## 6. Which side of the fast path the fix falls on

No image or snapshot format change and no new stored structure. But it is more than the two named places:
  (a) class/compare/default.rs, the capture guard: named in the brief;
  (b) the copy, made at the call of `act_on_instantiated_defaulted` in templ/subst/decls.rs, because the block-scope mapping needs the
      substitution;
  (c) bmi_image.rs and bmi_image/defcmp.rs: the importer restores the entries earlier;
  (d) planned, not built: `ord_routes` read from the pattern instead of cloned, its key mapped for block-scope functions, and copied for
      the out-of-class form (templ/class.rs).
(b) and (c) correct silent or link-time failures that (a) with a plain copy leaves. Unproved: that no golden, census or format test
moves; the format record test has not been run.

## 7. Rulings needed

1. Out-of-class `= default` in a class template (j01-j05). clang 19 and 22 use ADL only there: they select the ADL operator (7), or reject
   ("call to function 'operator==' that is neither visible in the template definition nor found by argument-dependent lookup"). g++ and
   main use the unqualified lookup (50), as [class.compare.default] reads and as clang itself does for the in-class form. My reading is a
   clang defect (the instantiated definition does not receive the stored lookups). Proposal: keep main's answer, with a row in
   docs/status/deviations.md and a test skipped under clang. Following clang would turn a right answer into a wrong selection.
2. GO for (b), (c) and (d) in this package?
3. Section 5: a package of its own, or included here because of row c06 at level 19? Proposal: its own.

## Appendix A: the carriage programs' results with the change

ns_global want=7 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
ns_sel want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
udir_ns want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
udecl_ns want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
friend want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
local_udir want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
local_udecl want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
gen_lambda want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
member_tmpl want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
member_tmpl_part want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
ool want=7 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
inst_in_unit want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
used_in_unit want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
block_decl want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
after want=50 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50

main, the same:

ns_global want=7 text: REJ[invalid operands to binary expression ('const e::E' and 'con] pch: REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=1): REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=2): REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=2 image): REJ[invalid operands to binary expression ('const e::E' and 'con]
ns_sel want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
udir_ns want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
udecl_ns want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
friend want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
local_udir want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
local_udecl want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
gen_lambda want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
member_tmpl want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
member_tmpl_part want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
ool want=7 text: run50 pch: run50 mod(kind=1): run50 mod(kind=2): run50 mod(kind=2 image): run50
inst_in_unit want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
used_in_unit want=50 text: run7 pch: run7 mod(kind=1): run7 mod(kind=2): run7 mod(kind=2 image): run7
block_decl want=50 text: REJ[invalid operands to binary expression ('const e::E' and 'con] pch: REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=1): REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=2): REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=2 image): REJ[invalid operands to binary expression ('const e::E' and 'con]
after want=50 text: REJ[invalid operands to binary expression ('const e::E' and 'con] pch: REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=1): REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=2): REJ[invalid operands to binary expression ('const e::E' and 'con] mod(kind=2 image): REJ[invalid operands to binary expression ('const e::E' and 'con]

## Appendix B: the programs (first line = the row's comment)

--- a01_member_nondep
// form 1
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { e::E m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- a02_member_dep
// form 2
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- a03_friend_nondep
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { e::E m; friend bool operator==(const L&, const L&) = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- a04_friend_dep
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- a05_ctl_nontemplate
// control
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
struct L { e::E m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L{} == L{} ? 7 : 50; return r; }

--- a06_ctl_adl
// control
namespace f { struct F { int v; }; constexpr bool operator==(F, F) { return true; } }
template <class T> struct L { f::F m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- a07_ne_from_eq
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} != L<e::E>{} ? 50 : 7; return r; }

--- b01_spaceship_member
// auto <=>
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} < L<e::E>{{2}} ? 7 : 50; return r; }

--- b02_spaceship_implicit_eq
// implicit == of a defaulted <=>
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50; return r; }

--- b03_spaceship_friend
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; friend auto operator<=>(const L&, const L&) = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} < L<e::E>{{2}} && L<e::E>{{1}} == L<e::E>{{1}} ? 7 : 50; return r; }

--- b04_synth_three_way
// synthesized from < and ==
#include <compare>
namespace e { struct E { int v; }; }
constexpr bool operator<(e::E a, e::E b) { return a.v < b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; std::weak_ordering operator<=>(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} < L<e::E>{{2}} && L<e::E>{{2}} > L<e::E>{{1}} ? 7 : 50; return r; }

--- b05_synth_three_way_friend
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr bool operator<(e::E a, e::E b) { return a.v < b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { e::E m; friend std::weak_ordering operator<=>(const L&, const L&) = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{{1}} < L<int>{{2}} && L<int>{{1}} == L<int>{{1}} ? 7 : 50; return r; }

--- b06_spaceship_nondep
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { e::E m; std::strong_ordering operator<=>(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{{1}} < L<int>{{2}} ? 7 : 50; return r; }

--- c01_secondary_ne
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator!=(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} != L<e::E>{{2}} ? 7 : 50; return r; }

--- c02_secondary_lt
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator<(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} < L<e::E>{{2}} ? 7 : 50; return r; }

--- c03_secondary_le
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator<=(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} <= L<e::E>{{2}} ? 7 : 50; return r; }

--- c04_secondary_gt
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator>(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{2}} > L<e::E>{{1}} ? 7 : 50; return r; }

--- c05_secondary_ge
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; auto operator<=>(const L&) const = default; bool operator>=(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{2}} >= L<e::E>{{1}} ? 7 : 50; return r; }

--- c06_secondary_ne_nonmember
// the == that a defaulted != uses is a global template, hidden from ADL
namespace e { template <class T> struct L; }
template <class T> constexpr bool operator==(const e::L<T>&, const e::L<T>&);
namespace e { template <class T> struct L { T m; bool operator!=(const L&) const = default; }; }
template <class T> constexpr bool operator==(const e::L<T>&, const e::L<T>&) { return false; }
#ifndef CE
#define CE
#endif
int main() { CE int r = e::L<int>{} != e::L<int>{} ? 7 : 50; return r; }

--- d01_base
// base subobject, nondependent
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L : e::E { bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- d02_base_dep
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L : T { bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- d03_array
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m[3]; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- d04_array2
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { e::E m[2][3]; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- e01_enclosing_ns
// 
namespace e { struct E { int v; }; }
namespace o { constexpr bool operator==(e::E, e::E) { return true; }
namespace i { template <class T> struct L { T m; bool operator==(const L&) const = default; }; } }
#ifndef CE
#define CE
#endif
int main() { CE int r = o::i::L<e::E>{} == o::i::L<e::E>{} ? 7 : 50; return r; }

--- e02_after_template
// declared after the template: ill-formed
namespace e { struct E { int v; }; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- e03_after_template_nondep
// 
namespace e { struct E { int v; }; }
template <class T> struct L { e::E m; bool operator==(const L&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- e04_after_friend
// 
namespace e { struct E { int v; }; }
template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; };
constexpr bool operator==(e::E, e::E) { return true; }
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- e05_after_sel
// declared in the template namespace AFTER the template: not found, 7
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace q { template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(const E&, const E&) { return false; } }
#ifndef CE
#define CE
#endif
int main() { CE int r = q::L<E>{} == q::L<E>{} ? 7 : 50; return r; }

--- e06_hidden
// hidden by a nearer operator==: deleted
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E, e::E) { return true; }
namespace h { struct Z {}; constexpr bool operator==(Z, Z) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = h::L<e::E>{} == h::L<e::E>{} ? 7 : 50; return r; }

--- e07_hidden_sel
// n::== hidden: the ADL one, 7
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
namespace h { struct Z {}; constexpr bool operator==(Z, Z) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; } }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::h::L<E>{} == n::h::L<E>{} ? 7 : 50; return r; }

--- f01_ns_sel
// wrong selection with a class template
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- f02_udecl_ns
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using n::operator==; template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = p::L<E>{} == p::L<E>{} ? 7 : 50; return r; }

--- f03_udir_ns
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using namespace n; template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = p::L<E>{} == p::L<E>{} ? 7 : 50; return r; }

--- f04_udir_ns_after
// directive after the template: not seen, 7
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { template <class T> struct L { T m; bool operator==(const L&) const = default; }; using namespace n; }
#ifndef CE
#define CE
#endif
int main() { CE int r = p::L<E>{} == p::L<E>{} ? 7 : 50; return r; }

--- f05_udir_ns_friend
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using namespace n; template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = p::L<E>{} == p::L<E>{} ? 7 : 50; return r; }

--- g01_local_udir_block
// form 3
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<int>(); return r; }

--- g02_local_udecl_block
// ud50
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using n::operator==; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<int>(); return r; }

--- g03_local_nontemplate
// control o50
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
constexpr int f() { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f(); return r; }

--- g04_local_dep_member
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<E>(); return r; }

--- g05_local_generic_lambda
// gl50
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; auto g = [](auto x) { struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(1); }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<int>(); return r; }

--- g06_local_plain_lambda
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; auto g = [] { struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(); }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<int>(); return r; }

--- g07_generic_lambda_nontemplate_fn
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
constexpr int f() { using namespace n; auto g = [](auto x) { struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(1); }
#ifndef CE
#define CE
#endif
int main() { CE int r = f(); return r; }

--- g08_local_in_memfn
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> struct S { constexpr int f() const { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; } };
#ifndef CE
#define CE
#endif
int main() { CE int r = S<int>{}.f(); return r; }

--- g09_local_in_memtmpl
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> struct S { template <class U> constexpr int f() const { using namespace n; struct L { T e; U u; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; } };
#ifndef CE
#define CE
#endif
int main() { CE int r = S<E>{}.f<int>(); return r; }

--- g10_alias_lambda
// lambda in an alias template
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> using A = decltype([] { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; });
#ifndef CE
#define CE
#endif
int main() { CE int r = A<int>{}(); return r; }

--- g11_var_template
// variable template
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int v = [] { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }();
#ifndef CE
#define CE
#endif
int main() { CE int r = v<int>; return r; }

--- g12_dmi
// default member initializer
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> struct S { int x = [] { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }(); };
#ifndef CE
#define CE
#endif
int main() { CE int r = S<int>{}.x; return r; }

--- g13_block_fn_decl
// block-scope function declaration, same signature
namespace e { struct E { int v; }; }
template <class T> constexpr int f() { constexpr bool operator==(const e::E&, const e::E&); struct L { e::E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
constexpr bool operator==(const e::E&, const e::E&) { return false; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<int>(); return r; }

--- g14_block_fn_decl_dep
// block-scope DEPENDENT function declaration: the found function must be the instantiated one
namespace e { struct E { int v; }; }
template <class T> int f() { bool operator==(const T&, const T&); struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
bool operator==(const e::E&, const e::E&) { return false; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<e::E>(); return r; }

--- g15_local_nested_class
// member class of a local class
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct O { struct L { T e; bool operator==(const L&) const = default; }; }; return typename O::L{} == typename O::L{} ? 7 : 50; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<E>(); return r; }

--- g16_local_friend
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { T e; auto operator<=>(const L&) const = delete; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<E>(); return r; }

--- g17_inner_block
// directive only in the inner block
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { { using namespace n; struct L { T e; bool operator==(const L&) const = default; }; if (!(L{} == L{})) return 50; } struct M { T e; bool operator==(const M&) const = default; }; return M{} == M{} ? 7 : 51; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<E>(); return r; }

--- g18_after_block
// directive at the use only: 7
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { struct M { T e; bool operator==(const M&) const = default; }; { using namespace n; return M{} == M{} ? 7 : 50; } }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<E>(); return r; }

--- h01_member_class
// member class of a class template
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { struct L { T m; bool operator==(const L&) const = default; }; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L{} == n::S<E>::L{} ? 7 : 50; return r; }

--- h02_member_template
// member class template
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L { T m; U u; bool operator==(const L&) const = default; }; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50; return r; }

--- h03_member_template_deep
// three levels
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct M { template <class V> struct L { T m; U u; V v; bool operator==(const L&) const = default; }; }; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::M<int>::L<char>{} == n::S<E>::M<int>::L<char>{} ? 7 : 50; return r; }

--- h04_member_template_friend
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L { T m; U u; friend bool operator==(const L&, const L&) = default; }; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50; return r; }

--- h05_member_class_ool
// member class defined out of class
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { struct L; }; template <class T> struct S<T>::L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L{} == n::S<E>::L{} ? 7 : 50; return r; }

--- h06_member_template_ool
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L; }; template <class T> template <class U> struct S<T>::L { T m; U u; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50; return r; }

--- i01_partial_spec
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L; template <class T> struct L<T*> { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E*>{} == n::L<E*>{} ? 7 : 50; return r; }

--- i02_explicit_spec
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L; template <> struct L<E> { E m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- i03_partial_after
// operator between primary and partial spec
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L<T*> { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E*>{} == n::L<E*>{} && !(n::L<E>{} == n::L<E>{}) ? 1 : (n::L<E*>{} == n::L<E*>{} ? 7 : 50); return r; }

--- i04_member_tmpl_partial
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L; template <class U> struct L<U*> { T m; U u; bool operator==(const L&) const = default; }; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L<int*>{} == n::S<E>::L<int*>{} ? 7 : 50; return r; }

--- i05_explicit_inst
// explicit instantiation
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; }; template struct L<E>; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- j01_ool_default
// out-of-class = default
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <class T> constexpr bool L<T>::operator==(const L&) const = default; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- j02_ool_between
// operator between the declaration and the = default
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
constexpr bool operator==(const E&, const E&) { return false; }
template <class T> constexpr bool L<T>::operator==(const L&) const = default; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- j03_ool_global
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <class T> constexpr bool L<T>::operator==(const L&) const = default;
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- j04_ool_member_template
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct S { template <class U> struct L { T m; U u; constexpr bool operator==(const L&) const; }; };
template <class T> template <class U> constexpr bool S<T>::L<U>::operator==(const L&) const = default; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50; return r; }

--- j05_ool_spaceship
// 
#include <compare>
namespace e { struct E { int v; }; }
constexpr std::strong_ordering operator<=>(e::E a, e::E b) { return a.v <=> b.v; }
constexpr bool operator==(e::E a, e::E b) { return a.v == b.v; }
template <class T> struct L { T m; constexpr std::strong_ordering operator<=>(const L&) const; };
template <class T> constexpr std::strong_ordering L<T>::operator<=>(const L&) const = default;
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{{1}} < L<e::E>{{2}} ? 7 : 50; return r; }

--- k01_requires
// 
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
template <class T> concept C = requires(T a) { a == a; };
#ifndef CE
#define CE
#endif
int main() { CE int r = C<L<e::E>> ? 7 : 50; return r; }

--- k02_equality_comparable
// 
#include <concepts>
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = std::equality_comparable<L<e::E>> ? 7 : 50; return r; }

--- k03_requires_after
// operator after the template: not comparable, 50
namespace e { struct E { int v; }; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
template <class T> concept C = requires(T a) { a == a; };
#ifndef CE
#define CE
#endif
int main() { CE int r = C<L<e::E>> ? 7 : 50; return r; }

--- k04_noexcept
// F operator is after L: ill-formed
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E, e::E) noexcept(false) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
namespace e { struct F { int v; }; }
constexpr bool operator==(e::F, e::F) noexcept { return true; }
#ifndef CE
#define CE
#endif
int main() { CE int r = (noexcept(L<e::E>{} == L<e::E>{}) ? 1 : 0) + (noexcept(L<e::F>{} == L<e::F>{}) ? 1 : 0); return r; }

--- k05_noexcept_sel
// exception specification follows the selection
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) noexcept { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = noexcept(n::L<E>{} == n::L<E>{}) ? 7 : 50; return r; }

--- k06_constexprness
// non-constexpr operator selected: constexpr mode is ill-formed
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { inline bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- l01_multi_inst
// several instantiations: 15
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f(int k) { using namespace n; struct L { E e; T t; bool operator==(const L&) const = default; }; return L{} == L{} ? k : 5; }
#ifndef CE
#define CE
#endif
int main() { CE int r = f<int>(1) + f<char>(1) + f<long>(1); return r; }

--- l02_nested_inst
// 57 = 50 + 7
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct A { T m; bool operator==(const A&) const = default; }; }
namespace z { template <class T> struct B { T m; bool operator==(const B&) const = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = (z::B<n::A<E>>{} == z::B<n::A<E>>{} ? 7 : 50) + (z::B<E>{} == z::B<E>{} ? 7 : 50); return r; }

--- l03_constrained
// 
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const requires (sizeof(T) > 1) = default; }; }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- l04_template_op
// the global operator is itself a template
namespace e { template <class T> struct E { T v; }; }
template <class T> constexpr bool operator==(e::E<T>, e::E<T>) { return true; }
template <class T> struct L { e::E<T> m; bool operator==(const L&) const = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<int>{} == L<int>{} ? 7 : 50; return r; }

--- l05_explicit_object
// C++23
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(this const L&, const L&) = default; };
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- l06_ns_reopen_sel
// a later overload is not seen
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; auto operator<=>(const L&) const = delete; friend bool operator==(const L&, const L&) = default; }; }
namespace n { constexpr bool operator==(const E&, E&) { return true; } }
#ifndef CE
#define CE
#endif
int main() { CE int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- l07_adl_later
// ADL at the instantiation is still added
namespace e { struct E { int v; }; }
struct Q {}; constexpr bool operator==(Q, Q) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
namespace e { constexpr bool operator==(E, E) { return true; } }
#ifndef CE
#define CE
#endif
int main() { CE int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

## Appendix C: the carriage headers (the interface unit wraps the same text in `export module m; export { ... }`)

--- ns_global
#pragma once
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
int main() { int r = L<e::E>{} == L<e::E>{} ? 7 : 50; return r; }

--- ns_sel
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
int main() { int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- udir_ns
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using namespace n; template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
int main() { int r = p::L<E>{} == p::L<E>{} ? 7 : 50; return r; }

--- udecl_ns
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using n::operator==; template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
int main() { int r = p::L<E>{} == p::L<E>{} ? 7 : 50; return r; }

--- friend
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; }; }
int main() { int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- local_udir
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
int main() { int r = f<E>(); return r; }

--- local_udecl
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using n::operator==; struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
int main() { int r = f<E>(); return r; }

--- gen_lambda
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; auto g = [](auto x) { struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(1); }
int main() { int r = f<E>(); return r; }

--- member_tmpl
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L { T m; U u; bool operator==(const L&) const = default; }; }; }
int main() { int r = n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50; return r; }

--- member_tmpl_part
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L { T m; U u; bool operator==(const L&) const = default; }; }; using SE = S<E>; inline SE se{}; }
int main() { int r = n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50; return r; }

--- ool
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; constexpr bool operator==(const L&) const; };
template <class T> constexpr bool L<T>::operator==(const L&) const = default; }
int main() { int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- inst_in_unit
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; }; inline L<E> le{}; }
int main() { int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- used_in_unit
#pragma once
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; }; inline int ue() { return L<E>{} == L<E>{} ? 7 : 50; } }
int main() { int r = n::L<E>{} == n::L<E>{} ? 7 : 50; return r; }

--- block_decl
#pragma once
namespace e { struct E { int v; }; }
template <class T> int f() { bool operator==(const T&, const T&); struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
inline bool operator==(const e::E&, const e::E&) { return false; }
int main() { int r = f<e::E>(); return r; }

--- after
#pragma once
namespace e { struct E { int v; }; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
template <class T> concept C = requires(T a) { a == a; };
int main() { int r = C<L<e::E>> ? 7 : 50; return r; }

## Appendix D: the throwaway change

diff --git a/crates/kiln_sema/src/bmi_image.rs b/crates/kiln_sema/src/bmi_image.rs
index 6925a2b30..3fe239903 100644
--- a/crates/kiln_sema/src/bmi_image.rs
+++ b/crates/kiln_sema/src/bmi_image.rs
@@ -7661,6 +7661,9 @@ impl Sema<'_, '_> {
             }
             debug_assert_eq!(ids.len(), i);
             ids.push(d);
+            // WP-5557: before a record that completes a specialization of
+            // its class copies it.
+            self.image_defaulted_cmp(img, i as u32, &ids, main);
             // WP-5134: as sema links it, once declared.
             if let Ok(k) = img.pattern_friend_links.binary_search_by_key(&(i as u32), |&(f, _)| f) {
                 let p = ids[img.pattern_friend_links[k].1 as usize];
@@ -7899,7 +7902,6 @@ impl Sema<'_, '_> {
         // (WP-5042; WP-5041 row 16).
         self.drop_shadowed_token_less(tl_from, tl_to);
         self.image_spec_defaults_and_messages(img, &ids, &params_all, main);
-        self.image_defaulted_cmps(img, &ids, main);
         self.image_explicit_insts(img, &mut tys, &ids, main);
         self.image_mark_specs(img, &ids, main);
         self.image_fn_spec_uses(img, &ids, main);
diff --git a/crates/kiln_sema/src/bmi_image/defcmp.rs b/crates/kiln_sema/src/bmi_image/defcmp.rs
index e75bafd90..e743647a4 100644
--- a/crates/kiln_sema/src/bmi_image/defcmp.rs
+++ b/crates/kiln_sema/src/bmi_image/defcmp.rs
@@ -169,18 +169,27 @@ pub(super) fn validate_defaulted_cmps(img: &Image) -> Res<()> {
 }
 
 impl Sema<'_, '_> {
-    /// Puts back what sema keeps beside the image's defaulted
-    /// comparisons, before anything uses them.
-    pub(super) fn image_defaulted_cmps(&mut self, img: &Image, ids: &[DeclId], main: &Locs) {
-        for c in &img.defcmps.recs {
-            let f = ids[c.rec as usize];
-            let first = self.ast.first(f);
-            let _ = self.special.cmp.default_loc.insert(first, (f, main.get(c.kw)));
-            if let Some(l) = &c.lookups {
-                let found: Vec<(DeclId, DeclId)> =
-                    l.iter().map(|&x| (ids[x as usize], ids[x as usize])).collect();
-                let _ = self.special.cmp.lookups.insert(first, found);
-            }
+    /// Puts back what sema keeps beside defaulted comparison `rec`, if it
+    /// is one, once it is declared: a later record can complete a
+    /// specialization of its class, whose instantiated comparison takes
+    /// the pattern's lookups (WP-5557). The lookups' records come before
+    /// it (`Writer::defaulted_cmp`).
+    pub(super) fn image_defaulted_cmp(
+        &mut self,
+        img: &Image,
+        rec: u32,
+        ids: &[DeclId],
+        main: &Locs,
+    ) {
+        let Ok(k) = img.defcmps.recs.binary_search_by_key(&rec, |c| c.rec) else { return };
+        let c = &img.defcmps.recs[k];
+        let f = ids[rec as usize];
+        let first = self.ast.first(f);
+        let _ = self.special.cmp.default_loc.insert(first, (f, main.get(c.kw)));
+        if let Some(l) = &c.lookups {
+            let found: Vec<(DeclId, DeclId)> =
+                l.iter().map(|&x| (ids[x as usize], ids[x as usize])).collect();
+            let _ = self.special.cmp.lookups.insert(first, found);
         }
     }
 }
diff --git a/crates/kiln_sema/src/class/compare/default.rs b/crates/kiln_sema/src/class/compare/default.rs
index 05e289332..017ac81ae 100644
--- a/crates/kiln_sema/src/class/compare/default.rs
+++ b/crates/kiln_sema/src/class/compare/default.rs
@@ -105,7 +105,7 @@ impl Sema<'_, '_> {
         self.ast.decls.mark_function(f, FnSpec::new().with_defaulted(Defaulted::Explicit));
         let first = self.ast.first(f);
         let _ = self.special.cmp.default_loc.insert(first, (f, loc));
-        if self.inst.stack.is_empty() {
+        if self.inst.stack.is_empty() && !self.special.cmp.lookups.contains_key(&first) {
             self.capture_cmp_lookups(f);
         }
         let lex = self.ast.decls.lexical_ctx(f);
diff --git a/crates/kiln_sema/src/templ/subst/decls.rs b/crates/kiln_sema/src/templ/subst/decls.rs
index 6fc1df1f2..c3b8df29d 100644
--- a/crates/kiln_sema/src/templ/subst/decls.rs
+++ b/crates/kiln_sema/src/templ/subst/decls.rs
@@ -1572,12 +1572,35 @@ impl Substituter<'_, '_, '_> {
                 // pattern's `default` keyword.
                 let first = self.sema.ast.first(d);
                 let at = self.sema.special.cmp.default_loc.get(&first).map_or(loc, |&(_, l)| l);
+                self.carry_cmp_lookups(f, d, loc);
                 self.sema.act_on_instantiated_defaulted(f, d, at);
             }
         }
         Ok(r)
     }
 
+    /// The operator lookups captured at pattern comparison `d`'s
+    /// `= default` are instantiation `f`'s too ([class.compare.default]/1;
+    /// clang `SubstDefaultedFunction`): a block-scope operator declaration
+    /// of the pattern becomes this instantiation's.
+    fn carry_cmp_lookups(&mut self, f: DeclId, d: DeclId, loc: Loc) {
+        let (pfirst, first) = (self.sema.ast.first(d), self.sema.ast.first(f));
+        let Some(mut found) = self.sema.special.cmp.lookups.get(&pfirst).cloned() else { return };
+        for (t, x) in &mut found {
+            // Only the function, as clang: a using-declarator's shadow in
+            // a block is not a declaration of the instantiation.
+            let direct = *x == *t;
+            *t = self.find_instantiated_decl(*t, loc).unwrap_or(*t);
+            if direct {
+                *x = *t;
+            }
+        }
+        let _ = self.sema.special.cmp.lookups.insert(first, found);
+        if let Some(r) = self.sema.special.cmp.ord_routes.get(&pfirst).cloned() {
+            let _ = self.sema.special.cmp.ord_routes.insert(first, r);
+        }
+    }
+
     /// A friend defined in the class: its definition is instantiated
     /// from the pattern `d` when used ([temp.inst]/4, clang's
     /// `isThisDeclarationInstantiatedFromAFriendDefinition`).
