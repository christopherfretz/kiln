# Precompiled headers

This is the contract of a kiln precompiled header (PCH): what the file
holds, what a producer writes, and what a consumer does with it. The
command-line surface that makes a compile a producer or a consumer
(`-x c++-header`, `-emit-pch`, `-include-pch`, the `-include` probe,
`-include-pch <dir>`, `-fno-validate-pch`, CMake's command lines) is in
spec/driver.md "Precompiled headers". The snapshot's encoding is in
spec/snap.md. Every statement below names the test that checks it;
paths are relative to `crates/kiln_driver/` unless they say otherwise.

The rule a consumer follows is [cpp.include]/2: a compile with
`-include-pch p.pch` behaves as if the header `p.pch` was built from
were `-include`d. kiln reaches that state in one of two ways:

- **restore**: it decodes the PCH's *snapshot*, the whole front-end state
  at the end of the header, and goes on with the main file;
- **replay**: it processes the header again, as if `-include`d.

A restore is the default. A replay is the fallback, and is always
correct: every reason not to restore (below, "Consumer") ends in a
replay or in an error that says the PCH must be rebuilt, never in a
compile against a state that differs from the header's.

**Trust.** A PCH is a trusted build artifact, tied to the exact kiln
build that wrote it and to its input files. kiln checks that it is the
file it wrote (checksums), that it was written by this build (the
record's `kiln` line, the snapshot's format version and schema hash),
that the configuration is the one it was built with (the identity),
and that its inputs have not changed (the file check). Nothing in it is
checked beyond that: a file crafted to pass those checks is not
defended against beyond what spec/snap.md "Threat model" says of any
decode (bounded counts, no panic, no unbounded allocation). Do not
consume a PCH from a source you would not take a compiler from.

## File layout

A kiln PCH is a text record followed by a binary section block:

```
KILNPCH 2 ... end <checksum>\n        the record (UTF-8 text)
<section block>                       bmi::write_sections + checksum
```

### The record (`KILNPCH 2`)

The record is UTF-8 text, one field per line. Values are tab-separated,
with `\\`, `\t`, `\n` and `\r` escaped. It is written atomically (a
temporary file, then a rename; spec/modules.md §11.3 "Written
atomically" has the paths that are not regular files). Lines, in order:

```
KILNPCH 2                               magic and format version
kiln <version> <commit|-> -fclang-compat=<N>
cwd <producer's working directory>
main <the header, as spelled>
include <a -include of the producer>    (0 or more, in order)
pch_boundary <1-based include count>    (0 or more, chained PCHs only, strictly increasing)
opt b\t<option>\t0|1                    a language option (bool)
opt v\t<option>\t<value>                a language option (value)
target <triple>
macro D\t<name>\t<definition>           -D/-U of the producer, in order
macro U\t<name>
file <size>\t<mtime ns>\t<fnv1a64 hex>\t<0|1 system>\t<spelled>\t<absolute>
image <length>\t<block checksum hex>    (with a section block)
end <fnv1a64 hex of every byte before this line>
<the section block: <length> bytes>
```

The text runs up to and including the `end` line; only the text has to
be UTF-8. Without an `image` line, any byte after `end` makes the record
corrupt ("trailing bytes"). With one, the bytes after `end` must be
exactly the section block, with that length and checksum. (The keyword
`image` is historical: the line frames the section block.) Tests:
`src/pch.rs` `record_round_trip`; `tests/pch_snapshot_fuzz.rs`
`framing_and_streamed_body_damage`.

The `file` lines list every file the producer read (the dependency list
`-MD` writes), with each file's size, modification time (nanoseconds
since the Unix epoch, taken before the file is read; 0 when the file
system has none) and FNV-1a 64 content hash. An unknown line, a missing
field or a bad checksum makes the record corrupt. Another `KILNPCH`
version is "older" (1, what kiln 1.0 and 1.1 wrote before the
modification time and the block checksum) or "newer"
(`src/pch.rs` `record_round_trip`; `tests/pch_snapshot.rs`
`cross_version`). The language options are those of the module-file
fingerprint (spec/modules.md §11.4), named as clang names them: the
standard levels, `char8_t keyword`, GNU extensions, exceptions, RTTI,
freestanding, signed char, short enum types, sized deallocation,
aligned allocation, the maximum alignment guaranteed by
`::operator new(size_t)`, C++26 reflection, the
reflection mangling, and the optimization level.

A consumer reads the record as a stream (WP-1401): the text whole, then
the section block in pieces through its checksum and the block's own,
leaving the block in the file. The checks, their order and their
verdicts are those of a read of the whole file (`src/pch.rs`
`streamed_record_reads_as_a_whole_one`).

### The section block

`bmi::write_sections` (crates/kiln_pp/src/bmi.rs), the module files'
kind-2 section block without the capsule:

```
u32 count                               little-endian, at least 1
count x { u32 tag; u32 length; length bytes }   by strictly increasing tag
u64 block checksum                      bmi::block_checksum of what precedes
```

`bmi::block_checksum` is word-wise (four lanes of 8-byte words, the
tail through FNV-1a), so it runs at memory speed over a section of tens
of megabytes; a change of any byte or of the length changes it.
`bmi::section_ranges` checks the checksum and returns each section's
tag and byte range; `bmi::section_table` reads the same table from a
block whose checksum was checked while it was streamed, reading only the
count and each tag and length. Both refuse a truncated block, a count
or length larger than the bytes left, a zero count, a tag of 0 or above
`bmi::SECTION_MAX`, and tags out of order. A damaged block is the
error `malformed or corrupted precompiled file` (never a guess):
`tests/pch_decls.rs` `damaged_section_block_is_an_error`,
`tests/pch_snapshot_fuzz.rs` `framing_and_streamed_body_damage`.

A kiln 1.2 PCH has one section, tag 4 (`bmi::SECTION_SNAPSHOT`). Tags
1 to 3 are the module files' (spec/modules.md §11.11, §11.13); a PCH
block holding them is read and they are ignored.

### The snapshot section

```
"KILNSNAP"                              8 bytes, the magic
u32 FORMAT_VERSION                      little-endian (now 401)
kiln_snap stream: u64 SCHEMA_HASH, identity, lookup log
kiln_snap stream: the roots
```

- The magic and `pch_snapshot::FORMAT_VERSION` are checked before
  anything is decoded: a section shorter than 12 bytes is `its section
  is truncated (no header)`, another magic `its section is not a kiln
  snapshot (bad magic)`, another version `its section has format version
  N, expected 8` (`src/pch_snapshot.rs` `tests::section_header`;
  `tests/pch_snapshot.rs` `section_header`, `cross_version`).
- The head's stream holds `pch_snapshot::SCHEMA_HASH` (u64), the
  identity (a list of `(component, text)` pairs, "Identity" below) and
  the prefix's lookup log (`kiln_pp::LookupLog`, "Lookup-tolerant search
  path" below). It is a stream of its own, so the roots' sharing table
  starts with the roots.
- The roots' stream holds, in this order, the source manager, the
  interner, the diagnostics engine, the preprocessor and `Sema` with its
  AST and Oven (spec/snap.md "Whole-compiler restore order"); a restore
  keeps every id unchanged. `Sema::ambient` (live pragma/ambient state) is
  snapshotted as part of `Sema` and continues into the main file, whereas
  `Parser::ambient_log` (the per-declaration ambient audit log used by
  exact-path edited re-run) is non-snapshotted parser scratch; prefix
  declarations therefore carry no `AmbientLog` entries after restore, which
  is safe because `run_exact_path` refuses any `-include-pch` / probed `.pch`
  input with `ExactPathError::PchRefused`
  (`crates/kiln_parse/tests/snap.rs`
  `ambient_state_and_log_across_pch_snapshot_round_trip`).
- The section has no checksum of its own: the block checksum covers it.
  A consumer that streams the block decodes the roots from the file
  (spec/snap.md "Streaming decode").

Version 1 (WP-1392) had no lookup log; version 2 (WP-1403) added it;
version 3 (WP-1411) is a new diagnostic id, which changes `DiagId`'s
schema hash; version 4 (WP-1417) is two more diagnostic ids and the
`Sema` target-feature configuration (`target_features`,
`target_attr_features`). Version 174 (WP-3275, WP-3276) is the lookup
log's dropped search directories and module probes; from it the schema
hash covers the head's lookup log as well as the roots.
Version 237 (WP-4142) extends the written-reference section with
namespace lookup paths and the recorded namespace of a splice
qualifier (spec/ast.md §18.16.4). Version 238 (WP-4189) carries the
written lookups cached with alias substitutions and constraint checks,
so a cache hit after restore can record the deduction guide's rows
(spec/ast.md §18.9.2). Version 239 (WP-4111, WP-4162) adds
`Sema::optimize_off`, the module frame's saved `optimize_off`,
`Ast::dependent_libraries`, and the new `#pragma` and
`-Wused-but-marked-unused` diagnostic ids. Version 240 (WP-4193) carries the location of
each recorded partial specialization's closing template argument
angle (spec/ast.md §18.14.3).
Version 241 (WP-4215 + WP-4218) carries the written-reference table's `declared`
links to the exact declarations written in the prefix (spec/ast.md §18) and
`LookupLog::list_origins` (`SearchDirOrigin` per search-list entry).
Version 242 (WP-4245 + WP-3994) carries substitution-key
completeness accounts (`SubstKey::unaccounted`), parse-time region spans,
member-partial `outer_bound` records, explicit delegation records, and
per-key account metadata in `WrittenRefsSection` plus `HeadBuild::region_spans`
(spec/ast.md §18.14.11), encapsulates live ambient pragma/module state
(including `optimize_off`) in `Sema::ambient`, and splits `sema_fields!` into
the four-way state census (`entity`, `ambient`, `order`, `diag`).
Version 243 (WP-4263 Stage 1) adds `TemplateTables::anon_window_tags`
(`ColdMap<DeclId, ListId>`).

Version 244 (WP-4308) adds the `sema_duplicate_attribute` diagnostic id
(GNU `error` / `warning` kept as an `ErrorAttr`; the attribute itself
travels in the attribute arena like any other).

Version 245 (WP-4290) adds the `QualStep::AnonRecord` route step for
transparent anonymous-union and anonymous-struct members.

Version 246 (WP-4305 + WP-4306) carries the `availability` attribute
(`AttrKind::AVAILABILITY` and its argument list) and its diagnostic ids.

Version 248 (WP-4307) adds the class-C subject diagnostic ids
(`sema_attribute_ivar_only`, `sema_attribute_nsobject_typedef_only`,
`sema_attribute_independent_class_typedef_only`); the transient
`AttrKind::TRIAGED` node is never attached, so no section changes. It also
carries (WP-4171) the reflected typedef alignment in the constant value's
second payload word and the map of canonical template argument values in
`TypeContext`.

Version 249 (batch50) carries the new pragma diagnostic ids (WP-4072:
`parse_numeric_udl`, `parse_pragma_max_tokens_*`), the
`-Wnon-c-typedef-for-linkage` diagnostic ids (WP-4096), the transient
`Sema::pending_friend_cmp` (WP-4386), and (WP-4231) the ordered dependent
name locations in a function's leading return type, including
macro-expansion locations, and the link from an explicitly specialized
member function template's generated first declaration to its written
in-class signature (spec/ast.md §18.9.4). It also adds (WP-4194) the
header-unit input conflict diagnostic and records captured source
spellings on header-unit file ranges, and (WP-4263 Stage 2)
`InstState::anon_window` (`AnonWindowGraph`: request edges, pins, seeds,
tag sets, and deferred vtable requesters) so tag propagation continues
identically across PCH boundaries
(`reproducible::anon_window_tags_round_trip`).

Version 250 (batch51) carries (WP-4112) the diagnostics for pre-C++20
pointer-to-member calls on rvalues through `const &` and for casts that
drop qualifiers through unrelated levels, and (WP-4059) the diagnostic ids
for a use of a template default argument whose parsing waits for class
completion.

Version 251 (WP-4401, WP-4402) adds `TypeAttrKind::Aligned` (storing
`log2(alignment) + 1` in `TypeNode.aux >> 8` so reflection splices and
`define_aggregate` fields carry GNU aligned-typedef alignment without
creating a synthetic type alias) and the transient `MetaState::info_values`
scratch buffer in `kiln_oven`.

Version 252 (WP-4480) carries the unkeyed marks of specialization rows.

Version 253 (WP-4501) classifies the transient `PpRecord::image_by_file`
index. Snapshot restore builds the index from the carried declaration
image records.

Version 254 (WP-4489) classifies the transient `PpRecord::read_count`
field. The accessor audit starts at zero when the record decodes.

Version 255 (WP-4467) adds function attribute index diagnostics.

Version 256 (WP-4246) requires non-type parameter type slots in partial
match roots.

Version 257 (WP-4488) adds the Clang configuration diagnostics.

Version 258 (WP-4537) carries class member lookup routes for
written references qualified by type-valued specifiers and the flag
identifying a pack-index qualifier's pack name (spec/ast.md §18.16.4).

Version 259 (WP-4533) adds the post-name namespace attribute diagnostic.
The existing namespace header byte also carries the attribute placement
flags (spec/ast.md §19.4).

Version 260 (WP-4560) records whether a friend binding awaits instantiation.

Version 261 (WP-4546) describes the transient argument type checks used
during non-type template parameter deduction. Snapshots omit those checks
and retain any resulting diagnostic.

Version 262 (WP-4562) adds the transient array bounds checked against
substituted non-type template parameter types. The bounds are also
omitted from snapshots.

Version 263 (WP-4670) carries failed substitution evidence.

Version 264 (WP-4658) carries a complete withholding decision in each
alias memo that proved it. A restored alias can reuse that proof at a
cache hit (spec/ast.md §18.14.1).

Version 265 (WP-4702) carries `WrittenRefsSection::proto_param_owners`,
linking each function-prototype `ParmVar` to its canonical non-`ParmVar`
text-owning declaration (spec/ast.md §18.3.2), validated on restore.

Version 266 (WP-4721) carries `WrittenRefsSection::dtor_companions`,
linking each companion destructor `RefRole::Type` row to its primary
`Member`/`Expr` destructor row (spec/ast.md §18.4), validated on restore.

Version 267 (WP-4720) carries `SubstKind::NttpType` substitution keys,
delegations, and `not_completed` counts in `WrittenRefsSection`
(spec/ast.md §18.14).

Version 269 (WP-4734) carries `ExprDeps::LOCAL` (bit 5, value 32) on
template-local references instead of `ExprDeps::INSTANTIATION`
(spec/ast.md §5.1); `ExprDeps`'s schema hash carries a note so pre-269
snapshots carrying the old `INSTANTIATION`-on-locals meaning are refused
and replayed.

Version 270 (WP-4742) extends `RegionPart` with `ReturnType`, `ParamType`,
`Noexcept`, and `Explicit` so `WrittenRefs::subst_region` exposes
pattern-relative coordinates for `SubstKind::Deduction` keys (spec/ast.md
§18.14.11, §18.14.12).

Version 271 (WP-4477) adds `TemplState::decl_type_spans`, the declarator
type extents written-reference substitution uses (spec/sema-templates.md
§5.8).

Version 272 (WP-4773) adds `TemplateTables::dependent_using_owner`, the
enclosing class whose dependent using-declaration an unqualified implicit
`CXXDependentScopeMemberExpr` found at definition time (spec/ast.md §8.9).

Version 273 (WP-4788) adds `frame: SpecMissFrame` (`Instantiation`, `Unknown`,
`KeylessFrame`, `CommittedRepeat`, `DiscardedNoKey`) to `SpecMiss` in
`WrittenRefsSection::spec_misses` (spec/ast.md §18.9.4, §18.9.5).

Version 274 (WP-4760) adds `DeclExtent::order_exempt`, the parser-recorded
declaration-order exemption flag (spec/ast.md §4.6, §19.2).

Version 275 (WP-4786) carries dependent range-for definition-context
ordinary routes (`stmt_ord_routes`), using-directives (`stmt_udirs`),
still-dependent pattern origins (`stmt_pattern_origins`),
`TOKEN_LESS_DEPENDENT` pattern rows, and unit-level `known_divergences`
in `WrittenRefsSection` (spec/ast.md §18.15).

Version 277 (WP-3930) adds `DeclExtent::locus`, the exact
point-of-declaration token location (spec/ast.md §4.6).

Version 278 (WP-4869) adds `TemplateTables::dependent_member_found`, the
definition-time found declarations of a `CXXDependentScopeMemberExpr`
(spec/ast.md §8.10).

Version 279 (WP-4920) adds `DiagId::sema_using_decl_empty_pack`.

Version 280 (WP-4929) adds `Sema::std_non_addr_warned` (per-expression
deduplication for pre-C++20 `-Wc++20-compat` non-addressable `std`
function diagnostics) and the two non-addressable `std` function
diagnostic ids (`sema_address_of_non_addressable_std_fn`,
`sema_cxx20_compat_address_of_non_addressable_std_fn`).

Version 281 (WP-4832) removes the dead `OverloadState::template_id_queued`
field, replaced by transient provisional use deferral in
`SpecialState::pending_tid_uses` (`#[snap(skip)]`, spec/sema-overload.md).

Version 282 (WP-4927) adds `ImmState::pattern_const_eval_calls` recording
template-pattern calls built inside an immediate function context or
manifestly constant-evaluated operand (`spec/sema.md` §5.10).

Version 283 (WP-4854) adds `Sema::member_depr_init`, the static data
member whose in-class initializer is being parsed (`spec/sema.md`
"Deprecation warnings").

Version 284 (WP-4883) adds `DiagId::parse_templated_using_directive_declaration`.

Version 285 (WP-4907) adds `DiagId::sema_explicit_inst_storage_class` and
`DiagId::sema_friend_function_spec_def`.

Version 289 (WP-4859) adds `DiagId::sema_template_in_declaration_name` and
`DiagId::sema_new_returns_null`.

Version 290 (WP-4913) adds `ConceptState::new_auto_locs`, carrying the
placeholder keyword (`auto` / `decltype(auto)`) source location of dependent
constrained placeholder `new`-expressions (`new C<T> auto(...)`) so
instantiation after a PCH restore reports type-constraint argument-list errors
at the placeholder keyword while satisfaction errors point at
`NewExtra::type_loc` (`tests/pch_snapshot.rs`
`pch_snapshot_preserves_constrained_new_auto_locs`).

Version 291 (WP-4828) adds `Sema::emitted_failures`, a `#[snap(skip)]` scratch
counter of failure diagnostics read only within one alias-template
substitution (never written to the snapshot).

Version 292 (WP-4899) marks the transient `ManglingState::journal` as
`#[snap(skip)]`; it is empty at every snapshot boundary.

Version 294 (WP-4967) adds `PpRecord::fates`, the preprocessing record's
fate logs; the field is `#[snap(skip)]` (not carried) and is named by the
schema.

Version 295 (WP-4966) adds to `PpRecord`, for `PpRecord::written_range`
(spec/pp.md "Written ranges"), written: `dir_bytes`, the bytes of every
directive read, of every skipped group and of where each `_Pragma` that
ran is written or taken in (one `(Loc, Loc)` row each, so a span in a
restored prefix that meets one is `Directive`); and `counter_at`, where
each `__COUNTER__` expanded is written or taken in (sorted file
locations, so a span in a restored prefix taking one in is `Made`). The
query tables (`written`) are not written (`#[snap(skip)]`). WP-4975 makes
`MacroDef`'s flags and `PpRecord::flags` atomics and shares definitions
as `Arc`s.

Version 296 (WP-4986) carries `SubstKind::BaseClause` keys, delegations, and
`RegionPart::BaseClause` spans in `WrittenRefsSection` (spec/ast.md §18.14)
and bumps `SATISFACTION_KEY_POLICY` to `"13"`.

Version 297 (WP-4976) adds `SourceManager::volatile_locs` (sorted file
locations where a `_Pragma` ran or a `__COUNTER__` expanded), so
`SourceManager::editable_range` and `editable_file_range` refuse non-empty
spans taking them in across PCH snapshot restores too (even without
`-fkiln-pp-record`).

Version 298 (WP-4996) carries `SubstKind::{VarInit, ConstexprBody}` keys,
delegations, and `RegionPart::{VarInit, ConstexprBody}` spans in
`WrittenRefsSection` (spec/ast.md §18.14) and bumps `SATISFACTION_KEY_POLICY`
to `"14"`.

Version 299 (WP-4987) carries `subst_inst_caller_events` in
`WrittenRefsSection` (spec/ast.md §18.9.3).

Version 300 (WP-5018) adds `TemplState::fn_spec_eval_miss`, the function
template specializations whose substituted signature evaluated an operand
no written-reference key row records (spec/ast.md §18.14.11); a deduction
in a key's region that finds one formed charges the key as the first did.

Version 301 (WP-5035) adds `TemplState::nttp_default_parse`, a transient flag
set while a non-type template parameter's default argument is parsed; it is
skipped in snapshots and changes only the schema hash.

Version 302 (WP-4999) turns `subst_inst_caller_events` into a per-entity set
with `CallerEvent::Inst` links to nested or reused instantiations
(spec/ast.md §18.9.3).

Version 303 (WP-5037) carries `member_default_spec_owners` in
`WrittenRefsSection` (`(param, owner)` pairs recording the exact
`written_spec_row()` owner of each deferred member-template NTTP default;
spec/ast.md §18.11.1, §18.16).

Version 304 (WP-5026) renames `TemplState::fn_spec_eval_miss` to
`TemplState::extent_miss` so class, member-class, variable, and function
specializations carry their entity-extent summary bits across PCH snapshots
(spec/ast.md §18.14.11).

Version 305 (WP-5034) adds `PpRecord::arg_pos`, the incremental
argument-position index of `PpRecord::origin`; it is skipped in snapshots
(rebuilt on the first lookup) and changes only the schema hash.

Version 306 (WP-5043) carries `PpRecord::fates`, the preprocessing
record's fate logs (delivered runs, the `(` and argument-ending `,` of
each invocation, `__VA_OPT__` outcomes, directive lines; their index
stays skipped and is rebuilt on the first query), and
`PpRecord::restored_why`, the named causes of `RESTORED`: a `Full` record
carried with the snapshot is complete, its fates, written ranges and
carried fates answering through the prefix as with the header as
`-include` (spec/pp.md "Fates", "Carried fates"). Only a recording PCH
grows: on `<bits/stdc++.h>` (bench/pch `gnu`, `-std=c++26`, release) the
PCH built with `-fkiln-pp-record` grows from 47,520,169 to 49,928,535
bytes (+5.07%; its record from 8.84 to 11.25 MB, 60% of the added bytes
the directive lines), its record's decode by about 1.5 ms within a
175-260 ms restore, the consumer's peak RSS by about 2%. A PCH built
without recording writes no record byte and is the same size as before
(38,677,292 bytes): bench/pch, which does not record, is unchanged.

Version 307 (WP-5033) adds `TemplState::exc_spec_miss`, the functions whose
computed implicit or defaulted exception specification (a lazy member
extent) read a part no written proof or key covers (spec/ast.md
§18.14.11): a trait or key that reads the specification after the prefix
charges as the first read did.

Version 308 (WP-5002) adds `delayed_diag_seq`, the monotonic sequence
counter that orders interleaved delayed access and deprecation
diagnostics, to Sema's scratch fields; it is not written in snapshots and
changes only the schema hash.

Version 309 (WP-5001) carries `subst_deduction_passed`, the passed
`Deduction` step identities with their region sets, and
`subst_deduction_failed_regions`, the regions the carried `Deduce`-step
`Failed` keys failed in, in `WrittenRefsSection` (spec/ast.md §18.14.12).

Version 310 (WP-5071) adds the `sema_using_dependent_value_is_type`
diagnostic id (a dependent using-declarator without `typename` that names
a type once instantiated); it changes only the schema hash.

Version 311 (WP-5087) carries `subst_spec_made_by` and
`subst_token_less_made_by`, the made-by links of template-keyed rows (each
row's kind bits, `unkeyed` marks and sorted maker keys, strictly sorted by
row), in `WrittenRefsSection`, and knows `PlaceIncomplete::ParentOmitted`
(tag 9) (spec/ast.md §18.14.12).
Version 312 (WP-5068) carries `sat_memo_miss` in the template state: the
cached satisfaction checks whose computation charged a holder, so a cache
hit after the prefix charges as the first check did (spec/ast.md §18.14.11,
rule O).

Version 313 (WP-5075) adds `TemplState::body_miss`, the `constexpr` and `consteval`
functions whose parsed or instantiated body read a part no written proof or
key covers (a body extent, spec/ast.md §18.14.11): a key whose evaluation
calls one after the prefix charges as one in the prefix's own evaluation did.

Version 324 (WP-4972) adds `FateLog::pragma_ops`, carrying `_Pragma`
string-literal operands in `PpRecord::fates` (validated on restore against
the restored source manager and expansion count alongside `puncts`).

Version 325 (WP-5182) changes `PpRecord`'s `Stage3::cond_prov` from
`Vec<Provenance>` to `Vec<CondProv>` (still 1 byte per conditional row,
packing 2-bit local provenance in bits 0..2 and 2-bit ambient provenance in
bits 2..4) and adds the transient `#[snap(skip)]` `Stage3::scope_state` for
`PpRecord::cond_local_provenance` and `PpRecord::cond_ambient_provenance`
(spec/pp.md "Preprocessing record"). Because every scope in a completed PCH
prefix has closed before snapshot write, `scope_state` writes zero bytes to
the snapshot and starts empty on restore (restored `push_prov` frames fall back
to `SCOPE_ALWAYS` automatically).

Version 326 (WP-5183) adds `SkippedInclusion::guarded_by_has_include` to
`PpRecord` for locally proven positive `__has_include` /
`__has_include_next` guards on skipped `#include` / `#include_next`
directives (spec/pp.md "Preprocessing record").

Version 327 (WP-5013) adds `TokenLessRole::SelectedCtor` (tag `36`) in
`WrittenRefsSection::token_less` for on-demand selected-constructor rows at
direct-initialization, mem-initializer, default/value-initialization, and
same-class copy-initialization places (spec/ast.md §18.14.12, §18.15.2).

Version 328 (WP-4977) adds the `sema_immediate_fn_used_before_defined`
diagnostic id, which changes only the schema hash.

Version 329 (WP-5197) widens `TypeContext::alias_converted` values from
`ArgListId` to `AliasConvertedArgs { args, written }` and records full
canonical converted argument tuples for dependent alias template
specialization sites as well as non-dependent ones (validated on restore).

Version 330 (WP-5196) adds `Lookup::skipped_probe` in the head's `LookupLog`
so PCH snapshot restore re-checks skipped-group inclusion probes (`stat`-only,
without opening files or trusting producer misses) on both the same search
list (`LookupLog::check_same_list`) and a different search list
(`LookupLog::check`), while leaving live-lookup miss trust unchanged.

Version 331 (WP-5249) encodes the keys-only ADL reach of a dependent
pattern entry in two bits of `WrittenRef::extra_flags` and validates
the entry's reach and lookup state when restoring the written-reference
section (spec/ast.md §18.12.8).

Version 332 (WP-5243) carries keys-only written template-id recognition
records (`template_ids` and `template_id_decls`) in `WrittenRefsSection`
(spec/ast.md §18.18).

Version 333 (WP-5217) adds prior prefix main files (`prefix_main_files`)
and per-inclusion resolved system origin (`Inclusion::resolved_system`) to
`PpRecord` in both `Full` and `Structure` scopes (validated on restore).

Version 334 (WP-5271) adds `#[snap(skip)]` `PpRecord::skipped_lookup`
(schema hash only; not serialized, wire format unchanged).

Version 335 (WP-5165) carries the quiet-window count of written
references (`suspended_instantiations`), module-image entry ranges,
parsed template argument-list spans (`arg_lists`), and the
selection-coverage region parts, and adds `Args::dump_selection_coverage`,
excluded from the identity (spec/ast.md §18.19).

Version 336 (WP-5232) adds function-template deduction-input provenance
(`subst_deduction_inputs`, `subst_deduction_input_params`,
`subst_deduction_input_operands`) to `WrittenRefsSection`, validated on
restore for liveness, bounds, completeness invariants, and AST handle ranges
(spec/ast.md §18.14.12).

Version 337 (WP-5268) adds the transient `Diag::using_decl_id` field
to the schema descriptor. The snapshot encoder skips the field.

Version 338 (WP-5094) carries `TemplState::atom_memo_miss` and
`TemplState::atom_memo_late` in the template state alongside
`ConceptState::atom_cache`, so an atomic-constraint cache hit after the
prefix replays its taint bit or late wait into the reader just as the
first evaluation did (spec/ast.md §18.14.11, rule O).

Version 344 (WP-5084) records indirect-call proof in the Oven memo entry's
`proof_flags` byte. The `body_miss` set carries lambda body evidence and
misses from required evaluations inside constexpr bodies
(spec/ast.md §18.14.11). A reader replays provisional versions 341 and 342
because their snapshots can lack the latter evidence.

Version 351 (WP-5450) adds the formed-type record of class and alias
template-id rows (`formed_rows`, `formed_classes`, `formed_reasons`) to
`WrittenRefsSection`, validated on restore (spec/ast.md §18.10.1,
§18.12.10).

Version 369 (WP-5603) changes no type. It reads `failed` for every failed
root slot of a failed partial match, also before an argument slot, and
carries the `->` row of a failed member access (spec/ast.md §18.14.10 and
§18.14.12). A snapshot of an earlier version holds the earlier roots, so
its header is replayed (`tests/pch_snapshot.rs`
`a_snapshot_with_the_earlier_failed_roots_is_replayed`).

Version 370 (WP-5749) has two new diagnostic ids, which change the
schema hash; the layout is that of version 369.

Version 376 (WP-5579) adds the written qualifiers of pseudo-destructors
(`pseudo_dtors`) to `WrittenRefsSection`, validated on restore
(spec/ast.md §18.10.1, §18.11.1).

Version 391 (WP-5928) adds the `sema_friend_spec_requires_clause`
diagnostic id, which changes `DiagId`'s schema hash.

Version 392 (WP-5763) carries the candidates each resolved call and
operator had: `AdlSet::found` and the side tables `candidate_rows` and
`candidate_token_less` of `WrittenRefsSection` (spec/ast.md §18.13.11).

Version 398 (WP-5816) adds the `sema_deduced_incomplete_pack` diagnostic
id and the field `DeducedArgs::empty_packs`, which is not encoded
(`#[snap(skip)]`) but part of the schema hash. A snapshot holds the prefix's calls as they were resolved, so one of an
older version can hold an overload that WP-5816 no longer chooses; the
version refuses it too.

Version 399 (WP-5689) adds the names of elaborated-type-specifiers without a
route set (`elaborated_tags`) to `WrittenRefsSection`, validated on restore
(spec/ast.md §18.10.1, §18.16.1).

Version 401 (WP-5560) carries `WrittenRefsSection::reflect_operands`, the
marks of the entries that name the operand of a `^^` (spec/ast.md
§18.4.1), validated on restore: strictly ascending, in range, each on an
entry whose role can name an operand.

Version 413 (WP-6865) carries `AdlSet::unsearched`, the places an
argument-dependent lookup left unsearched (spec/ast.md §18.13.11), refused
on restore when the set's candidates do not have the mark.

### SCHEMA_HASH and SHAPE_HASH

`Snap::SCHEMA_HASH` is a compile-time constant per type (spec/snap.md
"Schema hash"): a `SchemaHash` fold of the type's kind and name, each
field's name with its type's `SCHEMA_HASH`, each variant's name and
discriminant, and notes. It changes when any type the type reaches adds,
removes, renames, reorders or retypes a field, changes a variant, or
changes an attribute that changes the encoding. It is derived from
names only: it is the same on every host that builds the same sources
(no snapshotted type has a field under a `cfg` that differs between
aarch64 and x86-64 Linux).

`Snap::SHAPE_HASH` is a type's own items without what its fields reach
(a derived type's fields by their spelled types, a container's elements
by their `SHAPE_HASH`). It is what a field that closes a cycle of types
folds in place of a `SCHEMA_HASH` that would depend on itself; every
type that holds no other type has `SHAPE_HASH == SCHEMA_HASH`.

`pch_snapshot::SCHEMA_HASH` folds the five roots: `SourceManager` and
`Arc<Interner>` by their `SCHEMA_HASH`, the diagnostics engine, the
preprocessor and `Sema` by their `SNAP_SCHEMA_HASH` (configured roots,
which fold their registered fields' types). The diagnostics engine's
constant folds `DiagId` with the name of every diagnostic id, so adding,
removing or renaming a diagnostic changes it. `src/pch_snapshot.rs`
`tests::schema_constants_cover_every_type` checks that every type a
descriptor walk of the roots reaches has a constant, and that two
different descriptors never share one. A section with another schema
hash is refused, never misread: `written by another build (schema
hash)` (`tests/pch_snapshot.rs` `cross_version`).

### Format versioning

`crates/kiln_driver/pch-snapshot-format.txt` records every
(`FORMAT_VERSION`, `SCHEMA_HASH`) pair kiln has shipped, one line each,
`<version> <16 hex digits>`, oldest first. The rules:

- The last line is this build's pair.
- A change of `SCHEMA_HASH` bumps `FORMAT_VERSION` by one and appends the
  new pair. A line is never edited or removed, versions increase, and no
  hash has two versions.
- A pair made on a release branch is recorded only on that branch. Merging
  the branch forward into main gives that change the next free version on
  main and appends its pair there, so main's record never reuses a version.

`src/pch_snapshot.rs` `tests::format_record` fails when they do not
hold, and says what to do: for a schema hash that changed under the same
version, `the snapshot schema hash changed (<old> -> <new>) without a
format version bump: set FORMAT_VERSION in
crates/kiln_driver/src/pch_snapshot.rs to <N+1> and append `<N+1>
<new>` to crates/kiln_driver/pch-snapshot-format.txt`; for a bumped
version without its line, `FORMAT_VERSION is <N> but ... ends at <M>:
append `<N> <hash>` to it` (`tests::format_record_messages` checks each
message). A consumer refuses a snapshot of another version or schema
hash with a warning and replays ("Consumer"), so the version tells a
reader why, and the record tells a reviewer that a schema change was
meant.

`SHAPE_HASH` is not in the record: `SCHEMA_HASH` folds every shape a
cycle closes on, so a change of a `SHAPE_HASH` that a snapshot can see
already changes `SCHEMA_HASH`, and a per-type list would add nothing a
reader checks.

The record starts with the schema kiln 1.2.0 ships; versions 1 and 2
before it are described above. A PCH from another kiln build ends in a
correct compile either way (`tests/pch_snapshot.rs` `cross_version`):

| the PCH | result |
|---|---|
| another snapshot format version | warning `-Wpch-snapshot-unused`, replay |
| another schema hash | warning `-Wpch-snapshot-unused`, replay |
| no snapshot section (kiln 1.1.0's, or `-fno-kiln-pch-snapshot`) | replay, `-v` note only |
| another build in the record's `kiln` line, of another version or the same (WP-5749) | warning `-Wpch-snapshot-unused` (`another build of kiln wrote it: <theirs>; this is <ours>`), replay: nothing the other build computed is used; with `-fno-validate-pch` the record is not checked, and the snapshot is judged by its own identity |
| another `-fclang-compat` level in the record's `kiln` line | `error: PCH file built from a different branch (<theirs>) than the compiler (<ours>)`; not checked with `-fno-validate-pch` |
| a kiln without a build identity reads (spec/driver.md "Build identity") | warning `-Wpch-snapshot-unused` (`this kiln has no build identity, because it was built without all of its sources ('--version' says 'Build: none')`), replay |
| another kiln build in the snapshot's identity (same schema) | warning `-Wpch-snapshot-unused` (`kiln build differs`), replay |
| another or missing closure numbering policy | warning `-Wpch-snapshot-unused` (`Itanium closure numbering differs`), replay even with `-fno-validate-pch` |
| another or missing written type pattern policy | warning `-Wpch-snapshot-unused` (`written type patterns differ`), replay even with `-fno-validate-pch` |
| another or missing declaration use policy | warning `-Wpch-snapshot-unused` (`declaration use marking differs`), replay even with `-fno-validate-pch` |
| another or missing member-like constrained friend policy in clang 22 compatibility | warning `-Wpch-snapshot-unused` (`member-like constrained friends differ`), replay even with `-fno-validate-pch` |
| another or missing decltype member validation policy | warning `-Wpch-snapshot-unused` (`decltype member validation differs`), replay even with `-fno-validate-pch` |
| another or missing defaulted member macro location policy | warning `-Wpch-snapshot-unused` (`defaulted member macro locations differ`), replay even with `-fno-validate-pch` |
| another or missing designated initializer profiles policy | warning `-Wpch-snapshot-unused` (`designated initializer profiles differ`), replay even with `-fno-validate-pch` |
| another or missing elided list cast policy | warning `-Wpch-snapshot-unused` (`elided list casts differ`), replay even with `-fno-validate-pch` |
| another or missing default argument key origin policy in C++ | warning `-Wpch-snapshot-unused` (`default argument key origins differ`), replay even with `-fno-validate-pch` |
| another or missing attribute parameter index policy | warning `-Wpch-snapshot-unused`, replay even with `-fno-validate-pch` |
| another or missing array and atomic type layout policy | warning `-Wpch-snapshot-unused` (`array and atomic type layouts differ`), replay even with `-fno-validate-pch` |
| another or missing written-reference dependent lookup policy | warning `-Wpch-snapshot-unused` (`written-reference dependent lookup differs`), replay even with `-fno-validate-pch` |
| another or missing rejected substitution policy | warning `-Wpch-snapshot-unused` (`written-reference rejected substitutions differ`), replay even with `-fno-validate-pch` |
| another or missing written-reference misses policy | warning `-Wpch-snapshot-unused` (`written-reference misses differ`), replay even with `-fno-validate-pch` |
| another or missing attempt evidence policy | warning `-Wpch-snapshot-unused` (`written-reference attempt evidence differs`), replay even with `-fno-validate-pch` |
| another or missing member-template default origin policy in C++ | warning `-Wpch-snapshot-unused` (`member template default origins differ`), replay even with `-fno-validate-pch` |
| another or missing partial specialization argument range policy in C++ | warning `-Wpch-snapshot-unused` (`partial specialization argument ranges differ`), replay even with `-fno-validate-pch` |
| another or missing block using-directive lookup policy in C++ | warning `-Wpch-snapshot-unused` (`block using-directive lookup differs`), replay even with `-fno-validate-pch` |
| another or missing redeclaration chain policy in C++ | warning `-Wpch-snapshot-unused` (`redeclaration chains differ`), replay even with `-fno-validate-pch` |
| another or missing befriended member function policy in C++ | warning `-Wpch-snapshot-unused` (`befriended member functions differ`), replay even with `-fno-validate-pch` |
| another or missing member qualifier lookup policy in C++ | warning `-Wpch-snapshot-unused` (`member qualifier lookup differs`), replay even with `-fno-validate-pch` |
| another or missing temporary result object binding policy in C++ | warning `-Wpch-snapshot-unused` (`temporary result object binding differs`), replay even with `-fno-validate-pch` |
| another or missing qualified route origins policy in C++ | warning `-Wpch-snapshot-unused` (`written-reference qualified route origins differ`), replay even with `-fno-validate-pch` |
| another or missing enum fact evidence policy in C++ | warning `-Wpch-snapshot-unused` (`written-reference enum fact evidence differs`), replay even with `-fno-validate-pch` |
| another or missing folded operand coverage policy in C++ | warning `-Wpch-snapshot-unused` (`written-reference folded operand coverage differs`), replay even with `-fno-validate-pch` |
| another or missing static initialization verdict policy in C++ | warning `-Wpch-snapshot-unused` (`static initialization verdicts differ`), replay even with `-fno-validate-pch` |
| another or missing default initializer use policy in C++ | warning `-Wpch-snapshot-unused` (`default initializer uses differ`), replay even with `-fno-validate-pch` |
| another or missing spelling comparison policy in C++ | warning `-Wpch-snapshot-unused` (`written-reference spelling comparison differs`), replay even with `-fno-validate-pch` |
| another or missing unplaced key charge policy in C++ | warning `-Wpch-snapshot-unused` (`written-reference unplaced key charges differ`), replay even with `-fno-validate-pch` |
| `-fkiln-omit-completion-places-for-testing` on one side only, in C++ | warning `-Wpch-snapshot-unused` (`written-reference completion places differ`), replay even with `-fno-validate-pch` |
| another or missing variable template definition policy in C++ | warning `-Wpch-snapshot-unused` (`variable template definitions differ`), replay even with `-fno-validate-pch` |
| `KILNPCH 1` | `error: PCH file '<p>' uses an older format that is no longer supported` |

## Identity

The producer writes, and the consumer computes, the same components and
compares them in this order. The first that differs refuses the
snapshot with the warning (`-Wpch-snapshot-unused`), and `-v` names it:
`note: precompiled header 'p.pch': snapshot not used: target differs:
'aarch64-unknown-linux-gnu' (producer) vs 'x86_64-pc-linux-gnu'
(here)`, or for a component of several lines, `-D/-U list differs at
line 2: '-DA=1' (producer) vs '-DA=2' (here)`. Each component is
derived from the parsed configuration, so two spellings that reach the
same state agree (`tests/pch_snapshot.rs` `identity_components`;
`src/pch_snapshot.rs` `tests` for the language and `-verify` cases):

| component | what it is | covers |
|---|---|---|
| (schema hash) | checked first, before the identity is decoded | the layout of every root and of the lookup log |
| Itanium closure numbering | `6` since WP-4107's delayed-member update (`5` in its first revision, `4` since WP-4050, which adds this component) | the numbering policy of closures already present in the stored AST (spec/abi.md §8.9), including when the producer lacks a commit ID |
| written type patterns | `member-pointer class types` since WP-4282 | whether the producer links a dependent member-pointer class type to its written qualifier (spec/ast.md §18.9.4) |
| declaration use marking | `2` since WP-4516 | the `DeclFlags::USED` marking policy in the stored AST (spec/sema.md §5.2), including when the producer lacks a commit ID |
| written-reference satisfaction keys | `15` since WP-5685 (`14` WP-4996, `13` WP-4986), `12` since WP-4696/WP-4712, `11` since WP-4647, `10` since WP-4629, `9` since WP-4636, `8` since WP-4635, `7` since WP-4618, `6` since WP-4529, `5` since WP-4540 (`4` in its first revision, `3` since WP-4509) | the coverage policy for constraints, partial concept-id mappings, and dependent non-type template parameter types already checked in the prefix, including omitted defaults (spec/ast.md §18.14), even when the producer lacks a commit ID |
| partial specialization parameter types | `1` since WP-4563 | the dependent non-type parameter type check that selected partial specializations in the stored AST (spec/sema-templates.md §6.2) |
| member-like constrained friends | `2` since WP-4553 covers inherited type aliases, present at clang compatibility 22 and later | classification of already-instantiated friend templates (spec/abi.md), including when the producer lacks a commit ID |
| decltype member validation | `1` since WP-4549 | the producer checked each decltype operand for uses of non-static member functions without an object (spec/sema-class.md §2.5) |
| defaulted member macro locations | `1` since WP-4548 | the recorded end of a member defaulted in its class through a macro (spec/ast.md §26.2) |
| designated initializer profiles | `1` since WP-4552 | the written designators and braces in stored dependent expression profiles (spec/types.md §7.2) |
| elided list casts | `1` since WP-6087 | the marked cast that `T{y}` with a prvalue `y` of the class is in stored expressions (spec/ast.md §21.2), and with it their profiles and mangled names |
| source-location positions | `1` since WP-5556 | the position of a source-location builtin in a macro invocation, whose values are stored in the AST (spec/ast.md §5.8 "Position"), including when the producer lacks a commit ID |
| attribute parameter indices | `1` since WP-4550 | the flag state of normalized parameter indices in stored attributes (spec/ast.md §20.1), including when the producer lacks a commit ID |
| written-reference dependent lookup | `type member` since WP-4626 | the classification of deferred member lookup through dependent type qualifiers in stored written-reference patterns (spec/ast.md §18.9.1), including when the producer lacks a commit ID |
| written-reference rejected substitutions | `2` since WP-4530 | occurrence misses and caller key accounts for failed partial matches and function deductions (spec/ast.md §18.9.3) |
| written-reference misses | `1` since WP-5613 | the names that have no row: the miss counted in the keys of the attempts that meet one, such as a destructor name that fails in a requirement (spec/ast.md §18.9.4, §18.14.3); the names of reflect-expressions have rows since WP-5560 (`FORMAT_VERSION` 401), including when the producer lacks a commit ID |
| written-reference attempt evidence | `5` since WP-5087 (`4` WP-4981, `1` added failed partial matches, `2` added failed aliases and defaults, `3` WP-4670) | failed partial specialization match, alias, default-argument, and failed/rejected function template deduction keys, their failure points, repeat divergence checks, and caller delegations (spec/ast.md §18.14.12); since WP-4790 (`FORMAT_VERSION` 293, with `TokenLessRole::{DeclInit, LambdaCapture, DecltypeScope, ReturnInit, TypeQuery, ThrowInit, NewInit}`, `PlaceIncomplete::{UnsweptTypeHead, UnsweptSpecReplay, UnsweptHook, UnsweptAmbient, UnrecordedSelection}`, `pattern_heads`, and `Templates::nns_component_locs`), `WrittenRefsSection::subst_place_attempts` and `subst_place_incomplete` carry and validate bidirectional selection-place-to-attempt links (including `SpecEntry { spec, entry }` places and `PLACE_INCOMPLETE` flags, failing closed on unknown reason bytes) and `PatternNode::{DeclType, Base, MemInit, ExprType, ExprRow}` across PCH snapshots; since WP-4981 (policy `4`, same `FORMAT_VERSION` and schema, with `PlaceIncomplete::ClassDefinition`) for keys of every kind (`Alias`, `DefaultArg`, `Satisfaction`, `NttpType` as well as `Deduction` and `PartialMatch`); since WP-5087 (policy `5`, `FORMAT_VERSION` 311) `WrittenRefsSection::subst_spec_made_by` and `subst_token_less_made_by` carry the made-by links of template-keyed rows, a keyless run's template-keyed rows are marked `unkeyed`, and `PlaceIncomplete::ParentOmitted` (tag 9) is a known reason |
| block using-directive lookup | `1` since WP-4655, present in C++ | the lexical-namespace lookup policy for block-scope using-directives and their written-reference routes (spec/sema.md §3 and spec/ast.md §18.16.4) |
| defaulted comparison lookup | `1` since WP-5557, present in C++ | the unqualified lookup at the `= default` for the subobject comparisons of a template's defaulted comparison, in stored bodies, evaluated values, types and written-reference rows (spec/sema-class.md §4.12) |
| redeclaration chains | `1` since WP-5751, present in C++ | the link of a friend, or of a definition by a qualified name, to the earlier block-scope declaration of its entity, with the attributes and the assembler name merged from it (spec/sema.md, block-scope `extern` declarations; `tests/pch_snapshot.rs` `old_redeclaration_chain_policy_replays`) |
| array and atomic type layouts | `2` since WP-6345 (`offsetof` with an array of an enumeration aligned later), `1` since WP-5906, present in C and C++ | the evaluator's size and alignment of arrays, atomic types and enumerations completed after their first use, and `alignof(T[])`, in stored constants, class layouts and template arguments (spec/oven.md) |
| befriended member functions | `1` since WP-5993, present in C++ | the member functions of another class that a class befriends are not its own in the stored definition bits, layouts, key functions and evaluated constants (spec/sema-class.md §2.4) |
| member qualifier lookup | `1` since WP-5792, present in C++ | the written qualifier of a destructor name (`x.N::B::~B()`) kept in `expr_nns`, and the lookup of a member access's qualifier in the object's class at the instantiation, in stored patterns, bodies and evaluated values (spec/sema-templates.md). The layout did not change, so `SCHEMA_HASH` cannot show it |
| temporary result object binding | `1` since WP-5995, present in C++ | one `CXXBindTemporaryExpr` for a prvalue whose result object an operand passes on (`Y{Y{}}`), in stored bodies, default arguments and default member initializers; without it the object is destroyed twice (spec/sema-class.md §5.3) |
| written-reference qualified route origins | `1` since WP-5214, present in C++ | all visible origins of the same qualified lookup winner before result coalescing (spec/ast.md §18.16.6) |
| written-reference enum fact evidence | `2` since WP-5111, present in C++ | extent and key accounting for reads of enum size, alignment, underlying and promoted types (spec/ast.md §18.14.11) |
| written-reference folded operand coverage | `1` since WP-5244, present in C++ | marks dependent names inside instantiation-dependent arguments omitted from later substitution (spec/ast.md §18.19) |
| static initialization verdicts | `1` since WP-5584, present in C++ | whether a variable of static or thread storage in the prefix holds the verdict taken at its declaration (`VarData.eval`, `VarSpec::is_init_final`, `VarSpec::is_dtor_final`; spec/ast.md §25.1), including when the producer lacks a commit ID |
| default initializer uses | `2` since WP-5852, present in C++ | which variables and functions that a default argument or default member initializer names are used where it is instantiated, which are held back with it, and which members defaulted in a class template are constexpr (spec/sema.md, spec/sema-class.md): the queue of pending definitions, the held-back uses and the members in the stored AST |
| written-reference unplaced key charges | `3` since WP-6366 (`1` in WP-5838, `2` in WP-5819), present in C++ | the account of a key with a bare missing place is charged by one, and a completion no type names has a place, so its key is not charged (spec/ast.md §18.14.12); a key is charged by one for a class that it completes and does not name (§18.14.11) |
| written-reference completion places | `omitted for testing` since WP-5819, present in C++ only with `-fkiln-omit-completion-places-for-testing` | keys whose places the option took away (spec/driver.md "Omitted completion places") |
| written-reference spelling comparison | `1` since WP-5693, present in C++ | the `order_dependent` flag of a key's spelling record, set by a comparison of template parameters by identity and not by name (spec/ast.md §18.14.13) |
| variable template definitions | `1` since WP-5674, present in C++ | which used variable template specializations the producer recorded for instantiation, definitions without an initializer included; a consumer declares one without a record (spec/ast.md §29.1, spec/sema-templates.md §4.11), including when the producer lacks a commit ID |
| kiln build | `kiln <version> <build identity>` (spec/driver.md "Build identity"; WP-5749) | the build that wrote it; a consumer without an identity refuses every snapshot |
| working directory | the current directory; not compared when the prefix does not depend on it (below) | relative paths: the header, `-I`, `__FILE__` |
| language | the resolved standard (`LangStd`: C or C++, the standard, GNU or not; a C header's snapshot is refused by a C++ consumer and by another C standard) | `-std=`, `-ansi`, `-x`, the driver mode's default |
| member template default origins | `1` since WP-4637, present for C++ | the origin of an instantiated member-template parameter with a substituted default, including when written-reference recording is disabled |
| default argument key origins | `4` since WP-4767, present in C++ (`1` in WP-4651(a)/(b), `2` in WP-4651(c), `3` in WP-4659) | the written parameter owns inherited default-argument keys; definition-time defaults can commit, incomplete child accounts keep parent delegations, and member-template default keys include enclosing-class bindings and routes including enclosing using-shadow member routes (spec/ast.md §18.14) |
| partial specialization argument ranges | `1` since WP-4646, present for C++ | the partial's template-id bound used to choose source locations during substitution in every recording mode (spec/ast.md §18.14.3) |
| written-reference member alias keys | `4` since WP-4767, for C++ (`2` in WP-4657, `3` in WP-4765) | member alias keys include dependent type-id bindings already resolved by the enclosing instantiation, including direct enumerator/built-in bindings and enclosing using-shadow member routes (spec/ast.md §18.14.1) |
| dependent alias coverage marks | `2` since WP-4658, present in C++ (`1` added alias marks) | settled dependent alias substitutions have keys. Bound rows of expansions without a key carry the Alias mark (spec/ast.md §18.14.1, §18.14.8) |
| destructor written types | `1` since WP-4668, present in C++ | explicit destructor calls record `ColdExprData::dtor_written_type` and companion written destructor `type` rows when written references are enabled (spec/ast.md §5.11, §18.4) |
| odr-use records | `1` (the record version) when the producer recorded the odr-use records (`-fkiln-odr-uses`, `-fkiln-dump-odr-uses`, `KILN_VERIFY_ODR_USES=1`), else `off`; since WP-5141 (`FORMAT_VERSION` 318) | the records of `Ast::odr_uses`, which the snapshot carries (spec/ast.md §29.6.11). Compared one way only: a consumer that records refuses `off` ("odr-use records differ"); a consumer that does not record accepts either and drops the records |
| target | the triple and the resolved target features | `--target`, `-march`, `-mcpu`, `-m<feature>`, `-target-feature` |
| include search path | the resolved search list (each directory with its characteristic: `-v`'s text does not tell `-I` from `-isystem`) and the `--embed-dir` list; equal text is the fast path, other text is compared by the prefix's lookups (below) | `-I`, `-iquote`, `-isystem`, `-idirafter`, `-cxx-isystem`, `--sysroot`, `-isysroot`, `--gcc-toolchain`, `--gcc-install-dir`, the GCC installation found, `-stdlib`, `--llvm-dir`, `-resource-dir`, `-nostdinc*` |
| -D/-U list | `-D`/`-U` in order | the command-line macros |
| predefined macros | the predefines buffer without the `-D`/`-U`s and the `-include`s | everything that makes a predefined macro (`-O`, `-f[no-]exceptions`, `-fsanitize=`, `-fclang-compat=`, ...) |
| feature queries | the `__has_feature`/`__has_extension` flags in effect and the compat level | the raw `-f` options those read |
| warning policy | `DiagOptions::policy_fingerprint`: the policy's flags, every id mapped away from its default, and the last sign of each named group | `-W...`, `-w`, `-pedantic[-errors]`, `-R...` |
| prefix maps | `-fmacro-prefix-map`/`-ffile-prefix-map`, in order | `__FILE__` and source-location spellings |
| source path style | `-fkiln-source-path-style=` | the same |
| reproducible time | the fixed epoch, if any | `-fkiln-reproducible-time`, `KILN_REPRODUCIBLE_TIME`, `SOURCE_DATE_EPOCH` |
| options | every other parsed option (`Args`, pretty-printed, one field per line) | anything not listed here, including options added later |

In the options component, `-O0` is no `-O` (WP-1404: every reader of the
level treats them alike, so a PCH built without `-O` serves a `-O0 -c`
consumer); other levels stay as spelled.

The warning policy is the one component where option order can differ
and still match: two `-W` lists give the same text exactly when the
policies they build cannot be told apart by any diagnostic (the policy
reads the order of its `-W` options only to find the last sign of a
group). So `-Wshadow -Wunused-variable` and `-Wunused-variable -Wshadow`
match; `-Wall -Wno-unused-variable` and `-Wno-unused-variable -Wall` do
not. Every other list stays in order.

Left out of the identity (`pch_snapshot::excluded`), because they cannot
change the state at the end of the prefix:

| options | why |
|---|---|
| the inputs, `-o`, `-c`, `-S`, `-emit-llvm`, `-fsyntax-only`, `-E`, `--precompile`, `-fmodule-output` | the main file's compile and where it goes; the prefix is the same |
| the program as written (`argv[0]`) and a compiler launcher in front of it (`ccache g++ ...`) | what the program decides is compared by effect: the driver mode in `options`, the language, the Clang level of a versioned name in the predefined macros and `options`, and its GCC installation in the include search path (WP-5681) |
| the options of GCC's that a GCC driver's command had and kiln ignored (spec/driver.md "Options of a GCC driver's command", WP-6144) | kiln does nothing with them |
| `-include` | the PCH's own are matched by the record; the consumer's later ones are entered after the restore |
| `-include-pch` and the PCH options (`-f[no-]kiln-pch-*`, `-emit-pch`, `-fno-validate-pch`) | the mechanism itself |
| `-M*`, `-MD`, `-MMD`, `-MF`, `-MT`, `-MQ`, `-MP`, `-MG`, `-MJ` | dependency output is written from the record's file list and the main file's |
| `-g*` and the debug prefix maps | read only by code generation |
| `-v`, `--version`, `--help`, `-print-*`, `-###` | reports |
| `-fdump-*`, `-fkiln-dump-cfg`, `-fkiln-cfg-stats`, `-fkiln-memory-report`, `-ftime-trace*`, `-fkiln-bmi-image-census*` | reports about the main file's compile |
| `-fkiln-written-refs` (and the recording part of `-fkiln-dump-written-refs`) | the snapshot carries the written-reference table when the producer recorded it and the consumer reads it when it records; a consumer that records and restores a snapshot without the table lists the prefix as unrecorded (spec/ast.md §18.10.1) |
| `-fkiln-written-ref-keys` | the snapshot carries the table's substitution keys when the producer recorded them; a consumer that records keys and restores a snapshot made with the table but without keys lists the prefix as `PrefixKeys` (spec/ast.md §18.14.5); a consumer without keys drops them |
| `-fkiln-pp-record` (and the recording part of `-fkiln-dump-pp-record`) | the snapshot carries the preprocessing record when the producer recorded it (written last, after every root; nothing when off) and the consumer goes on from it when it records, complete (the fate logs included, version 302); a consumer that records and restores a snapshot without the record is `RESTORED` (cause `not-carried`), with a `-v` note (spec/pp.md "Preprocessing record", stage 4) |
| `-fkiln-pp-shadow-volatile=`, `-fkiln-pp-shadow-havoc=`, `-fkiln-pp-shadow-params` | shadow preprocessing's tables are not carried (snapshot format 224): a consumer with it on marks its record `SHADOW_INCOMPLETE` after the restore, and the producer's header pass runs without it (spec/pp.md "Shadow preprocessing") |
| `-fkiln-static-init-facts` | a prefix records no static-initialization facts (spec/ast.md §25.2), so a snapshot holds none whatever the option; a consumer that records them records its own at the end of its unit |
| `-verify`, `-verify=`, `-verify-ignore-unexpected` | they check the diagnostics the job emits; when a `-verify` consumer restores is in "Consumer" |
| how diagnostics are shown: colour, `-fdiagnostics-*`, `-ferror-limit=`, `-fmacro-backtrace-limit=`, `-ftabstop=`, carets, columns | a prefix with errors gets no snapshot, so the limit cannot have stopped it, and the rest only formats text |
| crash reporting (`-f[no-]crash-diagnostics*`, `-fkiln-crash-for-testing=`) | only after an internal error |
| `-fkiln-backend=`, `--hod=`, `-disable-llvm-passes`, `-Wa,`, `-Xassembler`, linker options, `-Qunused-arguments`, `-fmodules-prune-*` | after the front end, or cache housekeeping |

Command-line errors are left out too: a compile with any does not run.

## Lookup-tolerant search path

Build systems give each translation unit its own `-I` list: the PCH is
built once, and each consumer adds its own directory (some put one
first). clang does not require equal search lists for a PCH, and neither
does the snapshot (WP-1403).

**The lookup log.** The producer records every header lookup the prefix
performed (spec/pp.md "Lookup log"): for each `#include`,
`#include_next`, `#import`, `__has_include`, `__has_include_next`,
`#embed` and `__has_embed` evaluated (and, when
`-fkiln-pp-record-resolve-skipped` is enabled, each skipped-group
`HeaderName` probe via `IncludeResolver::probe_skipped`, WP-5181; nothing
is looked up in a skipped group otherwise), its key (the spelling, `"..."`
or `<...>`, the includer's
directory where the form tries it, and for the `_next` forms the
directory the search continues after) and its result (not found; found
relative to the includer; or found in search directory `D` with `D`'s
characteristic, user, system or `extern "C"` system). A lookup of an
absolute name does not use the search list; it is recorded too, with
its result (WP-2620; a found file is also in the record's file list when
the file was opened, whereas an identify-only skipped probe stays out of
the record's file list and is checked by `stat` without reading it).
Equal keys are recorded once.

**The comparison.** The consumer compares the `include search path`
component by text first: equal (and the working directory equal) is the
fast path, and only the lookups of absolute names and any skipped-group
probes (`Lookup::skipped_probe`, WP-5196) are repeated
(`LookupLog::check_same_list`, which reduces to
`LookupLog::check_absolute` when the log has no skipped-group probes: one
`stat` per absolute name the record's file list does not have, plus
`stat`-only re-checks of skipped-group probes over the search list and
`--embed-dir` list without opening files): a `__has_include("/abs/x.h")`
that failed and now finds the file, one that found a file now gone, or a
skipped-group probe whose target appeared, disappeared, or became shadowed
in a producer-searched directory, refuses the snapshot as below.
Otherwise, after the file check,
it repeats each recorded lookup in order with its own search list (and
its own `--embed-dir` list, working directory and file system) and
compares the results: all equal restores; the first that differs refuses
the snapshot with the warning, and `-v` names it: `include search path:
lookup of <vector> now finds '/w/shadow/vector' (was
'/usr/include/c++/14/vector')`, or `(was not found)`, `now finds
nothing`, `now finds '/w/inc/h' as a system header (was a user header)`.
An `#include_next` that continues after a directory the consumer's list
does not have is a difference (`... continues after '/d', which is not
in the search list`). Tests: `tests/pch_snapshot_search.rs`,
`tests/pp_record_carry.rs`.

**A damaged log** (WP-1396). The log is read after the block checksum has
accepted the section. Its counts are bounded by the bytes left
(spec/snap.md "Threat model"), and `LookupLog::validate` checks every
directory index (each result's, includer's, `after` and search-list
entry) against its directory table, and the `<...>` start against the
list. A log that fails is a section that cannot be read: the snapshot is
refused with a `-v` note (`its lookup log names directory 7 of 3
(result)`), not with the warning, as for any other decoding error. A
log that passes is repeated as written; its names and directories are
only joined into paths and asked about, so an empty, `..`, absolute, NUL
or very long name is a file that is not there, or another file
(`tests/pch_snapshot_fuzz.rs` `snapshot_corruption_fuzz`).

**Silent-failure marks** (WP-3281, version 176). The snapshot carries
`DeclArena::subst_failed` (spec/ast.md §4.1) with the other cold maps;
Sema's trap ledger is flushed before the snapshot is taken, so a prefix
has no entry in flight. A kind is its variant's tag: a value outside the
six kinds is `BadTag`, a decoding error, so the snapshot is refused
(`kiln_ast` `decl::tests::subst_failed_unknown_kind_is_bad_tag`;
`tests/pch_snapshot.rs` `subst_failed_marks_round_trip`).

**Soundness.** (1) The prefix's tokens depend on the search path only
through its lookups' results (the predefines and the feature queries,
which also read options, are components of their own); a result fixes
the file, the name it is known by, whether it is a system header, and
where an `#include_next` in it continues. (2) A result is a function of
its key, the search list and the file system; a key is a function of
earlier results (the includer's name, the directory it was found in).
(3) So, by induction over the producer's lookups in order, a consumer
whose search list gives every recorded key the recorded result performs
the same lookups with the same results, reads the same files (checked
by the file check) and reaches the same prefix.

**Repeating a lookup** asks the file system whether a path is a regular
file, without reading it. For live lookups (`skipped_probe == false`), it
asks only where the producer did not look: a directory the producer's
lookup searched without finding the name (its list from where the lookup
started to its result, and the includer's directory of a `"..."` lookup
found elsewhere) is not asked again when trusted — namely in the
producer's working directory or for absolute directories
(`Trust::ProducerMisses { same_cwd }`, i.e. `same_cwd || dir.starts_with('/')`)
— nor is the file a lookup found when the record's file list has it (the
file check has just seen it). This takes the file system to be the
producer's except for the files the record lists, which is what the fast
path takes for live lookups too; for a relative directory it holds only in
the producer's working directory, so from another one relative directories
are asked. For skipped-group probes (`skipped_probe == true`, WP-5196),
producer misses are never trusted: producer-searched directories (and
unopened skipped hits, which are absent from the record's file list) are
always re-checked by `stat` / directory listing without opening target
files, on both the fast path (`check_same_list`) and the replay path
(`check`). A directory that misses four times is read once as a listing
(spec/pp.md "Lookup caching"). The cost is in
docs/status/pch-snapshot-gates.md ("Search path").

*Corner cases* (`tests/pch_snapshot_search.rs`):

| consumer | result |
|---|---|
| adds a directory that holds none of the prefix's headers (first, last, between) | restores (`unrelated_directories_restore`) |
| reorders directories so that every lookup finds the same file | restores (`unrelated_directories_restore`) |
| adds a directory that shadows a prefix header | refused: `now finds '<dir>/<h>'` (`shadowing_refuses_and_the_replay_re_resolves`) |
| adds a directory that makes a failing `__has_include` succeed | refused: `now finds ... (was not found)` (`has_include_that_now_succeeds_refuses`) |
| gives a prefix directory as `-isystem` instead of `-I` (or back) | refused: the characteristic is part of the result (`the_consumers_list_is_in_force`) |
| `-iquote` | as `-I`, for `"..."` lookups only |
| `-idirafter` | a system directory searched last |
| `-isysroot`, `--sysroot`, `--gcc-toolchain`, `-resource-dir`, `-nostdinc*` | through the search list they build |
| `-stdlib=` | in `options` too (it also selects sema's library builtins), so it still refuses there |
| `CPATH`, `C_INCLUDE_PATH`, `CPLUS_INCLUDE_PATH` | kiln does not read them (no effect on either side) |
| a relative `-I` with the same text in another working directory | the working directory refuses, unless the prefix does not depend on it (below) (`working_directory`) |
| `#include_next` in the prefix | continues after the same directory in the consumer's list (`include_next_in_the_prefix`) |
| `#embed` in the prefix, `--embed-dir` | repeated with the consumer's `--embed-dir` list (`embed_lookups`) |

**Working directory.** The prefix does not depend on the working
directory when every file the record lists and every result of the
lookup log (the includer's directory of a relative hit, the search
directory of a hit, an `#embed` resource's path) is an absolute path:
file names, `__FILE__`, the restored source manager's lazy reads and the
diagnostics' paths are then the same from any directory. The consumer
then leaves the `working directory` component out, and repeats the
lookups when its directory differs. A prefix that names any file
relatively (a header given as `-include h.h` or built as `h.h`) keeps
the component (`tests/pch_snapshot_search.rs` `working_directory`).

## Producer

A producer (spec/driver.md "Precompiled headers") checks the header
exactly as `-fsyntax-only` does. Any error means no PCH is written and
the exit status is 1; a header with warnings gets a PCH and a snapshot
(`tests/pch_snapshot.rs` `werror_prefix_has_no_snapshot`). It then
writes the record and, unless `-fkiln-pch-snapshot=load` or
`-fno-kiln-pch-snapshot` is in force ("Options"), the snapshot section.

**The snapshot pass.** The section is the state after a pass over an
empty main file whose `-include`s are the producer's own followed by the
header (`pch_snapshot::produce`). That pass is the *single pass*
(WP-1393, spec/snap.md "The producer's single pass") when it may stand
in for the header pass, else it runs after the ordinary PCH job (*two
passes*).

- The single pass is not tried (`pch_snapshot::single_pass_blocker`) for
  a C header, with `KILN_PCH_SNAPSHOT_PASSES=2`, `-v`, `-verify`, a time
  trace, `-fkiln-memory-report`, `-fdump-ast`, `-fdump-record-layouts`,
  `-fdump-vtable-layouts`, `-fkiln-dump-cfg`, `-fkiln-cfg-stats`,
  `-fkiln-bmi-image-census`, `-fconstexpr-report`, constexpr profiling,
  or `-MG`.
- A single pass stands in for the header pass only when it wrote no
  diagnostics, the end of its translation unit gave no error, no
  instantiation report and no CFG dump, and nothing a main file alone
  gets could differ (`pch_snapshot::stands_in`: no `#include_next`,
  `#pragma system_header`, module or import line or `#pragma ...
  diagnostic` in the header; no main-file-only unused-declaration
  warning; no `__INCLUDE_LEVEL__` or `__BASE_FILE__`; the header found
  under its own name as a user header). Otherwise the header pass runs,
  and its result is the job's.

Either shape writes the same section and the same PCH, and reports the
same diagnostics and dependency list (`tests/pch_snapshot_producer.rs`
`the_single_pass_stands_in_for_a_quiet_header`,
`the_header_pass_runs_when_a_main_file_could_differ`;
`tests/pch_snapshot_search.rs` `single_pass_modes_and_reasons`). With
`KILN_SNAP_TIMING=1` the producer prints `snapshot-timing: producer single
pass: stands in for the header pass`, or `header pass needed (<why>)`.

**Refusals.** A header without errors whose prefix cannot be
snapshotted still gets its PCH, with no section. The reasons
(`syntax_cmd.rs` `SyntaxJob::snapshot_encode`, `kiln_parse::parse_prefix`):

- the target is not supported, or the preprocessor could not be built;
- the prefix has errors (`the prefix has N error(s)`);
- a module image or carried constants are being recorded;
- a part of the state is not at rest at the end of the header
  (`<Type>.<field>: <why>` from the quiescence checks: `Sema`, the
  parser and the preprocessor; for example a header that ends in a
  global module fragment's `module;` is `Parser.mods: not at rest`, and
  any header under `-fkiln-bmi-image`, whose name gate is on,
  `Preprocessor.name_gate: not at rest`);
- the prefix's header lookups were not recorded;
- an encoding error, or a section block that cannot be built (`the
  section block: <why>`).

Each is reported once: `warning: precompiled header 'p.pch' cannot carry
a snapshot (<why>); its consumers process the header again
[-Wpch-snapshot-unused]` (`drv_pch_snapshot_not_written`), and `-v`
notes `snapshot not written: <why>`. The consumers of such a PCH replay
with a `-v` note only (`tests/pch_snapshot_producer.rs`
`a_prefix_without_a_snapshot_still_gets_a_pch`).

**`-Werror`.** The group `pch-snapshot-unused` is exempt from a blanket
`-Werror` (its ids are `WarningNoWerror`, as clang's
`DefaultWarnNoWerror`): with `-Werror` the warning stays a warning and the
PCH is written. `-Werror=pch-snapshot-unused` promotes it; only then
does a producer that cannot snapshot fail, with exit status 1 and no PCH
written (`tests/pch_snapshot_producer.rs`
`a_prefix_without_a_snapshot_still_gets_a_pch`).
`-Wno-pch-snapshot-unused` silences it.

**Reproducibility** (WP-1415). Two producers give byte-identical PCH
files when they run the same kiln binary with the same command line,
in the same working directory, over input files with the same paths,
contents and modification times, with the same environment variables
that the identity reads (`SOURCE_DATE_EPOCH`, `KILN_REPRODUCIBLE_TIME`)
and the same toolchain found (GCC installation, resource directory).
Nothing else enters the bytes: not the output path, the process, the
time of the build, thread scheduling (the only threads list
directories, and their results are joined in order), memory addresses
(sharing is numbered in write order, spec/snap.md "Sharing") or a hash
seed (every hash table a snapshot writes has a fixed hasher,
spec/snap.md "Hash maps"); the encoding has no padding. The bytes that
legitimately depend on the invocation:

| bytes | depend on |
|---|---|
| the record's `cwd` line and the identity's `working directory` | the absolute working directory |
| each `file` line | the file's absolute path, size, modification time (nanoseconds) and content |
| the record's `kiln` line, the identity's `kiln build` | the kiln version and build identity (spec/driver.md "Build identity") |
| the identity's `include search path`, `predefined macros`, `target`, `options` | the command line and what it resolves to: the search directories as found (absolute where the toolchain's are), the target, the predefines |
| the identity's `reproducible time`; the text of `__DATE__`, `__TIME__` and `__TIMESTAMP__` the header expanded | `-fkiln-reproducible-time`, `KILN_REPRODUCIBLE_TIME`, `SOURCE_DATE_EPOCH` (spec/driver.md "Reproducible time"); without them, the time of the build and the header's modification time |
| the roots' file names (and `__FILE__` spellings) | the names as the header and the search list spell them: relative for a relative `-I`, absolute for an absolute one; `-fmacro-prefix-map` rewrites `__FILE__` |
| the `image` and `end` lines | the checksums of all of the above |

So a packager who builds the same sources twice in the same directory,
with the modification times clamped (as `SOURCE_DATE_EPOCH` builds
usually do) and the same epoch, gets the same file; building in another
directory changes the record's `cwd` and `file` lines and the identity's
working directory, and nothing in the roots (a relative `-I` leaves no
absolute path there). Byte equality is promised between runs of one
kiln binary, not between kiln builds for different host architectures:
a hash table's iteration order follows its group width, which is the
host's. Tests: `tests/pch_snapshot.rs` `reproducible::same_bytes_twice`
(a C++ prefix with templates, lambdas and inline functions, and a C
prefix, each built twice in fresh processes) and
`reproducible::another_directory_changes_only_its_paths`.

## Consumer

A compile with `-include-pch p.pch` (or a PCH found by the `-include`
probe, or picked from `-include-pch <dir>`) takes these steps in order
(`crate::pch::consumer`):

1. **Read the record** as a stream ("File layout"). An unreadable,
   foreign, clang, corrupt, older or newer record is an error
   (spec/driver.md "Precompiled headers", the record's diagnostics; the
   `-E`/`-M` exception there). `tests/pch.rs`
   `stale_missing_and_foreign`; `tests/pch_snapshot.rs` `cross_version`.
2. **`-E` and `-M`** replay without validating: they preprocess the
   header the PCH was built from, then the `-include`s.
3. **Validate the record** (unless `-fno-validate-pch`): the clang level
   in the `kiln` line ("built from a different branch"), the language
   options, the target,
   the macros, then every non-system file's size and content, with
   clang's diagnostics and order (spec/driver.md "Precompiled headers").
   Any failure is an error and the compile stops. `tests/pch.rs`
   `option_mismatches`, `stale_missing_and_foreign`.
   A record of another build passes this step when nothing else differs,
   and the consumer then replays, with the warning, before it looks at
   the snapshot (WP-5749). It takes from the record only what a replay of
   any PCH takes: the names of the header, of the producer's `-include`s
   and of the files for the dependency output. A header that is gone is
   an error, here or at the replay. `tests/pch_snapshot.rs`
   `another_build_at_the_same_path`, `another_build_without_the_header`,
   `another_build_with_a_changed_header`.
4. **Consumers that always replay**, with a `-v` note
   (`pch::snapshot_refused`): a module unit (an input whose first
   declaration, after comments and directives, is `module` or `export
   module`; a replay puts the header before its module declaration,
   which is an error, while a restore would accept it as clang's PCH
   does), and a `-verify` consumer whose header has a file that may
   hold a directive of one of its prefixes (a replay lexes the header,
   and its directives count). `src/pch.rs` `module_units`,
   `verify_directives`; `tests/pch_snapshot.rs` `verify_consumers`,
   `chained_and_module_consumers`.
5. **Find the snapshot** (`pch_snapshot::find`): the section in the
   block; its header; the schema hash; the identity; the lookup log's
   validity; the file check; the lookups (absolute names and skipped-group
   probes even when the search list and working directory match, via
   `LookupLog::check_same_list`; all lookups when either differs, via
   `LookupLog::check`). The first that fails refuses the snapshot.
6. **Restore** the roots and go on with the main file, then the
   consumer's own `-include`s that the producer did not have. A restore
   that gives up during the job replays (`snapshot not used (<why>); the
   header is replayed`).
7. Otherwise **replay**: the compile behaves like `<consumer args>
   -include <producer's -include>... -include <producer's main>
   -include <consumer's -include>...`. A consumer `-include` the producer
   already had is dropped (CMake's `-include-pch p.pch -include
   cmake_pch.hxx` would otherwise enter its unguarded `cmake_pch.hxx`
   twice). A relative path is resolved against the producer's working
   directory when the consumer's is different. `tests/pch.rs`
   `replay_order_and_cwd`, `cmake_producer_and_consumer`.

**The file check** (`pch_snapshot::file_changed`), every file the record
lists, system files included:

- `-fkiln-pch-validate=mtime` (the default): a file with the recorded
  size and modification time is unchanged and is not read. Another size
  is changed. The same size with another time is read and hashed: the
  same text is accepted (a touched file), other text is changed. A
  record without a time (0) is hashed. This is clang's check, with the
  content as the fallback rather than an error.
- `-fkiln-pch-validate=content`: every file is read and hashed.

`tests/pch_snapshot.rs` `file_check`. An edit that keeps both the size
and the modification time is not detected in `mtime` mode (as in
clang); `content` detects it. The restored source manager re-reads a
prefix file only when its text is first needed (a caret line, a
presumed location, `-g`), and checks it against the recorded length and
content hash then: a file that no longer matches ends the compilation
with `fatal error: file '<f>' has been modified since the precompiled
header '<p.pch>' was built: content changed` (`drv_pch_file_modified`)
after the consumer's own diagnostics, with exit status 1 and no output;
it never compiles against text it did not check. A `#line` directive
whose recorded physical line does not match the text is treated the
same (spec/source.md "Snapshots"). `tests/pch_snapshot.rs`
`prefix_file_changed_after_the_check`.

**Every reason to replay.** Each prints `note: precompiled header
'<pch>': snapshot not used: <why>` under `-v` (and `snapshot-timing:
note: not used: <why>` under `KILN_SNAP_TIMING=1`). The configuration
reasons also warn once, before the job: `warning: precompiled header
'p.pch' was built with a different configuration (<why>); the header is
processed again [-Wpch-snapshot-unused]` (`drv_pch_snapshot_unused`).

| reason | warns |
|---|---|
| `-fno-kiln-pch-snapshot`, `=write` (the consumer replays by request) | no (no note either) |
| `=check` (restores and replays; "Options") | no |
| `-E`, `-M` | no (no note) |
| a module unit; a `-verify` consumer with directives in the header (step 4) | no |
| the PCH has no snapshot section | no |
| the section block cannot be read (`<why> in its section block`) | no |
| the section is truncated, or has another magic | no |
| another build wrote the record, or this kiln has no build identity (step 3; not with `-fno-validate-pch`) | **yes** |
| the section has another format version | **yes** |
| another schema hash (`written by another build (schema hash)`) | **yes** |
| the head or the lookup log cannot be decoded | no |
| an identity component differs (`<component> differs ...`) | **yes** |
| the consumer records odr-use records and the producer did not (`odr-use records differ`, WP-5141) | **yes** |
| a file the record lists changed (`'<f>' changed`, `changed size`, `is gone`) | **yes** |
| a lookup finds something else (`include search path: ...`) | **yes** |
| the roots cannot be read from the file | no |
| the restore gives up during the job | no |

`tests/pch_snapshot_search.rs` `the_warning_is_controllable`,
`by_design_replays_do_not_warn`; `tests/pch_snapshot.rs`
`identity_components`, `section_header`, `cross_version`, `file_check`;
`tests/pch_snapshot_fuzz.rs` `snapshot_corruption_fuzz`.

As at the producer, the group is exempt from a blanket `-Werror`; only
`-Werror=pch-snapshot-unused` promotes the warning, and the compile then
stops as for a rejected PCH (exit status 1). `-Wno-pch-snapshot-unused`
silences it (`tests/pch_snapshot_search.rs`
`the_warning_is_controllable`).

**`-verify`.** A `-verify` consumer restores, and the verifier sees the
main file's (and the later `-include`s') comments and the consumer's
diagnostics. It replays when the header reported any warning or error
when it was built (a directive expecting one, e.g.
`expected-warning@p.h:1`, could not be satisfied by a restore) or in
the step-4 case. clang 19 instead never sees the header's diagnostics or
directives with `-include-pch` (`tests/pch_snapshot.rs`
`verify_consumers`).

**State carried across the PCH.** Identical to replay
(`tests/pch_snapshot.rs` `open_state_at_the_end_of_the_prefix`,
`pragma_visibility_not_carried_across_pch`, `c_header`; `tests/pch_decls.rs`):
`#pragma push_macro` without its pop, `#pragma clang diagnostic push` without
its pop, `#pragma pack(push)`, `#pragma once` in the header (the main
file's `#include` of it is skipped), `#pragma STDC FP_CONTRACT`, a
pending `#pragma weak` (the alias form too), a pending `#pragma
redefine_extname`; C headers (tentative and K&R definitions,
`_Static_assert`, `#pragma pack`, VLA typedefs in the main file).
`#pragma GCC visibility push` is *not* carried across a PCH boundary in
either snapshot or replay mode, including every inner boundary of a
chained PCH (matching clang 19/22: declarations inside each PCH keep
their pushed visibility, declarations in the next PCH or consumer do not
inherit it, pushes from a consumer's own `-include` survive into the
consumer, and `#pragma GCC visibility pop` in the next PCH or consumer
reports `#pragma visibility pop with no matching #pragma visibility
push`; `pragma_visibility_not_carried_across_pch`,
`pragma_visibility_consumer_include_survives_pch`,
`pragma_visibility_chained_pch`). A
header that ends inside a `#pragma clang attribute push` or inside `#if`
is an error at the producer (no PCH). `#pragma STDC FENV_ACCESS ON` is
an error in any header.

**Dependency output.** The consumer's `-MD` list is the same as
replay's: the PCH's input files (as recorded, relative to the
producer's directory), then the main file and its headers, as clang
lists them with `-include-pch`. With `-include p.h` the main file comes
first, as clang's (`tests/pch_snapshot.rs` `depfile_order`;
`tests/pch.rs` `user_only_depfile`).

**Chained and module consumers.** A PCH built with another
`-include-pch` gets a snapshot of the whole prefix, and its consumer
restores. A consumer with `-fmodule-file=` restores when the producer
had the same options (they are in the identity)
(`tests/pch_snapshot.rs` `chained_and_module_consumers`,
`module_fragment_repeats_the_prefix`).

## Diagnostics from the prefix

The header's own diagnostics are shown when the PCH is built and not
again when it is used, as with clang's PCH. The restored engine counts
only the consumer's, so the summary line is clang's (`1 warning and 4
errors generated.`). `-v` says how many were not shown (`snapshot
restored; the N warning(s) and error(s) its header reported when it was
built are not shown again`). A replay still shows them: its first N
warnings and errors are the header's ("Deviations from clang").
`tests/pch_snapshot.rs` `header_diagnostics_are_not_shown_again`;
`tests/pch_decls.rs` `check_accepts_header_warnings`.

State that affects later diagnostics is carried: the `#pragma clang/GCC
diagnostic` mappings and an open `push`, and the deduplication set
(spec/diag.md §7.4: a diagnostic the prefix printed at a place is not
printed again for the same place and context). Warnings kiln gives once
per entity keep their tables in `Sema` (spec/sema.md "Snapshots"): as
with replay, a template the main file instantiates again warns again at
the same place with the new context, an undefined internal function used
in the prefix is reported once at the end of the unit, and a deprecated
entity is reported at each use (`tests/pch_snapshot.rs`
`diagnostic_state_is_carried`; `tests/pch_snapshot_producer.rs`
`a_prefix_leaves_end_of_unit_warnings_to_its_consumer`). `-Werror`,
`-Wfatal-errors`, `-ferror-limit=` and `-ftemplate-backtrace-limit=` stay
the consumer's.

## Options

- **`-f[no-]kiln-pch-snapshot[=write|load|check]`**, the last one wins
  (`tests/pch_snapshot.rs` `modes`, `check_mode`,
  `check_mode_prefix_warns`):

  | option | producer | consumer |
  |---|---|---|
  | (none; the default since WP-1404) | writes the section | restores it |
  | `-fkiln-pch-snapshot` | writes the section | restores it |
  | `=write` | writes the section | replays |
  | `=load` | writes none | restores it |
  | `=check` | writes the section | restores it **and** replays, compares, reports a difference |
  | `-fno-kiln-pch-snapshot` | writes none | replays |

  `=check` compiles the main file to `-fdump-ast=locs` twice in the same
  process, once restored and once replaying, and compares (1) whether
  the snapshot could be restored at all, (2) the diagnostics, and (3)
  the dump. For (2), the `N warnings generated.` lines are left out and
  replay's diagnostics must be the restored ones, preceded only by lines
  without an error (the header's own warnings). The first difference is
  the error `the snapshot of precompiled header '<pch>' differs from
  replaying the header: <what> differs at line N: '<snapshot>'
  (snapshot) vs '<replay>' (replay)` (`drv_pch_snapshot_mismatch`), and
  the compile fails. The job's own results (diagnostics, dump, IR, `-MD`
  list) are replay's. It is the debugging mode: three front-end runs.
- **`-fkiln-pch-validate=mtime|content`**: the file check ("Consumer");
  `mtime` by default.
- **`-fkiln-pch-image[=write|check|load]`** (WP-1397) is accepted and
  ignored: it selected the declaration-image PCH of kiln 1.1, which the
  snapshot replaced. The driver warns once per invocation, naming the
  last one written: `warning: '-fkiln-pch-image' is ignored: the
  precompiled header snapshot replaced it [-Woption-ignored]`
  (`drv_pch_image_ignored`). `-fno-kiln-pch-image` is accepted silently;
  the last of the two wins. Any other value is still `invalid value
  '<v>' in '-fkiln-pch-image=<v>'`. The PCH and the compile are those
  without the option (`tests/pch.rs` `retired_image_option_is_ignored`).
- The options are listed in `--help` ("PRECOMPILED HEADERS").

**Environment.**

- `KILN_SNAP_TIMING=1` (any value but empty or `0`) prints
  `snapshot-timing:` lines on standard error: the producer's pass shape
  and encode time, the consumer's find and restore split, the
  `snapshot-timing: note: <what>` form of every `-v` snapshot note, and
  the process phases. The harness reads them (spec/harness.md "Snapshot
  accounting"); `tests/pch_decls.rs` and `tests/pch_snapshot_producer.rs`
  use them to tell a restore from a replay.
- `KILN_PCH_SNAPSHOT_PASSES=2` makes the producer take two passes
  ("Producer"), for a comparison of the two shapes
  (`scripts/pch-snapshot-diff.sh`).

## Deviations from clang

docs/COMPATIBILITY.md "Precompiled headers" lists these for users.
Tests: `tests/pch.rs` `stale_missing_and_foreign` (the clang PCH and
the same-size edit; `tests/pch_snapshot.rs` `file_check` the touch), `include_probes_for_pch` (the probe,
compared with clang++-19), `preprocess_unreadable_pch` (`-E`);
`tests/pch_snapshot.rs` `cross_version`, `header_diagnostics_are_not_shown_again`,
`verify_consumers`, `chained_and_module_consumers`,
`module_fragment_repeats_the_prefix`.

- A kiln PCH is not a clang PCH, and neither reads the other's: a clang
  PCH given to kiln is `fatal error: file 'p.pch' is a precompiled header
  built by clang; kiln reads only its own precompiled headers`.
- A touch that leaves the content unchanged is accepted, and a same-size
  edit is `content changed`; clang compares modification times (`mtime
  changed (was N, now M)`) or misses an edit made within the same
  second.
- A refused snapshot replays, with `-Wpch-snapshot-unused` where the
  configuration differs; clang rejects a PCH whose configuration differs
  (an error) and has no fallback. The record's own checks are clang's
  errors.
- A replay consumer reports the header's warnings again; a restore, like
  clang, does not.
- A `-verify` consumer replays when the header reported diagnostics or
  may hold directives; clang never sees them.
- The `.gch` probe accepts kiln's and clang's PCH magic, not an object
  file with a `__clangast` section, which clang also accepts.
  `-Wp,-include,<h>` is probed, since kiln splices `-Wp,` into the
  driver's arguments; clang does not probe it.
- A symbolic link given as the PCH's `-o` stays, and the file it names is
  replaced (`tests/output_paths.rs`). clang 22 renames its temporary file
  over the link and leaves the file it named as it was. Deliberate
  (WP-6019), and the same as kiln's and clang's module files. An object is
  written through a link too, but a tool that kiln runs can replace or
  remove a link: the in-place `llvm-objcopy` of `-c -g -gz`, the linker
  when it links onto a link to a file, and `llc` when it fails after it
  opened the output (a bad `asm`).
- `-fpch-preprocess` is an unknown argument; `-fpch-codegen` and
  `-fpch-debuginfo` are accepted and emit nothing (a PCH is not an
  object).
- clang's `-E` reads the header name from one of its own PCHs and
  preprocesses it; kiln reports a clang PCH and goes on without it.
- A module unit that kiln builds in-process for `-fmodule-file=M=a.cppm`
  begins with the importer's predefines, which carry its `-include` and
  `-include-pch` lines. So the PCH also applies to the module unit, and a
  declaration it adds before `module;` is an error there. A two-step
  build with the same flags behaves the same. clang never builds a module
  unit from an importer's command line.
