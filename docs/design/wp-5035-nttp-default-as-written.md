# WP-5035 design: keep multi-template NTTP defaults as written `UnresolvedLookupExpr`

## 1. Problem

WP-5027 retargets the written-reference entry of a function template-id used as
a non-type template argument (`m<int>` -> `m<int, double>`) to match `[over.over]`
resolution and codegen. However, `written_refs_accounting::every_name_expression_joins_its_entry`
fails on 12 sites in `tests/conformance/written_refs/nttp-template-id-retarget.cpp`:

- Namespace templates: `15:36` (`kd`), `17:36` (`CD`), `21:36` (`vd`),
  `22:36` (`Ad`), `61:36` (`kud` `um<int>`).
- Member and pointer-to-member templates: `27:38` (`S::k` `sm<int>`),
  `35:43` (`kmd` `&M::mf<int>`), `106-109:38` (`MemberTmpl::{v,A,In,f}`),
  `115:38` (`CrossOuter::In`).

All 12 sites are non-dependent NTTP default template arguments (0 of 12 are
explicit arguments; explicit arguments already replace the written argument
expression via `resolved_written_arg`).

The mismatch occurs because Kiln's template-id parser eagerly ran
`resolve_single_template_id` while parsing the default argument, storing an
early `DeclRefExpr(m<int>)` in `TemplateTables::defaults` while stashing the
underlying `UnresolvedLookupExpr` in transient `Sema::ovl.template_id_refs`.
When a use later retargeted the written-reference entry to `m<int, double>`, the
`DeclRefExpr` in `TemplateTables::defaults` still named `m<int>`, violating the
AST-to-written-reference join (`spec/ast.md` §18.11.1).

## 2. Options considered

### Option (a): keep stored defaults as written `UnresolvedLookupExpr` (chosen)

Do not eagerly resolve a multi-template function template-id inside a non-type
template parameter default argument (at parse time in `parse_non_type_param`,
and when redeclaring a member template's parameter defaults in
`templ/member.rs`). Store the written `UnresolvedLookupExpr` (preserving `&` and
parentheses) in `TemplateTables::defaults`, and never mutate
`TemplateTables::defaults` on use.

Each use converts the stored `UnresolvedLookupExpr` against the target NTTP type
via `[over.over]` (`resolve_address_of_overloaded`), producing a fresh converted
`DeclRefExpr(m<int, double>)` for that use's template argument without touching
the shared default:

1. **Matches Clang and `templ/args.rs`:** Clang represents
   `template <void (*P)(int, double) = m<int>>` with `UnresolvedLookupExpr` in
   the default `TemplateArgument`, matching plain overloaded names (`plain_h`)
   and the invariant in `templ/args.rs` ("Keep `TemplateTables::defaults` as the
   written `UnresolvedLookupExpr` (matching clang and keeping AST/PCH/BMI
   independent of use order), and patch only `written_refs`").
2. **Use-order and flag invariance:** Because `TemplateTables::defaults` is
   never mutated, `-ast-dump` is byte-identical before and after any use, across
   different use orders, and with written-reference recording on or off.
3. **PCH and BMI round-trip:** `UnresolvedLookupExpr` serializes the full
   candidate set and explicit template arguments natively in AST, PCH, and BMI
   (whereas transient `Sema::ovl.template_id_refs` is empty after import).
   Written-reference resolution falls back to carried `PatternNode::Expr`,
   `pattern_udir`, and `spec_ord_routes` so exported templates resolve to the
   same entry and AST after PCH or BMI import.
4. **Unused defaults stay accounted and `[temp.param]/13` is preserved:** An
   unused default keeps its `UnresolvedLookupExpr` and its dependent/pending
   written-reference entry with candidate definitions and lookup provenance,
   never silently missing and never diagnosed until a bad use.
5. **Dependent parameter types stay per-specialization:** For
   `template <typename Sig, Sig P = m<int>> struct Vary {}`, the stored default
   stays `UnresolvedLookupExpr`, the primary entry stays dependent, and each
   specialization (`Vary<void(*)(int)>`, `Vary<void(*)(int, double)>`) resolves
   independently and records its own `SpecRef` / `SubstRef` row.
6. **Join holds:** `TemplateTables::defaults` holds `UnresolvedLookupExpr`
   (matching `plain_h`), every converted use holds its own resolved
   `DeclRefExpr(m<int, double>)`, and `every_name_expression_joins_its_entry`
   passes with zero mismatches.
7. **Controls unchanged:** Single-template template-ids (`single_f<int>`) have
   only one function template in the overload set, so they still resolve early
   to `DeclRefExpr` with complete routes and no key. Plain overloaded function
   names (`plain_h`) are unaffected.

### Option (b): rewrite the stored `DeclRefExpr` in `TemplateTables::defaults` (rejected)

Two variants of rewriting the stored default were considered and rejected:

- **Rewrite on first use:** Mutates shared `TemplateTables::defaults` when a
  default is first instantiated, making `-ast-dump` differ before vs. after a
  use and violating the use-order invariance documented in `templ/args.rs`.
- **Rewrite eagerly at template definition time:** Violates `[temp.param]/13`,
  which forbids converting, instantiating, or diagnosing an unused default
  template argument when the template is declared (e.g.
  `template <void (*P)(int, double) = only1<int>> struct Unused {};` is valid
  C++ if never used). It also cannot handle dependent parameter types
  (`Vary<Sig, Sig P = m<int>>`) and fails across PCH/BMI import once transient
  `ovl.template_id_refs` is gone.

## 3. Summary of changes

- `TemplateState::nttp_default_parse` (`#[snap(skip)]`) set around NTTP default
  expression parsing in `parse_non_type_param`.
- `Sema::resolve_single_template_id` defers early resolution for
  `ule_has_multiple_function_templates(e)` while `nttp_default_parse` or
  `member_head_default` is active.
- `Sema::is_retargetable_template_id` recognizes deferred `UnresolvedLookupExpr`
  template-ids directly (in addition to `ovl.template_id_refs`), making it work
  after PCH/BMI import.
- `Sema::resolve_written_ref`, `Sema::resolve_pending_written_ref`, and
  `Sema::finish_written_name_lookup` handle carried `PatternNode::Expr` and
  `pattern_udir` / `spec_ord_routes` so PCH and BMI imports resolve the same
  entry with identical provenance and routes.
- `bmi_image/templ.rs` and `bmi_image/refs.rs` keep NTTP defaults in
  `img.texprs` (`sect = true`) so specializations instantiated inside a module
  interface never lose member-template defaults, while `ref_nodes` carries
  `PatternNode::Expr` for `sect = true` NTTP defaults via `NodeRec::Decl`
  pointing to the `NonTypeTemplateParm` record.
- `Sema::note_retargetable_default_resolved` records per-specialization and
  keyed rows for dependent-parameter deferred defaults (`Vary`, `VaryU`,
  `kd_dep`) without mutating the primary entry or `TemplateTables::defaults`.
