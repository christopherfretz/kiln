//! Kind-2 module files, part 2a: the declaration and type image
//! (spec/modules.md §11.11 "Part 2a").
//!
//! The writer serialises the declarations of a module interface unit's
//! purview and the types they use, with every id rewritten to an index in
//! the image (one index space per arena: names, types, declarations). An
//! importer that is given the image builds the unit from it through the
//! [`kiln_ast::AstBuilder`] instead of replaying the unit's source: one
//! builder call per record, no lexing, parsing or semantic analysis.
//!
//! Coverage. Only what can be rebuilt exactly is written: the list is
//! spec/modules.md §11.11 "Part 2a" (declarations, function bodies,
//! initializers, since S3 non-template classes, and since WP-1120
//! polymorphic ones with virtual bases). Anything else (a polymorphic
//! class template, a global module fragment, an import, a declaration
//! outside the unit's main file, ...)
//! makes the writer emit no image, and the importer replays the source as
//! before (the fallback; correctness first; `-v` prints the reason).
//!
//! Reading is total: [`decode`] validates every index, offset and length
//! before anything is built; a malformed image is the module file's
//! corrupt-file error and builds nothing.

use kiln_ast::consts::Scalar;
use kiln_ast::decl::{
    Access, ConstexprKind, CtorInitKind, DeclFlags, DeclKind, Defaulted, DefinitionBits, EnumData,
    FnSpec, FnStorage, FriendKind, FriendTarget, InitStyle, ParamData, TagKind, TemplLinkKind,
    TlsKind, VarPlaceholder, VarSpec, VarStorage,
};
use kiln_ast::ids::ListId;
use kiln_ast::modules::{Owner, UnitKind};
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator};
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{
    AutoKeyword, BuiltinType, ExcSpec, FuncInfo, Nns, NoexceptValue, ParamAbi, Quals, TagKeyword,
    TemplateArg, TypeContext, TypeView,
};
use kiln_ast::{DeclHead, DeclId, NnsId, QualType, TypeId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc};

use crate::Sema;
use crate::modules::Directive;

mod aggconsts;
mod alignfix;
mod anon;
mod attrs;
mod bindings;
mod body;
mod builtintempl;
mod classtempl;
mod classusing;
mod clauses;
mod constraints;
mod constrspec;
mod declocs;
mod dedup;
mod defcmp;
mod deptypes;
mod depusing;
mod diagif;
mod explinst;
mod exprs;
mod extents;
mod fnspec;
mod fnsugar;
mod fpstate;
mod friend;
mod lambdas;
mod latedef;
mod localexterns;
mod locs;
mod members;
mod membertempl;
mod mtspec;
mod named;
mod oodefault;
mod outerspec;
mod outside;
mod ovlmember;
mod patinit;
mod predef;
mod protoparams;
mod psel;
mod refs;
pub(crate) use psel::PartialChoice;
mod requires;
mod scope;
mod selfbase;
mod spec;
mod specbase;
mod specinit;
mod specparam;
mod splits;
mod templ;
mod tttp;
mod unattached;
pub use unattached::ArgumentWatch;
mod varspec;
mod written;

use body::{Bodies, BodyState, Root};
pub(crate) use exprs::TexprState;
pub(crate) use locs::Locs;
use locs::{FileRec, LocTable, SlocRec};

/// The image format's version (the first field); bumped on any change.
/// Version 132 (WP-4142) carries qualified routes and namespace path steps.
/// Version 133 (WP-4193) carries partial specialization argument bounds.
/// Version 134 (WP-4215) carries exact declarations of written declaration names.
/// Version 135 (WP-4245) carries substitution-key completeness accounts,
/// parse-time region spans, outer-bound records and delegation records.
/// Version 136 (WP-4290) records whether a namespace-scope anonymous union
/// object was declared `static`.
/// Version 137 (WP-4306) carries `availability` attributes (`Op::Avail`).
/// Version 138 (WP-4231) carries ordered leading return type locations.
/// Version 139 (WP-4480) carries the unkeyed marks of specialization rows.
/// Version 140 (WP-4246) requires non-type parameter type slots in partial match roots.
/// Version 141 (WP-4282) requires written member-pointer class type patterns.
/// Version 142 (WP-4516) requires the updated declaration use marks.
/// Version 143 (WP-4509) carries holes in Satisfaction key argument lists
/// and the lookup counts of short-circuited constraint slots.
/// Version 144 (WP-4550) requires normalized parameter-index attribute flags.
/// Version 145 (WP-4537) carries class-member route tag 5 and the flag for
/// pack-index qualifier entries.
/// Version 146 (WP-4533) records attribute placement in namespace headers.
/// Version 147 (WP-4560) carries the friend binding deferral flag.
/// Version 148 (WP-4540) requires the NTTP type coverage policy, including
/// omitted defaults, and its written parameter spans in the refs section.
/// Version 149 (WP-4563) requires substituted NTTP checks in partial matches.
/// Version 150 (WP-4562) also requires them for deduced array bounds.
/// Version 151 (WP-4549) requires validation of decltype operands.
/// Version 152 (WP-4548) carries explicitly defaulted declarator ends.
/// Version 153 (WP-4626) requires classification of deferred type member
/// lookup in written-reference patterns.
/// Version 154 (WP-4529) requires Satisfaction accounts to include constraint
/// entries that would have been dependent with unknown enclosing arguments.
/// Version 155 (WP-4618) requires Satisfaction accounts to track resolved
/// variable rows with value-dependent initializers.
/// Version 156 (WP-4530) requires written lookup misses for rejected deduction.
/// Version 157 (WP-4650) carries the deduced arguments of a selected partial.
/// Version 158 (WP-4651) keys inherited template defaults by their written parameter.
/// Version 159 (WP-4635) requires Satisfaction accounts to include dependent
/// enumerator values, constexpr bodies, dependent construction, default member
/// initializers and inherited names reached through dependent bases.
/// Version 160 (WP-4636) requires accounts for dependent value lookups in
/// accepted partial matches and defaults, including accepted member partials
/// and function defaults that depend on a selected partial.
/// Version 161 (WP-4629) links direct variable template initializers to their
/// concept Satisfaction accounts and covers other value-dependent variable
/// template initializers.
/// Version 162 (WP-4647) includes default member initializers reached through
/// implicit subobject construction.
/// Version 163 (WP-4646) requires partial specialization argument bounds in
/// all recording modes.
/// Version 164 (WP-4651, WP-4658) records fully bound definition-time defaults,
/// preserves coverage gaps in repeated or delegated defaults and requires
/// marks for unkeyed dependent alias bindings.
/// Version 165 (WP-4655) requires lexical scope for block using-directives.
/// Version 166 (WP-4670) carries failed attempts in the written-reference keys.
/// Version 167 (WP-4658) keys settled dependent aliases and preserves their first regions.
/// Version 168 (WP-4670) records failed partial specialization matches.
/// Version 169 (WP-4668) records written destructor type names and `COLD_DTOR_WRITTEN`
/// for explicit destructor calls when written references are enabled.
/// Version 170 (WP-4702) carries function-prototype `ParmVar`s and their canonical text owners in `refs`.
/// Version 171 (WP-4670) records failed alias and default-argument attempts.
/// Version 172 (WP-4721) carries typed destructor-companion links (`dtor_companions`) in `refs`.
/// Version 173 (WP-4670) records failed and rejected function template deductions.
/// Version 174 (WP-4696, WP-4712) exempts pure dependent initializers and
/// pure dependent base specifiers from dependent-value misses.
/// Version 175 (WP-4704) adds `COLD_CONV_WRITTEN` carrying `ColdExprData::conv_written_type`.
/// Version 176 (WP-4720) carries `SubstKind::NttpType` keys and delegations.
/// Version 177 (WP-4734) carries `ExprDeps::LOCAL` (bit 5, value 32) on
/// references to non-dependent template locals instead of `ExprDeps::INSTANTIATION`.
/// Version 178 (WP-4742) carries function template `Deduction` region spans
/// (`ReturnType`, `ParamType`, `Noexcept`, `Explicit`) in `refs`.
/// Version 179 (WP-4687) carries `USING_BEGIN` (`ColdDeclData::begin_loc`) in `declocs`
/// for using-declarations' qualifier start locations.
/// Version 180 (WP-4773) adds `COLD_USING_OWNER` (bit 23) carrying
/// `TemplateTables::dependent_using_owner`.
/// Version 181 (WP-4788) carries the `SpecMissFrame` discriminant byte on each
/// `spec_misses` record in `refs`.
/// Version 182 (WP-4786) carries dependent range-for ordinary routes/udirs/pattern origins,
/// `TOKEN_LESS_DEPENDENT` rows, and unit-level `known_divergences` in `refs`.
/// Version 183 (WP-4822) adds `COLD_TEMPLATE_ID_REF` (bit 24) carrying
/// `OverloadState::template_id_refs` (the `[over.over]` `UnresolvedLookupExpr`
/// overload set of an early-resolved function template-id).
/// Version 184 (WP-4833) carries `VarData::local_index` (`NONE` for non-locals) on `Payload::Var`.
/// Version 185 (WP-3930) carries `DeclExtent::locus` as the 11th location in `extents`.
/// Version 186 (WP-4869) adds `COLD_DEP_MEMBER_FOUND` (bit 25) carrying
/// `TemplateTables::dependent_member_found` (definition-time found declarations
/// of a `CXXDependentScopeMemberExpr`).
/// Version 187 (WP-4927) adds `COLD_PATTERN_CONST_EVAL` (bit 26, flag only)
/// carrying `ImmState::pattern_const_eval_calls` (pattern calls built inside
/// an immediate function context or manifestly constant-evaluated operand).
/// Version 188 (WP-4790) carries selection-place to `Deduction`/`PartialMatch` key
/// links (`place_attempts`), `place_incomplete` flags (`Unswept*`,
/// `UnrecordedSelection`, `ConstEval`, `DeductionGuide`; unknown bytes fail
/// closed), pattern-place nodes and `pattern_heads` in `refs`, `Key::NnsHead`
/// (tag 4) in `written`, and `TokenLessRole::{DeclInit, LambdaCapture,
/// DecltypeScope, ReturnInit, TypeQuery, ThrowInit, NewInit}` (tags 29–35).
/// Version 189 (WP-4986) carries `SubstKind::BaseClause` keys, delegations, and
/// `RegionPart::BaseClause` region spans for dependent class base-clauses.
/// Version 190 (WP-4981) carries `place_attempts` links and `place_incomplete`
/// flags for every key kind (`Alias`, `DefaultArg`, `Satisfaction`,
/// `NttpType` too) and the `place_incomplete` tag 8 (`ClassDefinition`).
/// Version 191 (WP-4996) carries `SubstKind::{VarInit, ConstexprBody}` keys,
/// delegations, and `RegionPart::{VarInit, ConstexprBody}` region spans.
/// Version 192 (WP-4987) carries each carried instantiation's caller events
/// (`inst_caller_events`: entity, reach, misses and delegations) in `refs`.
/// Version 193 (WP-4999) turns each instantiation's caller events into a set
/// with `Inst` links (tag `0xFE`) to nested or reused instantiations.
/// Version 194 (WP-5026) carries `TemplState::extent_miss` in `refs` for
/// cross-module entity-extent accounting (spec/ast.md §18.14.11).
/// Version 195 (WP-5033) carries `TemplState::exc_spec_miss` in `refs`
/// (computed exception specifications that read an unproved part).
/// Version 196 (WP-5001) carries the passed `Deduction` step identities
/// (`key_passes`) after the outer-bound records in `refs`.
/// Version 197 (WP-4998) generalizes bit `0x80` on carried delegation records
/// (`DELEG_LINKED`) across all `SubstKind`s and outcomes to record whether the
/// delegation was linked in the producer, so importers reconcile lost or newly
/// linked delegations of any kind and reverse unlinked charges when targets are
/// later committed.
/// Version 198 (WP-5087) carries the made-by links of template-keyed rows
/// (`made_by`) after `exc_spec_miss` in `refs`, and the `place_incomplete`
/// tag 9 (`ParentOmitted`) for a key whose enclosing attempt is left out.
/// Version 199 (WP-5068) carries `member_extent_miss` in `refs`: the missed
/// members of instantiated classes that have no word of their own.
/// Version 200 (WP-5075) carries `TemplState::body_miss` in `refs`, after
/// `member_extent_miss`: the `constexpr` functions whose parsed body read
/// an unproved part.
/// Version 201 (WP-5114) validates the dependent-call record of entries in
/// `refs` (`REF_DEPENDENT_CALL`, `REF_CALL_HELD` in `extra_flags`).
/// Version 202 (WP-5118) carries a key's spelling record (key flag 4,
/// after its failure point): written positions, formed flag, rest, sugared
/// converted arguments (encoded as the key's own: a pack as its count and
/// elements, a `Satisfaction` or `NttpType` key's holes as the hole tag)
/// and the root type as built.
/// Version 203 (WP-5121) carries `TemplState::late` in `refs`, after
/// `body_miss`, as a graph: the vertices the pending bits and the waiting
/// keys reach, each bit's vertex, and each key's edges.
/// Version 204 (WP-5142) carries `TemplState::selection_miss` in `refs`,
/// after `late`: the selection bits of class templates and the selection
/// marks of class template specializations (rule S).
/// Version 206 (WP-5134) adds the `pattern_friend_links` section after
/// `dependent_member_specs`: the friends of templated classes linked off
/// their entity's chain (`Ast::link_pattern_friend`), whose records carry
/// no previous declaration, then the `pattern_friend_firsts` section: the
/// declarations keyed by such a friend that declared their entity first
/// (`Ast::link_after_pattern_friend`, a side relation: the declaration's
/// record is an ordinary first declaration), then the
/// `pattern_friend_class_firsts` section: the friend class templates that
/// are still the first declaration of their entity, which key a later class
/// template of their namespace (`Sema::pattern_friend_class_firsts`), in an
/// importing unit too.
/// Version 207 (WP-5013) adds `TokenLessRole::SelectedCtor` (tag 36) in `refs`.
/// Version 208 (WP-4977) adds the `deferred_default_uses` section after
/// `pattern_friend_class_firsts`: `(expr_idx, [(decl_rec, loc), ...])` rows in
/// ascending `expr_idx` order carrying `InstState::deferred_default_uses` for
/// carried default arguments and default member initializers.
/// Version 209 (WP-5197) adds the `alias_converted` section after
/// `deferred_default_uses`: `(ty, written, args)` ascending by type index `ty`,
/// carrying the sparse `TypeContext::alias_converted` entries
/// (`AliasConvertedArgs`) for carried substituted alias template
/// specialization types (both non-dependent and dependent).
/// Version 210 (WP-5123) carries the AST/token head location on
/// `NodeRec::Oper` in `refs` (`pattern_head(PatternNode::Oper(e, slot))`),
/// matching `DeclType`/`ExprType`/`ExprRow`/`Base`/`MemInit`.
/// Version 211 (WP-5214) requires qualified route sets to retain all winning origins.
/// Version 212 (WP-5249) carries the ADL reach of a dependent pattern entry
/// in the written-reference section.
/// Version 213 (WP-5243) carries keys-only written template-id recognition
/// records (`template_ids`) in the written-reference section (`spec/ast.md`
/// §18.18).
/// Version 214 (WP-5165) carries the unit's quiet-window count and parsed
/// template argument-list spans (`arg_lists`) in `refs`, after
/// `keys_left_out`, and the selection-coverage region parts (`DeclType`,
/// `EnumBase`, `Contract`, `Body`, `Members`, `FunctionDefault`) in its
/// regions (`spec/ast.md` §18.19).
/// Version 215 (WP-5232) carries function-template deduction-input provenance
/// (`deduction_inputs`) after `place_attempts` in `refs`, failing closed when
/// an operand expression lives in an uncarried body.
/// Version 216 (WP-5111) requires written-reference evidence for reads of
/// enum underlying and promoted types in the existing extent and key records.
/// Version 217 (WP-5244) adds the folded-operand bit to the extra flags
/// of written-reference entries.
/// Version 222 (WP-5084) carries lambda body evidence and misses from required
/// evaluations inside constexpr bodies in `body_miss`. Provisional versions
/// 219 and 220 can lack the latter evidence and must replay the source capsule.
/// Version 223 (WP-5379) preserves attribute syntax on function declarations
/// even when semantic analysis discarded the attribute. Older images cannot
/// establish the absence of attributes on redeclarations.
/// Version 224 (WP-5450) carries the formed-type record of class and alias
/// template-id rows (`formed`, after `declared`) in `refs`.
/// Version 231 (WP-5557) has the layout of version 225 and requires a
/// template's defaulted comparisons to use the operators unqualified lookup
/// finds at the `= default`: stored bodies, types and rows of an older image
/// can name the operator argument-dependent lookup alone selected.
/// Version 238 (WP-5764) carries the definition-only routes of member-access
/// qualifier components (`def_only`, after `formed`) in `refs`.
/// Version 242 (WP-5603) reads `failed` for every failed root slot of a
/// failed partial match, also before an argument slot, and carries the
/// `->` row of a failed member access. Older images hold the earlier roots.
/// Version 256 (WP-5556): constants that a source-location builtin inside a
/// macro invocation went into (array bounds, template arguments, `constexpr`
/// variables) are those of the invocation's last token. Older images hold
/// those of its start and must replay.
/// Version 259 (WP-5579) carries the written qualifiers of
/// pseudo-destructors (`pseudo_dtors`, after `dtor_companions`) in `refs`.
/// Version 260 (WP-5693) keeps the layout. The `order_dependent` flag of a
/// key's spelling record compares template parameters by identity (position,
/// or place where they are written) and not by name: an older image can lack
/// the flag for two parameters of one name, and can hold it for a mere
/// difference in names.
/// Version 261 (WP-5745) carries what a substitution key skipped
/// (§18.14.15) and what its certificate leaves out (§18.14.11), behind two
/// more key flags.
/// Version 262 (WP-5838) has the layout of version 261 and requires the charge
/// of a bare missing place in its key's account (spec/ast.md §18.14.12). An
/// older image can hold such a key with an account of zero, which is malformed
/// here: its source capsule is replayed instead.
/// Version 263 (WP-5763) carries the candidates each resolved call and
/// operator had (`AdlSetRec::found`, `cand_rows`, `token_less_cand_rows`) in
/// `refs`: an older image has none, which would read as "not recorded".
/// Version 264 (WP-5819) has the layout of version 263. In it, a choice made by
/// a completion that no type names (`++p`, `p[1]`) has a place, so the bare
/// missing place of a key is a defect. An older image can hold such a key for
/// valid code, which the self-check of a dump rejects: its source capsule is
/// replayed instead.
/// Version 273 requires the constraint region of a lambda's own
/// requires-clause (WP-5645, WP-5685). In an older image the clause is part of
/// the declaration around the lambda, whose names would read as covered while
/// the lambda's satisfaction key is open (`spec/ast.md` §18.19).
/// Version 276 (WP-6087) keeps the layout. `T{y}` with a prvalue `y` of the
/// class is a marked cast over `y` (`ExprFlags::ELIDED_LIST`); an older image
/// holds `y` alone, which matches and mangles as `y`.
/// Version 277 (WP-5674) has the layout of version 276. Types, constants
/// and bodies of an older image can hold the bound 1 for a static data
/// member template declared as an array of unknown bound and used before
/// its definition; the definition's bound is stored now.
/// Version 283 (WP-5792) has the layout of version 277 and requires the
/// written qualifier of a destructor name (`x.N::B::~B()`) and the lookup of
/// a member access's qualifier in the object's class at the instantiation:
/// stored patterns, bodies and values of an older image can name what the
/// definition found.
/// Version 284 (WP-5906) carries the alignment an `alignof` keeps
/// (`ExprArena::fix_alignof`), one more word in each `sizeof` and `alignof`
/// record. Values, class layouts and template arguments of an older image can
/// come from the size 0 of an array whose element was completed later, from
/// the alignment 1 of an array of unknown bound, or from an atomic type laid
/// out before its class.
/// Version 285 (WP-5944) has the layout of version 284. An older image can
/// hold a wrong value for an enumerator whose value names its own
/// enumeration in an instantiation, and what was computed from it.
/// Version 286 (WP-5691) records the class heads that out-of-class member
/// declarations repeat (`RegionPart::Enclosing*`) and the constraints of
/// abbreviated function templates (`RegionPart::AbbreviatedConstraint`) as
/// region spans in `refs`. An older image would answer that a class head
/// has no copies.
/// Version 287 (WP-6214) carries the completed constraint checks that were
/// found to select nothing without a token and have no key here: they were
/// trivial, or their key is left out (`judged_checks`, after
/// `key_fail_regions`) in `refs`.
/// Version 288 (WP-5689) carries which `Type` entries name the tag of an
/// elaborated-type-specifier (`elaborated_tags`, after `dtor_companions`) in
/// `refs`.
/// Version 289 (WP-6249) carries the failed requirements that a key's
/// skipped places stand behind (§18.14.15).
/// Version 290 (WP-5560) carries the entries of `^^` operands and their
/// marks (`reflect_operands`, after `pseudo_dtors`) in `refs`. An older
/// image has neither: its importer would read a name after `^^` as absent.
/// Version 291 (WP-6501) has the layout of version 290. Each shadow of a
/// block-scope using-declaration has a record that names it, unless one of
/// them cannot be carried. An older image has records of the shadows an
/// expression names alone, and no names in them.
/// Version 292 (WP-5770) carries what instantiations find in the object's
/// class for the first name of a member-access qualifier (`object_sites`,
/// after `def_only`) in `refs`.
/// Version 293 (WP-6254) carries where the counted misses of a key stand,
/// behind its skipped places (§18.14.15): five more reason values.
/// Version 294 (WP-6345) has the layout of version 293. Values and template
/// arguments of an older image can come from an `offsetof` that rounded up the
/// size of an array of an enumeration aligned later.
/// Version 295 (WP-5584) has the layout of version 294; an inline variable's
/// stored value changed, and with it the start-up word an importer gives the
/// variable (the word itself is not stored). The value is decided at the
/// declaration, so a variable whose initializer uses something defined later
/// in the unit is not constant-initialized; an older image holds the value
/// computed at the end of the unit, which an importer would emit.
/// Version 297 (WP-5751) has the layout of version 294 and requires a friend
/// to redeclare the function an earlier block-scope declaration declared: an
/// older image can hold the friend without that declaration's attributes.
/// Version 298 (WP-5787) carries, in `attrs`, the declarations that lost a
/// written attribute and what the unit's pragmas and file-scope `asm` texts
/// can do.
/// Version 299 (WP-6865) carries the places an argument-dependent lookup left
/// unsearched (`AdlSetRec::unsearched`) in `refs`: an older image has none,
/// which would read as "anywhere".
/// Version 300 (WP-5787) adds the `attrs` fields of version 298 to the
/// layout of version 299.
/// Version 301 (WP-6864) carries a qualified pseudo-destructor's repeated
/// type-name and its location in the expression record (bit 27).
pub const IMAGE_VERSION: u32 = 301;

/// "None" in an index or offset field.
const NONE: u32 = u32::MAX;
/// `DeclFlags::DEPENDENT_CTX`: a template parameter, a pattern, or a
/// local of a pattern (S4).
const DEP: u8 = DeclFlags::DEPENDENT_CTX.bits();
/// The translation unit as a lexical context.
const LEX_TU: u32 = u32::MAX - 1;
/// Type references `1..=BUILTINS` are the builtins; `BUILTINS + 1 + i`
/// is the image's type `i`.
const BUILTINS: u32 = BuiltinType::ALL.len() as u32;
/// Special-name words in a record's name field: the constructors and the
/// destructor of the enclosing class, a conversion function (to its
/// return type), a deduction guide (of the class template its return
/// type names), `operator@` (`N_OP + op`). The importer recomputes the
/// name.
const N_CTOR: u32 = 0xFFFF_FF00;
const N_DTOR: u32 = 0xFFFF_FF01;
const N_CONV: u32 = 0xFFFF_FF02;
const N_GUIDE: u32 = 0xFFFF_FF03;
const N_OP: u32 = 0xFFFF_FE00;
/// A literal operator's name word: `N_LIT` plus its ud-suffix's index
/// in `names` (WP-1345, [over.literal]).
const N_LIT: u32 = 0x8000_0000;

/// What the writer hands the driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleImage {
    /// The [`kiln_pp::bmi::SECTION_IMAGE`] bytes; empty when there is no
    /// image.
    pub bytes: Vec<u8>,
    /// Declaration records in the image (parameters not counted).
    pub decls: usize,
    /// Why there is no image (the first unsupported construct).
    pub fallback: Option<&'static str>,
}

/// `-fkiln-bmi-image-census` (spec/modules.md §11.11 "Fallback
/// census"): why the image cannot carry the unit's top-level
/// declarations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageCensus {
    /// The module's name.
    pub module: String,
    /// Top-level declarations the writer recorded or refused.
    pub top_level: usize,
    /// Per first fallback reason: the top-level declarations it stops,
    /// and the presumed location of the first one, most frequent first.
    pub rows: Vec<CensusRow>,
    /// Why the writer could not start at all (no row is counted then).
    pub unit: Option<&'static str>,
    /// Per attribute name: the declarations of the attributed-declaration
    /// row that carry it, most frequent first.
    pub attrs: Vec<(String, usize)>,
    /// With `-fkiln-bmi-image-census=all` (WP-1320): every counted
    /// top-level declaration's reason and `file:line:col`, in the order
    /// the writer met them.
    pub all: Vec<(String, String)>,
}

/// One reason of an [`ImageCensus`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CensusRow {
    /// The fallback reason; prefixed `cascade: ` when it names a
    /// declaration a refused one made (an earlier row's).
    pub reason: String,
    /// Top-level declarations whose first fallback it is.
    pub count: usize,
    /// `file:line:col` of the first of them.
    pub example: String,
}

/// The census writer's state.
#[derive(Default)]
struct Census {
    /// Top-level declarations refused while recording: what they contain
    /// and their templates are skipped.
    dead: FxHashSet<DeclId>,
    /// Top-level declarations with a counted reason.
    failed: FxHashSet<DeclId>,
    /// Every top-level declaration recorded or refused.
    seen: FxHashSet<DeclId>,
    /// Reason, count, example, in first-seen order.
    rows: Vec<(String, usize, String)>,
    by_reason: FxHashMap<String, usize>,
    attrs: FxHashMap<String, usize>,
    /// Every counted top-level declaration, its reason and location, in
    /// census order (WP-1320, `-fkiln-bmi-image-census=all`).
    all: Vec<(String, String)>,
}

/// The lengths [`Writer::rollback`] restores after a census failure.
#[derive(Clone, Copy)]
struct Marks {
    decls: usize,
    types: usize,
    texprs: usize,
    roots: usize,
    overrides: usize,
    keys: usize,
    inits: usize,
}

/// [`Writer::collect`]'s state across declarations.
#[derive(Default)]
struct Pass {
    open_enum: Option<u32>,
    /// The open class definitions, innermost last.
    open: Vec<u32>,
    /// Per open class definition record, its last member (WP-1310).
    open_last: FxHashMap<u32, DeclId>,
    /// The implicitly declared special members, recorded after every
    /// class closed.
    implicit: Vec<(DeclId, u32, u8)>,
    /// The implicit instantiations the unit made, and everything
    /// declared in them (members of a class specialization).
    skipped: FxHashSet<DeclId>,
    /// The explicit class instantiations, listed after the walk in
    /// source order (WP-1320): the specialization's declaration is the
    /// one made where the specialization was first named, often before
    /// the namespace block the instantiation is written in.
    explinsts: Vec<DeclId>,
}

// ---------------------------------------------------------------------------
// The image model
// ---------------------------------------------------------------------------

/// A qualified type reference: builtin or image type, plus cv bits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct QRef {
    ty: u32,
    quals: u8,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum TyRec {
    Pointer(QRef),
    LRef(QRef),
    RRef(QRef),
    CArray(QRef, u64),
    IArray(QRef),
    Paren(QRef),
    /// `_Complex T` (WP-1320: `__complex__ float` in <complex>).
    Complex(QRef),
    /// A canonical template type parameter type, named by no parameter
    /// declaration (WP-1320: the adjusted type of a dependent array
    /// parameter, `const T a[2]`): depth, index, pack.
    CanonTtp(u32, u32, bool),
    Elab(u8, QRef),
    /// A type named through a nested-name-specifier (`ns::S`,
    /// `Outer::Inner`): keyword, the qualifier's steps outermost first,
    /// and the named type.
    ElabQ(u8, Vec<NnsRec>, QRef),
    Func {
        ret: QRef,
        params: Vec<QRef>,
        info: u32,
        exc: u8,
        /// WP-1300: for `exc` 7 to 9 (`noexcept(e)` false, true or
        /// dependent, [`exprs`]), the expression section of `e`; else
        /// [`NONE`].
        nx: u32,
        /// WP-1806: the parameters' ABIs (`ParamAbi`, clang
        /// `ExtParameterInfo`), up to the last one that is not ordinary;
        /// empty when every parameter is ordinary.
        abis: Vec<u8>,
    },
    Enum(u32),
    Typedef(u32),
    /// cv on array sugar (`const Quad` for `using Quad = int[4]`): the
    /// base, qualified through `TypeContext::qualify`.
    QArray(u8, QRef),
    /// One of the implicit builtin typedefs every translation unit
    /// declares (`__size_t` 0, `__signed_size_t` 1, `__ptrdiff_t` 2:
    /// the types of `sizeof` and pointer subtraction; `__int128_t` 3,
    /// `__uint128_t` 4, `__builtin_va_list` 5, WP-1310); the importer
    /// names its own.
    Sugar(u8),
    /// The class declared by a record.
    Record(u32),
    /// The type of a template type parameter record (S4).
    Ttp(u32),
    /// `X<args>` (S4b): the template record, the arguments as written
    /// and the underlying type (a [`TyRec::Record`] naming a
    /// specialization reference), `None` when dependent.
    Tst {
        template: u32,
        args: Vec<ArgRec>,
        under: Option<QRef>,
    },
    /// A substituted template type parameter (S4b): the replacement, the
    /// template record whose parameter it replaced, the parameter index
    /// and the pack element plus one (0: not a pack element).
    Subst {
        repl: QRef,
        assoc: u32,
        index: u32,
        pack: u32,
    },
    /// The injected-class-name type of a class template's pattern (S4b).
    Injected(u32),
    /// A pack expansion `P...` in a pattern (WP-1279).
    Pack(QRef),
    /// An unconstrained `auto` or `decltype(auto)` (WP-1279): bit 0 the
    /// keyword (`decltype(auto)`), bit 1 deduced as the dependent type (a
    /// placeholder in a pattern).
    Auto(u8),
    /// A dependent name, transform, member pointer or vector type
    /// (WP-1284, [`deptypes`]).
    Dep(deptypes::DepTy),
    /// A type holding an expression or a pack expansion count (WP-1300,
    /// [`exprs`]).
    Ex(exprs::ExTy),
    /// WP-1343: any other placeholder type ([dcl.spec.auto]): bit 0 of
    /// `k` the keyword (`decltype(auto)`), bit 1 a pack (`auto...`); what
    /// it was deduced as ([`DEDUCED_DEP`] the dependent type, else a
    /// type), and its type-constraint's concept record ([`NONE`]) and
    /// arguments as written (`std::integral auto`).
    Placeholder {
        k: u8,
        deduced: Option<QRef>,
        concept: u32,
        args: Vec<ArgRec>,
    },
    /// WP-1343: `_Atomic(T)` (C11, a GNU extension in C++).
    Atomic(QRef),
    /// WP-1350: typedef record `d` named with another underlying type
    /// (`pointer` in a member alias template, substituted again).
    TypedefAs(u32, QRef),
}

/// A [`TyRec::Placeholder`] deduced as the dependent type.
const DEDUCED_DEP: QRef = QRef { ty: NONE, quals: 0 };

/// A template argument (S4b): a type, or an integral or `bool` value of
/// a type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ArgRec {
    Type(QRef),
    Value(QRef, i128),
    /// An expression as written (WP-1300, [`exprs`]): its section and
    /// whether it has a profile (a dependent argument's).
    Expr(u32, bool),
    /// A template (WP-1342, [`tttp`]): the record of a carried template
    /// or template template parameter; 0 plain, 1 a pack expansion of
    /// unknown length, `k + 2` one of `k` elements.
    Template(u32, u32),
    /// A dependent template name `nns::template name` (WP-1342): the
    /// type `nns::template name<>` that carries it, and the pack word as
    /// for [`ArgRec::Template`].
    DepTemplate(u32, u32),
    /// An argument pack of a specialization reference's converted
    /// arguments (WP-1344, [`spec`]): the next `n` arguments are its
    /// elements. Only at the top level of a `Payload::Spec` list.
    Pack(u32),
    /// A failed parameter slot of a Satisfaction key or delegation.
    Hole,
}

impl ArgRec {
    /// The argument's type ([`exprs::EXPR_ARG_TY`] for an expression,
    /// whose type is its own).
    fn q(self) -> QRef {
        match self {
            ArgRec::Type(q) | ArgRec::Value(q, _) => q,
            ArgRec::Expr(..) | ArgRec::Template(..) | ArgRec::Pack(_) | ArgRec::Hole => {
                exprs::EXPR_ARG_TY
            }
            ArgRec::DepTemplate(ty, _) => QRef { ty, quals: 0 },
        }
    }
}

/// One step of a type's nested-name-specifier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NnsRec {
    /// `::` (only as the first step).
    Global,
    /// A namespace record.
    Ns(u32),
    /// A type, and whether `template` preceded it.
    Ty(QRef, bool),
    /// A namespace alias record (S6).
    Alias(u32),
    /// A dependent identifier `name::` (an index into the parameter
    /// names; WP-1284, [`deptypes`]).
    Ident(u32),
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct ParamRec {
    /// Index into the parameter names, or [`NONE`].
    name: u32,
    loc: u32,
    ty: QRef,
    /// `ParamData.flags` (scope depth only).
    pflags: u16,
    /// `USED` / `REFERENCED`.
    flags: u8,
    /// The default argument's expression record, or [`NONE`].
    default: u32,
    /// The type as written when it was adjusted ([dcl.fct]/5: an array
    /// or function type; WP-1310).
    orig: Option<QRef>,
}

/// A function's body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FnBody {
    None,
    /// The braces of a body the image does not carry (a non-inline
    /// function: importers only need to know it is defined).
    Braces(u32, u32),
    /// The body's compound statement record (inline, `constexpr` and
    /// `consteval` functions).
    Stmt(u32),
}

/// A base-specifier of a class definition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct BaseRec {
    ty: QRef,
    loc: u32,
    /// [`Access`] as written (0 when defaulted).
    access: u8,
    /// `virtual` (WP-1120).
    virt: bool,
    /// A pack expansion `Ts...` (WP-1292; `ty` is the pattern `Ts`).
    pack: bool,
}

/// A class definition: its frozen `DefinitionBits` (without
/// `BEING_DEFINED` / `COMPLETE`), the first record after its members, its
/// key function (a member function record of the class, or [`NONE`];
/// Itanium C++ ABI §5.2.3, WP-1120) and its bases.
#[derive(Clone, PartialEq, Eq, Debug)]
struct RecDef {
    bits: u64,
    end: u32,
    key: u32,
    bases: Vec<BaseRec>,
    /// The befriended records (first declarations), in the order the
    /// class declared them (WP-1292, `friend.rs`).
    friends: Vec<u32>,
}

/// A ctor-initializer: `kind` is `CtorInitKind` (`Base` 0: `target` the
/// base's position in its class's base list; `VirtualBase` 1: the type
/// reference (unqualified) of the virtual base as written, direct or
/// indirect; `Field` 2: a field record of the class, possibly after the
/// constructor; `Delegating` 4: 0).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct InitRec {
    kind: u8,
    target: u32,
    written: u8,
    /// The initializer's expression record.
    init: u32,
    loc: u32,
}

/// `Function.kind`: the declaration kind of a function record.
const FN_KINDS: [DeclKind; 6] = [
    DeclKind::Function,
    DeclKind::CXXMethod,
    DeclKind::CXXConstructor,
    DeclKind::CXXDestructor,
    DeclKind::CXXConversion,
    DeclKind::CXXDeductionGuide,
];
/// The `Function.kind` of a deduction guide (namespace scope only).
const FN_GUIDE: u8 = 5;

#[derive(Clone, PartialEq, Eq, Debug)]
enum Payload {
    Namespace,
    Export,
    /// A `static_assert` in a class template (WP-1307): the condition
    /// and message expressions (or [`NONE`]), patched by `walk_roots`.
    Assert {
        cond: u32,
        msg: u32,
    },
    /// A local structured binding (WP-1343, [dcl.struct.bind]): its type
    /// (none while dependent), its decomposition variable's record, its
    /// holding variable's (a tuple-like binding's) or [`NONE`], and its
    /// binding expression or [`NONE`], patched by `walk_roots`.
    Binding {
        ty: Option<QRef>,
        decomp: u32,
        holding: u32,
        expr: u32,
    },
    Function {
        /// Index into [`FN_KINDS`].
        kind: u8,
        ty: QRef,
        /// `FnSpec` bits (the subset [`fn_spec`] accepts).
        spec: u32,
        /// The type's exception specification is deferred to the
        /// function itself (`ExcSpec::Deferred`; `ty` is built with none).
        deferred: bool,
        params: Vec<ParamRec>,
        body: FnBody,
        /// A constructor's ctor-initializers, in initialization order.
        inits: Vec<InitRec>,
        /// The virtual functions a first declaration overrides
        /// ([class.virtual]/2, sema's `cold.overrides`): function or
        /// implicit member records, possibly after this one (WP-1120).
        overrides: Vec<u32>,
    },
    Var {
        ty: QRef,
        /// `VarSpec` bits (the subset [`var_spec`] accepts).
        spec: u32,
        /// The initializer's expression record, or [`NONE`].
        init: u32,
        /// The evaluated value: [`NONE`] not evaluated (or a value the
        /// image does not carry), [`body::NOT_CONST`], or a constant.
        eval: u32,
        /// Stable 0-based `Ast::local_index` (WP-4833), or [`NONE`].
        local_index: u32,
    },
    /// A label (a local declaration only).
    Label,
    /// A `LifetimeExtendedTemporary` (a local declaration only): the
    /// temporary's type, the local variable record whose reference
    /// binding extends it, and its mangling index.
    Let {
        ty: QRef,
        extending: u32,
        index: u32,
    },
    /// `scoped` is `EnumData` `SCOPED | SCOPED_STRUCT`; `def` is present
    /// for a definition, holding the computed (underlying, promotion)
    /// types of one without a fixed underlying type.
    Enum {
        scoped: u8,
        fixed: Option<(QRef, QRef)>,
        // Three states: a declaration only, a definition with a fixed
        // type, a definition with computed types (spec/modules.md §11.11
        // "Encoding", the enumeration payload).
        #[allow(clippy::option_option)]
        def: Option<Option<(QRef, QRef)>>,
    },
    /// An enumerator: its value, `None` in a dependent enumeration (a
    /// class template's member, WP-1310), whose initializer as written
    /// is the expression `init` ([`NONE`]: none, or not dependent).
    Enumerator {
        ty: QRef,
        value: Option<i128>,
        init: u32,
    },
    Typedef {
        alias: bool,
        underlying: QRef,
    },
    /// A class: `tag` is `TagKind`; `def` is present for a definition.
    Record {
        tag: u8,
        def: Option<RecDef>,
    },
    /// A non-static data member: `FieldData.flags` (the subset
    /// [`FIELD_FLAGS`]), the bit-field width and default member
    /// initializer expression records (or [`NONE`]).
    Field {
        ty: QRef,
        flags: u32,
        width: u32,
        init: u32,
    },
    /// An access specifier (its access is the header's).
    Access,
    /// An implicitly declared special member (`SpecialKind`) of the
    /// complete class `ctx`: the importer declares it the way sema does
    /// lazily (spec/modules.md §11.11 "Classes").
    Implicit {
        kind: u8,
    },
    /// A template type parameter (S4): `begin` is its first token when
    /// that is not its name (`class` in `class T`), or [`NONE`].
    Ttp {
        depth: u16,
        index: u16,
        typename_kw: bool,
        /// A template parameter pack (WP-1279).
        pack: bool,
        begin: u32,
        /// Its default template argument, a type (S4b).
        default: Option<QRef>,
    },
    /// A non-type template parameter (S4); a pack (WP-1279); its default
    /// template argument's expression record or [`NONE`], and whether
    /// that argument carries its canonical profile (WP-1279); with `sect`
    /// (WP-1320), `default` is an expression section instead, built with
    /// the record ([`templ`]).
    Nttp {
        ty: QRef,
        depth: u16,
        index: u16,
        pack: bool,
        default: u32,
        profile: bool,
        sect: bool,
    },
    /// A template template parameter (WP-1342, [`tttp`]).
    Tttp(Box<tttp::TttpRec>),
    /// A template (S4): `kind` 0 a function template; its pattern record
    /// (earlier, same name and context) and its template-head (the
    /// `template`, `<` and `>` locations, depth, parameter records);
    /// kind 1 a class template, kind 2 an alias template, whose `using`
    /// keyword is `using` ([`NONE`] for the other kinds; WP-1279).
    Template {
        kind: u8,
        pattern: u32,
        tloc: u32,
        using: u32,
        langle: u32,
        rangle: u32,
        depth: u16,
        params: Vec<u32>,
    },
    /// A specialization reference (S4b): a specialization of template
    /// record `template` the unit made implicitly, `complete` when its
    /// class definition was instantiated, and its converted arguments.
    Spec {
        template: u32,
        complete: bool,
        args: Vec<ArgRec>,
    },
    /// A member reference (S4b): the member of class specialization
    /// reference `spec` instantiated from pattern member `pattern`.
    Member {
        spec: u32,
        pattern: u32,
    },
    /// A using-declaration (S6): its qualifier; its shadows follow it.
    Using {
        steps: Vec<NnsRec>,
    },
    /// The shadow a using-declarator introduces (S6) for `target`;
    /// `using` is the record of the using-declaration (a [`Payload::Using`]
    /// or [`Payload::UsingEnum`] before it, in the same context) that
    /// introduced it, or [`NONE`] (WP-2025, `Ast::using_shadows`);
    /// `hidden` is the record of the member of the same class that hides
    /// it ([namespace.udecl]/14, `DeclArena::hidden_shadow`), or [`NONE`]
    /// (WP-3145); `named` is the record of the shadow the
    /// using-declarator's lookup found for the target, when it found one
    /// (`Ast::shadow_named`), or [`NONE`] (WP-3401).
    Shadow {
        target: u32,
        using: u32,
        hidden: u32,
        named: u32,
    },
    /// A using-directive (S6) nominating namespace record `ns` (a first
    /// declaration).
    UsingDir {
        ns: u32,
    },
    /// A namespace alias (S6) of a namespace or alias record.
    NsAlias {
        target: u32,
    },
    /// A using-enum-declaration (S6) of an enumeration's definition; the
    /// shadows of its enumerators follow it.
    UsingEnum {
        e: u32,
    },
    /// A friend declaration in its class (WP-1292, `friend.rs`): the
    /// befriended function's record `target`, or a type friend `ty`
    /// (`target` [`NONE`]) with the class record its elaborated
    /// specifier declared, `owned`, or [`NONE`]; `specs` and `spec_locs`
    /// carry `FriendForm::specs` (`constexpr`/`consteval`/`inline`) and their
    /// token locations when non-empty (WP-3732); `class_row` carries a
    /// `FriendFormKind::Class` row and its own template-head (WP-3782);
    /// `fn_found` carries an unqualified dependent function friend's
    /// definition lookup as earlier declaration records (WP-4058).
    Friend {
        target: u32,
        ty: Option<QRef>,
        owned: u32,
        specs: u8,
        spec_locs: [u32; 3],
        class_row: Option<Box<FriendClassRec>>,
        fn_found: Option<FriendFunctionLookupRec>,
        binding: FriendBindingRec,
    },
    /// A dependent using-declarator in a class template (WP-1345,
    /// [`depusing`]): `typename` written, and the qualifier.
    DepUsing {
        typename: bool,
        steps: Vec<NnsRec>,
    },
    /// The unnamed object of an anonymous union or struct
    /// (WP-1345, WP-4290, [`anon`]): the class record and whether a
    /// namespace-scope anonymous union was declared `static`.
    AnonObj {
        rec: u32,
        is_static: bool,
    },
    /// A member name an anonymous union or struct injected (WP-1345,
    /// [`anon`]): the member object's record.
    Indirect {
        obj: u32,
    },
    /// A namespace-scope `asm ( string-literal ) ;` ([dcl.asm], WP-1345):
    /// the string literal, an expression of the body section patched in
    /// with the bodies.
    Asm {
        string: u32,
    },
}

/// The lookup rule and introduction flag, plus optional earlier records.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FriendBindingRec {
    flags: u8,
    bound: u32,
    via: u32,
}

/// A dependent function friend's definition lookup in a declaration image.
#[derive(Clone, PartialEq, Eq, Debug)]
struct FriendFunctionLookupRec {
    found: Vec<u32>,
    complete: bool,
}

/// The written `FriendFormKind::Class` metadata carried on a `Payload::Friend`
/// record for a qualified or enclosing-member friend class template
/// (spec/ast.md §23.1, §23.5; WP-3782).
#[derive(Clone, PartialEq, Eq, Debug)]
struct FriendClassRec {
    /// Location of the befriended template's name (`FriendForm::name_loc`).
    name_loc: u32,
    /// Optional nested-name-specifier (`FriendForm::qualifier`), empty when
    /// unqualified (enclosing-member friend).
    qual: Vec<NnsRec>,
    /// Location where `qual` begins, or [`NONE`] when unqualified.
    qual_loc: u32,
    /// The friend's own template-head (`FriendForm::heads`), when present.
    head: Option<FriendHeadRec>,
}

/// A friend class template's own template-head (`TemplateParamList`) carried
/// on [`FriendClassRec`] (its requires-clause, if any, is carried by
/// `Constraints` with `K_HEAD`).
#[derive(Clone, PartialEq, Eq, Debug)]
struct FriendHeadRec {
    tloc: u32,
    langle: u32,
    rangle: u32,
    depth: u16,
    params: Vec<u32>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct DeclRec {
    /// `USED` / `REFERENCED`.
    flags: u8,
    /// Bit 0 purview, bit 1 exported.
    owner: u8,
    /// [`Access`] of a class member (0 elsewhere).
    access: u8,
    /// Index into the names, or [`NONE`].
    name: u32,
    /// Record index, or [`NONE`] for the translation unit.
    ctx: u32,
    /// Record index, [`LEX_TU`], or [`NONE`] when it is `ctx`.
    lexical: u32,
    loc: u32,
    /// Record index of the previous declaration, or [`NONE`].
    prev: u32,
    payload: Payload,
}

/// WP-5197: canonical converted arguments and leading written count for a
/// carried alias template specialization type (`TypeContext::alias_converted`).
#[derive(Clone, PartialEq, Eq, Debug)]
struct AliasConvRec {
    ty: u32,
    written: u16,
    args: Vec<ArgRec>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Image {
    main: String,
    module: String,
    kw: u32,
    name_loc: u32,
    /// S6: the main-file offset just past the unit's last top-level
    /// module or import directive, which an importer replays before it
    /// builds the records; [`NONE`] for a primary interface without
    /// imports (the reader then applies the module directive itself).
    preamble: u32,
    /// The unit's declared names.
    names: Vec<String>,
    /// The names (indices into `names`, ascending) of its declarations at
    /// global namespace scope: the preprocessor's gate ([`gated_names`]).
    gated: Vec<u32>,
    /// S7: the buffers the image's locations are in (index 0: the main
    /// file) and the location records ([`locs`]).
    files: Vec<FileRec>,
    slocs: Vec<SlocRec>,
    /// Parameter and local names (not gated).
    pnames: Vec<String>,
    types: Vec<TyRec>,
    decls: Vec<DeclRec>,
    bodies: Bodies,
    /// WP-1278: the declarations' attributes and builtin identity.
    attrs: attrs::Attrs,
    /// WP-1278: inline namespaces and linkage specifications.
    scopes: scope::Scopes,
    /// WP-1283: explicit and partial class template specializations.
    cspecs: classtempl::ClassSpecs,
    /// WP-1283: declarator locations of dependent declarations.
    declocs: declocs::DeclLocs,
    /// WP-2090: the records' declaration extents (spec/ast.md §19.6).
    extents: extents::Extents,
    /// WP-3703: the records' clause extents (spec/ast.md §27).
    clauses: clauses::Clauses,
    /// WP-2542: the split `>` tokens at carried locations (spec/ast.md
    /// §21.2), ascending.
    splits: Vec<u32>,
    /// WP-3772: pre-evaluated variable reliance flags (`Ast::eval_rejected.decls`),
    /// `(decl_rec, bits)` ascending by `decl_rec` (empty in all compat-22 and
    /// clean compat-19 modules).
    eval_rejected_decls: Vec<(u32, u8)>,
    /// WP-3861: class-scope explicit specializations of a constructor or
    /// `operator=` template that the class template's pattern declares
    /// as plain members (`TemplState::dependent_member_specs`),
    /// `(function_rec, member_template_rec)` ascending by function.
    dependent_member_specs: Vec<(u32, u32)>,
    /// WP-5134: `(friend_rec, prev_rec)` ascending by friend: a friend of a
    /// templated class (a class or function record, a template's pattern)
    /// linked off the chain of the entity `prev_rec` declares
    /// (`Ast::link_pattern_friend`, spec/ast.md §4.4). Its record's `prev`
    /// is [`NONE`].
    pattern_friend_links: Vec<(u32, u32)>,
    /// WP-5134: `(decl_rec, friend_rec)` ascending by declaration: a
    /// declaration with no previous declaration (a class or function
    /// record, a template's pattern) keyed by `friend_rec`, the friend of a
    /// templated class that declared its entity first
    /// (`Ast::link_after_pattern_friend`, spec/ast.md §4.4).
    pattern_friend_firsts: Vec<(u32, u32)>,
    /// WP-5134: the class records, ascending, of the patterns of friend
    /// class templates of templated classes that are still the first
    /// declaration of their entity (`Sema::pattern_friend_class_firsts`,
    /// spec/ast.md §4.4): a later class template of their namespace, in
    /// this unit or an importing one, is keyed by them.
    pattern_friend_class_firsts: Vec<u32>,
    /// WP-4977: `(expr_idx, [(decl_rec, loc), ...])` ascending by `expr_idx`:
    /// deferred default-argument and default-member-initializer uses
    /// (`InstState::deferred_default_uses`) for carried expressions in
    /// `bodies.exprs`.
    deferred_default_uses: Vec<DeferredDefaultUseRow>,
    /// WP-5197: canonical converted arguments of carried substituted alias
    /// template specializations (`TypeContext::alias_converted`), ascending
    /// by `ty` (an index into `types`).
    alias_converted: Vec<AliasConvRec>,
    /// WP-1934: the written-reference table (spec/ast.md §18.10.2), the
    /// last section.
    refs: refs::Refs,
    /// WP-1284: constraints and concepts' constraint-expressions.
    cons: constraints::Constraints,
    /// WP-1284: requires-expression bodies.
    reqs: requires::ReqBodies,
    /// WP-1284: where the carried dependent names were written.
    written: Vec<written::WrittenRec>,
    /// WP-1859: the written parameters of nested function types.
    nested: Vec<written::NestedRec>,
    /// WP-1293: block-scope declarations, in `local_externs` order.
    lexterns: localexterns::LocalExterns,
    /// WP-1307: explicit instantiations of class templates.
    explinsts: explinst::ExplInsts,
    /// WP-1310: mem-initializers of constructors in class templates.
    patinits: patinit::PatInits,
    /// WP-1300: the expressions types and template arguments hold, one
    /// section each ([`exprs`]).
    texprs: Vec<Bodies>,
    /// WP-1300: `noexcept(e)` naming the function's own parameters, in
    /// the bodies ([`exprs::LateNx`]).
    late_nx: Vec<exprs::LateNx>,
    /// WP-1314: what sema keeps beside defaulted comparisons.
    defcmps: defcmp::DefCmps,
    /// WP-1352: the heads of partial specialization definitions written
    /// after their declarations.
    lheads: latedef::LateHeads,
    /// WP-1352: the specialization references that are explicit
    /// instantiation declarations of function template specializations.
    fexpl: varspec::FnExplDecls,
    /// WP-1352: the uses of explicit function specializations.
    fsuses: fnspec::FnSpecUses,
    /// WP-1353: a precompiled header's cross-unit deduplication keys.
    dedup: dedup::Dedup,
    /// WP-1350: lambda-expressions' side records ([`lambdas`]).
    lambdas: lambdas::Lambdas,
    /// WP-1358: the partial specializations complete specializations of
    /// templates with constrained ones were instantiated from.
    psels: psel::PartialSels,
    /// WP-1369: the written types of functions declared through a
    /// typedef.
    fsugar: fnsugar::FnSugars,
    /// WP-1369: the member classes of specializations the unit completed.
    mclasses: specbase::MemberClasses,
    /// WP-1923: the FP pragma states of mem-initializers, default member
    /// initializers and default arguments ([`fpstate`]).
    fp_inits: Vec<fpstate::FpInit>,
    /// WP-3640: the declared type as written of a variable or function
    /// whose type (or return type) was deduced from a placeholder
    /// (`ColdDeclData::written_decl_type`), in ascending record order.
    written_decls: Vec<(u32, QRef)>,
    /// WP-3919: the target written by an out-of-line conversion function
    /// definition whose declared type is its earlier declaration's
    /// (`TemplState::conv_written_ret`), in ascending record order.
    conv_written: Vec<(u32, QRef)>,
    /// WP-3690: the nested-name-specifier written on a carried declaration
    /// (`ColdDeclData::decl_qualifier`), in ascending record order.
    decl_qualifiers: Vec<(u32, Vec<NnsRec>)>,
    /// WP-3721: explicit instantiation `(directive_loc, qualifier_steps)` lists
    /// targeting carried declarations (excluding `ExplInst` class specs, which
    /// carry their own list in `explinsts`), in ascending record order.
    explicit_inst_qualifiers: Vec<written::ExplInstQualRow>,
    /// WP-3766: overflow per-declaration written template arguments
    /// `(name_loc, args)` targeting carried declarations (excluding `ExplInst`
    /// class specs, which carry their own list in `explinsts`), in ascending
    /// record order.
    spec_written_args: Vec<written::SpecWrittenArgsRow>,
    /// WP-3784: explicit instantiation declarator types that carry written
    /// expressions `(directive_loc, ty)` targeting carried declarations, in
    /// ascending record order.
    explicit_inst_types: Vec<written::ExplInstTypeRow>,
}

const K_NAMESPACE: u8 = 1;
const K_EXPORT: u8 = 2;
const K_FUNCTION: u8 = 3;
const K_VAR: u8 = 4;
const K_ENUM: u8 = 5;
const K_ENUMERATOR: u8 = 6;
const K_TYPEDEF: u8 = 7;
const K_ALIAS: u8 = 8;
const K_LABEL: u8 = 9;
const K_LET: u8 = 10;
const K_RECORD: u8 = 11;
const K_FIELD: u8 = 12;
const K_ACCESS: u8 = 13;
const K_IMPLICIT: u8 = 14;
const K_TTP: u8 = 15;
const K_NTTP: u8 = 16;
const K_TEMPLATE: u8 = 17;
const K_SPEC: u8 = 18;
const K_MEMBER: u8 = 19;
const K_USING: u8 = 20;
const K_SHADOW: u8 = 21;
const K_USING_DIR: u8 = 22;
const K_NS_ALIAS: u8 = 23;
const K_USING_ENUM: u8 = 24;
const K_FRIEND: u8 = 25;
const K_ASSERT: u8 = 26;
/// A template template parameter (WP-1342, [`tttp`]).
const K_TTTP: u8 = 27;
/// A block-scope structured binding (WP-1343).
const K_BINDING: u8 = 28;
/// A dependent using-declarator (WP-1345, [`depusing`]).
const K_DEP_USING: u8 = 29;
/// An anonymous union's member object (WP-1345, [`anon`]).
const K_ANON_OBJ: u8 = 30;
/// A member an anonymous union injected (WP-1345, [`anon`]).
const K_INDIRECT: u8 = 31;
const K_ASM: u8 = 32;

impl Payload {
    fn code(&self) -> u8 {
        match self {
            Payload::Namespace => K_NAMESPACE,
            Payload::Export => K_EXPORT,
            Payload::Function { .. } => K_FUNCTION,
            Payload::Var { .. } => K_VAR,
            Payload::Enum { .. } => K_ENUM,
            Payload::Enumerator { .. } => K_ENUMERATOR,
            Payload::Typedef { alias: false, .. } => K_TYPEDEF,
            Payload::Typedef { alias: true, .. } => K_ALIAS,
            Payload::Label => K_LABEL,
            Payload::Let { .. } => K_LET,
            Payload::Record { .. } => K_RECORD,
            Payload::Field { .. } => K_FIELD,
            Payload::Access => K_ACCESS,
            Payload::Implicit { .. } => K_IMPLICIT,
            Payload::Ttp { .. } => K_TTP,
            Payload::Nttp { .. } => K_NTTP,
            Payload::Template { .. } => K_TEMPLATE,
            Payload::Spec { .. } => K_SPEC,
            Payload::Member { .. } => K_MEMBER,
            Payload::Using { .. } => K_USING,
            Payload::Shadow { .. } => K_SHADOW,
            Payload::UsingDir { .. } => K_USING_DIR,
            Payload::NsAlias { .. } => K_NS_ALIAS,
            Payload::UsingEnum { .. } => K_USING_ENUM,
            Payload::Friend { .. } => K_FRIEND,
            Payload::Assert { .. } => K_ASSERT,
            Payload::Tttp(_) => K_TTTP,
            Payload::Binding { .. } => K_BINDING,
            Payload::DepUsing { .. } => K_DEP_USING,
            Payload::AnonObj { .. } => K_ANON_OBJ,
            Payload::Indirect { .. } => K_INDIRECT,
            Payload::Asm { .. } => K_ASM,
        }
    }
}

const DECL_FLAGS: u8 = DeclFlags::USED.bits() | DeclFlags::REFERENCED.bits();

/// The fallback reason of a declaration with attributes (the census
/// names them).
const ATTRIBUTED: &str = attrs::UNCARRIED;

/// `FieldData.flags` carried: `mutable`, the initializer style, a
/// default member initializer (`[[no_unique_address]]` is an attribute).
const FIELD_FLAGS: u32 =
    kiln_ast::decl::FieldData::MUTABLE | (3 << 2) | kiln_ast::decl::FieldData::HAS_DEFAULT_INIT;

/// `DefinitionBits` a carried class may have: every defined bit (through
/// WP-1109's `NONTRIVIAL_*`, bits 57-61) except a lambda, anonymous, with
/// inherited members, or `trivial_abi` (spec/modules.md §11.11
/// "Classes"; polymorphic, abstract and virtual bases since WP-1120).
const DEF_BITS: u64 = {
    use kiln_ast::decl::DefinitionBits as B;
    ((B::NONTRIVIAL_MOVE_ASSIGN.bits() << 1) - 1)
        & !(B::BEING_DEFINED.bits()
            | B::COMPLETE.bits()
            | B::ANONYMOUS.bits()
            | B::LAMBDA.bits()
            | B::HAS_INHERITED_CTOR.bits()
            | B::HAS_INHERITED_ASSIGN.bits()
            | B::LAMBDA_CAPTURES.bits()
            | B::TRIVIAL_ABI.bits())
};

/// Function specifier bits carried: storage, inline (written and
/// implicit), `constexpr`/`consteval`, explicitly defaulted, deleted,
/// `explicit`, trivial, immediate-escalating, escalated, `...`, inherited
/// storage, not selected ([special]/6, WP-1109), deduced return type,
/// computed exception specification (WP-2505), written attribute syntax
/// (WP-5379); since WP-1120 virtual
/// (semantic and written), pure, `override` and `final`. Anything else (implicitly defaulted, coroutine, contracts,
/// explicit object parameter, ...) is not carried yet.
fn fn_spec(bits: u32) -> Option<FnSpec> {
    let storage = match bits & 3 {
        0 => FnStorage::None,
        1 => FnStorage::Static,
        2 => FnStorage::Extern,
        _ => return None,
    };
    let ck = match (bits >> 4) & 3 {
        0 => ConstexprKind::None,
        1 => ConstexprKind::Constexpr,
        2 => ConstexprKind::Consteval,
        _ => return None,
    };
    let bit = |b: u32| bits & (1 << b) != 0;
    let spec = FnSpec::new()
        .with_storage(storage)
        .with_inline(bit(2))
        .with_implicit_inline(bit(3))
        .with_constexpr_kind(ck)
        .with_virtual(bit(6))
        .with_pure(bit(7))
        .with_defaulted(if bit(8) { Defaulted::Explicit } else { Defaulted::No })
        .with_deleted(bit(10))
        .with_explicit(bit(11))
        .with_trivial(bit(12))
        .with_immediate_escalating(bit(13))
        .with_escalated(bit(16))
        .with_variadic(bit(17))
        .with_override(bit(18))
        .with_final(bit(19))
        // An explicit object member function ([dcl.fct]/6, WP-1345).
        .with_explicit_object(bit(20))
        .with_virtual_written(bit(21))
        .with_storage_inherited(bit(22))
        .with_not_selected(bit(23))
        .with_return_deduced(bit(24))
        .with_exc_spec_computed(bit(25))
        .with_written_attrs(bit(26))
        .with_other_written_attrs(bit(27));
    (spec.bits() == bits).then_some(spec)
}

/// `Access` from its `u8` (validated `<= 3`).
fn access_of(a: u8) -> Access {
    match a {
        1 => Access::Public,
        2 => Access::Protected,
        3 => Access::Private,
        _ => Access::None,
    }
}

/// `TagKind` from its `u8` (validated `<= 2`).
fn tag_of(t: u8) -> TagKind {
    match t {
        1 => TagKind::Class,
        2 => TagKind::Union,
        _ => TagKind::Struct,
    }
}

/// `CtorInitKind` from a carried initializer's kind (0, 2 or 4).
fn init_kind_of(k: u8) -> CtorInitKind {
    match k {
        0 => CtorInitKind::Base,
        2 => CtorInitKind::Field,
        3 => CtorInitKind::IndirectField,
        _ => CtorInitKind::Delegating,
    }
}

/// The ABIs of the first `n` parameters of a function type with `info`
/// (WP-1806), up to the last one that is not ordinary.
fn param_abis_of(types: &TypeContext, info: FuncInfo, n: usize) -> Vec<u8> {
    if info.param_abis() == 0 {
        return Vec::new();
    }
    let mut v: Vec<u8> = (0..n).map(|i| types.param_abi(info, i) as u8).collect();
    while v.last() == Some(&0) {
        v.pop();
    }
    v
}

/// Variable specifier bits carried: storage (none, static, extern), the
/// thread storage duration (`__thread` / `_Thread_local` static TLS,
/// `thread_local` dynamic TLS; WP-1824), the initialization style,
/// `constexpr`, `constinit`, `inline` (and whether it is implied), NRVO
/// and range-`for` variables, and the placeholder kind of a deduced type.
fn var_spec(bits: u32) -> Option<VarSpec> {
    let storage = match bits & 7 {
        0 => VarStorage::None,
        1 => VarStorage::Static,
        2 => VarStorage::Extern,
        _ => return None,
    };
    let tls = match (bits >> 3) & 3 {
        0 => TlsKind::None,
        1 => TlsKind::Static,
        2 => TlsKind::Dynamic,
        _ => return None,
    };
    let style = match (bits >> 5) & 3 {
        0 => InitStyle::C,
        1 => InitStyle::Call,
        2 => InitStyle::List,
        _ => InitStyle::ParenList,
    };
    let bit = |b: u32| bits & (1 << b) != 0;
    let spec = VarSpec::new()
        .with_storage(storage)
        .with_tls(tls)
        .with_init_style(style)
        .with_constexpr(bit(7))
        .with_constinit(bit(8))
        .with_inline(bit(9))
        .with_nrvo(bit(10))
        // A handler's exception variable (WP-1343).
        .with_exception_var(bit(11))
        .with_cxx_for_range(bit(12))
        // `inline` implied, not written (WP-1517).
        .with_inline_implied(bit(13))
        // The placeholder the type was deduced from (WP-3583).
        .with_placeholder(match (bits >> 14) & 3 {
            0 => VarPlaceholder::None,
            1 => VarPlaceholder::Auto,
            2 => VarPlaceholder::DecltypeAuto,
            _ => VarPlaceholder::GnuAutoType,
        });
    (spec.bits() == bits & !specinit::INIT_SECT).then_some(spec)
}

fn tag_keyword(k: u8) -> Option<TagKeyword> {
    Some(match k {
        0 => TagKeyword::None,
        1 => TagKeyword::Struct,
        2 => TagKeyword::Class,
        3 => TagKeyword::Union,
        4 => TagKeyword::Enum,
        5 => TagKeyword::Typename,
        6 => TagKeyword::Interface,
        _ => return None,
    })
}

fn exc_spec(e: u8) -> Option<ExcSpec> {
    Some(match e {
        0 => ExcSpec::None,
        1 => ExcSpec::BasicNoexcept,
        2 => ExcSpec::DynamicNone,
        3 => ExcSpec::Nothrow,
        4 => ExcSpec::NothrowAttr,
        _ => return None,
    })
}

/// The exception specification words 5 (`noexcept(true)`) and 6
/// (`noexcept(false)`): a `noexcept` whose operand is a `bool` literal (the
/// C library's `__THROW`), which the importer builds again.
fn noexcept_literal(ast: &kiln_ast::Ast, e: kiln_ast::ExprId, v: NoexceptValue) -> W<u8> {
    use kiln_ast::expr::ExprKind;
    let n = ast.exprs.get(e);
    let lit = n.kind() == ExprKind::ConstantExpr && {
        let l = ast.exprs.get(ast.exprs.operand(e));
        l.kind() == ExprKind::CXXBoolLiteralExpr && l.ty() == QualType::BOOL
    };
    match v {
        NoexceptValue::True if lit => Ok(5),
        NoexceptValue::False if lit => Ok(6),
        _ => Err("an exception specification the image does not carry"),
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

struct Wr(Vec<u8>);

impl Wr {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn len(&mut self, n: usize) {
        self.u32(u32::try_from(n).unwrap_or(u32::MAX));
    }
    fn str(&mut self, s: &str) {
        self.len(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
    fn args(&mut self, args: &[ArgRec]) {
        self.len(args.len());
        for a in args {
            match *a {
                ArgRec::Type(q) => (self.u8(0), self.q(q)).1,
                ArgRec::Value(q, v) => {
                    self.u8(1);
                    self.q(q);
                    self.0.extend_from_slice(&v.to_le_bytes());
                }
                ArgRec::Expr(e, p) => {
                    self.u8(2);
                    self.u32(e);
                    self.u8(u8::from(p));
                }
                ArgRec::Template(d, k) => {
                    self.u8(3);
                    self.u32(d);
                    self.u32(k);
                }
                ArgRec::DepTemplate(t, k) => {
                    self.u8(4);
                    self.u32(t);
                    self.u32(k);
                }
                ArgRec::Pack(n) => {
                    self.u8(5);
                    self.u32(n);
                }
                ArgRec::Hole => {
                    self.u8(6);
                    self.u32(0);
                }
            }
        }
    }
    fn q(&mut self, q: QRef) {
        self.u32(q.ty);
        self.u8(q.quals);
    }
    /// A qualifier: `n`, then the steps.
    fn steps(&mut self, steps: &[NnsRec]) {
        self.len(steps.len());
        for st in steps {
            match st {
                NnsRec::Global => self.u8(0),
                NnsRec::Ns(d) => (self.u8(1), self.u32(*d)).1,
                NnsRec::Ty(q, t) => {
                    self.u8(2);
                    self.q(*q);
                    self.u8(u8::from(*t));
                }
                NnsRec::Alias(d) => (self.u8(3), self.u32(*d)).1,
                NnsRec::Ident(n) => (self.u8(4), self.u32(*n)).1,
            }
        }
    }
    fn pair(&mut self, p: Option<(QRef, QRef)>) {
        match p {
            None => self.u8(0),
            Some((a, b)) => {
                self.u8(1);
                self.q(a);
                self.q(b);
            }
        }
    }
}

#[allow(clippy::too_many_lines)] // one arm per record kind, kept together with the format
fn encode_decl(w: &mut Wr, d: &DeclRec) {
    w.u8(d.payload.code());
    w.u8(d.flags);
    w.u8(d.owner);
    w.u8(d.access);
    for v in [d.name, d.ctx, d.lexical, d.loc, d.prev] {
        w.u32(v);
    }
    match &d.payload {
        Payload::Namespace | Payload::Export | Payload::Label | Payload::Access => {}
        Payload::Assert { cond, msg } => {
            w.u32(*cond);
            w.u32(*msg);
        }
        Payload::Function { kind, ty, spec, deferred, params, body, inits, overrides } => {
            w.u8(*kind);
            w.q(*ty);
            w.u32(*spec);
            w.u8(u8::from(*deferred));
            w.len(params.len());
            for p in params {
                w.u32(p.name);
                w.u32(p.loc);
                w.q(p.ty);
                w.u16(p.pflags);
                w.u8(p.flags);
                w.u32(p.default);
                match p.orig {
                    Some(q) => {
                        w.u8(1);
                        w.q(q);
                    }
                    None => w.u8(0),
                }
            }
            match body {
                FnBody::None => w.u8(0),
                FnBody::Braces(lb, rb) => {
                    w.u8(1);
                    w.u32(*lb);
                    w.u32(*rb);
                }
                FnBody::Stmt(s) => {
                    w.u8(2);
                    w.u32(*s);
                }
            }
            w.len(inits.len());
            for i in inits {
                w.u8(i.kind);
                w.u32(i.target);
                w.u8(i.written);
                w.u32(i.init);
                w.u32(i.loc);
            }
            w.len(overrides.len());
            for &o in overrides {
                w.u32(o);
            }
        }
        Payload::Var { ty, spec, init, eval, local_index } => {
            w.q(*ty);
            w.u32(*spec);
            w.u32(*init);
            w.u32(*eval);
            w.u32(*local_index);
        }
        Payload::Let { ty, extending, index } => {
            w.q(*ty);
            w.u32(*extending);
            w.u32(*index);
        }
        Payload::Binding { ty, decomp, holding, expr } => {
            match ty {
                None => w.u8(0),
                Some(q) => {
                    w.u8(1);
                    w.q(*q);
                }
            }
            w.u32(*decomp);
            w.u32(*holding);
            w.u32(*expr);
        }
        Payload::Enum { scoped, fixed, def } => {
            w.u8(*scoped);
            w.pair(*fixed);
            match def {
                None => w.u8(0),
                Some(c) => {
                    w.u8(1);
                    w.pair(*c);
                }
            }
        }
        Payload::Enumerator { ty, value, init } => {
            w.q(*ty);
            match value {
                Some(v) => {
                    w.u8(1);
                    w.0.extend_from_slice(&v.to_le_bytes());
                }
                None => w.u8(0),
            }
            w.u32(*init);
        }
        Payload::Typedef { underlying, .. } => w.q(*underlying),
        Payload::Record { tag, def } => {
            w.u8(*tag);
            match def {
                None => w.u8(0),
                Some(d) => {
                    w.u8(1);
                    w.u64(d.bits);
                    w.u32(d.end);
                    w.u32(d.key);
                    w.len(d.bases.len());
                    for b in &d.bases {
                        w.q(b.ty);
                        w.u32(b.loc);
                        w.u8(b.access);
                        w.u8(u8::from(b.virt) | u8::from(b.pack) << 1);
                    }
                    w.len(d.friends.len());
                    for &f in &d.friends {
                        w.u32(f);
                    }
                }
            }
        }
        Payload::Field { ty, flags, width, init } => {
            w.q(*ty);
            w.u32(*flags);
            w.u32(*width);
            w.u32(*init);
        }
        Payload::Implicit { kind } => w.u8(*kind),
        Payload::Ttp { depth, index, typename_kw, pack, begin, default } => {
            w.u16(*depth);
            w.u16(*index);
            w.u8(u8::from(*typename_kw) | u8::from(*pack) << 1);
            w.u32(*begin);
            w.u32(default.map_or(0, |q| q.ty));
            w.u8(default.map_or(0, |q| q.quals));
        }
        Payload::Tttp(t) => tttp::encode_tttp(w, t),
        Payload::Nttp { ty, depth, index, pack, default, profile, sect } => {
            w.q(*ty);
            w.u16(*depth);
            w.u16(*index);
            w.u8(u8::from(*pack) | u8::from(*profile) << 1 | u8::from(*sect) << 2);
            w.u32(*default);
        }
        Payload::Template { kind, pattern, tloc, using, langle, rangle, depth, params } => {
            w.u8(*kind);
            for v in [*pattern, *tloc, *using, *langle, *rangle] {
                w.u32(v);
            }
            w.u16(*depth);
            w.len(params.len());
            for &p in params {
                w.u32(p);
            }
        }
        Payload::Spec { template, complete, args } => {
            w.u32(*template);
            w.u8(u8::from(*complete));
            w.args(args);
        }
        Payload::Member { spec, pattern } => {
            w.u32(*spec);
            w.u32(*pattern);
        }
        Payload::Using { steps } => w.steps(steps),
        Payload::DepUsing { typename, steps } => {
            w.u8(u8::from(*typename));
            w.steps(steps);
        }
        Payload::Shadow { target, using, hidden, named } => {
            w.u32(*target);
            w.u32(*using);
            w.u32(*hidden);
            w.u32(*named);
        }
        Payload::AnonObj { rec, is_static } => {
            w.u32(*rec);
            w.u8(u8::from(*is_static));
        }
        Payload::Indirect { obj: x }
        | Payload::Asm { string: x }
        | Payload::UsingDir { ns: x }
        | Payload::NsAlias { target: x }
        | Payload::UsingEnum { e: x } => w.u32(*x),
        Payload::Friend { target, ty, owned, specs, spec_locs, class_row, fn_found, binding } => {
            w.u8(binding.flags);
            w.u32(binding.bound);
            w.u32(binding.via);
            w.u32(*target);
            match ty {
                None => w.u8(0),
                Some(q) => {
                    w.u8(1);
                    w.q(*q);
                }
            }
            w.u32(*owned);
            w.u8(*specs);
            if *specs != 0 {
                for &l in spec_locs {
                    w.u32(l);
                }
            }
            match (class_row, fn_found) {
                (None, None) => w.u8(0),
                (None, Some(lookup)) => {
                    w.u8(if lookup.complete { 2 } else { 3 });
                    w.len(lookup.found.len());
                    for &f in &lookup.found {
                        w.u32(f);
                    }
                }
                (Some(cr), _) => {
                    w.u8(1);
                    w.u32(cr.name_loc);
                    if cr.qual.is_empty() {
                        w.u8(0);
                    } else {
                        w.u8(1);
                        w.steps(&cr.qual);
                        w.u32(cr.qual_loc);
                    }
                    match &cr.head {
                        None => w.u8(0),
                        Some(h) => {
                            w.u8(1);
                            w.u32(h.tloc);
                            w.u32(h.langle);
                            w.u32(h.rangle);
                            w.u16(h.depth);
                            w.len(h.params.len());
                            for &p in &h.params {
                                w.u32(p);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_lines)] // the sections in format order, kept together with the format
fn encode(img: &Image) -> Vec<u8> {
    let mut w = Wr(Vec::new());
    w.u32(IMAGE_VERSION);
    w.str(&img.main);
    w.str(&img.module);
    w.u32(img.kw);
    w.u32(img.name_loc);
    w.u32(img.preamble);
    w.len(img.names.len());
    for s in &img.names {
        w.str(s);
    }
    w.len(img.gated.len());
    for &g in &img.gated {
        w.u32(g);
    }
    w.len(img.files.len());
    for f in &img.files {
        w.str(&f.name);
        w.str(&f.path);
        w.u32(f.len);
        w.u64(f.hash);
        let lines = u8::from(!f.lines.is_empty()) << 2;
        w.u8(u8::from(f.system) | (u8::from(f.text.is_some()) << 1) | lines);
        if let Some(t) = &f.text {
            w.str(t);
        }
        if !f.lines.is_empty() {
            w.len(f.lines.len());
            for (o, line, name) in &f.lines {
                w.u32(*o);
                w.u32(*line);
                w.u8(u8::from(name.is_some()));
                if let Some(n) = name {
                    w.str(n);
                }
            }
        }
    }
    w.len(img.slocs.len());
    for s in &img.slocs {
        match s {
            SlocRec::File { file, from, marks } => {
                w.u8(0);
                w.u32(*file);
                w.u32(*from);
                w.len(marks.len());
                for &(o, k) in marks {
                    w.u32(o);
                    w.u8(k);
                }
            }
            SlocRec::Macro { spelling, len, exp, name } => {
                w.u8(1);
                for v in [*spelling, *len, exp[0], exp[1], name[0], name[1]] {
                    w.u32(v);
                }
            }
            SlocRec::Arg { spelling, len, exp } => {
                w.u8(2);
                for v in [*spelling, *len, exp[0], exp[1]] {
                    w.u32(v);
                }
            }
            SlocRec::Embed { spelling, len, exp } => {
                w.u8(3);
                for v in [*spelling, *len, exp[0], exp[1]] {
                    w.u32(v);
                }
            }
        }
    }
    w.len(img.pnames.len());
    for s in &img.pnames {
        w.str(s);
    }
    w.len(img.types.len());
    for t in &img.types {
        match t {
            TyRec::Pointer(q) => (w.u8(1), w.q(*q)).1,
            TyRec::LRef(q) => (w.u8(2), w.q(*q)).1,
            TyRec::RRef(q) => (w.u8(3), w.q(*q)).1,
            TyRec::CArray(q, n) => {
                w.u8(4);
                w.q(*q);
                w.0.extend_from_slice(&n.to_le_bytes());
            }
            TyRec::IArray(q) => (w.u8(5), w.q(*q)).1,
            TyRec::Paren(q) => (w.u8(6), w.q(*q)).1,
            TyRec::Elab(k, q) => {
                w.u8(7);
                w.u8(*k);
                w.q(*q);
            }
            TyRec::Func { ret, params, info, exc, nx, abis } => {
                w.u8(8);
                w.q(*ret);
                w.len(params.len());
                for p in params {
                    w.q(*p);
                }
                w.u32(*info);
                w.u8(*exc);
                if *exc >= exprs::NX_FALSE {
                    w.u32(*nx);
                }
                w.len(abis.len());
                for &a in abis {
                    w.u8(a);
                }
            }
            TyRec::Enum(d) => (w.u8(9), w.u32(*d)).1,
            TyRec::Typedef(d) => (w.u8(10), w.u32(*d)).1,
            TyRec::QArray(c, q) => {
                w.u8(11);
                w.u8(*c);
                w.q(*q);
            }
            TyRec::Sugar(k) => (w.u8(12), w.u8(*k)).1,
            TyRec::Record(d) => (w.u8(13), w.u32(*d)).1,
            TyRec::Ttp(d) => (w.u8(15), w.u32(*d)).1,
            TyRec::Tst { template, args, under } => {
                w.u8(16);
                w.u32(*template);
                w.args(args);
                w.u32(under.map_or(0, |q| q.ty));
                w.u8(under.map_or(0, |q| q.quals));
            }
            TyRec::Injected(d) => (w.u8(17), w.u32(*d)).1,
            TyRec::Pack(q) => (w.u8(19), w.q(*q)).1,
            TyRec::Auto(k) => (w.u8(20), w.u8(*k)).1,
            TyRec::Dep(d) => (w.u8(21), deptypes::encode_dep(&mut w, d)).1,
            TyRec::Ex(x) => (w.u8(22), exprs::encode_ex(&mut w, x)).1,
            TyRec::Complex(q) => (w.u8(23), w.q(*q)).1,
            TyRec::Placeholder { k, deduced, concept, args } => {
                w.u8(25);
                w.u8(*k);
                match deduced {
                    None => w.u8(0),
                    Some(q) => {
                        w.u8(1);
                        w.q(*q);
                    }
                }
                w.u32(*concept);
                w.args(args);
            }
            TyRec::Atomic(q) => (w.u8(26), w.q(*q)).1,
            TyRec::TypedefAs(d, q) => (w.u8(27), w.u32(*d), w.q(*q)).2,
            TyRec::CanonTtp(depth, index, pack) => {
                w.u8(24);
                w.u32(*depth);
                w.u32(*index);
                w.u8(u8::from(*pack));
            }
            TyRec::Subst { repl, assoc, index, pack } => {
                w.u8(18);
                w.q(*repl);
                w.u32(*assoc);
                w.u32(*index);
                w.u32(*pack);
            }
            TyRec::ElabQ(k, steps, q) => {
                w.u8(14);
                w.u8(*k);
                w.steps(steps);
                w.q(*q);
            }
        }
    }
    // Declarations: an offset table into the record blob, so a reader
    // can find record `i` without decoding the ones before it.
    let mut blob = Wr(Vec::new());
    let mut offsets = Vec::with_capacity(img.decls.len());
    for d in &img.decls {
        offsets.push(u32::try_from(blob.0.len()).unwrap_or(u32::MAX));
        encode_decl(&mut blob, d);
    }
    w.len(img.decls.len());
    for o in offsets {
        w.u32(o);
    }
    w.len(blob.0.len());
    w.0.extend_from_slice(&blob.0);
    // The top-level lookup table: (context, name, record), sorted.
    let mut lookup: Vec<(u32, u32, u32)> = img
        .decls
        .iter()
        .enumerate()
        .filter(|(i, d)| d.name != NONE && !unlisted(img, *i, d))
        .map(|(i, d)| (d.ctx, d.name, i as u32))
        .collect();
    lookup.sort_unstable();
    w.len(lookup.len());
    for (c, n, d) in lookup {
        w.u32(c);
        w.u32(n);
        w.u32(d);
    }
    body::encode_bodies(&mut w, &img.bodies);
    attrs::encode_attrs(&mut w, &img.attrs);
    scope::encode_scopes(&mut w, &img.scopes);
    classtempl::encode_class_specs(&mut w, &img.cspecs);
    declocs::encode_decl_locs(&mut w, &img.declocs);
    constraints::encode_constraints(&mut w, &img.cons);
    requires::encode_requires(&mut w, &img.reqs);
    written::encode_written(&mut w, &img.written);
    written::encode_nested(&mut w, &img.nested);
    localexterns::encode_local_externs(&mut w, &img.lexterns);
    explinst::encode_explicit_insts(&mut w, &img.explinsts);
    patinit::encode_pattern_inits(&mut w, &img.patinits);
    exprs::encode_texprs(&mut w, &img.texprs, &img.late_nx);
    defcmp::encode_defaulted_cmps(&mut w, &img.defcmps);
    latedef::encode_late_heads(&mut w, &img.lheads);
    varspec::encode_fn_expl_decls(&mut w, &img.fexpl);
    fnspec::encode_fn_spec_uses(&mut w, &img.fsuses);
    dedup::encode_dedup(&mut w, &img.dedup);
    lambdas::encode_lambdas(&mut w, &img.lambdas);
    psel::encode_partial_sels(&mut w, &img.psels);
    fnsugar::encode_fn_sugars(&mut w, &img.fsugar);
    specbase::encode_member_classes(&mut w, &img.mclasses);
    fpstate::encode_fp_inits(&mut w, &img.fp_inits);
    written::encode_written_decls(&mut w, &img.written_decls);
    written::encode_written_decls(&mut w, &img.conv_written);
    written::encode_decl_qualifiers(&mut w, &img.decl_qualifiers);
    written::encode_explicit_inst_qualifiers(&mut w, &img.explicit_inst_qualifiers);
    written::encode_spec_written_args(&mut w, &img.spec_written_args);
    written::encode_explicit_inst_types(&mut w, &img.explicit_inst_types);
    extents::encode_extents(&mut w, &img.extents);
    clauses::encode_clauses(&mut w, &img.clauses);
    splits::encode_splits(&mut w, &img.splits);
    encode_eval_rejected_decls(&mut w, &img.eval_rejected_decls);
    encode_dependent_member_specs(&mut w, &img.dependent_member_specs);
    encode_dependent_member_specs(&mut w, &img.pattern_friend_links);
    encode_dependent_member_specs(&mut w, &img.pattern_friend_firsts);
    w.len(img.pattern_friend_class_firsts.len());
    for &rec in &img.pattern_friend_class_firsts {
        w.u32(rec);
    }
    encode_deferred_default_uses(&mut w, &img.deferred_default_uses);
    encode_alias_converted(&mut w, &img.alias_converted);
    refs::encode_refs(&mut w, &img.refs);
    w.0
}

fn encode_eval_rejected_decls(w: &mut Wr, rows: &[(u32, u8)]) {
    w.len(rows.len());
    for &(rec, bits) in rows {
        w.u32(rec);
        w.u8(bits);
    }
}

fn encode_dependent_member_specs(w: &mut Wr, rows: &[(u32, u32)]) {
    w.len(rows.len());
    for &(f, t) in rows {
        w.u32(f);
        w.u32(t);
    }
}

fn decode_dependent_member_specs(r: &mut Rd<'_>) -> Res<Vec<(u32, u32)>> {
    let n = r.count(8)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let f = r.u32()?;
        let t = r.u32()?;
        out.push((f, t));
    }
    if !out.windows(2).all(|w| w[0].0 < w[1].0) {
        return bad("dependent member specializations not ascending");
    }
    Ok(out)
}

fn decode_pattern_friend_links(r: &mut Rd<'_>) -> Res<Vec<(u32, u32)>> {
    let n = r.count(8)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let f = r.u32()?;
        let p = r.u32()?;
        out.push((f, p));
    }
    if !out.windows(2).all(|w| w[0].0 < w[1].0) {
        return bad("pattern friend rows not ascending");
    }
    Ok(out)
}

fn decode_pattern_friend_class_firsts(r: &mut Rd<'_>) -> Res<Vec<u32>> {
    let n = r.count(4)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(r.u32()?);
    }
    if !out.windows(2).all(|w| w[0] < w[1]) {
        return bad("pattern friend class templates not ascending");
    }
    Ok(out)
}

type DeferredDefaultUseRow = (u32, Vec<(u32, u32)>);

fn encode_deferred_default_uses(w: &mut Wr, rows: &[DeferredDefaultUseRow]) {
    w.len(rows.len());
    for (expr, uses) in rows {
        w.u32(*expr);
        w.len(uses.len());
        for &(decl, loc) in uses {
            w.u32(decl);
            w.u32(loc);
        }
    }
}

fn decode_deferred_default_uses(r: &mut Rd<'_>) -> Res<Vec<DeferredDefaultUseRow>> {
    let n = r.count(8)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let expr = r.u32()?;
        let m = r.count(8)?;
        if m == 0 {
            return bad("empty deferred default uses row");
        }
        let mut uses = Vec::with_capacity(m);
        for _ in 0..m {
            let decl = r.u32()?;
            let loc = r.u32()?;
            uses.push((decl, loc));
        }
        out.push((expr, uses));
    }
    if !out.windows(2).all(|w| w[0].0 < w[1].0) {
        return bad("deferred default uses rows not ascending");
    }
    Ok(out)
}

fn encode_alias_converted(w: &mut Wr, rows: &[AliasConvRec]) {
    w.len(rows.len());
    for row in rows {
        w.u32(row.ty);
        w.u16(row.written);
        w.args(&row.args);
    }
}

fn decode_alias_converted(r: &mut Rd<'_>) -> Res<Vec<AliasConvRec>> {
    let n = r.count(10)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let ty = r.u32()?;
        let written = r.u16()?;
        let args = r.args()?;
        out.push(AliasConvRec { ty, written, args });
    }
    if !out.windows(2).all(|w| w[0].ty < w[1].ty) {
        return bad("alias converted rows not ascending");
    }
    Ok(out)
}

fn is_alias_tst(img: &Image, ty: u32) -> bool {
    let tst_is_alias = |t: &TyRec| match t {
        TyRec::Tst { template, under: Some(_), .. } => matches!(
            img.decls.get(*template as usize).map(|d| &d.payload),
            Some(Payload::Template { kind: 2, .. })
        ),
        _ => false,
    };
    match img.types.get(ty as usize) {
        Some(TyRec::Dep(deptypes::DepTy::QualTst { tst, .. })) => tst
            .ty
            .checked_sub(BUILTINS + 1)
            .and_then(|i| img.types.get(i as usize))
            .is_some_and(tst_is_alias),
        Some(t) => tst_is_alias(t),
        None => false,
    }
}

fn validate_alias_converted(img: &Image, qref_ok: &dyn Fn(QRef) -> bool) -> Res<()> {
    for row in &img.alias_converted {
        if !is_alias_tst(img, row.ty) {
            return bad("bad alias converted type");
        }
        let mut k = 0;
        let mut count = 0usize;
        while k < row.args.len() {
            match row.args[k] {
                ArgRec::Pack(n) => {
                    let Some(elems) = row.args[k + 1..].get(..n as usize) else {
                        return bad("bad alias converted pack");
                    };
                    if !elems.iter().all(|a| written::written_arg_rec_ok(img, a, qref_ok)) {
                        return bad("bad alias converted pack element");
                    }
                    k += 1 + n as usize;
                    count += 1;
                }
                ref a if written::written_arg_rec_ok(img, a, qref_ok) => {
                    k += 1;
                    count += 1;
                }
                _ => return bad("bad alias converted argument"),
            }
        }
        if usize::from(row.written) > count {
            return bad("bad alias converted written count");
        }
    }
    Ok(())
}
fn decode_eval_rejected_decls(r: &mut Rd<'_>) -> Res<Vec<(u32, u8)>> {
    let n = r.count(5)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let rec = r.u32()?;
        let bits = r.u8()?;
        if bits == 0 || bits & !0xF != 0 {
            return bad("bad eval-rejected flags");
        }
        out.push((rec, bits));
    }
    if !out.windows(2).all(|w| w[0].0 < w[1].0) {
        return bad("eval-rejected declarations not ascending");
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Decoding (total)
// ---------------------------------------------------------------------------

/// A malformed image; the text is the corrupt-file diagnostic's reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImageError(pub String);

type Res<T> = Result<T, ImageError>;

fn bad<T>(why: &str) -> Res<T> {
    Err(ImageError(format!("declaration image: {why}")))
}

struct Rd<'a>(&'a [u8]);

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        if n > self.0.len() {
            return bad("truncated");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Res<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Res<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Res<u64> {
        let mut a = [0u8; 8];
        a.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(a))
    }
    fn i128(&mut self) -> Res<i128> {
        let mut a = [0u8; 16];
        a.copy_from_slice(self.take(16)?);
        Ok(i128::from_le_bytes(a))
    }
    /// A count whose elements take at least `min` bytes each, checked
    /// against the bytes left before anything is sized by it.
    fn count(&mut self, min: usize) -> Res<usize> {
        let n = self.u32()? as usize;
        if n.saturating_mul(min.max(1)) > self.0.len() {
            return bad("length exceeds the section");
        }
        Ok(n)
    }
    fn str(&mut self) -> Res<String> {
        let n = self.count(1)?;
        match std::str::from_utf8(self.take(n)?) {
            Ok(s) => Ok(s.to_owned()),
            Err(_) => bad("invalid UTF-8 in a name"),
        }
    }
    fn q(&mut self) -> Res<QRef> {
        let ty = self.u32()?;
        let quals = self.u8()?;
        if quals > 7 {
            return bad("bad qualifier bits");
        }
        Ok(QRef { ty, quals })
    }
    fn args(&mut self) -> Res<Vec<ArgRec>> {
        self.args_with_holes(false)
    }

    /// A hole has a reserved zero word so all arguments still occupy at
    /// least five bytes, as required by the count check below.
    fn args_with_holes(&mut self, allow_holes: bool) -> Res<Vec<ArgRec>> {
        let n = self.count(5)?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(match self.u8()? {
                0 => ArgRec::Type(self.q()?),
                1 => ArgRec::Value(self.q()?, self.i128()?),
                2 => {
                    let e = self.u32()?;
                    match self.u8()? {
                        p @ 0..=1 => ArgRec::Expr(e, p != 0),
                        _ => return bad("bad template argument"),
                    }
                }
                3 => ArgRec::Template(self.u32()?, self.u32()?),
                4 => ArgRec::DepTemplate(self.u32()?, self.u32()?),
                5 => ArgRec::Pack(self.u32()?),
                6 if allow_holes && self.u32()? == 0 => ArgRec::Hole,
                _ => return bad("bad template argument"),
            });
        }
        Ok(v)
    }
    /// A qualifier ([`Wr::steps`]): never empty, `::` only first.
    fn steps(&mut self) -> Res<Vec<NnsRec>> {
        let n = self.count(1)?;
        if n == 0 {
            return bad("an empty qualifier");
        }
        let mut steps = Vec::with_capacity(n);
        for i in 0..n {
            steps.push(match self.u8()? {
                0 if i == 0 => NnsRec::Global,
                1 => NnsRec::Ns(self.u32()?),
                2 => {
                    let q = self.q()?;
                    match self.u8()? {
                        t @ 0..=1 => NnsRec::Ty(q, t == 1),
                        _ => return bad("bad qualifier step"),
                    }
                }
                3 => NnsRec::Alias(self.u32()?),
                4 => NnsRec::Ident(self.u32()?),
                _ => return bad("bad qualifier step"),
            });
        }
        Ok(steps)
    }
    fn pair(&mut self) -> Res<Option<(QRef, QRef)>> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some((self.q()?, self.q()?))),
            _ => bad("bad flag byte"),
        }
    }
}

/// The smallest encoded type and declaration record.
const MIN_TYPE: usize = 5;
const MIN_DECL: usize = 4 + 20;

#[allow(clippy::too_many_lines)] // one arm per record kind, kept together with the format
fn decode_decl(r: &mut Rd<'_>) -> Res<DeclRec> {
    let code = r.u8()?;
    let flags = r.u8()?;
    let owner = r.u8()?;
    let access = r.u8()?;
    let (name, ctx, lexical, loc, prev) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?);
    let payload = match code {
        K_NAMESPACE => Payload::Namespace,
        K_EXPORT => Payload::Export,
        K_FUNCTION => {
            let kind = r.u8()?;
            let ty = r.q()?;
            let spec = r.u32()?;
            let deferred = match r.u8()? {
                0 => false,
                1 => true,
                _ => return bad("bad flag byte"),
            };
            let n = r.count(21)?;
            let mut params = Vec::with_capacity(n);
            for _ in 0..n {
                let mut p = ParamRec {
                    name: r.u32()?,
                    loc: r.u32()?,
                    ty: r.q()?,
                    pflags: r.u16()?,
                    flags: r.u8()?,
                    default: r.u32()?,
                    orig: None,
                };
                p.orig = match r.u8()? {
                    0 => None,
                    1 => Some(r.q()?),
                    _ => return bad("bad parameter type as written"),
                };
                params.push(p);
            }
            let body = match r.u8()? {
                0 => FnBody::None,
                1 => FnBody::Braces(r.u32()?, r.u32()?),
                2 => FnBody::Stmt(r.u32()?),
                _ => return bad("bad flag byte"),
            };
            let n = r.count(14)?;
            let mut inits = Vec::with_capacity(n);
            for _ in 0..n {
                inits.push(InitRec {
                    kind: r.u8()?,
                    target: r.u32()?,
                    written: r.u8()?,
                    init: r.u32()?,
                    loc: r.u32()?,
                });
            }
            let n = r.count(4)?;
            let mut overrides = Vec::with_capacity(n);
            for _ in 0..n {
                overrides.push(r.u32()?);
            }
            Payload::Function { kind, ty, spec, deferred, params, body, inits, overrides }
        }
        K_VAR => Payload::Var {
            ty: r.q()?,
            spec: r.u32()?,
            init: r.u32()?,
            eval: r.u32()?,
            local_index: r.u32()?,
        },
        K_LABEL => Payload::Label,
        K_LET => Payload::Let { ty: r.q()?, extending: r.u32()?, index: r.u32()? },
        K_ENUM => {
            let scoped = r.u8()?;
            let fixed = r.pair()?;
            let def = match r.u8()? {
                0 => None,
                1 => Some(r.pair()?),
                _ => return bad("bad flag byte"),
            };
            Payload::Enum { scoped, fixed, def }
        }
        K_ENUMERATOR => {
            let ty = r.q()?;
            let value = match r.u8()? {
                0 => None,
                1 => Some(r.i128()?),
                _ => return bad("bad enumerator value"),
            };
            Payload::Enumerator { ty, value, init: r.u32()? }
        }
        K_TYPEDEF | K_ALIAS => Payload::Typedef { alias: code == K_ALIAS, underlying: r.q()? },
        K_RECORD => {
            let tag = r.u8()?;
            let def = match r.u8()? {
                0 => None,
                1 => {
                    let bits = r.u64()?;
                    let end = r.u32()?;
                    let key = r.u32()?;
                    let n = r.count(11)?;
                    let mut bases = Vec::with_capacity(n);
                    for _ in 0..n {
                        let (ty, loc, access) = (r.q()?, r.u32()?, r.u8()?);
                        let f = r.u8()?;
                        if f > 3 {
                            return bad("bad flag byte");
                        }
                        let (virt, pack) = (f & 1 != 0, f & 2 != 0);
                        bases.push(BaseRec { ty, loc, access, virt, pack });
                    }
                    let n = r.count(4)?;
                    let mut friends = Vec::with_capacity(n);
                    for _ in 0..n {
                        friends.push(r.u32()?);
                    }
                    Some(RecDef { bits, end, key, bases, friends })
                }
                _ => return bad("bad flag byte"),
            };
            Payload::Record { tag, def }
        }
        K_FIELD => Payload::Field { ty: r.q()?, flags: r.u32()?, width: r.u32()?, init: r.u32()? },
        K_ACCESS => Payload::Access,
        K_ASSERT => Payload::Assert { cond: r.u32()?, msg: r.u32()? },
        K_BINDING => {
            let ty = match r.u8()? {
                0 => None,
                1 => Some(r.q()?),
                _ => return bad("bad binding type"),
            };
            Payload::Binding { ty, decomp: r.u32()?, holding: r.u32()?, expr: r.u32()? }
        }
        K_IMPLICIT => Payload::Implicit { kind: r.u8()? },
        K_TTP => {
            let (depth, index) = (r.u16()?, r.u16()?);
            let bits = r.u8()?;
            if bits > 3 {
                return bad("bad flag byte");
            }
            let (typename_kw, pack) = (bits & 1 != 0, bits & 2 != 0);
            let begin = r.u32()?;
            let default = match r.q()? {
                QRef { ty: 0, quals: 0 } => None,
                QRef { ty: 0, .. } => return bad("bad type reference"),
                q => Some(q),
            };
            Payload::Ttp { depth, index, typename_kw, pack, begin, default }
        }
        K_TTTP => tttp::decode_tttp(r)?,
        K_NTTP => {
            let (ty, depth, index, bits) = (r.q()?, r.u16()?, r.u16()?, r.u8()?);
            if bits > 7 {
                return bad("bad flag byte");
            }
            let (pack, profile, sect) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            Payload::Nttp { ty, depth, index, pack, default: r.u32()?, profile, sect }
        }
        K_TEMPLATE => {
            let kind = r.u8()?;
            let (pattern, tloc, using) = (r.u32()?, r.u32()?, r.u32()?);
            let (langle, rangle) = (r.u32()?, r.u32()?);
            let depth = r.u16()?;
            let n = r.count(4)?;
            let mut params = Vec::with_capacity(n);
            for _ in 0..n {
                params.push(r.u32()?);
            }
            Payload::Template { kind, pattern, tloc, using, langle, rangle, depth, params }
        }
        K_SPEC => {
            let template = r.u32()?;
            let complete = match r.u8()? {
                0 => false,
                1 => true,
                _ => return bad("bad flag byte"),
            };
            Payload::Spec { template, complete, args: r.args()? }
        }
        K_MEMBER => Payload::Member { spec: r.u32()?, pattern: r.u32()? },
        K_USING => Payload::Using { steps: r.steps()? },
        K_DEP_USING => {
            let typename = match r.u8()? {
                0 => false,
                1 => true,
                _ => return bad("bad flag byte"),
            };
            Payload::DepUsing { typename, steps: r.steps()? }
        }
        K_SHADOW => {
            Payload::Shadow { target: r.u32()?, using: r.u32()?, hidden: r.u32()?, named: r.u32()? }
        }
        K_ANON_OBJ => {
            let rec = r.u32()?;
            let is_static = match r.u8()? {
                0 => false,
                1 => true,
                _ => return bad("bad flag byte"),
            };
            Payload::AnonObj { rec, is_static }
        }
        K_INDIRECT => Payload::Indirect { obj: r.u32()? },
        K_ASM => Payload::Asm { string: r.u32()? },
        K_USING_DIR => Payload::UsingDir { ns: r.u32()? },
        K_NS_ALIAS => Payload::NsAlias { target: r.u32()? },
        K_USING_ENUM => Payload::UsingEnum { e: r.u32()? },
        K_FRIEND => {
            let binding = FriendBindingRec { flags: r.u8()?, bound: r.u32()?, via: r.u32()? };
            let target = r.u32()?;
            let ty = match r.u8()? {
                0 => None,
                1 => Some(r.q()?),
                _ => return bad("bad flag byte"),
            };
            let owned_tag = r.u32()?;
            let specs = r.u8()?;
            let spec_locs = if specs == 0 { [NONE; 3] } else { [r.u32()?, r.u32()?, r.u32()?] };
            let mut fn_found = None;
            let class_row = match r.u8()? {
                0 => None,
                1 => {
                    let name_loc = r.u32()?;
                    let (qual, qual_loc) = match r.u8()? {
                        0 => (Vec::new(), NONE),
                        1 => (r.steps()?, r.u32()?),
                        _ => return bad("bad flag byte"),
                    };
                    let head = match r.u8()? {
                        0 => None,
                        1 => {
                            let tloc = r.u32()?;
                            let langle = r.u32()?;
                            let rangle = r.u32()?;
                            let depth = r.u16()?;
                            let n = r.count(4)?;
                            let mut params = Vec::with_capacity(n);
                            for _ in 0..n {
                                params.push(r.u32()?);
                            }
                            Some(FriendHeadRec { tloc, langle, rangle, depth, params })
                        }
                        _ => return bad("bad flag byte"),
                    };
                    Some(Box::new(FriendClassRec { name_loc, qual, qual_loc, head }))
                }
                tag @ (2 | 3) => {
                    let n = r.count(4)?;
                    let mut found = Vec::with_capacity(n);
                    for _ in 0..n {
                        found.push(r.u32()?);
                    }
                    fn_found = Some(FriendFunctionLookupRec { found, complete: tag == 2 });
                    None
                }
                _ => return bad("bad flag byte"),
            };
            Payload::Friend {
                target,
                ty,
                owned: owned_tag,
                specs,
                spec_locs,
                class_row,
                fn_found,
                binding,
            }
        }
        _ => return bad("unknown declaration kind"),
    };
    Ok(DeclRec { flags, owner, access, name, ctx, lexical, loc, prev, payload })
}

/// The type references a type record uses, and the records it names.
fn ty_refs(t: &TyRec) -> (Vec<QRef>, Vec<u32>) {
    match t {
        TyRec::Pointer(q)
        | TyRec::LRef(q)
        | TyRec::RRef(q)
        | TyRec::CArray(q, _)
        | TyRec::IArray(q)
        | TyRec::Paren(q)
        | TyRec::Elab(_, q)
        | TyRec::QArray(_, q)
        | TyRec::Complex(q)
        | TyRec::Atomic(q)
        | TyRec::Pack(q) => (vec![*q], Vec::new()),
        TyRec::ElabQ(_, steps, q) => {
            let (mut qs, mut ds) = (vec![*q], Vec::new());
            for st in steps {
                match st {
                    NnsRec::Global | NnsRec::Ident(_) => {}
                    NnsRec::Ns(d) | NnsRec::Alias(d) => ds.push(*d),
                    NnsRec::Ty(q, _) => qs.push(*q),
                }
            }
            (qs, ds)
        }
        TyRec::Func { ret, params, .. } => {
            let mut v = Vec::with_capacity(params.len() + 1);
            v.push(*ret);
            v.extend_from_slice(params);
            (v, Vec::new())
        }
        TyRec::Enum(d)
        | TyRec::Typedef(d)
        | TyRec::Record(d)
        | TyRec::Ttp(d)
        | TyRec::Injected(d) => (Vec::new(), vec![*d]),
        TyRec::Tst { template, args, under } => {
            (args.iter().map(|a| a.q()).chain(*under).collect(), vec![*template])
        }
        TyRec::Subst { repl, assoc, .. } => (vec![*repl], vec![*assoc]),
        TyRec::TypedefAs(d, q) => (vec![*q], vec![*d]),
        TyRec::Sugar(_) | TyRec::Auto(_) | TyRec::CanonTtp(..) => (Vec::new(), Vec::new()),
        TyRec::Placeholder { deduced, concept, args, .. } => (
            args.iter().map(|a| a.q()).chain(deduced.filter(|&q| q != DEDUCED_DEP)).collect(),
            if *concept == NONE { Vec::new() } else { vec![*concept] },
        ),
        TyRec::Dep(d) => deptypes::dep_refs(d),
        TyRec::Ex(x) => (exprs::ex_refs(x), Vec::new()),
    }
}

/// The type references a declaration record uses.
fn decl_refs(d: &DeclRec) -> Vec<QRef> {
    match &d.payload {
        Payload::Namespace
        | Payload::Export
        | Payload::Label
        | Payload::Access
        | Payload::Assert { .. }
        | Payload::Implicit { .. }
        | Payload::Template { .. }
        | Payload::Tttp(_)
        | Payload::Member { .. }
        | Payload::Shadow { .. }
        | Payload::UsingDir { .. }
        | Payload::NsAlias { .. }
        | Payload::UsingEnum { .. }
        | Payload::AnonObj { .. }
        | Payload::Indirect { .. }
        | Payload::Asm { .. }
        | Payload::Record { def: None, .. } => Vec::new(),
        Payload::Using { steps } | Payload::DepUsing { steps, .. } => steps
            .iter()
            .filter_map(|s| match s {
                NnsRec::Ty(q, _) => Some(*q),
                _ => None,
            })
            .collect(),
        Payload::Ttp { default, .. } => default.iter().copied().collect(),
        Payload::Friend { ty, class_row, .. } => {
            let mut v: Vec<QRef> = ty.iter().copied().collect();
            if let Some(cr) = class_row {
                for st in &cr.qual {
                    if let NnsRec::Ty(q, _) = st {
                        v.push(*q);
                    }
                }
            }
            v
        }
        Payload::Binding { ty, .. } => ty.iter().copied().collect(),
        Payload::Spec { args, .. } => args.iter().map(|a| a.q()).collect(),
        Payload::Record { def: Some(d), .. } => d.bases.iter().map(|b| b.ty).collect(),
        Payload::Function { ty, params, inits, .. } => std::iter::once(*ty)
            .chain(params.iter().flat_map(|p| std::iter::once(p.ty).chain(p.orig)))
            .chain(inits.iter().filter(|x| x.kind == 1).map(|x| QRef { ty: x.target, quals: 0 }))
            .collect(),
        Payload::Field { ty, .. }
        | Payload::Var { ty, .. }
        | Payload::Enumerator { ty, .. }
        | Payload::Let { ty, .. }
        | Payload::Nttp { ty, .. } => vec![*ty],
        Payload::Enum { fixed, def, .. } => {
            let mut v = Vec::new();
            for (a, b) in fixed.iter().chain(def.iter().flatten()) {
                v.push(*a);
                v.push(*b);
            }
            v
        }
        Payload::Typedef { underlying, .. } => vec![*underlying],
    }
}

fn same_kind(a: &Payload, b: &Payload) -> bool {
    match (a, b) {
        (Payload::Function { kind: x, .. }, Payload::Function { kind: y, .. }) => x == y,
        // A redeclared template (WP-1292): the same kind of template.
        (Payload::Template { kind: x, .. }, Payload::Template { kind: y, .. }) if x == y => true,
        (
            Payload::Field { .. }
            | Payload::Access
            | Payload::Implicit { .. }
            | Payload::Export
            | Payload::Ttp { .. }
            | Payload::Nttp { .. }
            | Payload::Tttp(_)
            | Payload::Template { .. }
            | Payload::Spec { .. }
            | Payload::Member { .. }
            | Payload::Using { .. }
            | Payload::UsingDir { .. }
            | Payload::UsingEnum { .. }
            | Payload::Friend { .. },
            _,
        ) => false,
        _ => a.code() == b.code(),
    }
}

/// Decodes and validates the file and location tables (S7), returning
/// their location record bases ([`locs::validate`]).
fn decode_locs(r: &mut Rd<'_>, img: &mut Image) -> Res<Vec<u32>> {
    let n = r.count(21)?;
    img.files = Vec::with_capacity(n);
    for _ in 0..n {
        let (name, path, len, hash) = (r.str()?, r.str()?, r.u32()?, r.u64()?);
        let flags = r.u8()?;
        if flags > 7 {
            return bad("bad file flags");
        }
        let text = if flags & 2 != 0 { Some(r.str()?) } else { None };
        let mut lines = Vec::new();
        if flags & 4 != 0 {
            let m = r.count(9)?;
            lines.reserve(m);
            for _ in 0..m {
                let (o, line) = (r.u32()?, r.u32()?);
                let name = match r.u8()? {
                    0 => None,
                    1 => Some(r.str()?),
                    _ => return bad("bad line directive"),
                };
                lines.push((o, line, name));
            }
        }
        img.files.push(FileRec { name, path, len, hash, system: flags & 1 != 0, text, lines });
    }
    let n = r.count(13)?;
    img.slocs = Vec::with_capacity(n);
    for _ in 0..n {
        let s = match r.u8()? {
            0 => {
                let (file, from) = (r.u32()?, r.u32()?);
                let m = r.count(5)?;
                let mut marks = Vec::with_capacity(m);
                for _ in 0..m {
                    marks.push((r.u32()?, r.u8()?));
                }
                SlocRec::File { file, from, marks }
            }
            1 => SlocRec::Macro {
                spelling: r.u32()?,
                len: r.u32()?,
                exp: [r.u32()?, r.u32()?],
                name: [r.u32()?, r.u32()?],
            },
            2 => SlocRec::Arg { spelling: r.u32()?, len: r.u32()?, exp: [r.u32()?, r.u32()?] },
            3 => SlocRec::Embed { spelling: r.u32()?, len: r.u32()?, exp: [r.u32()?, r.u32()?] },
            _ => return bad("bad location record"),
        };
        img.slocs.push(s);
    }
    match locs::validate(&img.files, &img.slocs) {
        Ok(bases) => Ok(bases),
        Err(why) => bad(why),
    }
}

/// Decodes and validates an image. Total: any malformed input is an
/// [`ImageError`]; an `Ok` image can be built without further checks
/// other than its offsets against the main file's length.
fn decode(bytes: &[u8]) -> Res<Image> {
    decode_with(bytes, true)
}

/// [`decode`]; `want_refs`: the importer records written references
/// (otherwise their section is skipped undecoded, WP-1934).
#[allow(clippy::too_many_lines)] // the sections in format order, kept together with the format
fn decode_with(bytes: &[u8], want_refs: bool) -> Res<Image> {
    let mut r = Rd(bytes);
    if r.u32()? != IMAGE_VERSION {
        return bad("unsupported version");
    }
    let mut img = Image { main: r.str()?, module: r.str()?, ..Image::default() };
    img.kw = r.u32()?;
    img.name_loc = r.u32()?;
    img.preamble = r.u32()?;
    let mut loc_bases = Vec::new();
    for which in 0..2 {
        let n = r.count(4)?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(r.str()?);
        }
        if which == 0 {
            img.names = v;
            let n = r.count(4)?;
            img.gated = Vec::with_capacity(n);
            for _ in 0..n {
                match r.u32()? {
                    g if (g as usize) < img.names.len() => img.gated.push(g),
                    _ => return bad("a gated name out of range"),
                }
            }
            loc_bases = decode_locs(&mut r, &mut img)?;
        } else {
            img.pnames = v;
        }
    }
    let nt = r.count(MIN_TYPE)?;
    img.types = Vec::with_capacity(nt);
    for _ in 0..nt {
        let t = match r.u8()? {
            1 => TyRec::Pointer(r.q()?),
            2 => TyRec::LRef(r.q()?),
            3 => TyRec::RRef(r.q()?),
            4 => TyRec::CArray(r.q()?, r.u64()?),
            5 => TyRec::IArray(r.q()?),
            6 => TyRec::Paren(r.q()?),
            7 => {
                let k = r.u8()?;
                if tag_keyword(k).is_none() {
                    return bad("bad tag keyword");
                }
                TyRec::Elab(k, r.q()?)
            }
            8 => {
                let ret = r.q()?;
                let n = r.count(5)?;
                let mut params = Vec::with_capacity(n);
                for _ in 0..n {
                    params.push(r.q()?);
                }
                let info = r.u32()?;
                let exc = r.u8()?;
                if exc_spec(exc).is_none() && !matches!(exc, 5..=exprs::NX_DEPENDENT) {
                    return bad("bad exception specification");
                }
                let nx = if exc >= exprs::NX_FALSE { r.u32()? } else { NONE };
                let n = r.count(1)?;
                let mut abis = Vec::with_capacity(n);
                for _ in 0..n {
                    abis.push(r.u8()?);
                }
                // At most one per parameter, the last not ordinary, each a
                // `ParamAbi`.
                if n > params.len()
                    || abis.last() == Some(&0)
                    || abis.iter().any(|&a| a > ParamAbi::SwiftIndirectResult as u8)
                {
                    return bad("bad parameter ABIs");
                }
                TyRec::Func { ret, params, info, exc, nx, abis }
            }
            9 => TyRec::Enum(r.u32()?),
            10 => TyRec::Typedef(r.u32()?),
            11 => {
                let c = r.u8()?;
                let q = r.q()?;
                if c == 0 || c > 7 || q.quals != 0 {
                    return bad("bad qualified array");
                }
                TyRec::QArray(c, q)
            }
            12 => match r.u8()? {
                k if usize::from(k) < predef::sugar_count() => TyRec::Sugar(k),
                _ => return bad("unknown builtin typedef"),
            },
            13 => TyRec::Record(r.u32()?),
            15 => TyRec::Ttp(r.u32()?),
            16 => {
                let template = r.u32()?;
                let args = r.args()?;
                let under = match r.q()? {
                    QRef { ty: 0, quals: 0 } => None,
                    QRef { ty: 0, .. } => return bad("bad type reference"),
                    q => Some(q),
                };
                TyRec::Tst { template, args, under }
            }
            17 => TyRec::Injected(r.u32()?),
            19 => TyRec::Pack(r.q()?),
            20 => match r.u8()? {
                k @ 0..=3 => TyRec::Auto(k),
                _ => return bad("bad placeholder type"),
            },
            21 => TyRec::Dep(deptypes::decode_dep(&mut r)?),
            22 => TyRec::Ex(exprs::decode_ex(&mut r)?),
            23 => TyRec::Complex(r.q()?),
            25 => {
                let k = r.u8()?;
                let deduced = match r.u8()? {
                    0 => None,
                    1 => Some(r.q()?),
                    _ => return bad("bad placeholder type"),
                };
                let concept = r.u32()?;
                let args = r.args()?;
                if k > 3 || (concept == NONE && !args.is_empty()) {
                    return bad("bad placeholder type");
                }
                TyRec::Placeholder { k, deduced, concept, args }
            }
            26 => TyRec::Atomic(r.q()?),
            27 => TyRec::TypedefAs(r.u32()?, r.q()?),
            24 => {
                let (depth, index) = (r.u32()?, r.u32()?);
                match r.u8()? {
                    p @ 0..=1 => TyRec::CanonTtp(depth, index, p == 1),
                    _ => return bad("bad template parameter type"),
                }
            }
            18 => {
                let repl = r.q()?;
                let (assoc, index, pack) = (r.u32()?, r.u32()?, r.u32()?);
                if pack > 0xffff {
                    return bad("bad pack index");
                }
                TyRec::Subst { repl, assoc, index, pack }
            }
            14 => {
                let k = r.u8()?;
                if tag_keyword(k).is_none() {
                    return bad("bad tag keyword");
                }
                let steps = r.steps()?;
                TyRec::ElabQ(k, steps, r.q()?)
            }
            _ => return bad("unknown type kind"),
        };
        img.types.push(t);
    }
    let nd = r.count(4 + MIN_DECL)?;
    let mut offsets = Vec::with_capacity(nd);
    for _ in 0..nd {
        offsets.push(r.u32()?);
    }
    let blob_len = r.count(1)?;
    let blob = r.take(blob_len)?;
    let mut br = Rd(blob);
    img.decls = Vec::with_capacity(nd);
    for &o in &offsets {
        if o as usize != blob_len - br.0.len() {
            return bad("bad declaration offset");
        }
        img.decls.push(decode_decl(&mut br)?);
    }
    if !br.0.is_empty() {
        return bad("trailing declaration bytes");
    }
    let nl = r.count(12)?;
    let mut lookup = Vec::with_capacity(nl);
    for _ in 0..nl {
        lookup.push((r.u32()?, r.u32()?, r.u32()?));
    }
    img.bodies = body::decode_bodies(&mut r)?;
    img.attrs = attrs::decode_attrs(&mut r)?;
    img.scopes = scope::decode_scopes(&mut r)?;
    img.cspecs = classtempl::decode_class_specs(&mut r)?;
    img.declocs = declocs::decode_decl_locs(&mut r)?;
    img.cons = constraints::decode_constraints(&mut r)?;
    img.reqs = requires::decode_requires(&mut r)?;
    img.written = written::decode_written(&mut r)?;
    written::validate_leading_type_offsets(&img, &loc_bases)?;
    img.nested = written::decode_nested(&mut r)?;
    img.lexterns = localexterns::decode_local_externs(&mut r)?;
    img.explinsts = explinst::decode_explicit_insts(&mut r)?;
    img.patinits = patinit::decode_pattern_inits(&mut r)?;
    (img.texprs, img.late_nx) = exprs::decode_texprs(&mut r)?;
    img.defcmps = defcmp::decode_defaulted_cmps(&mut r)?;
    img.lheads = latedef::decode_late_heads(&mut r)?;
    img.fexpl = varspec::decode_fn_expl_decls(&mut r)?;
    img.fsuses = fnspec::decode_fn_spec_uses(&mut r)?;
    img.dedup = dedup::decode_dedup(&mut r)?;
    img.lambdas = lambdas::decode_lambdas(&mut r)?;
    img.psels = psel::decode_partial_sels(&mut r)?;
    img.fsugar = fnsugar::decode_fn_sugars(&mut r)?;
    img.mclasses = specbase::decode_member_classes(&mut r)?;
    img.fp_inits = fpstate::decode_fp_inits(&mut r)?;
    img.written_decls = written::decode_written_decls(&mut r)?;
    img.conv_written = written::decode_written_decls(&mut r)?;
    img.decl_qualifiers = written::decode_decl_qualifiers(&mut r)?;
    img.explicit_inst_qualifiers = written::decode_explicit_inst_qualifiers(&mut r)?;
    img.spec_written_args = written::decode_spec_written_args(&mut r)?;
    img.explicit_inst_types = written::decode_explicit_inst_types(&mut r)?;
    img.extents = extents::decode_extents(&mut r)?;
    img.clauses = clauses::decode_clauses(&mut r)?;
    img.splits = splits::decode_splits(&mut r)?;
    img.eval_rejected_decls = decode_eval_rejected_decls(&mut r)?;
    img.dependent_member_specs = decode_dependent_member_specs(&mut r)?;
    img.pattern_friend_links = decode_pattern_friend_links(&mut r)?;
    img.pattern_friend_firsts = decode_pattern_friend_links(&mut r)?;
    img.pattern_friend_class_firsts = decode_pattern_friend_class_firsts(&mut r)?;
    img.deferred_default_uses = decode_deferred_default_uses(&mut r)?;
    img.alias_converted = decode_alias_converted(&mut r)?;
    img.refs = refs::decode_refs(&mut r, want_refs)?;
    if !r.0.is_empty() {
        return bad("trailing bytes");
    }
    validate(&img, &lookup)?;
    Ok(img)
}

/// The class a base-specifier's type `q` names: a class definition
/// `complete` accepts, through elaborated, parenthesized and
/// typedef sugar.
fn base_class(img: &Image, q: QRef, complete: &dyn Fn(u32) -> bool) -> Option<u32> {
    let mut t = q.ty;
    for _ in 0..64 {
        let j = t.checked_sub(BUILTINS + 1)? as usize;
        t = match img.types.get(j)? {
            TyRec::Elab(_, q)
            | TyRec::ElabQ(_, _, q)
            | TyRec::Paren(q)
            | TyRec::TypedefAs(_, q)
            | TyRec::Tst { under: Some(q), .. }
            | TyRec::Dep(deptypes::DepTy::QualTst { tst: q, .. }) => q.ty,
            TyRec::Typedef(d) => match img.decls.get(*d as usize)?.payload {
                Payload::Typedef { underlying, .. } => underlying.ty,
                // A completed specialization's member typedef (WP-1344).
                Payload::Member { spec, .. } => {
                    return spec::member_typedef_base(img, spec).then_some(*d);
                }
                _ => return None,
            },
            TyRec::Record(d) => {
                let ok = match img.decls.get(*d as usize)?.payload {
                    Payload::Record { .. } => complete(*d),
                    // A specialization the importer completes (S4b).
                    Payload::Spec { complete, .. } => complete,
                    _ => false,
                };
                return ok.then_some(*d);
            }
            _ => return None,
        };
    }
    None
}

/// Whether `q` is a dependent base class type of a class template's
/// pattern (S4b): a type parameter or a dependent specialization, also
/// named through a dependent alias template specialization
/// (`__bool_constant<__is_x<T>::value>`, WP-1300), or a dependent
/// member type of one.
fn dependent_base(img: &Image, q: QRef) -> bool {
    let mut q = q;
    for _ in 0..64 {
        if q.quals != 0 || q.ty <= BUILTINS {
            return false;
        }
        match img.types.get((q.ty - BUILTINS - 1) as usize) {
            // `decltype(impl::test<T>(0))` too (WP-1314: `is_referenceable`).
            Some(
                TyRec::Ttp(_)
                | TyRec::Tst { under: None, .. }
                | TyRec::Ex(exprs::ExTy::Decltype { dep: true, .. }),
            ) => return true,
            // And `typename nns::template X<args>` (WP-1353: `_Or<...>`'s
            // substituted pattern); `std::X<T>` too, the qualifier is only
            // sugar (WP-1350).
            Some(
                TyRec::Tst { under: Some(u), .. }
                | TyRec::Dep(deptypes::DepTy::QualTst { tst: u, .. })
                | TyRec::Elab(_, u)
                | TyRec::ElabQ(_, _, u)
                | TyRec::Paren(u)
                | TyRec::TypedefAs(_, u),
            ) => q = *u,
            // `typename X<T>::type` (WP-1320: `is_signed`'s base).
            Some(TyRec::Dep(deptypes::DepTy::Name { .. } | deptypes::DepTy::Tmpl { .. })) => {
                return true;
            }
            _ => return false,
        }
    }
    false
}

/// Whether record `d` (index `i`) stays out of the lookup table: a
/// local, a template parameter, a pattern (its template is looked up in
/// its place) or a specialization (WP-1283).
fn unlisted(img: &Image, i: usize, d: &DeclRec) -> bool {
    body::is_local(img, d)
        || d.flags & DEP != 0
        || classtempl::explicit_of(img, i as u32).is_some()
        || latedef::late_def_of(img, i as u32).is_some()
        // Found through their shadows (S6).
        || matches!(d.payload, Payload::Using { .. } | Payload::UsingEnum { .. })
}

/// Whether every step of a qualifier names a record below `below` of its
/// kind: a namespace step a namespace, an alias step an alias (S6).
fn steps_ok(img: &Image, steps: &[NnsRec], below: usize) -> bool {
    steps.iter().all(|s| match *s {
        NnsRec::Global | NnsRec::Ty(..) => true,
        NnsRec::Ident(n) => (n as usize) < img.pnames.len(),
        NnsRec::Ns(x) => {
            (x as usize) < below
                && matches!(img.decls.get(x as usize).map(|r| &r.payload), Some(Payload::Namespace))
        }
        NnsRec::Alias(x) => {
            (x as usize) < below
                && matches!(
                    img.decls.get(x as usize).map(|r| &r.payload),
                    Some(Payload::NsAlias { .. })
                )
        }
    })
}

/// The class template (its first declaration) deduction guide type
/// `fty` returns a specialization of, as written: `C<args>` directly.
fn guided_template(ast: &kiln_ast::Ast, fty: Option<QualType>) -> Option<DeclId> {
    let TypeView::Function(p) = ast.types.view(ast.types.desugar_top(fty?).ty()) else {
        return None;
    };
    let TypeView::TemplateSpecialization { name, alias: false, .. } = ast.types.view(p.ret().ty())
    else {
        return None;
    };
    match ast.types.template_name_view(name) {
        kiln_ast::types::TemplateName::Template(t) => Some(ast.first(t)),
        _ => None,
    }
}

/// The structural checks of [`decode`].
#[allow(clippy::too_many_lines)] // one arm per record or type kind, kept together with the format
fn validate(img: &Image, lookup: &[(u32, u32, u32)]) -> Res<()> {
    let nt = img.types.len() as u64;
    let nd = img.decls.len();
    let qref_ok = |q: QRef, below: u64| -> bool {
        let t = u64::from(q.ty);
        (1..=u64::from(BUILTINS)).contains(&t)
            || (t > u64::from(BUILTINS) && t - u64::from(BUILTINS) - 1 < below)
    };
    // Per type, the highest record (plus one) it or any earlier type
    // names: types are built in order, so a record using type `j` needs
    // every record named by types `0..=j` built before it.
    let mut pdep = Vec::with_capacity(img.types.len());
    let mut acc = 0usize;
    let mut texprs_used = vec![false; img.texprs.len()];
    let owners = body::param_owners(img);
    for (j, t) in img.types.iter().enumerate() {
        let (refs, decl) = ty_refs(t);
        if refs.iter().any(|&q| !qref_ok(q, j as u64)) {
            return bad("bad type reference");
        }
        for d in decl {
            let class_tmpl = |x: u32| {
                matches!(
                    img.decls.get(x as usize).map(|r| &r.payload),
                    Some(Payload::Template { kind: 1, .. })
                )
            };
            let ok = img.decls.get(d as usize).is_some_and(|r| {
                matches!(
                    (t, &r.payload),
                    // Or the implicit `std::align_val_t` (WP-1353).
                    (
                        TyRec::Enum(_),
                        Payload::Enum { .. } | Payload::Implicit { kind: scope::ALIGN_VAL_T_KIND }
                    )
                        // Or a specialization's member typedef (WP-1344).
                        | (
                            TyRec::Typedef(_) | TyRec::TypedefAs(..),
                            Payload::Typedef { .. } | Payload::Member { .. }
                        )
                        // A member class of a specialization (WP-1369).
                        | (TyRec::Record(_), Payload::Record { .. } | Payload::Member { .. })
                        | (
                            TyRec::ElabQ(..) | TyRec::Dep(_),
                            Payload::Namespace | Payload::NsAlias { .. }
                        )
                        | (TyRec::Ttp(_), Payload::Ttp { .. })
                        | (
                            TyRec::Injected(_) | TyRec::Tst { .. } | TyRec::Dep(_),
                            Payload::Template { kind: 1, .. }
                        )
                        | (TyRec::Tst { under: Some(_), .. }, Payload::Template { kind: 2, .. })
                        // `TT<args>` (WP-1342).
                        | (
                            TyRec::Tst { under: None, .. } | TyRec::Dep(deptypes::DepTy::Deduced { .. }),
                            Payload::Tttp(_)
                        )
                        | (TyRec::Subst { .. }, Payload::Template { .. })
                        // WP-1345: `using typename B<T>::type;`.
                        | (TyRec::Dep(deptypes::DepTy::Using(_)), Payload::DepUsing { .. })
                ) || matches!((t, &r.payload),
                    // A dependent builtin template specialization (WP-1344).
                    (TyRec::Tst { under: None, .. }, Payload::Implicit { kind })
                        if builtintempl::is_kind(*kind))
                    || matches!((t, &r.payload),
                    (TyRec::Placeholder { .. }, Payload::Template { kind, .. })
                        if *kind == constraints::CONCEPT_KIND)
                    || matches!((t, &r.payload),
                    (TyRec::Record(_), Payload::Spec { template, .. }) if class_tmpl(*template))
                    // A partial specialization's injected-class-name (WP-1283).
                    || matches!(t, TyRec::Injected(_) | TyRec::Subst { .. })
                        && classtempl::partial_of(img, d).is_some()
                    // A member function template's parameter (WP-1358).
                    || matches!(t, TyRec::Subst { .. }) && mtspec::params(img, d).is_some()
            });
            if !ok {
                return bad("bad declaration reference in a type");
            }
            acc = acc.max(d as usize + 1);
        }
        // Template-name arguments (WP-1342): earlier templates.
        if let TyRec::Tst { args, .. } | TyRec::Dep(deptypes::DepTy::Tmpl { args, .. }) = t {
            acc = acc.max(tttp::validate_tname_args(img, args, nd)?);
        }
        if let TyRec::ElabQ(_, steps, _) = t
            && !steps_ok(img, steps, nd)
        {
            return bad("bad qualifier step");
        }
        if let TyRec::Dep(d) = t
            && !deptypes::dep_ok(img, d, nd)
        {
            return bad("bad dependent type");
        }
        if let TyRec::Func { info, .. } = t
            && FuncInfo::from_bits(*info).bits() != *info
        {
            return bad("bad function type bits");
        }
        // A specialization type's underlying type is the record type of
        // a specialization reference of the same template, or (WP-1320)
        // the dependent specialization of the same template with its
        // defaults written.
        if let TyRec::Tst { template, under: Some(u), .. } = t
            && !matches!(
                img.decls.get(*template as usize).map(|r| &r.payload),
                Some(Payload::Template { kind: 2, .. })
            )
        {
            let ok = u.quals == 0
                && u.ty > BUILTINS
                && match img.types.get((u.ty - BUILTINS - 1) as usize) {
                    Some(TyRec::Record(r)) => {
                        matches!(img.decls.get(*r as usize).map(|x| &x.payload),
                            Some(Payload::Spec { template: st, .. }) if st == template)
                            || classtempl::explicit_of(img, *r) == Some(*template)
                    }
                    Some(TyRec::Tst { template: t2, under: None, .. }) => t2 == template,
                    _ => false,
                };
            if !ok {
                return bad("bad specialization type");
            }
        }
        // WP-1300: the expressions a type holds name earlier types and
        // records only; the type is built after those records.
        let below = |q: QRef| qref_ok(q, j as u64);
        acc = acc.max(exprs::validate_ty_texprs(img, t, &below, &mut texprs_used, &owners)?);
        pdep.push(acc);
    }
    exprs::validate_unused_texprs(img, &texprs_used, &|q| qref_ok(q, nt))?;
    let qref_at = |q: QRef, i: usize| -> bool {
        if !qref_ok(q, nt) {
            return false;
        }
        let t = u64::from(q.ty);
        t <= u64::from(BUILTINS) || pdep[(t - u64::from(BUILTINS) - 1) as usize] <= i
    };
    let mut open_enum: Option<usize> = None;
    // The open class definitions (record, end), innermost last; per
    // record, the first declaration of its entity; per entity, whether
    // a definition was seen; the implicit members declared.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut chain: Vec<usize> = Vec::with_capacity(nd);
    // Per entity (its first record), the end of its definition.
    let mut def_end = vec![usize::MAX; nd];
    let mut implicit: FxHashSet<(u32, u8)> = FxHashSet::default();
    // S4: the dependent non-local records; per record, whether a
    // template claimed it as its pattern or a parameter.
    let mut dependent: Vec<usize> = Vec::new();
    let mut claimed = vec![false; nd];
    // WP-1292: per pattern record, its template record.
    let pats = membertempl::template_patterns(img);
    // WP-3410: per closure with an owner, the owner's record.
    let cowners = lambdas::closure_owners(img, &owners);
    classtempl::validate_class_specs(img, &qref_at, &mut claimed)?;
    declocs::validate_decl_locs(img)?;
    extents::validate_extents(img)?;
    clauses::validate_clauses(img)?;
    if img.eval_rejected_decls.iter().any(|&(rec, _)| (rec as usize) >= nd) {
        return bad("bad eval-rejected declaration");
    }
    for &(f, t) in &img.dependent_member_specs {
        let fun = img.decls.get(f as usize).map(|d| &d.payload);
        let tmpl = img.decls.get(t as usize).map(|d| &d.payload);
        if !matches!(fun, Some(Payload::Function { .. }))
            || !matches!(tmpl, Some(Payload::Template { kind: 0, .. }))
        {
            return bad("bad dependent member specialization");
        }
    }
    // Both a function or both a class record, the later one without `prev`.
    let friend_row_ok = |later: u32, earlier: u32| {
        earlier < later
            && img.decls.get(later as usize).is_some_and(|d| d.prev == NONE)
            && match (img.decls.get(later as usize), img.decls.get(earlier as usize)) {
                (Some(a), Some(b)) => matches!(
                    (&a.payload, &b.payload),
                    (Payload::Function { .. }, Payload::Function { .. })
                        | (Payload::Record { .. }, Payload::Record { .. })
                ),
                _ => false,
            }
    };
    for &(f, p) in &img.pattern_friend_links {
        if !friend_row_ok(f, p) {
            return bad("bad pattern friend link");
        }
    }
    for &(d, f) in &img.pattern_friend_firsts {
        if !friend_row_ok(d, f) {
            return bad("bad pattern friend first declaration");
        }
    }
    // A friend's class record, which has no previous declaration.
    for &f in &img.pattern_friend_class_firsts {
        let ok = img.decls.get(f as usize).is_some_and(|d| {
            d.prev == NONE
                && matches!(d.payload, Payload::Record { .. })
                && friend::kind_bits(d) != 0
        });
        if !ok {
            return bad("bad pattern friend class template");
        }
    }
    for (expr, uses) in &img.deferred_default_uses {
        if (*expr as usize) >= img.bodies.exprs.len() || uses.is_empty() {
            return bad("bad deferred default uses expression");
        }
        for &(decl, _) in uses {
            if !body::dc_ok(img, 0, decl, body::Dc::Value) {
                return bad("bad deferred default use declaration");
            }
        }
    }
    validate_alias_converted(img, &|q| qref_ok(q, nt))?;
    refs::validate_refs(img, &|q| qref_ok(q, nt))?;
    localexterns::validate_local_externs(img)?;
    explinst::validate_explicit_insts(img, &|q| qref_at(q, nd))?;
    patinit::validate_pattern_inits(img, &|q| qref_at(q, nd))?;
    defcmp::validate_defaulted_cmps(img)?;
    latedef::validate_late_defs(img, &mut claimed)?;
    varspec::validate_fn_expl_decls(img)?;
    fnspec::validate_fn_spec_uses(img)?;
    dedup::validate_dedup(img)?;
    lambdas::validate_lambdas(img, body::param_count(img))?;
    psel::validate_partial_sels(img, &qref_at)?;
    fnsugar::validate_fn_sugars(img, &qref_at)?;
    specbase::validate_member_classes(img)?;
    for (i, d) in img.decls.iter().enumerate() {
        let kind_of = |x: u32| img.decls.get(x as usize).filter(|_| (x as usize) < i);
        while stack.last().is_some_and(|&(_, end)| end <= i) {
            stack.pop();
        }
        chain.push(if (d.prev as usize) < i { chain[d.prev as usize] } else { i });
        // S4b: a specialization or member reference is no declaration of
        // the unit: it has no name or context and may lie anywhere after
        // what it names (inside a class definition too).
        if matches!(d.payload, Payload::Spec { .. } | Payload::Member { .. }) {
            let lex_ok = d.lexical == NONE
                || (matches!(d.payload, Payload::Spec { .. })
                    && img.fexpl.contains(i as u32)
                    && (d.lexical == LEX_TU
                        || kind_of(d.lexical).is_some_and(|r| {
                            matches!(r.payload, Payload::Namespace | Payload::Export)
                        })));
            if d.flags & !DECL_FLAGS != 0
                || d.owner > 3
                || d.access != 0
                || d.name != NONE
                || d.ctx != NONE
                || !lex_ok
                || d.prev != NONE
            {
                return bad("bad specialization reference");
            }
            let ok = match &d.payload {
                Payload::Spec { template, complete, args } => {
                    kind_of(*template).is_some_and(|t| match &t.payload {
                        Payload::Template { kind, params, .. } => {
                            *kind < constraints::CONCEPT_KIND
                                && (*kind == 1 || !*complete)
                                && spec::spec_args_ok(img, params, args, i, &qref_at)
                        }
                        // WP-1358: of a member function template.
                        Payload::Member { .. } => {
                            mtspec::params(img, *template).is_some_and(|params| {
                                !*complete && spec::spec_args_ok(img, params, args, i, &qref_at)
                            })
                        }
                        _ => false,
                    })
                }
                Payload::Member { spec, pattern } => {
                    kind_of(*spec).is_some_and(|sr| match sr.payload {
                        Payload::Spec { template, complete: true, .. } => {
                            match img.decls[template as usize].payload {
                                Payload::Template { kind: 1, pattern: p, .. } => kind_of(*pattern)
                                    .is_some_and(|m| {
                                        // A member of the definition of a
                                        // template declared before it
                                        // (WP-1307): the same entity.
                                        (m.ctx == p
                                            || chain.get(m.ctx as usize) == chain.get(p as usize)
                                            || classtempl::partial_of(img, m.ctx) == Some(template)
                                            // Its definition's record
                                            // (WP-1358).
                                            || latedef::late_def_of(img, m.ctx)
                                                .and_then(|p| classtempl::partial_of(img, p))
                                                == Some(template))
                                            && m.lexical == NONE
                                            && matches!(
                                                m.payload,
                                                Payload::Function { .. }
                                                    | Payload::Var { .. }
                                                    | Payload::Field { .. }
                                                    // A member typedef (WP-1344).
                                                    | Payload::Typedef { .. }
                                                    // A member template a
                                                    // class's using names
                                                    // (WP-1353), a member
                                                    // function template (WP-1358).
                                                    | Payload::Template { .. }
                                                    // A member class (WP-1369).
                                                    | Payload::Record { .. }
                                            )
                                    }),
                                _ => false,
                            }
                        }
                        _ => false,
                    })
                }
                _ => false,
            };
            if !ok {
                return bad("bad specialization reference");
            }
            continue;
        }
        // A local declaration (a body's variable or label): its context
        // is an earlier function record; it is never looked up by name.
        // A local class or enumeration (WP-1350) is checked as a class
        // at namespace scope, its name a `pnames` entry.
        let local_tag = matches!(d.payload, Payload::Record { .. } | Payload::Enum { .. })
            && kind_of(d.ctx).is_some_and(|c| matches!(c.payload, Payload::Function { .. }));
        if let Some(f) = kind_of(d.ctx)
            .filter(|c| matches!(c.payload, Payload::Function { .. }))
            .filter(|_| !local_tag)
        {
            // A local of a template's pattern is dependent, like it.
            if d.flags & !(body::LOCAL_FLAGS | DEP) != 0
                || ((d.flags & DEP) != (f.flags & DEP)
                    // WP-1369: sema's using-directive has no
                    // `DEPENDENT_CTX` (`Sema::using_directive`), in a
                    // template as elsewhere.
                    && !(f.flags & DEP != 0 && matches!(d.payload, Payload::UsingDir { .. })))
                || d.owner > 3
                || d.access != 0
                || d.lexical != NONE
                // A block-scope function or `extern` declaration may
                // redeclare an earlier one (WP-1293).
                || (d.prev != NONE
                    && !(matches!(d.payload, Payload::Var { .. } | Payload::Function { .. })
                        && kind_of(d.prev).is_some_and(|p| same_kind(&p.payload, &d.payload))))
                || (d.name != NONE && d.name as usize >= img.pnames.len())
            {
                return bad("bad local declaration");
            }
            open_enum = None;
            match &d.payload {
                // A block-scope `static_assert` (WP-1320): its operands are
                // checked with every texpr.
                Payload::Label | Payload::Assert { .. } => {}
                // A block-scope function declaration (WP-1293).
                Payload::Function { .. } => {
                    if !localexterns::local_fn_ok(img, i, &qref_at) {
                        return bad("bad local function");
                    }
                }
                Payload::Var { ty, spec, .. } => {
                    if !qref_at(*ty, i) || var_spec(*spec).is_none() {
                        return bad("bad local variable");
                    }
                }
                Payload::Let { ty, extending, .. } => {
                    let ext = kind_of(*extending);
                    if !qref_at(*ty, i)
                        || !ext.is_some_and(|x| {
                            matches!(x.payload, Payload::Var { .. }) && x.ctx == d.ctx
                        })
                    {
                        return bad("bad lifetime-extended temporary");
                    }
                }
                // A block-scope alias (WP-1320).
                Payload::Typedef { underlying, .. } => {
                    if !qref_at(*underlying, i) {
                        return bad("bad local alias");
                    }
                }
                // WP-1343: a structured binding of an earlier
                // decomposition variable of the block's function.
                Payload::Binding { ty, decomp, holding, .. } => {
                    let var = |x: u32| {
                        kind_of(x).is_some_and(|v| {
                            matches!(v.payload, Payload::Var { .. }) && v.ctx == d.ctx
                        })
                    };
                    if ty.is_some_and(|t| !qref_at(t, i))
                        || d.name == NONE
                        || d.prev != NONE
                        || !var(*decomp)
                        || (*holding != NONE && !var(*holding))
                    {
                        return bad("bad structured binding");
                    }
                }
                // WP-1343: a block-scope using-declaration, its shadows and
                // a using-directive, as at namespace scope (S6).
                Payload::Using { .. }
                | Payload::Shadow { .. }
                | Payload::UsingDir { .. }
                | Payload::NsAlias { .. }
                | Payload::UsingEnum { .. } => {
                    if !body::local_using_ok(img, i, d) || !body::local_shadow_ok(img, i, d) {
                        return bad("bad local using-declaration or using-directive");
                    }
                }
                _ => return bad("bad local declaration"),
            }
            continue;
        }
        // An invented template parameter is implicit (WP-1345).
        let invented = match d.payload {
            Payload::Ttp { .. } => DeclFlags::IMPLICIT.bits(),
            // A closure type, its conversion function and static invoker
            // (WP-1350).
            _ if lambdas::implicit_ok(img, i as u32) => DeclFlags::IMPLICIT.bits(),
            _ => 0,
        };
        if d.flags & !(DECL_FLAGS | DEP | invented) != 0
            || d.owner >> 2 > 2
            || matches!(d.payload, Payload::Label | Payload::Let { .. })
        {
            return bad("bad declaration flags");
        }
        // A member of a class template's pattern (S4b) is claimed by its
        // class, which must be claimed itself.
        // A befriended declaration of a class template's pattern is
        // claimed by the class that declared it, its lexical context
        // (WP-1307).
        // (A class an elaborated `friend struct Q;` introduced there is
        // not dependent, and is nobody's.)
        let befriended = friend::kind_bits(d) != 0
            && d.flags & DEP != 0
            && d.lexical != NONE
            && d.lexical != LEX_TU;
        let owner_class = if befriended { d.lexical } else { d.ctx };
        // A dependent member enumeration claims its enumerators (WP-1310).
        let dep_class = kind_of(owner_class).is_some_and(|c| {
            c.flags & DEP != 0 && matches!(c.payload, Payload::Record { .. } | Payload::Enum { .. })
        });
        if dep_class {
            // A generic lambda's conversion function and static invoker
            // templates (and their patterns), which sema declares outside
            // the template scope, are not dependent themselves in a
            // dependent closure (WP-1350, WP-3410).
            let thunk = d.flags & DeclFlags::IMPLICIT.bits() != 0
                && !lambdas::closure_def(img, i as u32)
                && lambdas::implicit_ok(img, i as u32);
            if (d.flags & DEP == 0 && !thunk) || !claimed[owner_class as usize] {
                return bad("a member of an unclaimed dependent class");
            }
            // A member template's pattern and parameters are its
            // template record's (WP-1292).
            let own_tmpl = pats.get(&(i as u32)).map(|&t| &img.decls[t as usize].payload);
            if own_tmpl.is_some()
                || matches!(
                    d.payload,
                    Payload::Ttp { .. } | Payload::Nttp { .. } | Payload::Tttp(_)
                )
            {
                dependent.push(i);
            } else {
                claimed[i] = true;
            }
            if d.lexical != NONE && !befriended && !matches!(d.payload, Payload::Template { .. }) {
                // An out-of-line member definition claims the parameters
                // of the template-heads enclosing it, just before its own
                // (its template record, after it, claims none).
                let own = match own_tmpl {
                    Some(Payload::Template { params, .. }) => params.len(),
                    _ => 0,
                };
                membertempl::claim_outer_heads(img, &pats, &cowners, i, own, &mut claimed)?;
            }
        } else if (local_tag || lambdas::closure_def(img, i as u32)) && d.flags & DEP != 0 {
            // A closure type or local class of a template's pattern
            // (WP-1350): its function or initializer claims it.
            claimed[i] = true;
        } else if d.flags & DEP != 0 && !friend::names_template(img, d) {
            // Only template parameters and patterns (claimed below); the
            // `Friend` record of a friend template is checked by
            // `validate_friend` (WP-1307).
            dependent.push(i);
        }
        let scope = |x: u32| {
            x == NONE
                || kind_of(x)
                    .is_some_and(|r| matches!(r.payload, Payload::Namespace | Payload::Export))
        };
        let closed = |x: u32| {
            kind_of(x).is_some_and(|r| {
                matches!(&r.payload, Payload::Record { def: Some(df), .. } if df.end as usize <= i)
            })
        };
        let in_class = kind_of(d.ctx).is_some_and(|r| matches!(r.payload, Payload::Record { .. }));
        let top = stack.last().map(|&(r, _)| r as u32);
        let is_enumerator = matches!(d.payload, Payload::Enumerator { .. });
        if is_enumerator {
            if open_enum.is_none() || d.ctx as usize != open_enum.unwrap_or(usize::MAX) {
                return bad("an enumerator outside its enumeration");
            }
        } else {
            open_enum = None;
            // Class members follow their class's definition record and
            // precede its end; an out-of-line member definition names a
            // complete class and a previous declaration; an implicit
            // member names a complete class.
            let ok = match (&d.payload, d.lexical) {
                // A builtin function, at global scope (WP-1278); declared
                // lazily, its record may fall among the members of the
                // class whose member first used it (WP-1310).
                (
                    Payload::Implicit {
                        kind: scope::BUILTIN_KIND | scope::GLOBAL_OP_KIND | scope::ALIGN_VAL_T_KIND,
                    },
                    _,
                ) => d.ctx == NONE && d.lexical == NONE,
                // A builtin template's stub (WP-1344).
                (Payload::Implicit { kind }, _) if builtintempl::is_kind(*kind) => {
                    d.ctx == NONE && d.lexical == NONE
                }
                // A closure type's, written when something in an open
                // class (a static data member's initializer) named it
                // (WP-1350); inside another class when a type named it
                // (WP-1360); one of a complete specialization reference
                // named by a member's record of an open class (WP-1358,
                // `named.rs`).
                // WP-1369: the `va_list` class stub, at global scope.
                (Payload::Implicit { kind: predef::VA_RECORD_KIND }, _) => {
                    predef::va_stub_ok(img, i)
                }
                (Payload::Implicit { .. }, _) => {
                    (closed(d.ctx)
                        || members::complete_spec(img, d.ctx)
                        || predef::is_va_stub(img, d.ctx))
                        && d.lexical == NONE
                }
                // A class template's record follows its pattern's record,
                // inside the pattern's definition (S4b), in the pattern's
                // context (a class too, WP-1292; an out-of-line definition
                // of a member class template, its lexical context too).
                (Payload::Template { kind: 1, pattern, .. }, lex) if top == Some(*pattern) => {
                    match stack.len() {
                        1 if lex == NONE => scope(d.ctx),
                        1 => closed(d.ctx) && d.prev != NONE,
                        n => lex == NONE && stack[n - 2].0 == d.ctx as usize,
                    }
                }
                // A befriended function or class (WP-1292): in its
                // namespace, declared in the open class.
                _ if friend::kind_bits(d) != 0 => friend::friend_context_ok(d, top, scope(d.ctx)),
                // A class an elaborated-type-specifier of a member
                // declaration introduces (WP-1310): in its namespace,
                // declared in the open class.
                (Payload::Record { def: None, .. }, NONE)
                    if top.is_some() && d.prev == NONE && scope(d.ctx) =>
                {
                    true
                }
                // A namespace reopened while the class sema completed
                // from its first declaration is open (WP-1314), lexically
                // in a reopened block of its enclosing namespace too
                // (`namespace a { namespace b {`, WP-1368).
                (Payload::Namespace, lex)
                    if top.is_some()
                        && d.prev != NONE
                        && scope(d.ctx)
                        && (lex == LEX_TU || scope(lex)) =>
                {
                    true
                }
                (_, NONE) if local_tag => top.is_none_or(|t| d.ctx == t),
                // A default member initializer's closure type, written when
                // the initializer is, after its class closed (WP-1350).
                (Payload::Record { .. }, NONE)
                    if top.is_none() && lambdas::closure_def(img, i as u32) && closed(d.ctx) =>
                {
                    true
                }
                (_, NONE) => top.map_or_else(|| scope(d.ctx), |t| d.ctx == t),
                // An out-of-line partial specialization of a member
                // template has no previous declaration (WP-1345), nor
                // has an explicit one (WP-1353).
                _ => {
                    top.is_none()
                        && (scope(d.ctx)
                            || (closed(d.ctx)
                                && (d.prev != NONE
                                    || (d.lexical != NONE
                                        && (classtempl::partial_of(img, i as u32).is_some()
                                            || classtempl::explicit_of(img, i as u32).is_some())))))
                }
            };
            let member_only = matches!(
                d.payload,
                Payload::Field { .. } | Payload::Access | Payload::Assert { .. }
            );
            if !ok || (member_only && !in_class) {
                return bad("bad declaration context");
            }
        }
        // Members carry their access; so do the enumerators of a member
        // enumeration (which share its access).
        let member_enum = is_enumerator && kind_of(d.ctx).is_some_and(|e| e.access != 0);
        if d.access > 3 || (!in_class && !member_enum && d.access != 0) {
            return bad("bad member access");
        }
        if d.lexical != NONE
            && d.lexical != LEX_TU
            && !scope(d.lexical)
            && friend::kind_bits(d) == 0
        {
            return bad("bad lexical context");
        }
        if d.prev != NONE && !kind_of(d.prev).is_some_and(|p| same_kind(&p.payload, &d.payload)) {
            return bad("bad previous declaration");
        }
        // WP-2025: a shadow's using-declaration is an earlier one of its
        // context.
        if let Payload::Shadow { using, .. } = d.payload
            && using != NONE
            && !kind_of(using).is_some_and(|u| {
                u.ctx == d.ctx
                    && matches!(u.payload, Payload::Using { .. } | Payload::UsingEnum { .. })
            })
        {
            return bad("bad shadow's using-declaration");
        }
        // WP-3145: a hidden shadow's hider is another member of its class,
        // before or after it.
        if let Payload::Shadow { hidden, .. } = d.payload
            && hidden != NONE
            && (d.ctx == NONE
                || hidden as usize == i
                || img.decls.get(hidden as usize).is_none_or(|h| h.ctx != d.ctx))
        {
            return bad("bad hidden shadow's member");
        }
        // WP-3401: the shadow a shadow's lookup found is another shadow
        // record, before or after it.
        if let Payload::Shadow { named, .. } = d.payload
            && named != NONE
            && (named as usize == i
                || !img
                    .decls
                    .get(named as usize)
                    .is_some_and(|n| matches!(n.payload, Payload::Shadow { .. })))
        {
            return bad("bad shadow's named shadow");
        }
        let ident = |n: u32| (n as usize) < img.names.len();
        let name_ok = match &d.payload {
            Payload::Export
            | Payload::Access
            | Payload::Assert { .. }
            | Payload::Implicit { .. }
            | Payload::UsingDir { .. }
            | Payload::Asm { .. }
            | Payload::Friend { .. } => d.name == NONE,
            // The target's, the enumeration's or the pattern's name
            // (checked below); a using-declarator may name an operator.
            // ... and, checked with the payload, WP-1345's.
            Payload::Shadow { .. }
            | Payload::UsingEnum { .. }
            | Payload::Template { .. }
            | Payload::DepUsing { .. }
            | Payload::AnonObj { .. }
            | Payload::Indirect { .. } => true,
            Payload::Using { .. } => match d.name {
                n if n >= N_OP => {
                    n < N_CTOR
                        && u8::try_from(n - N_OP)
                            .ok()
                            .and_then(OverloadedOperator::from_u8)
                            .is_some()
                }
                n => ident(n),
            },
            // Template parameters name `pnames`, like function parameters.
            Payload::Ttp { .. } | Payload::Nttp { .. } | Payload::Tttp(_) => {
                d.name == NONE || (d.name as usize) < img.pnames.len()
            }
            // An unnamed namespace has no name.
            Payload::Field { .. } | Payload::Namespace => d.name == NONE || ident(d.name),
            // An unnamed class or enumeration: one a typedef names
            // (WP-1278) or none ([dcl.enum]/2, [class.pre]/1; WP-1284).
            Payload::Record { .. } | Payload::Enum { .. } if d.name == NONE => true,
            _ if local_tag => (d.name as usize) < img.pnames.len(),
            Payload::Function { kind, .. } => match d.name {
                N_CTOR => *kind == 2,
                N_DTOR => *kind == 3,
                N_CONV => *kind == 4,
                N_GUIDE => *kind == FN_GUIDE,
                n if (N_LIT..N_OP).contains(&n) => *kind == 0 && ident(n - N_LIT),
                n if (N_OP..N_CTOR).contains(&n) => {
                    *kind < 2
                        && u8::try_from(n - N_OP)
                            .ok()
                            .and_then(OverloadedOperator::from_u8)
                            .is_some()
                }
                n => *kind < 2 && ident(n),
            },
            _ => ident(d.name),
        };
        if !name_ok {
            return bad("bad declaration name");
        }
        let refs_at = selfbase::bases_at(img, i, &d.payload);
        if decl_refs(d).into_iter().any(|q| !qref_at(q, refs_at)) {
            return bad("bad type reference");
        }
        match &d.payload {
            Payload::Function { kind, ty, spec, params, inits, overrides, .. } => {
                if *kind as usize >= FN_KINDS.len() || matches!(*kind, 0 | FN_GUIDE) == in_class {
                    return bad("bad function kind");
                }
                // A first declaration's overridden functions: other
                // member functions (records anywhere in the image).
                let overrider = |x: u32| {
                    x as usize != i
                        && img.decls.get(x as usize).is_some_and(|o| match o.payload {
                            Payload::Function { kind: 1 | 3 | 4, .. } => o.prev == NONE,
                            // An implicit assignment operator or destructor.
                            Payload::Implicit { kind } => (3..=5).contains(&kind),
                            _ => false,
                        })
                };
                if (!overrides.is_empty() && (d.prev != NONE || !matches!(*kind, 1 | 3 | 4)))
                    || !overrides.iter().all(|&x| overrider(x))
                {
                    return bad("bad overridden functions");
                }
                if !inits.is_empty() && *kind != 2 {
                    return bad("ctor-initializers of a function that is not a constructor");
                }
                let nbases = kind_of(d.ctx).map_or(0, |r| match &r.payload {
                    Payload::Record { def: Some(df), .. } => df.bases.len(),
                    _ => 0,
                });
                for x in inits {
                    let ok = match x.kind {
                        0 => (x.target as usize) < nbases,
                        // The field may follow the constructor in its
                        // class: inits are applied after every record.
                        2 => img.decls.get(x.target as usize).is_some_and(|f| {
                            matches!(f.payload, Payload::Field { .. })
                                && (f.ctx == d.ctx || anon::anon_within(img, f.ctx, d.ctx))
                        }),
                        // An injected member (WP-1345).
                        3 => img.decls.get(x.target as usize).is_some_and(|f| {
                            matches!(f.payload, Payload::Indirect { .. }) && f.ctx == d.ctx
                        }),
                        4 => x.target == 0,
                        // A virtual base (its type checked with the
                        // record's type references).
                        1 => base_class(img, QRef { ty: x.target, quals: 0 }, &|_| true).is_some(),
                        _ => false,
                    };
                    if !ok {
                        return bad("bad ctor-initializer");
                    }
                }
                let proto = (ty.ty > BUILTINS)
                    .then(|| img.types.get((ty.ty - BUILTINS - 1) as usize))
                    .flatten();
                let Some(TyRec::Func { params: pt, .. }) = proto else {
                    return bad("a function without a function type");
                };
                if ty.quals != 0 || pt.len() != params.len() || params.len() > usize::from(u16::MAX)
                {
                    return bad("bad function type");
                }
                if fn_spec(*spec).is_none() {
                    return bad("bad function specifiers");
                }
                let pack = if d.flags & DEP != 0 { ParamData::PACK } else { 0 };
                let this = fn_spec(*spec).is_some_and(FnSpec::has_explicit_object);
                for (k, p) in params.iter().enumerate() {
                    // The explicit object parameter is the first (WP-1345).
                    let eo = if this && k == 0 { ParamData::EXPLICIT_OBJECT } else { 0 };
                    if (p.name != NONE && p.name as usize >= img.pnames.len())
                        || p.flags & !(DECL_FLAGS | (d.flags & DEP)) != 0
                        || p.pflags & !(ParamData::SCOPE_DEPTH_MASK | pack | eo) != 0
                        || (this && k == 0 && p.pflags & ParamData::EXPLICIT_OBJECT == 0)
                    {
                        return bad("bad parameter");
                    }
                }
            }
            Payload::Var { spec, local_index, .. } => {
                if var_spec(*spec).is_none() {
                    return bad("bad variable specifiers");
                }
                if *local_index != NONE {
                    return bad("bad variable local index");
                }
                specinit::validate_init_section(img, i, &d.payload, &qref_at)?;
            }
            Payload::Enum { scoped, def, .. } => {
                if u32::from(*scoped) & !(EnumData::SCOPED | EnumData::SCOPED_STRUCT) != 0 {
                    return bad("bad enumeration flags");
                }
                if def.is_some() {
                    open_enum = Some(i);
                }
            }
            Payload::Enumerator { ty, value, init } => {
                if ty.quals != 0 {
                    return bad("bad enumerator type");
                }
                // Dependent: no value, in a dependent record's scope.
                if value.is_some() && *init != NONE || value.is_none() && d.flags & DEP == 0 {
                    return bad("bad dependent enumerator");
                }
            }
            Payload::Record { tag, def } => {
                if *tag > TagKind::Union as u8 {
                    return bad("bad class tag");
                }
                if let Some(df) = def {
                    let parent_end = stack.last().map_or(nd, |&(_, e)| e);
                    let end = df.end as usize;
                    let anon_bit = if d.name == NONE { anon::ANON_BIT } else { 0 };
                    // A pattern's dependent inheriting declarator (WP-1345).
                    let inh = if d.flags & DEP != 0 {
                        DefinitionBits::HAS_INHERITED_CTOR.bits()
                    } else {
                        0
                    };
                    if end <= i
                        || end > parent_end
                        || df.bits
                            & !(DEF_BITS
                                | selfbase::BASES_AFTER
                                | selfbase::BASES_SELF
                                | anon_bit
                                | inh
                                | lambdas::CLOSURE_BITS)
                            != 0
                        || !selfbase::bases_after_ok(img, i, df)
                    {
                        return bad("bad class definition");
                    }
                    // The key function: a member function declared in the
                    // class (not an out-of-line definition).
                    if df.key != NONE
                        && (!(i + 1..end).contains(&(df.key as usize))
                            || img.decls.get(df.key as usize).is_none_or(|k| {
                                !matches!(k.payload, Payload::Function { kind: 1 | 3 | 4, .. })
                                    || k.ctx as usize != i
                                    || k.lexical != NONE
                            }))
                    {
                        return bad("bad key function");
                    }
                    if def_end[chain[i]] != usize::MAX {
                        return bad("a class defined twice");
                    }
                    def_end[chain[i]] = end;
                    friend::validate_friend_list(img, df.end, &df.friends)?;
                    let complete = |x: u32| chain.get(x as usize).is_some_and(|&c| def_end[c] <= i);
                    for b in &df.bases {
                        // A pack expansion's pattern is dependent.
                        let ok = (!b.pack && base_class(img, b.ty, &complete).is_some())
                            || (d.flags & DEP != 0 && dependent_base(img, b.ty));
                        if b.access > 3 || !ok {
                            return bad("bad base class");
                        }
                    }
                    stack.push((i, end));
                }
            }
            Payload::Field { flags, .. } => {
                if flags & !FIELD_FLAGS != 0 {
                    return bad("bad field flags");
                }
            }
            Payload::Implicit { kind: scope::BUILTIN_KIND | scope::GLOBAL_OP_KIND } => {
                if d.prev != NONE {
                    return bad("bad builtin function record");
                }
            }
            Payload::Implicit { kind: scope::ALIGN_VAL_T_KIND } => {
                if d.prev != NONE || d.name != NONE || !scope::align_val_t_stub_ok(img, i) {
                    return bad("bad implicit std::align_val_t record");
                }
            }
            Payload::Implicit { kind: predef::VA_RECORD_KIND } => {
                if !predef::va_stub_ok(img, i) || d.flags != 0 || d.owner != 0 {
                    return bad("bad va_list class record");
                }
            }
            Payload::Implicit { kind } if builtintempl::is_kind(*kind) => {
                if d.prev != NONE || d.flags != 0 || d.owner != 0 {
                    return bad("bad builtin template record");
                }
            }
            Payload::Implicit { kind } => {
                if *kind > 5 || d.prev != NONE || !implicit.insert((d.ctx, *kind)) {
                    return bad("bad implicit member");
                }
            }
            Payload::Ttp { .. } | Payload::Nttp { .. } | Payload::Tttp(_) => {
                // A member template's are in its class (WP-1292).
                if d.flags & DEP == 0
                    || !(scope(d.ctx) || in_class)
                    || d.lexical != NONE
                    || d.prev != NONE
                {
                    return bad("bad template parameter");
                }
                templ::validate_nttp_section(img, i, &d.payload, &qref_at)?;
                if let Payload::Tttp(t) = &d.payload {
                    tttp::validate_tttp(img, i, t, &mut claimed)?;
                }
            }
            Payload::Template { kind, pattern, depth, params, .. } => {
                // S4: a function template, its pattern the function just
                // declared; S4b: a class template, its pattern the class
                // record just before it; WP-1279: alias and variable
                // templates. WP-1292: in a class too (a member template,
                // dependent inside a class template), its depth the
                // template-heads enclosing it; a redeclaration (an
                // out-of-line definition) names the template it
                // redeclares, its pattern that template's pattern.
                let p = *pattern as usize;
                // WP-1284: a concept, at namespace scope, has no pattern.
                let concept = *kind == constraints::CONCEPT_KIND;
                let lvl = membertempl::level(img, &pats, &cowners, friend::head_ctx(d));
                let prev_pat = match kind_of(d.prev).map(|x| &x.payload) {
                    _ if d.prev == NONE => Some(NONE),
                    Some(Payload::Template { kind: k, pattern: pp, .. }) if k == kind => Some(*pp),
                    _ => None,
                };
                let ok = if concept {
                    *depth == 0
                        && d.flags & DEP == 0
                        && scope(d.ctx)
                        && d.lexical == NONE
                        && d.prev == NONE
                        && *pattern == NONE
                        && ident(d.name)
                } else {
                    *kind <= 3
                        && lvl == Some(usize::from(*depth))
                        && ((d.flags & DEP != 0) == (*depth > 0)
                            // A generic lambda's conversion function or
                            // invoker template in a template (WP-3410).
                            || (d.flags & DEP == 0
                                && d.flags & DeclFlags::IMPLICIT.bits() != 0
                                && lambdas::implicit_ok(img, i as u32)))
                        && (scope(d.ctx) || in_class)
                        && prev_pat.is_some()
                        && (*kind == 0 || p + 1 == i)
                        && kind_of(*pattern).is_some_and(|r| {
                            matches!(
                                (*kind, &r.payload),
                                (0, Payload::Function { kind: 0 | 1 | 2 | 4 | FN_GUIDE, .. })
                                    | (1, Payload::Record { .. })
                                    | (2, Payload::Typedef { alias: true, .. })
                                    | (3, Payload::Var { .. })
                            ) && (r.flags & DEP != 0
                                // A generic lambda's conversion function
                                // or invoker template's pattern, which
                                // sema declares outside the template
                                // scope (WP-1350).
                                || (r.flags & DeclFlags::IMPLICIT.bits() != 0
                                    && lambdas::implicit_ok(img, *pattern)))
                                && r.name == d.name
                                && r.ctx == d.ctx
                                && r.owner == d.owner
                                && r.lexical == d.lexical
                                && Some(r.prev) == prev_pat
                        })
                        && !claimed[p]
                };
                if !ok || params.len() > usize::from(u16::MAX) {
                    return bad("bad template");
                }
                if !concept {
                    claimed[p] = true;
                }
                let pscope = membertempl::param_scope(d.lexical, d.ctx);
                // A generic lambda's conversion function and invoker
                // templates share its call operator's template-head
                // (WP-1350).
                let thunk = !concept
                    && img.decls[p].flags & DeclFlags::IMPLICIT.bits() != 0
                    && lambdas::implicit_ok(img, *pattern);
                for (k, &x) in params.iter().enumerate() {
                    let ok = kind_of(x).is_some_and(|r| {
                        r.ctx == pscope
                            && match &r.payload {
                                Payload::Ttp { depth: pd, index, .. }
                                | Payload::Nttp { depth: pd, index, .. } => {
                                    pd == depth && usize::from(*index) == k
                                }
                                Payload::Tttp(t) => t.depth == *depth && usize::from(t.index) == k,
                                _ => false,
                            }
                    });
                    if !ok || (claimed[x as usize] && !thunk) {
                        return bad("bad template parameter list");
                    }
                    claimed[x as usize] = true;
                }
            }
            // S6: the using family, at namespace scope only.
            // WP-1353: a non-dependent class-scope using-declaration and
            // its shadows.
            Payload::Using { .. } | Payload::Shadow { .. }
                if in_class
                    && kind_of(d.ctx)
                        .is_some_and(|c| classusing::class_using_rec_ok(img, c, d, i)) => {}
            Payload::Using { steps } => {
                if in_class || !steps_ok(img, steps, i) {
                    return bad("bad using-declaration");
                }
            }
            Payload::Shadow { target, .. } => {
                let ok = kind_of(*target).is_some_and(|t| {
                    t.flags & DEP == 0
                        && t.name == d.name
                        && matches!(
                            t.payload,
                            Payload::Function { kind: 0, .. }
                                | Payload::Var { .. }
                                | Payload::Enum { .. }
                                | Payload::Enumerator { .. }
                                | Payload::Typedef { .. }
                                | Payload::Record { .. }
                                | Payload::Template { .. }
                                | Payload::Shadow { .. }
                        )
                });
                // An enumerator a class's using-enum-declaration
                // introduces (WP-1345).
                let class_enum = in_class
                    && d.flags & DEP == 0
                    && kind_of(*target)
                        .is_some_and(|t| matches!(t.payload, Payload::Enumerator { .. }));
                if (in_class && !class_enum) || !ok {
                    return bad("bad using-shadow");
                }
            }
            Payload::UsingDir { ns } => {
                let ok = kind_of(*ns)
                    .is_some_and(|n| matches!(n.payload, Payload::Namespace) && n.prev == NONE);
                if in_class || !ok {
                    return bad("bad using-directive");
                }
            }
            Payload::NsAlias { target } => {
                let ok = kind_of(*target).is_some_and(|t| {
                    matches!(t.payload, Payload::Namespace | Payload::NsAlias { .. })
                });
                if in_class || !ok {
                    return bad("bad namespace alias");
                }
            }
            Payload::UsingEnum { e } => {
                let ok = kind_of(*e).is_some_and(|t| {
                    t.name == d.name && matches!(t.payload, Payload::Enum { def: Some(_), .. })
                });
                if (in_class && d.flags & DEP != 0) || !ok {
                    return bad("bad using-enum-declaration");
                }
            }
            Payload::Friend { .. } => {
                friend::validate_friend(img, i, d, &pats, &cowners, &mut claimed)?;
            }
            Payload::DepUsing { .. } => {
                if d.prev != NONE || !depusing::dep_using_ok(img, d) {
                    return bad("bad dependent using-declaration");
                }
            }
            // At namespace scope only (WP-1345).
            Payload::Asm { .. } => {
                if in_class || d.prev != NONE || d.flags & DEP != 0 {
                    return bad("bad file-scope asm declaration");
                }
            }
            Payload::AnonObj { .. } | Payload::Indirect { .. } => {
                if d.prev != NONE || d.lexical != NONE || !anon::anon_ok(img, i, d) {
                    return bad("bad anonymous union member");
                }
            }
            // Only a block's (WP-1343).
            Payload::Binding { .. } => return bad("a structured binding outside a block"),
            Payload::Namespace
            | Payload::Export
            | Payload::Typedef { .. }
            | Payload::Access
            | Payload::Label
            | Payload::Let { .. }
            | Payload::Spec { .. }
            | Payload::Member { .. } => {}
            // In a dependent class only (WP-1307).
            Payload::Assert { .. } => {
                if d.flags & DEP == 0 || kind_of(d.ctx).is_none_or(|c| c.flags & DEP == 0) {
                    return bad("bad static assertion");
                }
            }
        }
    }
    if dependent.iter().any(|&i| !claimed[i]) {
        return bad("a dependent declaration outside a template");
    }
    // The lookup table: exactly the named listed records, sorted.
    let named = img
        .decls
        .iter()
        .enumerate()
        .filter(|(i, d)| d.name != NONE && !unlisted(img, *i, d))
        .count();
    if lookup.len() != named || lookup.windows(2).any(|w| w[0] >= w[1]) {
        return bad("bad lookup table");
    }
    for &(c, n, d) in lookup {
        if !img.decls.get(d as usize).is_some_and(|r| r.ctx == c && r.name == n) {
            return bad("bad lookup table");
        }
    }
    let _ = nd;
    attrs::validate_attrs(img)?;
    scope::validate_scopes(img)?;
    constraints::validate_constraints(img)?;
    requires::validate_requires(img, &|q| qref_ok(q, nt))?;
    written::validate_written(img, &|q| qref_ok(q, nt))?;
    written::validate_nested(img, &|q| qref_ok(q, nt))?;
    exprs::validate_late_nx(img)?;
    fpstate::validate_fp_inits(img)?;
    written::validate_written_decls(img, &|q| qref_ok(q, nt))?;
    written::validate_conv_written(img, &|q| qref_ok(q, nt))?;
    written::validate_decl_qualifiers(img, &|q| qref_ok(q, nt))?;
    written::validate_explicit_inst_qualifiers(img, &|q| qref_ok(q, nt))?;
    written::validate_spec_written_args(img, &|q| qref_ok(q, nt))?;
    written::validate_explicit_inst_types(img, &|q| qref_ok(q, nt))?;
    body::validate_bodies(img, &|q| qref_ok(q, nt))
}

// ---------------------------------------------------------------------------
// The writer
// ---------------------------------------------------------------------------

type W<T> = Result<T, &'static str>;

/// The header fields every record shares (see [`DeclRec`]).
struct Head {
    flags: u8,
    access: u8,
    name: u32,
    ctx: u32,
    lexical: u32,
    loc: u32,
    prev: u32,
}

struct Writer<'s, 'a, 'b> {
    s: &'s Sema<'a, 'b>,
    main: FileId,
    /// S7: the file table and location records made so far.
    lt: std::cell::RefCell<LocTable>,
    recs: FxHashMap<DeclId, u32>,
    names: FxHashMap<String, u32>,
    pnames: FxHashMap<String, u32>,
    tmemo: FxHashMap<TypeId, u32>,
    img: Image,
    bs: BodyState,
    /// Function records and the functions they override, class records
    /// and their key functions: resolved once every record is written
    /// (the targets may follow, implicit members last; WP-1120).
    overrides: Vec<(u32, Vec<DeclId>)>,
    keys: Vec<(u32, DeclId)>,
    /// S6: per lookup context, name and entity, the latest shadow or
    /// namespace alias record (what a redeclaration replaces in lookup).
    usings: FxHashMap<(DeclId, DeclName, DeclId), u32>,
    /// `-fkiln-bmi-image-census`: record every refusal and go on.
    census: Option<Census>,
    /// WP-1320: the implicit instantiations by point of instantiation
    /// ([`classtempl`]).
    poi: std::cell::OnceCell<FxHashMap<Loc, Vec<DeclId>>>,
    /// WP-1345: the explicit specializations named before their
    /// definitions, recorded at their first members ([`members`]).
    deferred: FxHashSet<DeclId>,
    /// WP-1345: the complete specialization references, whose used
    /// implicit members are recorded after the declarations.
    complete_specs: Vec<(DeclId, u32)>,
    /// WP-1344: the class template whose pattern's bases are being
    /// written, and the record it will have ([`selfbase`]).
    fwd_tmpl: Option<(DeclId, u32)>,
    /// WP-1360: the function template pattern whose deduced type, set
    /// from a later redeclaration, is being written ([`outside`]).
    redecl_ttps: Option<DeclId>,
    /// WP-1352: explicit specializations defined after other
    /// declarations ([`latedef`]).
    late: latedef::LateDefs,
    /// WP-4702: function-prototype `ParmVar`s carried in `refs.proto_params`
    /// (`DeclId` -> index in `RefsRec::proto_params`).
    proto_params: FxHashMap<DeclId, u32>,
    /// The declarations `refs` could not emit on demand for a substitution
    /// key or a per-specialization row (`Writer::ref_key_word`), so a
    /// refused specialization or member is not tried again.
    key_word_fails: FxHashSet<DeclId>,
    /// WP-5041: the static data members of carried class template
    /// patterns whose initializers go to the bodies, with their records
    /// ([`specinit`]).
    pending_static_inits: Vec<(DeclId, u32)>,
    /// WP-5197: first `Image::texprs` section encoded for each `ExprId` /
    /// canonical `ProfileId`, so `alias_converted` reuses already-encoded
    /// expression sections instead of duplicating expressions on import.
    texpr_memo: FxHashMap<kiln_ast::ids::ExprId, u32>,
    profile_texprs: FxHashMap<kiln_ast::ids::ProfileId, u32>,
}

/// A reserved identifier ([lex.name]/3): `__x` or `_X`.
/// The names of `img`'s declarations at global namespace scope, which
/// the importer's preprocessor checks before it uses the image
/// (spec/modules.md §11.11 "Part 2a", "ODR merging"): those whose
/// context is the translation unit, seen through export blocks, unnamed
/// namespaces and unscoped enumerations (whose names are visible in the
/// enclosing scope). Any other declaration sits in a class, a named
/// namespace, a function or a template parameter list of the image, so
/// an importer's declaration can meet it only through a gated name.
fn gated_names(img: &Image) -> Vec<u32> {
    let mut on = vec![false; img.names.len()];
    for r in &img.decls {
        if (r.name as usize) >= on.len()
            || body::is_local(img, r)
            || matches!(r.payload, Payload::Ttp { .. } | Payload::Nttp { .. } | Payload::Tttp(_))
        {
            continue;
        }
        let mut ctx = r.ctx;
        let mut steps = 0;
        let top = loop {
            if ctx == NONE {
                break true;
            }
            let Some(c) = img.decls.get(ctx as usize).filter(|_| steps < img.decls.len()) else {
                break false;
            };
            let transparent = match &c.payload {
                Payload::Export => true,
                Payload::Namespace => c.name == NONE,
                Payload::Enum { scoped, .. } => *scoped == 0,
                _ => false,
            };
            if !transparent {
                break false;
            }
            ctx = c.ctx;
            steps += 1;
        };
        if top {
            on[r.name as usize] = true;
        }
    }
    (0u32..).zip(on).filter_map(|(i, on)| on.then_some(i)).collect()
}

fn reserved(s: &str) -> bool {
    let b = s.as_bytes();
    b.first() == Some(&b'_') && b.get(1).is_some_and(|&c| c == b'_' || c.is_ascii_uppercase())
}

impl Writer<'_, '_, '_> {
    /// The image location of `l` (S7: [`locs`]).
    fn loc(&self, l: Loc) -> W<u32> {
        self.lt.borrow_mut().loc(self.s.diags.sm(), l)
    }

    /// The image file-table index of `f` (S7: [`locs`]).
    fn file_ix(&self, f: FileId) -> W<u32> {
        self.lt.borrow_mut().file_index(self.s.diags.sm(), f)
    }

    fn name_ix(map: &mut FxHashMap<String, u32>, list: &mut Vec<String>, s: &str) -> u32 {
        if let Some(&i) = map.get(s) {
            return i;
        }
        let i = list.len() as u32;
        list.push(s.to_owned());
        map.insert(s.to_owned(), i);
        i
    }

    fn ident(&self, n: DeclName) -> Option<String> {
        n.as_ident().map(|sym| self.s.ast.symbols().as_str(sym).to_owned())
    }

    fn qref(&mut self, q: QualType) -> W<QRef> {
        // A substituted pack index's sugar (WP-3582) is not carried: the
        // importer sees the selected element, as before.
        if let TypeView::PackIndexing { selected: Some(s), .. } = self.s.ast.types.view(q.ty()) {
            return self.qref(QualType::new(s.ty(), s.quals_bits() | q.quals_bits()));
        }
        let ty = self.ty(q.ty())?;
        let quals = q.quals_bits();
        if quals != 0
            && ty > BUILTINS
            && matches!(
                self.img.types[(ty - BUILTINS - 1) as usize],
                TyRec::LRef(_)
                    | TyRec::RRef(_)
                    | TyRec::CArray(..)
                    | TyRec::IArray(_)
                    | TyRec::Func { .. }
            )
        {
            return Err("a qualified array, reference or function type");
        }
        Ok(QRef { ty, quals })
    }

    /// Whether `t` names typedef `d` with an underlying type other than
    /// `d`'s own (WP-1350: a member typedef named in a member alias
    /// template, its underlying type substituted again).
    fn resugared(&self, d: DeclId, t: TypeId) -> bool {
        let types = &self.s.ast.types;
        self.s.ast.decls.get(d).ty().is_some_and(|q| {
            q.ty() != t
                && q.quals_bits() == 0
                && matches!(types.view(q.ty()), TypeView::Typedef { decl, .. } if decl == d)
        })
    }

    /// The record of `d` naming type `t` (its own type, unqualified).
    pub(super) fn type_decl(&self, d: DeclId, t: TypeId) -> W<u32> {
        let Some(r) = self.recs.get(&d).copied().or_else(|| self.redecl_ttp(d)) else {
            return Err(self.outside_type_why(d));
        };
        match self.s.ast.decls.get(d).ty() {
            Some(q) if q.ty() == t && q.quals_bits() == 0 => Ok(r),
            _ => Err("a type the image does not carry"),
        }
    }

    /// A type's qualifier, outermost step first.
    fn nns_steps(&mut self, n: NnsId) -> W<Vec<NnsRec>> {
        let mut chain = Vec::new();
        let mut cur = Some(n);
        while let Some(id) = cur {
            if chain.len() > 1024 {
                return Err("a malformed qualifier");
            }
            let v = self.s.ast.types.nns_view(id);
            cur = match v {
                Nns::Global => None,
                Nns::Namespace { prefix, .. }
                | Nns::Type { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Identifier { prefix, .. } => prefix,
                Nns::Splice(_) => return Err("a qualifier naming a splice"),
            };
            chain.push(v);
        }
        let mut steps = Vec::with_capacity(chain.len());
        for v in chain.into_iter().rev() {
            steps.push(match v {
                Nns::Global => NnsRec::Global,
                Nns::Namespace { ns, .. } => match self.recs.get(&ns) {
                    Some(&r)
                        if matches!(self.img.decls[r as usize].payload, Payload::Namespace) =>
                    {
                        NnsRec::Ns(r)
                    }
                    _ => return Err("a qualifier naming a namespace outside the image"),
                },
                Nns::Type { ty, template_kw, .. } => NnsRec::Ty(self.qref(ty)?, template_kw),
                // S6: the importer resolves the alias again.
                Nns::NamespaceAlias { alias, ns, .. } => match self.recs.get(&alias) {
                    Some(&r)
                        if matches!(
                            self.img.decls[r as usize].payload,
                            Payload::NsAlias { .. }
                        ) && self.s.ast.resolve_alias(alias) == ns =>
                    {
                        NnsRec::Alias(r)
                    }
                    _ => return Err("a qualifier naming a namespace alias outside the image"),
                },
                Nns::Identifier { name, .. } => NnsRec::Ident(self.sym_ix(name)),
                Nns::Splice(_) => return Err("a malformed qualifier"),
            });
        }
        Ok(steps)
    }

    #[allow(clippy::too_many_lines)] // one arm per type form
    fn ty(&mut self, t: TypeId) -> W<u32> {
        if let Some(&i) = self.tmemo.get(&t) {
            return Ok(i);
        }
        if let Some(r) = self.uncarried_subst(t) {
            return self.ty(r);
        }
        // See [`Self::qref`] (WP-3582); a qualified element goes there.
        if let TypeView::PackIndexing { selected: Some(s), .. } = self.s.ast.types.view(t)
            && s.quals_bits() == 0
        {
            return self.ty(s.ty());
        }
        if let Some(rec) = self.template_ty(t)? {
            let i = BUILTINS + 1 + self.img.types.len() as u32;
            self.img.types.push(rec);
            self.tmemo.insert(t, i);
            return Ok(i);
        }
        let types = &self.s.ast.types;
        // A written default calling convention's sugar (WP-1858) is not
        // carried: the importer sees the function type.
        if let TypeView::Attributed {
            kind: kiln_ast::types::TypeAttrKind::CallingConv,
            equivalent,
            ..
        } = types.view(t)
        {
            let i = self.ty(equivalent.ty())?;
            self.tmemo.insert(t, i);
            return Ok(i);
        }
        let rec = match types.view(t) {
            TypeView::Builtin(b) => {
                let i = b as u32;
                if i == 0 || i > BUILTINS || b.type_id() != t {
                    return Err("a builtin type the image does not carry");
                }
                return Ok(i);
            }
            TypeView::Pointer(q) => TyRec::Pointer(self.qref(q)?),
            TypeView::LValueRef(q) => TyRec::LRef(self.qref(q)?),
            TypeView::RValueRef(q) => TyRec::RRef(self.qref(q)?),
            // A kept bound (WP-2720) and a bound kept as written
            // (spec/types.md §7.2 "Written bounds", WP-3015, WP-3102) are
            // expression types ([`exprs`]); a bound not written is the
            // value.
            TypeView::ConstantArray(a) if a.size_expr.is_none() => {
                TyRec::CArray(self.qref(a.elem)?, a.size)
            }
            TypeView::IncompleteArray(q) => TyRec::IArray(self.qref(q)?),
            TypeView::Complex(q) => TyRec::Complex(self.qref(q)?),
            TypeView::CanonTemplateTypeParm { depth, index, pack } => {
                TyRec::CanonTtp(depth, index, pack)
            }
            TypeView::Paren(q) => TyRec::Paren(self.qref(q)?),
            TypeView::Elaborated { keyword, nns: None, named } => {
                TyRec::Elab(keyword as u8, self.qref(named)?)
            }
            TypeView::Elaborated { keyword, nns: Some(n), named } => {
                let steps = self.nns_steps(n)?;
                TyRec::ElabQ(keyword as u8, steps, self.qref(named)?)
            }
            // WP-1300: `noexcept(e)` of any other operand ([`exprs`]).
            TypeView::Function(p)
                if matches!(types.exc_spec(&p), ExcSpec::NoexceptExpr { expr, value }
                    if noexcept_literal(&self.s.ast, expr, value).is_err()) =>
            {
                self.noexcept_fn_ty(p)?
            }
            TypeView::Function(p) => {
                let exc = match types.exc_spec(&p) {
                    ExcSpec::None => 0,
                    ExcSpec::BasicNoexcept => 1,
                    ExcSpec::DynamicNone => 2,
                    ExcSpec::Nothrow => 3,
                    ExcSpec::NothrowAttr => 4,
                    ExcSpec::NoexceptExpr { expr, value } => {
                        noexcept_literal(&self.s.ast, expr, value)?
                    }
                    _ => return Err("an exception specification the image does not carry"),
                };
                let ps: Vec<QualType> = types.params(&p).to_vec();
                let info = p.info().bits();
                let abis = param_abis_of(types, p.info(), ps.len());
                let ret = self.qref(p.ret())?;
                let params = ps.into_iter().map(|q| self.qref(q)).collect::<W<Vec<_>>>()?;
                TyRec::Func { ret, params, info, exc, nx: NONE, abis }
            }
            TypeView::Enum(d) => {
                if let Some(r) = self.align_val_t_stub(d) {
                    TyRec::Enum(r)
                } else {
                    // WP-1350: a local enumeration, written on use.
                    self.lazy_type(d)?;
                    TyRec::Enum(self.type_decl(d, t)?)
                }
            }
            TypeView::Record(d) => {
                let d = self.s.ast.first(d);
                // WP-1369: the class `__builtin_va_list` names (`predef.rs`).
                if self.is_va_record(d) && self.s.ast.decls.get(d).ty().is_some_and(|q| q.ty() == t)
                {
                    TyRec::Sugar(predef::SUGAR_VA_RECORD)
                } else {
                    // WP-1350: a closure type or local class, written on use.
                    self.lazy_type(d)?;
                    TyRec::Record(self.record_type_decl(d, t)?)
                }
            }
            TypeView::TemplateTypeParm(d) => TyRec::Ttp(self.type_decl(d, t)?),
            TypeView::PackExpansion { pattern, num_expansions: None } => {
                TyRec::Pack(self.qref(pattern)?)
            }
            TypeView::Auto { keyword, deduced, concept: None, args: None, pack: false }
                if keyword != AutoKeyword::GnuAutoType
                    && deduced.is_none_or(|q| q == QualType::DEPENDENT) =>
            {
                TyRec::Auto(keyword as u8 | u8::from(deduced.is_some()) << 1)
            }
            TypeView::Auto { keyword, deduced, concept, args, pack }
                if keyword != AutoKeyword::GnuAutoType =>
            {
                let deduced = match deduced {
                    None => None,
                    Some(q) if q == QualType::DEPENDENT => Some(DEDUCED_DEP),
                    Some(q) => Some(self.qref(q)?),
                };
                let concept = match concept {
                    None => NONE,
                    Some(c) => *self
                        .recs
                        .get(&self.s.ast.first(c))
                        .ok_or("a placeholder constrained by a concept outside the image")?,
                };
                let args = match args {
                    Some(l) => self.written_arg_recs(l)?,
                    None => Vec::new(),
                };
                TyRec::Placeholder {
                    k: keyword as u8 | u8::from(pack) << 1,
                    deduced,
                    concept,
                    args,
                }
            }
            TypeView::Atomic(v) => TyRec::Atomic(self.qref(v)?),
            TypeView::Typedef { .. }
                if self.s.image_sugar().iter().any(|q| q.is_some_and(|q| q.ty() == t)) =>
            {
                let sugar = self.s.image_sugar();
                let k = sugar.iter().position(|q| q.is_some_and(|q| q.ty() == t)).unwrap_or(0);
                TyRec::Sugar(k as u8)
            }
            // WP-1369: a predefined SVE typedef (`predef.rs`).
            TypeView::Typedef { decl, .. } if self.sve_sugar(decl, t).is_some() => {
                TyRec::Sugar(self.sve_sugar(decl, t).unwrap_or(predef::SUGAR_SVE))
            }
            TypeView::Typedef { decl, underlying } if self.resugared(decl, t) => {
                let r = *self.recs.get(&decl).ok_or("a type declared outside the image")?;
                TyRec::TypedefAs(r, self.qref(underlying)?)
            }
            TypeView::Typedef { decl, .. } => TyRec::Typedef(self.type_decl(decl, t)?),
            TypeView::QualifiedArray { quals, base } => {
                let sugar = matches!(
                    types.view(base),
                    TypeView::Typedef { .. } | TypeView::Paren(_) | TypeView::Elaborated { .. }
                );
                if !sugar || quals.bits() == 0 {
                    return Err("a qualified array type the image does not carry");
                }
                TyRec::QArray(quals.bits(), self.qref(QualType::unqual(base))?)
            }
            v => match self.ex_ty(t, v)? {
                Some(rec) => rec,
                None => self.dep_ty(v)?.ok_or("a type the image does not carry")?,
            },
        };
        let i = BUILTINS + 1 + self.img.types.len() as u32;
        self.img.types.push(rec);
        self.tmemo.insert(t, i);
        Ok(i)
    }

    /// The name word of `d`: a name index, [`NONE`], or a special name
    /// (constructor, destructor, conversion, operator) the importer
    /// recomputes from the class and the function type.
    /// S6: the payload of a using-declaration, using-shadow,
    /// using-directive, namespace alias or using-enum-declaration at
    /// namespace scope, whose target must be a record of the image.
    fn using_record(&mut self, d: DeclId) -> W<Payload> {
        // A non-dependent class-scope using-declaration's shadow (WP-1353).
        let class_shadow = match self.s.ast.decls.get(d).ctx().and_then(|c| self.recs.get(&c)) {
            Some(&c)
                if matches!(self.img.decls[c as usize].payload, Payload::Record { .. })
                    && self.s.ast.decls.get(d).kind() == DeclKind::UsingShadow
                    && self.class_using_ok(d) =>
            {
                Some(
                    self.class_shadow_target(d)?
                        .ok_or("a using-declaration naming a declaration outside the image")?,
                )
            }
            _ => None,
        };
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        let in_class = n
            .ctx()
            .and_then(|c| self.recs.get(&c))
            .is_some_and(|&c| matches!(self.img.decls[c as usize].payload, Payload::Record { .. }));
        // A using-enum-declaration in a class and the enumerator shadows
        // it introduces ([enum.udecl]/1, WP-1345).
        let class_using_enum = || {
            !n.has(DeclFlags::DEPENDENT_CTX)
                && match n.kind() {
                    DeclKind::UsingEnum => true,
                    DeclKind::UsingShadow => ast
                        .using_target(d)
                        .is_some_and(|t| ast.decls.get(t).kind() == DeclKind::EnumConstant),
                    _ => false,
                }
        };
        // A non-dependent class-scope using-declaration (WP-1353).
        let class_using = in_class && self.class_using_ok(d);
        if in_class && !class_using_enum() && !class_using {
            return Err(classusing::CLASS_USING);
        }
        let rec = |x: Option<DeclId>| x.and_then(|x| self.recs.get(&x).copied());
        let payload_of = |r: u32| &self.img.decls[r as usize].payload;
        Ok(match n.kind() {
            DeclKind::Using => {
                let q = ast.using_qualifier(d).ok_or("a using-declaration without a qualifier")?;
                Payload::Using { steps: self.nns_steps(q)? }
            }
            DeclKind::UsingShadow if class_using => Payload::Shadow {
                target: class_shadow.ok_or(classusing::CLASS_USING)?,
                using: NONE,
                hidden: NONE,
                named: NONE,
            },
            DeclKind::UsingShadow => {
                let t = rec(ast.using_target(d))
                    .ok_or("a using-declaration naming a declaration outside the image")?;
                if self.img.decls[t as usize].flags & DEP != 0 {
                    return Err("a using-declaration naming a template pattern");
                }
                Payload::Shadow { target: t, using: NONE, hidden: NONE, named: NONE }
            }
            DeclKind::UsingDirective => {
                let ns = rec(ast.using_target(d).map(|x| ast.first(x)))
                    .filter(|&r| matches!(payload_of(r), Payload::Namespace))
                    .ok_or("a using-directive or alias naming a namespace outside the image")?;
                Payload::UsingDir { ns }
            }
            DeclKind::NamespaceAlias => {
                let target = rec(ast.using_target(d))
                    .filter(|&r| {
                        matches!(payload_of(r), Payload::Namespace | Payload::NsAlias { .. })
                    })
                    .ok_or("a using-directive or alias naming a namespace outside the image")?;
                Payload::NsAlias { target }
            }
            _ => {
                let e = rec(ast.using_target(d))
                    .filter(|&r| matches!(payload_of(r), Payload::Enum { def: Some(_), .. }))
                    .ok_or("a using-declaration naming a declaration outside the image")?;
                Payload::UsingEnum { e }
            }
        })
    }

    /// S6: the lookup context, name and entity of shadow or namespace
    /// alias `d`, which a later one of the same entity replaces in lookup
    /// (sema's `introduce_shadow` and `act_on_namespace_alias`).
    fn using_key(&self, d: DeclId) -> Option<(DeclId, DeclName, DeclId)> {
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        let target = ast.using_target(d)?;
        let entity = match n.kind() {
            DeclKind::UsingShadow => ast.first(ast.strip_shadow(target)),
            DeclKind::NamespaceAlias => ast.resolve_alias(target),
            _ => return None,
        };
        let mut c = n.ctx()?;
        for _ in 0..1024 {
            if !matches!(ast.decls.get(c).kind(), DeclKind::Export | DeclKind::LinkageSpec) {
                break;
            }
            c = ast.decls.get(c).ctx()?;
        }
        Some((ast.primary_context(ast.redecl_context(c)), n.name(), entity))
    }

    /// S6: the earlier shadow or alias record `d` replaces in lookup, or
    /// [`NONE`]. Its entity is a record of the image, so an earlier one
    /// can only be a record of the image too (an import cannot name it,
    /// and a global module fragment is refused).
    fn using_prev(&self, d: DeclId) -> W<u32> {
        let k = self.using_key(d).ok_or("a malformed using-declaration")?;
        Ok(self.usings.get(&k).copied().unwrap_or(NONE))
    }

    fn name_word(&mut self, d: DeclId) -> W<u32> {
        use kiln_ast::names::DeclNameView as V;
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        let class_canon =
            || n.ctx().and_then(|c| ast.decls.get(c).ty()).map(|q| ast.types.canonical(q).ty());
        Ok(match ast.names.view(n.name()) {
            V::Empty => NONE,
            V::Identifier(sym) => {
                let s = ast.symbols().as_str(sym).to_owned();
                self.check_name(d, &s)?;
                Self::name_ix(&mut self.names, &mut self.img.names, &s)
            }
            V::Operator(op) => N_OP + u32::from(op as u8),
            // A constructor template's too: its pattern's name (WP-1310).
            V::Constructor(t)
                if (n.kind() == DeclKind::CXXConstructor
                    || (n.kind() == DeclKind::FunctionTemplate
                        && ast.template_info(d).and_then(|i| i.pattern).is_some_and(|p| {
                            ast.decls.get(p).kind() == DeclKind::CXXConstructor
                        })))
                    && class_canon() == Some(t) =>
            {
                N_CTOR
            }
            // A dependent inheriting using-declarator (WP-1345, checked by
            // `depusing.rs`).
            V::Constructor(_) if n.kind() == DeclKind::UnresolvedUsingValue => N_CTOR,
            V::Destructor(t) if n.kind() == DeclKind::CXXDestructor && class_canon() == Some(t) => {
                N_DTOR
            }
            // A conversion function template's too: its pattern's name
            // (WP-1345).
            V::Conversion(q)
                if n.kind() == DeclKind::CXXConversion
                    || ast
                        .template_info(d)
                        .and_then(|i| i.pattern)
                        .is_some_and(|p| ast.decls.get(p).kind() == DeclKind::CXXConversion) =>
            {
                let f = match n.kind() {
                    DeclKind::FunctionTemplate => ast.template_info(d).and_then(|i| i.pattern),
                    _ => Some(d),
                };
                let ret = f.and_then(|f| ast.decls.get(f).ty()).and_then(|f| {
                    match ast.types.view(f.ty()) {
                        TypeView::Function(p) => Some(ast.types.canonical(p.ret())),
                        _ => None,
                    }
                });
                if ret != Some(q) {
                    return Err("a conversion function declared through a typedef");
                }
                N_CONV
            }
            // A literal operator (or literal operator template, WP-1345):
            // its ud-suffix is written in its literal token, which no
            // macro replaces, so it is not gated.
            V::LiteralOperator(sym) => {
                let s = ast.symbols().as_str(sym).to_owned();
                let k = Self::name_ix(&mut self.names, &mut self.img.names, &s);
                if k >= N_LIT {
                    return Err("an image with too many names");
                }
                N_LIT + k
            }
            V::DeductionGuide(t) => {
                // A guide is carried at namespace scope only; a member
                // guide (of a member class template) is WP-1300's.
                if n.ctx().is_some_and(|c| ast.decls.record(c).is_some()) {
                    return Err("a member deduction guide");
                }
                // The importer names the guide (and its template) after
                // the class template its return type names
                // ([temp.deduct.guide]/3).
                let g = match n.kind() {
                    DeclKind::CXXDeductionGuide => Some(d),
                    DeclKind::FunctionTemplate => ast.template_info(d).and_then(|i| i.pattern),
                    _ => None,
                };
                let fty = g.and_then(|g| ast.decls.get(g).ty());
                if guided_template(ast, fty) != Some(ast.first(t)) {
                    return Err("a deduction guide whose return type is sugared");
                }
                N_GUIDE
            }
            _ => return Err("a declaration not named by an identifier"),
        })
    }

    /// The flags of declaration `d` the image carries, or the fallback
    /// reason for the first one it does not.
    fn head_flags(&self, d: DeclId) -> W<()> {
        let n = self.s.ast.decls.get(d);
        let mut extra = n.flags().bits() & !(DECL_FLAGS | DEP | DeclFlags::HAS_LEXICAL_CTX.bits());
        if n.kind() == DeclKind::UsingShadow {
            // Every shadow is implicit; the reader's builder marks it.
            extra &= !DeclFlags::IMPLICIT.bits();
        }
        if matches!(n.kind(), DeclKind::Field | DeclKind::IndirectField) || self.is_anon_var(d) {
            // What an anonymous class declares, made again by the
            // importer (WP-1345, WP-4290, `anon.rs`; the record refuses others).
            extra &= !DeclFlags::IMPLICIT.bits();
        }
        if n.kind() == DeclKind::TemplateTypeParm {
            // An abbreviated function template's invented parameter
            // ([dcl.fct]/22), carried in the record's flags (WP-1345).
            extra &= !DeclFlags::IMPLICIT.bits();
        }
        if self.in_lazy_write(d) && self.lazy_implicit(d) {
            // A closure type and its conversion function and static
            // invoker, carried in the record's flags (WP-1350).
            extra &= !DeclFlags::IMPLICIT.bits();
        }
        if extra & DeclFlags::HAS_ATTRS.bits() != 0 && self.attrs_carried(d) {
            // Carried by `attr_recs` (WP-1278).
            extra &= !DeclFlags::HAS_ATTRS.bits();
        }
        if extra != 0 {
            return Err(if extra & DeclFlags::INVALID.bits() != 0 {
                "an invalid declaration"
            } else if extra & DeclFlags::IMPLICIT.bits() != 0 {
                "an implicit declaration of a kind the image does not carry"
            } else if extra & DeclFlags::INJECTED.bits() != 0 {
                "a declaration injected by define_aggregate"
            } else if extra & DeclFlags::HAS_ATTRS.bits() != 0 {
                ATTRIBUTED
            } else {
                "a declaration with flags the image does not carry"
            });
        }
        Ok(())
    }

    /// Checks the header fields every record shares.
    fn head(&mut self, d: DeclId) -> W<Head> {
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        self.head_flags(d)?;
        let parm = matches!(
            n.kind(),
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        );
        if n.has(DeclFlags::DEPENDENT_CTX)
            && !parm
            && !matches!(
                self.s.ast.templ_link(d).get(),
                Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
            )
            && !self.dep_member(d)
            && !self.template_friend_decl(d)
            && self.dep_friend_class(d).is_none()
            && !self.in_lazy_write(d)
        {
            return Err(self.in_template_reason(d));
        }
        // An out-of-line member of a class nested in a class template
        // (`template <class C> basic_ostream<C>::sentry::sentry(...)`)
        // names every enclosing template-head's parameters
        // (`membertempl::claim_outer_heads`; WP-1345).
        let m = n.misc();
        if m.friend() != FriendKind::None {
            self.friend_gate(d)?;
        }
        if m.local_extern() || m.name_independent() {
            return Err("a declaration with local scope");
        }
        let access = m.access() as u8;
        let ctx = match n.ctx() {
            // A generic lambda's template parameter: declared in the
            // lambda's scope, recorded in its closure type (WP-1350).
            Some(_) if self.lazy_head(d) => self.writing_rec()?,
            Some(c) if c == ast.tu => NONE,
            Some(c) => match self.class_rec(c) {
                Some(r) => r,
                // A member (an out-of-line definition, say) of a class the
                // image refused: a cascade of the class's own reason.
                None if ast.decls.get(c).kind() == DeclKind::CXXRecord => {
                    return Err("a member of a class outside the image");
                }
                None => return Err("a declaration in an unsupported context"),
            },
            None => return Err("a declaration in an unsupported context"),
        };
        let lexical = if n.has(DeclFlags::HAS_LEXICAL_CTX) {
            match ast.decls.lexical_ctx(d) {
                Some(c) if c == ast.tu => LEX_TU,
                Some(c) => self.class_rec(c).ok_or("an unsupported lexical context")?,
                None => return Err("an unsupported lexical context"),
            }
        } else {
            NONE
        };
        let loc = self.loc(n.loc())?;
        let prev = match ast.decls.redecl(d).and_then(|r| r.prev) {
            // Linked by `pattern_friend_links` instead (WP-5134).
            Some(_) if ast.is_pattern_friend_link(d) => NONE,
            None if matches!(n.kind(), DeclKind::UsingShadow | DeclKind::NamespaceAlias) => {
                self.using_prev(d)?
            }
            None if matches!(
                n.kind(),
                DeclKind::FunctionTemplate
                    | DeclKind::ClassTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::VarTemplate
            ) =>
            {
                self.template_prev(d)?
            }
            None => NONE,
            Some(p) => self.redecl_prev(d, p)?,
        };
        let flags = n.flags().bits() & (DECL_FLAGS | DEP) | self.invented_bits(d);
        let name = if parm {
            // Not a declared name of the unit: not gated, like a
            // function parameter's.
            match n.name() {
                x if x == DeclName::EMPTY => NONE,
                x => {
                    let s =
                        self.ident(x).ok_or("a template parameter not named by an identifier")?;
                    Self::name_ix(&mut self.pnames, &mut self.img.pnames, &s)
                }
            }
        } else if let Some(x) = self.local_tag_name(d)? {
            x
        } else {
            self.name_word(d)?
        };
        Ok(Head { flags, access, name, ctx, lexical, loc, prev })
    }

    /// The record index for previous declaration `p` of `d`, skipping omitted
    /// block-scope `extern` declarations from non-inlined function bodies of
    /// the same unit when they carry no attributes or linkage/module state
    /// that `d` does not already express.
    fn redecl_prev(&self, d: DeclId, mut p: DeclId) -> W<u32> {
        let ast = &self.s.ast;
        let d_non_extern_const_in_global = ast.decls.get(d).kind() == DeclKind::Var
            && ast.module_attachment(d).is_none()
            && ast.decls.var(d).is_some_and(|v| v.spec.storage() != VarStorage::Extern)
            && ast.decls.get(d).ty().is_some_and(|t| ast.types.effective_quals(t).is_const());
        loop {
            if self.implicit_prev(d, p) {
                return Ok(NONE);
            }
            if let Some(&rec) = self.recs.get(&p) {
                return Ok(rec);
            }
            if !d_non_extern_const_in_global
                && ast.is_block_scope_extern(p)
                && !ast.decls.get(p).has(DeclFlags::HAS_ATTRS)
                && ast.modules.owner(p).unit == ast.modules.owner(d).unit
                && ast.in_extern_c_context(p) == ast.in_extern_c_context(d)
                && ast.module_attachment(p) == ast.module_attachment(d)
            {
                match ast.decls.redecl(p).and_then(|r| r.prev) {
                    Some(prev) => {
                        p = prev;
                        continue;
                    }
                    None => return Ok(NONE),
                }
            }
            return Err("a redeclaration of an entity outside the image");
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per record or type kind, kept together with the format
    /// The payload of record `i`, declaration `d`.
    fn record(&mut self, d: DeclId, i: u32) -> W<Payload> {
        let ast = &self.s.ast;
        let n = ast.decls.get(d);
        // WP-1345: an anonymous class's member object or injected member.
        if let Some(p) = self.anon_member(d)? {
            return Ok(p);
        }
        let ast = &self.s.ast;
        Ok(match n.kind() {
            DeclKind::Namespace => {
                let nd = ast.decls.namespace(d).ok_or("a malformed namespace")?;
                self.namespace_flags(i, nd.flags)?;
                Payload::Namespace
            }
            DeclKind::Export => Payload::Export,
            DeclKind::LinkageSpec => self.linkage_record(d, i)?,
            DeclKind::Using
            | DeclKind::UsingShadow
            | DeclKind::UsingDirective
            | DeclKind::NamespaceAlias
            | DeclKind::UsingEnum => self.using_record(d)?,
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => self.function(d, i)?,
            DeclKind::Var => self.var_payload(d, i)?,
            DeclKind::Enum => {
                let ed = *ast.decls.enumeration(d).ok_or("a malformed enumeration")?;
                if !ed.templ.is_none() {
                    return Err("a template");
                }
                let defined = ast.definition(d) == Some(d);
                let complete = ed.flags & EnumData::COMPLETE != 0;
                if ed.flags & EnumData::BEING_DEFINED != 0 || complete != defined {
                    return Err("an opaque enumeration declaration");
                }
                let pair = |w: &mut Self| -> W<Option<(QRef, QRef)>> {
                    match (ed.int_type, ed.promotion_type) {
                        (Some(a), Some(b)) => Ok(Some((w.qref(a)?, w.qref(b)?))),
                        _ => Err("an enumeration without an underlying type"),
                    }
                };
                let fixed = if ed.is_fixed() { pair(self)? } else { None };
                let def = match (defined, ed.is_fixed()) {
                    (false, _) => None,
                    (true, true) => Some(None),
                    (true, false) => Some(pair(self)?),
                };
                let scoped = (ed.flags & (EnumData::SCOPED | EnumData::SCOPED_STRUCT)) as u8;
                Payload::Enum { scoped, fixed, def }
            }
            DeclKind::EnumConstant => {
                let ec = *ast.decls.enumerator(d).ok_or("a malformed enumerator")?;
                let parent = n.ctx().ok_or("a malformed enumerator")?;
                if n.ty() != ast.decls.get(parent).ty() {
                    return Err("an enumerator whose type is not its enumeration");
                }
                if ec.value.is_none() && n.has(DeclFlags::DEPENDENT_CTX) && self.dep_member(d) {
                    // A dependent enumeration's (WP-1310): substituted by
                    // each instantiation of its class.
                    if let Some(e) = ec.init {
                        self.bs.roots.push(Root::EnumInit(i, e));
                    }
                    let ty = self.qref(n.ty().ok_or("a malformed enumerator")?)?;
                    return Ok(Payload::Enumerator { ty, value: None, init: NONE });
                }
                let v = ec.value.ok_or("an enumerator without a value")?;
                // The value's type is the underlying type as written, a
                // typedef (`uint8_t`) or `bool` included (WP-1307); the
                // importer's `int_const` makes the same scalar of it.
                let (ty, value) = match ast.consts.scalar(v) {
                    Some(Scalar::Int { ty, signed, bits }) => (
                        ty,
                        if signed {
                            bits.to_i128()
                        } else {
                            bits.to_u128().and_then(|u| i128::try_from(u).ok())
                        },
                    ),
                    Some(Scalar::Bool { ty, value }) => (ty, Some(i128::from(value))),
                    _ => return Err("an enumerator value the image does not carry"),
                };
                let value = value.ok_or("an enumerator value the image does not carry")?;
                let q = self.qref(ty)?;
                if q.quals != 0 {
                    return Err("an enumerator value the image does not carry");
                }
                Payload::Enumerator { ty: q, value: Some(value), init: NONE }
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let td = *ast.decls.typedef(d).ok_or("a malformed typedef")?;
                if !td.templ.is_none() && !self.pattern_of(d, DeclKind::TypeAliasTemplate) {
                    return Err("a template");
                }
                Payload::Typedef {
                    alias: n.kind() == DeclKind::TypeAlias,
                    underlying: self.qref(td.underlying)?,
                }
            }
            DeclKind::CXXRecord => self.class(d, i)?,
            DeclKind::Field => {
                let fd = *ast.decls.field(d).ok_or("a malformed field")?;
                if fd.flags & !FIELD_FLAGS != 0 {
                    return Err("a field with [[no_unique_address]]");
                }
                if n.name() == DeclName::EMPTY && fd.bit_width.is_none() && !self.capture_field(d) {
                    return Err("an anonymous union or struct member");
                }
                // Patched by `walk_roots`.
                if let Some(e) = fd.bit_width {
                    self.bs.roots.push(Root::FieldWidth(i, e));
                }
                if let Some(e) = fd.init {
                    self.bs.roots.push(Root::FieldInit(i, e));
                }
                let ty = self.qref(n.ty().ok_or("a malformed field")?)?;
                Payload::Field { ty, flags: fd.flags, width: NONE, init: NONE }
            }
            DeclKind::AccessSpec => Payload::Access,
            DeclKind::StaticAssert => {
                // Patched by `walk_roots`; checked again by each
                // instantiation of the class (WP-1307).
                let sa = *ast.decls.static_assert(d).ok_or("a malformed static assertion")?;
                self.bs.roots.push(Root::Assert(i, 0, sa.cond));
                if let Some(m) = sa.message {
                    self.bs.roots.push(Root::Assert(i, 1, m));
                }
                Payload::Assert { cond: NONE, msg: NONE }
            }
            DeclKind::FileScopeAsm => {
                // Patched by `walk_roots` (WP-1345).
                let e = ast.file_scope_asm_string(d).ok_or("a malformed asm declaration")?;
                self.bs.roots.push(Root::Assert(i, 2, e));
                Payload::Asm { string: NONE }
            }
            DeclKind::Friend => self.friend_record(d)?,
            DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm => self.template_parm(d)?,
            DeclKind::TemplateTemplateParm => self.tttp(d)?,
            DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename => {
                self.dep_using(d)?
            }
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::VarTemplate
            | DeclKind::Concept => self.template(d)?,
            _ => return Err("a declaration the image does not carry yet"),
        })
    }

    /// Rejects declarations whose cold side data the image does not carry.
    fn cold_gate(&self, d: DeclId) -> W<()> {
        let c = &self.s.ast.decls.cold;
        // The overridden functions, key function and deleting
        // destructor's `operator delete` are carried or recomputed
        // (WP-1120); a destroying `operator delete` is not.
        if c.dtor_delete_this.contains(d) {
            return Err("a destroying operator delete");
        }
        if c.inheriting_ctor.contains(d) || c.inherited_ctor.contains(d) {
            return Err("an inherited constructor or assignment operator");
        }
        if c.delete_message.contains(d)
            // `explicit(expr)` travels with the constraints (WP-1345).
            || (c.explicit_expr.contains(d) && self.s.ast.decls.function(d).is_none())
            || c.record_pack.contains(d)
            || c.contracts.contains(d)
            || (c.asm_label.contains(d) && !self.own_asm_label(d))
            || c.alignment.contains(d)
            || c.deprecation.contains(d)
            || c.injection_point.contains(d)
            || c.conversion_spec_target.contains(d)
        {
            return Err("a declaration with side data the image does not carry");
        }
        Ok(())
    }

    /// A function record (namespace scope or a member), record `i`.
    #[allow(clippy::too_many_lines)] // the checks, the type, parameters, body and initializers
    fn function(&mut self, d: DeclId, i: u32) -> W<Payload> {
        let s = self.s;
        let ast = &s.ast;
        let n = ast.decls.get(d);
        let kind = FN_KINDS.iter().position(|&k| k == n.kind()).ok_or("a malformed function")?;
        let fd = *ast.decls.function(d).ok_or("a malformed function")?;
        // The pattern of a function template (S4): its body is always
        // carried, as dependent records, for importers to instantiate.
        let pattern = match fd.templ.get() {
            // A friend function a class template's pattern declares is
            // instantiated with it (WP-1307).
            None => self.dep_member(d) || self.dep_friend_class(d).is_some(),
            // A member function template's (WP-1292) and a deduction
            // guide's (WP-1284) too.
            Some((TemplLinkKind::Pattern, _)) => true,
            // WP-1352: an explicit specialization's written declaration.
            Some(_) if self.fn_spec_entry(d, i)? => false,
            Some(_) => return Err("a template specialization"),
        };
        let spec = fd.spec;
        let bits = spec.bits();
        if fn_spec(bits) != Some(spec) {
            return Err("a coroutine, contract-checked or implicitly defaulted function");
        }
        if s.inh_ctor_base.contains_key(&d) {
            return Err("an inherited constructor or assignment operator");
        }
        if kind == 1
            && matches!(
                ast.names.view(n.name()),
                DeclNameView::Operator(
                    OverloadedOperator::New
                        | OverloadedOperator::Delete
                        | OverloadedOperator::ArrayNew
                        | OverloadedOperator::ArrayDelete
                )
            )
        {
            return Err("a class-specific allocation function");
        }
        let first = ast.first(d) == d;
        // An explicitly defaulted special member on its first
        // declaration: the importer defines it again (its body and
        // ctor-initializers are synthesized, spec/modules.md §11.11).
        let defaulted = spec.defaulted() == Defaulted::Explicit;
        // A defaulted comparison (WP-1314): its `default` keyword and
        // operator lookups travel in `defcmp`.
        let cmp = defaulted && first && s.cmp_kind(d).is_some();
        // WP-1345: a member of a class template's pattern whose special
        // kind sema leaves to the instantiation (`E(E const&) = default`
        // of `template <bool B> struct E`, whose parameter names the
        // injected class through a value argument): the importer
        // defines only the instantiations, as after replay.
        let pattern_special = || s.special_kind_of(d).is_some() || self.dep_member(d);
        // WP-1353: a special member defaulted outside its class.
        let out_of_line = defaulted && !first && self.out_of_line_defaulted_ok(d);
        if defaulted && !cmp && !out_of_line && (!first || !pattern_special()) {
            return Err("an out-of-line defaulted function");
        }
        if cmp {
            self.defaulted_cmp(d, i)?;
        }
        let written = n.ty().ok_or("a malformed function")?;
        // WP-1369: one declared through a typedef records the function
        // type under the sugar, and the sugar in `fnsugar`.
        let fty = self.fn_type_under(written).ok_or("a function declared through a typedef")?;
        let TypeView::Function(proto) = ast.types.view(fty.ty()) else {
            return Err("a function declared through a typedef");
        };
        // WP-1343: the parameters are numbered before the type, which
        // may name them (`-> decltype(x + y)`, [basic.scope.param]).
        let plist: Vec<DeclId> = ast.lists.iter::<DeclId>(fd.params).collect();
        let g0 = self.bs.param_pos.len() as u32;
        for (k, &p) in plist.iter().enumerate() {
            self.bs.param_pos.push((i, k as u32));
            if self.bs.params.insert(p, g0 + k as u32).is_some() {
                return Err("a parameter shared between declarations");
            }
        }
        // A destructor written without one keeps its implicit
        // specification deferred even once computed (WP-1036).
        let deferred = ast.types.exc_spec(&proto) == ExcSpec::Deferred(ast.first(d))
            || (first && s.implicit_exc_dtors.contains(&d));
        // WP-1360: a type deduced from a later redeclaration names its
        // template parameters (`outside.rs`); reset at the next function.
        self.redecl_ttps = self.deduced_from_redecl(d);
        let late = if deferred { None } else { self.late_noexcept(fty, &proto)? };
        let ty = if let Some((q, _)) = late {
            q
        } else if deferred {
            // The exception specification names the function itself:
            // build the type without it (the importer defers it again).
            let ps: Vec<QualType> = ast.types.params(&proto).to_vec();
            let info = proto.info().bits();
            let abis = param_abis_of(&ast.types, proto.info(), ps.len());
            let ret = self.qref(proto.ret())?;
            let params = ps.into_iter().map(|q| self.qref(q)).collect::<W<Vec<_>>>()?;
            let t = BUILTINS + 1 + self.img.types.len() as u32;
            self.img.types.push(TyRec::Func { ret, params, info, exc: 0, nx: NONE, abis });
            QRef { ty: t, quals: fty.quals_bits() }
        } else {
            self.qref(fty)?
        };
        self.redecl_ttps = None;
        if ty.quals != 0 {
            return Err("a function declared through a typedef");
        }
        if written != fty {
            if deferred || late.is_some() {
                return Err("a function declared through a typedef");
            }
            self.fn_sugar(i, written)?;
        }
        // The Function record carries no default arguments on a written
        // explicit specialization. The reader defers them from the
        // primary template after loading its default expressions.
        let write_default = self.img.cspecs.get_fn(i).is_none();
        let mut params = Vec::with_capacity(plist.len());
        for (k, p) in plist.into_iter().enumerate() {
            let g = g0 + k as u32;
            params.push(self.param(p, g, write_default)?);
            if ast.decls.get(p).has(DeclFlags::HAS_ATTRS) {
                self.param_attrs(p, i, params.len() as u32 - 1)?;
            }
        }
        if let Some((_, (exc, e))) = late {
            self.bs.roots.push(Root::Noexcept(i, exc, e));
        }
        let nproto = match self.img.types.get((ty.ty - BUILTINS - 1) as usize) {
            Some(TyRec::Func { params, .. }) => params.len(),
            _ => usize::MAX,
        };
        if nproto != params.len() {
            return Err("a function whose parameters do not match its type");
        }
        let mut inits = Vec::new();
        let body = match fd.body {
            _ if defaulted => FnBody::None,
            None => FnBody::None,
            Some(b) => {
                let st = &s.ast.stmts;
                if st.get(b).kind() != StmtKind::CompoundStmt {
                    return Err("a function-try-block");
                }
                if pattern || Self::carries_body(spec) {
                    // Patched by `walk_roots`.
                    self.bs.roots.push(Root::Body(i, b));
                    if kind == 2 {
                        inits = self.ctor_inits(d, i)?;
                        if pattern {
                            // As parsed, in the template state (WP-1310).
                            self.pattern_mem_inits(d, i)?;
                        }
                    }
                    FnBody::None
                } else {
                    // A non-inline body (a member defined in a named
                    // module's class is not implicitly inline,
                    // [class.mfct]/1) is emitted by the module's own object;
                    // importers only need to know it is defined.
                    FnBody::Braces(self.loc(st.get(b).loc())?, self.loc(st.rbrace(b))?)
                }
            }
        };
        if inits.is_empty()
            && !defaulted
            && !matches!(body, FnBody::Braces(..))
            && ast.decls.ctor_inits(d, &ast.lists).len() != 0
        {
            return Err("ctor-initializers of a constructor without a carried body");
        }
        // The functions a first declaration overrides (resolved in
        // `collect`); a redeclaration shares its first declaration's.
        let ov = |x: DeclId| {
            let l = ast.decls.cold.overrides.get(x).copied();
            l.map(|l| ast.lists.iter::<DeclId>(l).collect::<Vec<_>>()).unwrap_or_default()
        };
        let mine = ov(d);
        if first {
            if !mine.is_empty() {
                self.overrides.push((i, mine));
            }
        } else if !mine.is_empty() && mine != ov(ast.first(d)) {
            return Err("a redeclared virtual function with other overridden functions");
        }
        let overrides = Vec::new();
        Ok(Payload::Function {
            kind: kind as u8,
            ty,
            spec: bits,
            deferred,
            params,
            body,
            inits,
            overrides,
        })
    }

    /// The ctor-initializers of constructor `d`, record `i`.
    fn ctor_inits(&mut self, d: DeclId, i: u32) -> W<Vec<InitRec>> {
        let ast = &self.s.ast;
        let class = ast.decls.get(d).ctx().ok_or("a malformed constructor")?;
        let bases: Vec<u32> =
            ast.decls.record(class).map(|r| ast.lists.get(r.bases).to_vec()).unwrap_or_default();
        let list: Vec<kiln_ast::decl::CtorInit> =
            ast.decls.ctor_inits(d, &ast.lists).copied().collect();
        let mut out = Vec::with_capacity(list.len());
        for (k, x) in list.into_iter().enumerate() {
            let target = match x.kind {
                CtorInitKind::Base => {
                    // The target is the type as written in the
                    // mem-initializer (`B<int>`, an alias): match it
                    // canonically.
                    let tq = QualType::unqual(TypeId::new(x.target));
                    let want = ast.types.canonical(tq).ty();
                    let pos = bases.iter().position(|&b| {
                        let q = ast.decls.base_spec(b).ty;
                        ast.types.canonical(q).ty() == want
                    });
                    pos.ok_or("a ctor-initializer of an indirect base")? as u32
                }
                CtorInitKind::Field => {
                    let f = DeclId::try_new(x.target).ok_or("a malformed ctor-initializer")?;
                    // A member of an anonymous class of the class
                    // (WP-1345) too.
                    if ast.decls.get(f).ctx() != Some(class) && !self.anon_member_of(f, class) {
                        return Err("a ctor-initializer of an anonymous union member");
                    }
                    // The field may follow the constructor: resolved when
                    // the declarations are all recorded.
                    self.bs.init_fields.push((i, k as u32, f));
                    NONE
                }
                CtorInitKind::Delegating => 0,
                CtorInitKind::VirtualBase => {
                    // The virtual base's type as written (direct or
                    // indirect).
                    let q = self.qref(QualType::unqual(TypeId::new(x.target)))?;
                    if q.quals != 0 {
                        return Err("a malformed ctor-initializer");
                    }
                    q.ty
                }
                // WP-1345: resolved as a field's.
                CtorInitKind::IndirectField => {
                    let f = DeclId::try_new(x.target).ok_or("a malformed ctor-initializer")?;
                    self.bs.init_fields.push((i, k as u32, f));
                    NONE
                }
            };
            // Patched by `walk_roots`.
            self.bs.roots.push(Root::CtorInit(i, k as u32, x.init));
            out.push(InitRec {
                kind: x.kind as u8,
                target,
                written: x.written_index,
                init: NONE,
                loc: self.loc(x.loc)?,
            });
        }
        Ok(out)
    }

    /// Ends the definition of class record `r` before the next record.
    fn close_class(&mut self, r: u32) {
        let end = self.img.decls.len() as u32;
        if let Payload::Record { def: Some(df), .. } = &mut self.img.decls[r as usize].payload {
            df.end = end;
        }
    }

    /// A class record (`CXXRecord`), record `i`. A definition's `end` is
    /// patched by `collect` when the class closes.
    fn class(&mut self, d: DeclId, i: u32) -> W<Payload> {
        let ast = &self.s.ast;
        let rd = ast.decls.record(d).ok_or("a malformed class")?;
        if rd.lambda.is_some() && !self.in_lazy_write(d) {
            return Err("a closure type");
        }
        match rd.templ.get() {
            None => {}
            Some((TemplLinkKind::Pattern, _))
                if ast
                    .described_template(ast.first(d))
                    .is_some_and(|t| ast.decls.get(t).kind() == DeclKind::ClassTemplate) => {}
            // WP-1283: listed with its template and arguments.
            Some((TemplLinkKind::Specialization | TemplLinkKind::PartialSpecialization, _))
                if self.late_emitting(d) => {}
            Some((TemplLinkKind::Specialization | TemplLinkKind::PartialSpecialization, _)) => {
                self.class_spec_entry(d, i)?;
            }
            _ => return Err("a member template or a template in a template"),
        }
        self.cold_gate(d)?;
        let tag = rd.tag as u8;
        if ast.definition(d) != Some(d) {
            return Ok(Payload::Record { tag, def: None });
        }
        // WP-1352: defined after other declarations, in a record of its own.
        if let Some(m) = self.late_split(d) {
            self.late_defer(d, m);
            return Ok(Payload::Record { tag, def: None });
        }
        let b = rd.defn;
        if !b.contains(DefinitionBits::COMPLETE) || b.contains(DefinitionBits::BEING_DEFINED) {
            return Err("an incomplete class definition");
        }
        if let Some(&k) = ast.decls.cold.key_function.get(d) {
            self.keys.push((i, k));
        }
        // A class template pattern whose inheriting declarators are all
        // dependent keeps the bit (WP-1345, `depusing.rs`).
        if b.contains(DefinitionBits::HAS_INHERITED_CTOR) && !depusing::dep_inheriting(ast, d) {
            return Err("an inherited constructor or assignment operator");
        }
        if b.contains(DefinitionBits::ANONYMOUS) && !self.anon_class_ok(d) {
            return Err("an anonymous union or struct member");
        }
        // The implicit members sema declared eagerly at `}`
        // (`finish_special_members`: a dynamic class's, and those that need
        // overload resolution) are carried as implicit records in id order,
        // and the importer declares them again on the completed class
        // (WP-1292).
        // `COMPLETE_DEFINITION_REQUIRED` (limited -g's declaration rule,
        // WP-1389) is this unit's use, not a property of the class: it is
        // not carried, and the importing unit marks its own uses.
        // `HAS_INHERITED_ASSIGN` is read only at the class's `}`; what it
        // did there (the implicit assignment operators declared eagerly,
        // the shadows they hide) is carried by the implicit records, whose
        // declaration marks the shadows again (WP-3146).
        let bits = b
            .without(DefinitionBits::COMPLETE)
            .without(DefinitionBits::COMPLETE_DEFINITION_REQUIRED)
            .without(DefinitionBits::HAS_INHERITED_ASSIGN)
            .bits();
        // An anonymous class keeps its bit (WP-1345, `anon.rs`).
        let closure = if rd.lambda.is_some() { lambdas::CLOSURE_BITS } else { 0 };
        if bits & !(DEF_BITS | anon::ANON_BIT | DefinitionBits::HAS_INHERITED_CTOR.bits() | closure)
            != 0
        {
            return Err("a class with properties the image does not carry yet");
        }
        let list: Vec<u32> = ast.lists.get(rd.bases).to_vec();
        let write_bases = |w: &mut Self| -> W<Vec<BaseRec>> {
            let ast = &w.s.ast;
            let mut bases = Vec::with_capacity(list.len());
            for (pos, &g) in list.iter().enumerate() {
                let bs = *ast.decls.base_spec(g);
                let _ = w.bs.bspec.insert(g, (i, pos as u32));
                bases.push(BaseRec {
                    ty: w.qref(bs.ty)?,
                    loc: w.loc(bs.loc)?,
                    access: bs.access as u8,
                    virt: bs.is_virtual,
                    pack: bs.pack_expansion,
                });
            }
            Ok(bases)
        };
        // WP-1344: a class template pattern's bases may name its template
        // ([`selfbase`]).
        let pattern_of = match rd.templ.get() {
            Some((TemplLinkKind::Pattern, _)) if ast.first(d) == d => ast.described_template(d),
            _ => None,
        };
        let mut bits = bits;
        let bases = match pattern_of {
            Some(t) => {
                let (b, named) = self.with_fwd_template(t, i, write_bases);
                if named {
                    bits |= selfbase::BASES_AFTER;
                }
                b?
            }
            // WP-1360: a class whose bases name the class itself gets
            // them once its record is pushed (`self_bases`).
            None if ast.first(d) == d && self.bases_name_self(d) => {
                bits |= selfbase::BASES_SELF;
                Vec::new()
            }
            None => write_bases(self)?,
        };
        Ok(Payload::Record {
            tag,
            def: Some(RecDef { bits, end: NONE, key: NONE, bases, friends: Vec::new() }),
        })
    }

    /// Parameter `p`, the image's parameter `g`.
    fn param(&mut self, p: DeclId, g: u32, write_default: bool) -> W<ParamRec> {
        let ast = &self.s.ast;
        let pd = *ast.decls.param(p).ok_or("a malformed parameter")?;
        let n = ast.decls.get(p);
        // A function parameter pack (WP-1279) only in a pattern.
        let pack = if n.has(DeclFlags::DEPENDENT_CTX) { ParamData::PACK } else { 0 };
        // A late-parsed default argument ([class.mem]/7) that parsing
        // finished is an ordinary one (WP-1307); instantiation drops the
        // bit too.
        let pflags = if pd.default_arg.is_some() || !write_default {
            pd.flags & !ParamData::DEFAULT_ARG_PENDING
        } else {
            pd.flags
        };
        // An explicit object parameter (WP-1345; the function's spec bit
        // says which).
        if pflags & !(ParamData::SCOPE_DEPTH_MASK | pack | ParamData::EXPLICIT_OBJECT) != 0 {
            return Err("a parameter with an adjusted type or a pack");
        }
        let orig = pd.original_ty.map(|q| self.qref(q)).transpose()?;
        if let Some(e) = pd.default_arg.filter(|_| write_default) {
            // Patched by `walk_roots`.
            self.bs.roots.push(Root::Default(g, e));
        }
        // Attributes (WP-1314): `Writer::param_attrs`.
        let allowed =
            DECL_FLAGS | DEP | DeclFlags::HAS_LEXICAL_CTX.bits() | DeclFlags::HAS_ATTRS.bits();
        if n.flags().bits() & !allowed != 0 || n.misc().name_independent() {
            return Err("an implicit, invalid or attributed parameter");
        }
        let name = match n.name() {
            x if x == DeclName::EMPTY => NONE,
            x => {
                let s = self.ident(x).ok_or("a parameter not named by an identifier")?;
                Self::name_ix(&mut self.pnames, &mut self.img.pnames, &s)
            }
        };
        let loc = self.loc(n.loc())?;
        let ty = self.qref(n.ty().ok_or("a malformed parameter")?)?;
        Ok(ParamRec {
            name,
            loc,
            ty,
            pflags,
            flags: n.flags().bits() & (DECL_FLAGS | DEP),
            default: NONE,
            orig,
        })
    }

    /// Whether `d` lies inside a function (a local declaration: it gets a
    /// record only when a carried body names it).
    fn local(&self, d: DeclId) -> bool {
        let decls = &self.s.ast.decls;
        let mut c = decls.get(d).ctx();
        let mut steps = 0u32;
        while let Some(x) = c {
            if decls.function(x).is_some() {
                return true;
            }
            steps += 1;
            if steps > 4096 {
                return false;
            }
            c = decls.get(x).ctx();
        }
        false
    }

    #[allow(clippy::too_many_lines)] // one pass over the purview in id order, with the class nesting
    fn collect(&mut self) -> W<()> {
        let s = self.s;
        let ast = &s.ast;
        let mt = &ast.modules;
        let sm = s.diags.sm();
        self.module_header()?;
        #[expect(clippy::disallowed_methods, reason = "position: BMI image main file name")]
        {
            self.img.main = sm.file_name(self.main).to_owned();
        }
        let mut st = Pass::default();
        for d in self.collect_order() {
            self.late_def_at(d, &mut st)?;
            if self.census.as_ref().is_some_and(|c| !c.dead.is_empty()) && self.census_dead(d) {
                continue;
            }
            if self.var_spec_at(d)? || self.member_inst_at(d)? || self.mt_spec_at(d) {
                continue;
            }
            let before = self.marks();
            match self.one(d, &mut st) {
                Ok(()) => {
                    if self.census.is_some() && self.img.decls.len() > before.decls {
                        let root = self.census_root(d);
                        // A carried scope is not counted itself; what it
                        // holds is.
                        let scope = matches!(
                            self.s.ast.decls.get(root).kind(),
                            DeclKind::Export | DeclKind::LinkageSpec | DeclKind::Namespace
                        );
                        if let Some(c) = self.census.as_mut().filter(|_| !scope) {
                            let _ = c.seen.insert(root);
                        }
                    }
                }
                Err(why) if self.census.is_some() => {
                    self.rollback(before);
                    let ns = self.s.ast.decls.get(d).kind() == DeclKind::Namespace;
                    self.census_fail(d, why, !ns);
                    if ns {
                        // What the namespace holds is counted on its own:
                        // a placeholder stands for it.
                        let ctx = self.s.ast.decls.get(d).ctx();
                        let ctx = ctx.and_then(|c| self.recs.get(&c).copied()).unwrap_or(NONE);
                        let i = self.img.decls.len() as u32;
                        self.img.decls.push(DeclRec {
                            flags: 0,
                            owner: 1,
                            access: 0,
                            name: NONE,
                            ctx,
                            lexical: NONE,
                            loc: NONE,
                            prev: NONE,
                            payload: Payload::Namespace,
                        });
                        self.recs.insert(d, i);
                    }
                }
                Err(why) => return Err(why),
            }
        }
        let mut insts = std::mem::take(&mut st.explinsts);
        insts.sort_by_key(|&d| ast.decls.get(d).loc());
        for d in insts {
            let before = self.marks();
            match self.explicit_class_inst(d) {
                Ok(()) => {}
                Err(why) if self.census.is_some() => {
                    self.rollback(before);
                    self.census_fail(d, why, true);
                }
                Err(why) => return Err(why),
            }
        }
        let Pass { mut open, implicit, .. } = st;
        while let Some(top) = open.pop() {
            self.close_class(top);
        }
        for (d, ctx, kind) in implicit {
            // Written already where a type named it (WP-1360, `outside.rs`).
            if self.recs.contains_key(&d) {
                continue;
            }
            let o = mt.owner(d);
            let i = self.img.decls.len() as u32;
            self.img.decls.push(DeclRec {
                flags: ast.decls.get(d).flags().bits() & DECL_FLAGS,
                owner: u8::from(o.purview) | (u8::from(o.exported) << 1),
                access: 0,
                name: NONE,
                ctx,
                lexical: NONE,
                loc: NONE,
                prev: NONE,
                payload: Payload::Implicit { kind },
            });
            self.recs.insert(d, i);
        }
        for (i, list) in std::mem::take(&mut self.overrides) {
            let mut out = Vec::with_capacity(list.len());
            for o in list {
                match self.recs.get(&o) {
                    Some(&r) => out.push(r),
                    None => self.miss(i, "an override of a function outside the image")?,
                }
            }
            if let Payload::Function { overrides, .. } = &mut self.img.decls[i as usize].payload {
                *overrides = out;
            }
        }
        for (i, k) in std::mem::take(&mut self.keys) {
            let Some(&r) = self.recs.get(&k) else {
                self.miss(i, "a key function outside the image")?;
                continue;
            };
            if let Payload::Record { def: Some(df), .. } = &mut self.img.decls[i as usize].payload {
                df.key = r;
            }
        }
        self.shadow_usings()?;
        self.shadow_hiders()?;
        self.shadow_nameds()?;
        self.friend_lists()?;
        self.decl_locs()?;
        self.spec_implicit_members()?;
        // WP-5041: every record exists now (the implicit members' too).
        self.spec_static_inits()?;
        for (i, k, f) in std::mem::take(&mut self.bs.init_fields) {
            let Some(&r) = self.recs.get(&f) else {
                self.miss(i, "a ctor-initializer of a field outside the image")?;
                continue;
            };
            if let Payload::Function { inits, .. } = &mut self.img.decls[i as usize].payload
                && let Some(x) = inits.get_mut(k as usize)
            {
                x.target = r;
            }
        }
        self.walk_roots()?;
        self.deferred_default_uses_section()?;
        if !self.bs.roots.is_empty() {
            self.walk_roots()?;
        }
        self.lambda_contexts()?;
        // WP-4263 Stage 3: after `walk_roots` so local unnamed classes and
        // their `typedef` / `using` aliases inside function and template
        // bodies are already in `self.recs` when `typedef_for_anon` is
        // recorded.
        self.anon_typedefs()?;
        self.written_decl_types()?;
        self.conv_written_rets()?;
        self.decl_qualifiers()?;
        self.explicit_inst_qualifiers()?;
        self.spec_written_args()?;
        self.explicit_inst_types()?;
        self.written_section()?;
        self.fp_inits();
        self.extents_section()?;
        self.clauses_section();
        self.refs_section()?;
        self.eval_rejected_section();
        self.dependent_member_specs_section()?;
        self.pattern_friend_links_section()?;
        self.alias_converted_section();
        // Last: only locations the sections above carry.
        self.splits_section();
        Ok(())
    }

    /// Collects deferred default-argument and default-member-initializer uses
    /// (`InstState::deferred_default_uses`, WP-4977) for expressions carried
    /// in `img.bodies`.
    fn deferred_default_uses_section(&mut self) -> W<()> {
        let mut entries: Vec<(u32, Vec<(DeclId, Loc)>)> = self
            .s
            .inst
            .deferred_default_uses
            .iter()
            .filter_map(|(&e, uses)| {
                // Without the parameter or field that marks uses a dependent
                // cast left (`Sema::instantiating_default`): the importer's
                // first use outside a template definition makes them.
                let uses: Vec<_> = uses
                    .iter()
                    .filter(|&&(d, _)| {
                        !matches!(self.s.kind_of(d), DeclKind::ParmVar | DeclKind::Field)
                    })
                    .copied()
                    .collect();
                (!uses.is_empty()).then(|| self.expr_word(e).ok().map(|ix| (ix, uses))).flatten()
            })
            .collect();
        entries.sort_unstable_by_key(|&(ix, _)| ix);
        let mut out = Vec::with_capacity(entries.len());
        for (ix, uses) in entries {
            let mut enc = Vec::with_capacity(uses.len());
            for (d, loc) in uses {
                let w = self.dref(d, body::Dc::Value)?;
                if w & body::PARAM != 0 || w == LEX_TU {
                    return Err("a deferred default use naming a non-record declaration");
                }
                enc.push((w, self.loc(loc)?));
            }
            out.push((ix, enc));
        }
        self.img.deferred_default_uses = out;
        Ok(())
    }

    /// Collects the sparse `TypeContext::alias_converted` entries of carried
    /// substituted alias template specializations (WP-5197). An entry whose
    /// converted argument list cannot be encoded is dropped alone without
    /// refusing the image.
    fn alias_converted_section(&mut self) {
        let mut seen: FxHashSet<u32> = FxHashSet::default();
        let mut out: Vec<AliasConvRec> = Vec::new();
        loop {
            let mut batch: Vec<(u32, kiln_ast::types::AliasConvertedArgs)> = self
                .tmemo
                .iter()
                .filter_map(|(&ty, &idx)| {
                    let ty_idx = idx.checked_sub(BUILTINS + 1)?;
                    if seen.contains(&ty_idx) {
                        return None;
                    }
                    let info = self.s.ast.types.alias_converted_entry(ty)?;
                    Some((ty_idx, info))
                })
                .collect();
            if batch.is_empty() {
                break;
            }
            batch.sort_unstable_by_key(|&(ty_idx, _)| ty_idx);
            for (ty_idx, info) in batch {
                seen.insert(ty_idx);
                if !is_alias_tst(&self.img, ty_idx) {
                    continue;
                }
                let m = self.marks();
                match self.spelling_arg_recs(info.args, false) {
                    Ok(args) => out.push(AliasConvRec { ty: ty_idx, written: info.written, args }),
                    Err(_) => self.rollback(m),
                }
            }
        }
        out.sort_unstable_by_key(|r| r.ty);
        self.img.alias_converted = out;
    }

    /// Collects pre-evaluated variable reliance flags (`Ast::eval_rejected.decls`)
    /// for declarations carried by the image (WP-3772; empty on clean/compat-22
    /// modules).
    fn eval_rejected_section(&mut self) {
        if !self.s.ast.has_eval_rejected() {
            return;
        }
        let mut out: Vec<(u32, u8)> = self
            .s
            .ast
            .eval_rejected_decls()
            .filter_map(|(d, bits)| self.recs.get(&d).map(|&r| (r, bits)))
            .collect();
        out.sort_unstable_by_key(|&(r, _)| r);
        out.dedup_by(|b, a| {
            if a.0 == b.0 {
                a.1 |= b.1;
                true
            } else {
                false
            }
        });
        self.img.eval_rejected_decls = out;
    }

    /// The class-scope specializations the pattern declares as plain
    /// members (WP-3861): an importer matches them in each instantiation
    /// as replay does, so one whose member template has no record is a
    /// fallback (its instantiations would keep their own `explicit`).
    fn dependent_member_specs_section(&mut self) -> W<()> {
        let mut out = Vec::new();
        for (f, t) in &self.s.templ.dependent_member_specs {
            let Some(&rf) = self.recs.get(f) else { continue };
            if self.s.ast.templates.args_as_written(*f).is_some() {
                return Err("a dependent member function specialization with explicit arguments");
            }
            let rt = *self
                .recs
                .get(t)
                .ok_or("a class-scope specialization whose member template is outside the image")?;
            out.push((rf, rt));
        }
        out.sort_unstable();
        self.img.dependent_member_specs = out;
        Ok(())
    }

    /// The friends of templated classes linked off their entity's chain
    /// (WP-5134): each record's previous declaration, which its own record
    /// leaves out (`prev` is [`NONE`]) so that an importer builds it off the
    /// chain too, and the declarations keyed by such a friend that declared
    /// their entity first (`Ast::pattern_friend_first`), with that friend.
    fn pattern_friend_links_section(&mut self) -> W<()> {
        let ast = &self.s.ast;
        let mut out = Vec::new();
        let mut firsts = Vec::new();
        for (&d, &rec) in &self.recs {
            if kiln_ast::templates::is_template_kind(ast.decls.get(d).kind()) {
                continue;
            }
            // An instantiated declaration (a `Member` reference) is linked
            // again where the importer instantiates it.
            if let Some(f) = ast.pattern_friend_first(d)
                && matches!(
                    self.img.decls.get(rec as usize).map(|r| &r.payload),
                    Some(Payload::Function { .. } | Payload::Record { .. })
                )
            {
                let f = ast.template_info(f).and_then(|t| t.pattern).unwrap_or(f);
                let rf =
                    *self.recs.get(&f).ok_or("a declaration of an entity outside the image")?;
                firsts.push((rec, rf));
            }
            if !ast.is_pattern_friend_link(d) {
                continue;
            }
            // A friend that is its entity's first declaration has no `prev`.
            let Some(p) = ast.prev(d) else { continue };
            let rp = *self.recs.get(&p).ok_or("a redeclaration of an entity outside the image")?;
            out.push((rec, rp));
        }
        out.sort_unstable();
        firsts.sort_unstable();
        self.img.pattern_friend_links = out;
        self.img.pattern_friend_firsts = firsts;
        // The friend class templates that may still key a later class template,
        // in an importing unit too; another module's are its image's.
        let mut classes = Vec::new();
        for &t in self.s.pattern_friend_class_firsts.values().flatten() {
            if ast.modules.is_imported_named_unit_decl(t) {
                continue;
            }
            let p = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
            let rec = *self
                .recs
                .get(&p)
                .ok_or("a first-declaration friend class template outside the image")?;
            classes.push(rec);
        }
        classes.sort_unstable();
        classes.dedup();
        self.img.pattern_friend_class_firsts = classes;
        Ok(())
    }

    /// The module unit's name, keyword and preamble words of the image.
    fn module_header(&mut self) -> W<()> {
        let s = self.s;
        let mt = &s.ast.modules;
        let unit = mt.units.first().ok_or("no module unit")?;
        let partition = match unit.kind {
            UnitKind::Interface => false,
            UnitKind::PartitionInterface | UnitKind::PartitionImplementation => true,
            _ => return Err("a unit that is not a module interface or partition"),
        };
        let module = unit.module.clone().ok_or("no module declaration")?;
        // A trait keyword the unit reverted (`struct __is_void`) is an
        // identifier in its importers too, as in clang 22, where the
        // module file keeps the revert per identifier; the image does not
        // carry it, so the importer replays the unit (spec/parse.md §1,
        // "Trait keywords"; WP-1721).
        if !s.reverted_traits().is_empty() {
            return Err("a trait keyword reverted to an identifier");
        }
        // S6: a unit with imports, or a partition, is entered by replaying
        // its preamble; the records follow it (spec/modules.md §11.11
        // "Imports, partitions and using-declarations").
        if partition || !unit.imports.is_empty() || mt.units.len() != 1 {
            let (end, bad) = s.module_preamble();
            if bad {
                return Err("an import outside the module's main file, or code after its `;`");
            }
            self.img.preamble = end.ok_or("an import outside the module's main file")?;
        }
        self.img.module = match &unit.partition {
            Some(p) if partition => format!("{module}:{p}"),
            _ => module,
        };
        let (kw, kw_loc, private) = s.module_main_frame().ok_or("no module declaration")?;
        if private {
            return Err("a private module fragment");
        }
        self.img.kw = self.loc(kw)?;
        self.img.name_loc = self.loc(kw_loc)?;
        if self.img.kw == NONE || self.img.name_loc == NONE {
            return Err("no module declaration");
        }
        Ok(())
    }

    fn marks(&self) -> Marks {
        Marks {
            decls: self.img.decls.len(),
            types: self.img.types.len(),
            texprs: self.img.texprs.len(),
            roots: self.bs.roots.len(),
            overrides: self.overrides.len(),
            keys: self.keys.len(),
            inits: self.bs.init_fields.len(),
        }
    }

    /// The census writer drops what a refused declaration recorded.
    fn rollback(&mut self, m: Marks) {
        self.img.decls.truncate(m.decls);
        self.img.types.truncate(m.types);
        self.img.texprs.truncate(m.texprs);
        self.bs.roots.truncate(m.roots);
        self.overrides.truncate(m.overrides);
        self.keys.truncate(m.keys);
        self.bs.init_fields.truncate(m.inits);
        let (n, t) = (m.decls as u32, BUILTINS + 1 + m.types as u32);
        self.recs.retain(|_, v| *v < n);
        self.usings.retain(|_, v| *v < n);
        self.tmemo.retain(|_, v| *v < t);
        self.img.cspecs.truncate(n);
        self.late.truncate(n);
        self.img.lheads.truncate(n);
        self.img.fexpl.truncate(n);
        self.img.fsuses.truncate(n);
        self.img.psels.truncate(n);
        self.img.fsugar.truncate(n);
        self.img.mclasses.truncate(n);
        self.img.attrs.params.retain(|(_, r)| r.decl < n);
        let k = self.img.explinsts_len() as u32;
        self.img.attrs.insts.retain(|r| r.decl < k);
        self.img.defcmps.truncate(n);
        self.pending_static_inits.retain(|&(_, r)| r < n);
        self.texpr_memo.retain(|_, v| *v < m.texprs as u32);
        self.profile_texprs.retain(|_, v| *v < m.texprs as u32);
        self.lam_rollback();
    }

    /// The top-level declaration `d` belongs to: the outermost enclosing
    /// declaration below a namespace, an export block, a linkage
    /// specification or the translation unit, seen as its template when
    /// it is a template's pattern.
    /// The census refused `d`'s top-level declaration already (WP-1360).
    fn census_refused(&self, d: DeclId) -> bool {
        self.census.as_ref().is_some_and(|c| c.dead.contains(&self.census_root(d)))
    }

    fn census_root(&self, d: DeclId) -> DeclId {
        let ast = &self.s.ast;
        let mut cur = d;
        loop {
            let n = ast.decls.get(cur);
            let up = if n.has(DeclFlags::HAS_LEXICAL_CTX) {
                ast.decls.lexical_ctx(cur)
            } else {
                n.ctx()
            };
            match up {
                Some(p)
                    if !matches!(
                        ast.decls.get(p).kind(),
                        DeclKind::TranslationUnit
                            | DeclKind::Namespace
                            | DeclKind::Export
                            | DeclKind::LinkageSpec
                    ) =>
                {
                    cur = p;
                }
                _ => break,
            }
        }
        ast.described_template(cur).unwrap_or(cur)
    }

    /// `d` is in (or is) a top-level declaration the census refused.
    fn census_dead(&self, d: DeclId) -> bool {
        let Some(c) = &self.census else { return false };
        let ast = &self.s.ast;
        let mut cur = Some(d);
        while let Some(x) = cur {
            if c.dead.contains(&x) || ast.described_template(x).is_some_and(|t| c.dead.contains(&t))
            {
                return true;
            }
            let n = ast.decls.get(x);
            cur =
                if n.has(DeclFlags::HAS_LEXICAL_CTX) { ast.decls.lexical_ctx(x) } else { n.ctx() };
        }
        false
    }

    /// Counts `why` as the first fallback reason of `d`'s top-level
    /// declaration; `kill` skips the rest of it.
    fn census_fail(&mut self, d: DeclId, why: &'static str, kill: bool) {
        let root = self.census_root(d);
        let sm = self.s.diags.sm();
        let ast = &self.s.ast;
        let at = Some(ast.decls.get(d).loc())
            .filter(|l| l.is_valid())
            .unwrap_or_else(|| ast.decls.get(root).loc());
        let mut attrs: Vec<String> = Vec::new();
        if why == ATTRIBUTED {
            attrs = ast
                .lists
                .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(d))
                .map(|a| ast.attrs.get(a))
                .filter(|a| !attrs::carried(a, ast.symbols().len()))
                .map(|a| match crate::decl_attrs::attr_name(a) {
                    Some(n) => n.to_owned(),
                    None => format!("(kind {})", a.kind.0),
                })
                .collect();
            attrs.sort_unstable();
            attrs.dedup();
        }
        let kind = format!("{why} ({:?})", ast.decls.get(d).kind());
        let Some(c) = self.census.as_mut() else { return };
        let cascade = !c.dead.is_empty() && why.contains("outside the image");
        if kill {
            let _ = c.dead.insert(root);
        }
        let _ = c.seen.insert(root);
        if !c.failed.insert(root) {
            return;
        }
        for a in attrs {
            *c.attrs.entry(a).or_default() += 1;
        }
        let reason = match () {
            () if cascade => format!("cascade: {why}"),
            () if why.starts_with("an implicit declaration") => kind,
            () => why.to_owned(),
        };
        let row = c.by_reason.get(&reason).copied();
        #[expect(clippy::disallowed_methods, reason = "position: diagnostic text")]
        let example = sm.presumed_line_col(at).map_or_else(
            || format!("{:?} '{}'", ast.decls.get(d).kind(), self.s.qualified_decl_name(d)),
            |p| format!("{}:{}:{}", p.file_name, p.line, p.col),
        );
        c.all.push((reason.clone(), example.clone()));
        if let Some(i) = row {
            c.rows[i].1 += 1;
            return;
        }
        c.by_reason.insert(reason.clone(), c.rows.len());
        c.rows.push((reason, 1, example));
    }

    /// A fix-up of record `rec` names a declaration outside the image:
    /// the census counts it, the writer falls back.
    /// WP-2025: the `using` word of each shadow record, from the
    /// using-declaration that introduced it (`Ast::using_shadows`). The
    /// importer rebuilds the list from the shadow records in record order,
    /// so every shadow of a carried using-declaration must have a record
    /// after it, in introduction order; anything else is a fallback, not
    /// a shorter list.
    fn shadow_usings(&mut self) -> W<()> {
        let s = self.s;
        let ast = &s.ast;
        let mut usings: Vec<(u32, DeclId)> = self
            .recs
            .iter()
            .filter(|&(&d, _)| ast.decls.using_shadow_list(d).is_some())
            .map(|(&d, &i)| (i, d))
            .collect();
        usings.sort_unstable();
        for (ui, u) in usings {
            let mut last = ui;
            for sh in ast.using_shadows(u) {
                match self.recs.get(&sh).copied() {
                    Some(si) if si > last => {
                        if let Payload::Shadow { using, .. } =
                            &mut self.img.decls[si as usize].payload
                        {
                            *using = ui;
                        }
                        last = si;
                    }
                    _ => {
                        self.miss(
                            ui,
                            "a using-declaration whose shadows are not carried in order",
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    /// WP-3145: the `hidden` word of each class-scope shadow record a
    /// member of the class hides (`DeclArena::hidden_shadow`), so that the
    /// importer marks it as the replay does, whichever of the two was
    /// declared first. A hider without a record is a fallback.
    fn shadow_hiders(&mut self) -> W<()> {
        let ast = &self.s.ast;
        let mut hidden: Vec<(u32, DeclId)> = self
            .recs
            .iter()
            .filter(|&(&d, _)| ast.decls.get(d).kind() == DeclKind::UsingShadow)
            .filter_map(|(&d, &i)| Some((i, ast.decls.hidden_shadow(d)?)))
            .collect();
        hidden.sort_unstable();
        for (si, by) in hidden {
            let Some(&hi) = self.recs.get(&by) else {
                self.miss(si, "a hidden using-shadow whose member is not carried")?;
                continue;
            };
            if let Payload::Shadow { hidden, .. } = &mut self.img.decls[si as usize].payload {
                *hidden = hi;
            }
        }
        Ok(())
    }

    /// WP-3401: the `named` word of each shadow record whose
    /// using-declarator's lookup found a shadow (`Ast::shadow_named`), so
    /// that the importer has the first link of the chain as the replay
    /// does. A named shadow without a record is a fallback, never a
    /// dropped link.
    fn shadow_nameds(&mut self) -> W<()> {
        let ast = &self.s.ast;
        let mut named: Vec<(u32, DeclId)> = self
            .recs
            .iter()
            .filter(|&(&d, _)| ast.decls.get(d).kind() == DeclKind::UsingShadow)
            .filter_map(|(&d, &i)| Some((i, ast.decls.cold.shadow_named.get(d).copied()?)))
            .collect();
        named.sort_unstable();
        for (si, f) in named {
            let Some(&fi) = self.recs.get(&f) else {
                self.miss(si, "a using-shadow whose named shadow is not carried")?;
                continue;
            };
            if let Payload::Shadow { named, .. } = &mut self.img.decls[si as usize].payload {
                *named = fi;
            }
        }
        Ok(())
    }

    fn miss(&mut self, rec: u32, why: &'static str) -> W<()> {
        if self.census.is_none() {
            return Err(why);
        }
        if let Some(d) = self.recs.iter().find(|&(_, &v)| v == rec).map(|(&d, _)| d) {
            self.census_fail(d, why, false);
        }
        Ok(())
    }

    /// Whether `d` is an implicit deduction guide or its template.
    fn implicit_guide(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        let guide = |x: DeclId| {
            let n = ast.decls.get(x);
            n.kind() == DeclKind::CXXDeductionGuide && n.has(DeclFlags::IMPLICIT)
        };
        guide(d)
            || (ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                && ast.template_info(d).and_then(|i| i.pattern).is_some_and(guide))
    }

    /// One declaration of the purview, in id order ([`Writer::collect`]).
    #[allow(clippy::too_many_lines)] // the purview's declaration kinds, with the class nesting
    fn one(&mut self, d: DeclId, st: &mut Pass) -> W<()> {
        let entry_len = self.img.decls.len();
        let s = self.s;
        let ast = &s.ast;
        let mt = &ast.modules;
        let sm = s.diags.sm();
        let n = ast.decls.get(d);
        let in_skipped = |c: Option<DeclId>| c.is_some_and(|c| st.skipped.contains(&c));
        if in_skipped(n.ctx())
            && d != ast.first(d)
            && ast
                .member_spec_info(ast.first(d))
                .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
        {
            return Err(
                "an explicit specialization of a member of a class template specialization",
            );
        }
        if in_skipped(n.ctx())
            || (n.has(DeclFlags::HAS_LEXICAL_CTX) && in_skipped(ast.decls.lexical_ctx(d)))
        {
            let _ = st.skipped.insert(d);
            return Ok(());
        }
        let o = mt.owner(d);
        if o.unit != 0 {
            // Imported, or replayed for an import of the preamble.
            return Ok(());
        }
        if !o.purview {
            // Predefined declarations have no location in a real
            // file; anything else is a global module fragment.
            #[expect(clippy::disallowed_methods, reason = "position: BMI file table metadata")]
            let real = sm
                .offset_of(sm.expansion_loc(n.loc()))
                .is_some_and(|(f, _)| !crate::bmi_ast::unstable_file(sm.file_name(f)));
            if real && !n.has(DeclFlags::IMPLICIT) {
                return Err("a global module fragment");
            }
            return Ok(());
        }
        if n.kind() == DeclKind::ParmVar {
            return Ok(());
        }
        if self.lazy_skip(d) {
            // WP-1350: written with its closure type or local class when
            // something carried names it (`lambdas.rs`).
            return Ok(());
        }
        if self.local(d) && !self.in_lazy_write(d) {
            // Locals get their records on first use in a body.
            return Ok(());
        }
        if n.kind() == DeclKind::TranslationUnit {
            return Ok(());
        }
        if n.kind() == DeclKind::StaticAssert {
            // Checked when the module was compiled; nothing to import.
            // In a class template, each instantiation checks it again:
            // carried as a member (WP-1307). In a function template it
            // is a local declaration.
            if n.has(DeclFlags::DEPENDENT_CTX) {
                let in_class =
                    n.ctx().is_some_and(|c| ast.decls.get(c).kind() == DeclKind::CXXRecord);
                if !in_class {
                    return Err("a static assertion in a template");
                }
            } else {
                return Ok(());
            }
        }
        if n.kind() == DeclKind::RequiresExprBody {
            // Carried by the requires-expression that names it, with its
            // parameters and invented parameters (bmi_image/requires.rs).
            let _ = st.skipped.insert(d);
            return Ok(());
        }
        if n.has(DeclFlags::IMPLICIT) && self.implicit_guide(d) {
            // An implicit deduction guide: formed again by the importer
            // at its first class template argument deduction
            // ([over.match.class.deduct]/1); it joins no member list or
            // lookup table.
            let _ = st.skipped.insert(d);
            return Ok(());
        }
        if self.is_explicit_class_inst(d) {
            // An explicit instantiation (WP-1307): run again by the
            // importer after its bodies (`explinst.rs`); its members are
            // the instantiation's.
            let _ = st.skipped.insert(d);
            st.explinsts.push(d);
            return Ok(());
        }
        if ast.spec_info(d).is_some_and(|(_, si)| {
            matches!(si.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
        }) {
            // An implicit instantiation the unit made: an importer
            // instantiates the carried template again on use (S4); a
            // carried body or type naming one names it through a
            // specialization reference (S4b).
            let _ = st.skipped.insert(d);
            return Ok(());
        }
        if Some(d) == s.templ.decltype_scope {
            // Sema's transient dependent-scope marker
            // (`Sema::decltype_scope_marker`): an unlinked implicit alias of
            // `<dependent type>` linked into no context or lookup table. The
            // importer creates its own on demand; do not add `d` to
            // `st.skipped` so any declaration whose semantic context was set
            // to the marker (e.g. a deferred qualified friend) is still
            // visited and rejected rather than silently dropped.
            return Ok(());
        }
        if n.has(DeclFlags::IMPLICIT) && self.implicit_scope_decl(d) {
            // Declared again by the importer with its unnamed namespace.
            return Ok(());
        }
        if n.has(DeclFlags::IMPLICIT) && self.builtin_record(d)? {
            return Ok(());
        }
        let carried_implicit = (self.in_lazy_write(d) && self.lazy_implicit(d))
            || matches!(
                n.kind(),
                DeclKind::UsingShadow
                    | DeclKind::TemplateTypeParm
                    // An anonymous class's member object and injected
                    // members (WP-1345, `anon.rs`).
                    | DeclKind::Field
                    | DeclKind::IndirectField
            )
            || self.is_anon_var(d);
        if n.has(DeclFlags::IMPLICIT) && !carried_implicit {
            // An implicitly declared special member: the importer
            // declares it again (spec/modules.md §11.11 "Classes").
            if n.kind() == DeclKind::IndirectField {
                return Err("an anonymous union or struct member");
            }
            let k = s
                .special_kind_of(d)
                .ok_or("an implicit declaration that is not a special member")?;
            let implicit_default =
                ast.decls.function(d).is_some_and(|f| f.spec.defaulted() == Defaulted::Implicit);
            let class = n.ctx().and_then(|c| self.class_rec(c));
            if class.is_some_and(|c| self.img.decls[c as usize].flags & DEP != 0) {
                return Err("an implicit member of a class template");
            }
            match class {
                Some(c)
                    if implicit_default
                        && n.flags().bits() & !DECL_FLAGS == DeclFlags::IMPLICIT.bits() =>
                {
                    st.implicit.push((d, c, k as u8));
                }
                None => return Err("an implicit special member of a class outside the image"),
                Some(_) => {
                    return Err(
                        "an implicit special member that is deleted, not defaulted, or flagged",
                    );
                }
            }
            return Ok(());
        }
        kind_gate(n.kind())?;
        self.cold_gate(d)?;
        let at = self.loc(n.loc())?;
        let main_at = locs::main_pos(sm, self.main, n.loc());
        if self.img.preamble != NONE && at != NONE && main_at.is_none_or(|p| p < self.img.preamble)
        {
            // Before the preamble's end: the importer replays it.
            return Err("a declaration before the module's last import");
        }
        let h = self.head(d)?;
        // WP-1358: what it is no member of ends first.
        if self.img.decls.len() == entry_len {
            self.close_before(d, &h, st);
        }
        // The specialization references its types name come first
        // (S4b): `record` must not add records before its own.
        self.prescan(d);
        let before = self.named_marks();
        let i = self.img.decls.len() as u32;
        let payload = self.record(d, i)?;
        // WP-1358: what `prescan` missed, written first.
        let (i, payload) = if self.img.decls.len() as u32 == i {
            (i, payload)
        } else {
            self.record_after_named(d, before)?
        };
        let tmpl_of_open = matches!(payload,
            Payload::Template { kind: 1, pattern, .. } if st.open.last() == Some(&pattern));
        match &payload {
            Payload::Enumerator { .. } => {
                if st.open_enum != Some(h.ctx) {
                    return Err("an enumerator outside its enumeration's definition");
                }
            }
            Payload::Enum { def: Some(_), .. } => st.open_enum = Some(i),
            _ => st.open_enum = None,
        }
        if !matches!(payload, Payload::Enumerator { .. }) && !tmpl_of_open {
            // Close the classes this declaration is not a member of.
            let befriended = n.misc().friend() != FriendKind::None;
            // The class an elaborated-type-specifier in a member
            // declaration introduces into the enclosing namespace
            // ([dcl.type.elab]/3, [basic.scope.pdecl]/7; WP-1310), declared
            // in the open class as a friend is.
            let elaborated = matches!(payload, Payload::Record { def: None, .. })
                && h.prev == NONE
                && h.lexical == NONE
                && !befriended;
            // A namespace reopened between a class's first declaration
            // and its definition's members (`template <> struct
            // char_traits<char>;` in one block, its definition in the
            // next: sema completes the first declaration; WP-1314).
            let reopened = matches!(payload, Payload::Namespace) && h.prev != NONE;
            while let Some(&top) = st.open.last() {
                let inside = || st.open_last.get(&top).is_some_and(|&l| l > d);
                if h.lexical == NONE && h.ctx == top
                    || befriended && h.lexical == top
                    || (elaborated || reopened) && inside()
                {
                    break;
                }
                self.close_class(top);
                let _ = st.open.pop();
            }
            let class_ctx = h.ctx != NONE
                && matches!(self.img.decls[h.ctx as usize].payload, Payload::Record { .. });
            // A partial specialization of a member class template declared
            // at namespace scope (`template <class R> struct
            // fb::res<R&> { ... };`, [temp.spec.partial.general]/7;
            // WP-1345) has no previous declaration.
            // ... and an explicit specialization of one (`template <>
            // struct fb::res<void> { ... };`, [temp.expl.spec]/2; WP-1353).
            let outer_partial = h.lexical != NONE
                && n.kind() == DeclKind::CXXRecord
                && (self.s.ast.partial_spec_info(d).is_some() || self.outer_explicit_spec(d));
            // A lazy tag (WP-1350) is no member of the class or function
            // it is declared in.
            let tag = self.bs.lam.writing.last() == Some(&d);
            if class_ctx
                && !tag
                && st.open.is_empty()
                && (h.lexical == NONE || (h.prev == NONE && !outer_partial))
            {
                return Err("a class member outside its class definition");
            }
            if h.ctx != NONE
                && !tag
                && !matches!(
                    self.img.decls[h.ctx as usize].payload,
                    Payload::Namespace | Payload::Export | Payload::Record { .. }
                )
            {
                return Err("a declaration in an unsupported context");
            }
        }
        let class_def = matches!(payload, Payload::Record { def: Some(_), .. });
        let attrs = self.attr_recs(d, i)?;
        let cons = self.constraint_roots(d)?;
        let owner = u8::from(o.purview)
            | (u8::from(o.exported) << 1)
            | friend::owner_bits(n.misc().friend());
        self.img.decls.push(DeclRec {
            flags: h.flags,
            owner,
            access: h.access,
            name: h.name,
            ctx: h.ctx,
            lexical: h.lexical,
            loc: h.loc,
            prev: h.prev,
            payload,
        });
        self.recs.insert(d, i);
        if class_def {
            self.pending_self_bases(d, i)?;
        }
        self.attr_commit(i, attrs);
        self.constraint_commit(i, cons);
        if let Some(k) = self.using_key(d) {
            self.usings.insert(k, i);
        }
        if class_def {
            st.open.push(i);
            if let Some(last) = ast.decls.record(d).and_then(|r| r.members.last) {
                st.open_last.insert(i, last);
            }
        }
        Ok(())
    }
}

impl<'s, 'a, 'b> Writer<'s, 'a, 'b> {
    fn new(s: &'s Sema<'a, 'b>, main: FileId, census: bool) -> W<Self> {
        let lt = LocTable::new(s.diags.sm(), main)?;
        Ok(Writer {
            s,
            main,
            lt: std::cell::RefCell::new(lt),
            recs: FxHashMap::default(),
            names: FxHashMap::default(),
            pnames: FxHashMap::default(),
            tmemo: FxHashMap::default(),
            img: Image { preamble: NONE, ..Image::default() },
            bs: BodyState::default(),
            overrides: Vec::new(),
            keys: Vec::new(),
            usings: FxHashMap::default(),
            census: census.then(Census::default),
            poi: std::cell::OnceCell::new(),
            deferred: FxHashSet::default(),
            complete_specs: Vec::new(),
            fwd_tmpl: None,
            redecl_ttps: None,
            late: latedef::LateDefs::default(),
            proto_params: FxHashMap::default(),
            key_word_fails: FxHashSet::default(),
            pending_static_inits: Vec::new(),
            texpr_memo: FxHashMap::default(),
            profile_texprs: FxHashMap::default(),
        })
    }

    /// [`Writer::collect`], failed by a refusal a caller went on without
    /// ([`body::BodyState::pseudo_dtor_refused`]). That refusal came before
    /// any other the collection stopped at, so it is the reason.
    ///
    /// Nothing is collected when an attribute's argument made something
    /// ([`Sema::watch_image_argument`]), except for a census, which counts
    /// the unit's other reasons too.
    fn collect_image(&mut self) -> W<()> {
        let made = self.s.bmi.argument_made;
        if made && self.census.is_none() {
            return Err(unattached::ARGUMENT_MADE);
        }
        let collected = self.collect();
        if made {
            return Err(unattached::ARGUMENT_MADE);
        }
        if self.bs.pseudo_dtor_refused { Err(body::PSEUDO_DTOR_IN_TYPE) } else { collected }
    }
}

/// The declaration kinds the image carries; the fallback reason for the
/// others.
fn kind_gate(k: DeclKind) -> W<()> {
    use DeclKind as K;
    match k {
        K::Namespace
        | K::Export
        | K::LinkageSpec
        | K::Function
        | K::Var
        | K::Enum
        | K::EnumConstant
        | K::Typedef
        | K::TypeAlias
        | K::CXXRecord
        | K::Field
        | K::AccessSpec
        | K::FileScopeAsm
        | K::CXXMethod
        | K::CXXConstructor
        | K::CXXDestructor
        | K::CXXConversion
        | K::CXXDeductionGuide
        | K::FunctionTemplate
        | K::ClassTemplate
        | K::TypeAliasTemplate
        | K::VarTemplate
        | K::Concept
        | K::TemplateTypeParm
        | K::NonTypeTemplateParm
        | K::TemplateTemplateParm
        | K::NamespaceAlias
        | K::UsingDirective
        | K::Using
        | K::UsingEnum
        | K::UsingShadow
        | K::Friend
        | K::StaticAssert
        | K::UnresolvedUsingValue
        | K::UnresolvedUsingTypename
        // WP-1345 (`anon.rs`).
        | K::IndirectField => Ok(()),
        K::ClassTemplateSpecialization
        | K::ClassTemplatePartialSpecialization
        | K::VarTemplateSpecialization
        | K::VarTemplatePartialSpecialization
        | K::FriendTemplate => Err("a template"),
        K::ConstructorUsingShadow => Err("an inheriting constructor"),
        K::UsingPack => Err("a dependent using-declaration"),
        _ => Err("a declaration the image does not carry yet"),
    }
}

impl Sema<'_, '_> {
    /// Records the main unit's declaration image for a kind-2 module file
    /// (spec/modules.md §11.11 "Part 2a"); set by the driver for
    /// `-fkiln-bmi-image`.
    pub fn record_module_image(&mut self) {
        self.bmi.record_image = true;
    }

    /// The main unit's declaration image ([`Sema::record_module_image`]),
    /// once: the section bytes, or why the unit has none.
    pub fn take_module_image(&mut self) -> Option<ModuleImage> {
        if !std::mem::take(&mut self.bmi.record_image) {
            return None;
        }
        debug_assert!(
            self.special.pending_tid_uses.is_empty(),
            "pending_tid_uses must be empty at BMI image write"
        );
        let none = |why| Some(ModuleImage { bytes: Vec::new(), decls: 0, fallback: Some(why) });
        let sm = self.diags.sm();
        let Some((_, kw_loc, _)) = self.module_main_frame() else {
            return none("no module declaration");
        };
        let Some((main, _)) = sm.offset_of(kw_loc) else {
            return none("a module declaration outside a file");
        };
        let mut w = match Writer::new(self, main, false) {
            Ok(w) => w,
            Err(why) => return none(why),
        };
        if let Err(why) = w.collect_image() {
            return none(why);
        }
        (w.img.files, w.img.slocs) = w.lt.into_inner().finish();
        w.img.gated = gated_names(&w.img);
        w.img.attrs.effects = self.unit_effects();
        let decls = w.img.decls.len();
        let bytes = encode(&w.img);
        // The writer's own output must pass the reader's checks (a body
        // shape the schema and the AST disagree on is a fallback, never
        // a corrupt module file).
        if decode(&bytes).is_err() {
            return none("an internal image inconsistency");
        }
        Some(ModuleImage { bytes, decls, fallback: None })
    }

    /// `-fkiln-bmi-image-census`: runs the writer over the main unit and
    /// counts, per top-level declaration it cannot carry, the first
    /// fallback reason (spec/modules.md §11.11 "Fallback census"). No
    /// module file changes. `None` outside a module unit.
    pub fn image_census(&mut self) -> Option<ImageCensus> {
        let sm = self.diags.sm();
        let (_, kw_loc, _) = self.module_main_frame()?;
        let (main, _) = sm.offset_of(kw_loc)?;
        let mut out = ImageCensus::default();
        let mut w = match Writer::new(self, main, true) {
            Ok(w) => w,
            Err(why) => {
                out.unit = Some(why);
                return Some(out);
            }
        };
        if let Err(why) = w.collect_image() {
            out.unit = Some(why);
        }
        out.module.clone_from(&w.img.module);
        let c = w.census.take().unwrap_or_default();
        out.top_level = c.seen.len();
        out.rows = c
            .rows
            .into_iter()
            .map(|(reason, count, example)| CensusRow { reason, count, example })
            .collect();
        out.rows.sort_by_key(|r| std::cmp::Reverse(r.count));
        out.all = c.all;
        out.attrs = c.attrs.into_iter().collect();
        out.attrs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Some(out)
    }

    /// Builds the unit just begun from the declaration image `bytes` of
    /// module file `path`, whose file table the preprocessor loaded as
    /// `files` (index 0: the main file; spec/modules.md §11.11 "Part 2a",
    /// "File table"). A malformed image is the module file's corrupt-file
    /// fatal error at `at`, and nothing is built.
    pub fn load_module_image(
        &mut self,
        path: &str,
        bytes: &[u8],
        files: &[FileId],
        at: Loc,
        after_preamble: bool,
    ) {
        let Some(&main) = files.first() else { return };
        self.ast.written_refs.note_instantiation_artifact();
        let len = self.diags.sm().text(main).len();
        let key = self.module_current_key().to_owned();
        let checked = decode_with(bytes, self.ast.written_refs.is_on()).and_then(|img| {
            // S6: an image with a preamble is built at its end, in the
            // unit the replayed preamble entered, which must be the
            // image's; one without is built in place of the unit.
            if after_preamble != (img.preamble != NONE) {
                return bad("a preamble that does not match the import");
            }
            if after_preamble && (key != img.module || img.preamble as usize > len) {
                return bad("a preamble that does not enter the image's unit");
            }
            let Ok(bases) = locs::validate(&img.files, &img.slocs) else {
                return bad("bad location records");
            };
            if files.len() != img.files.len() {
                return bad("a file table the importer did not load");
            }
            if !self.image_builtins_ok(&img) {
                return bad("a builtin function the importer does not declare");
            }
            let off_ok = |o: u32| Locs::in_space(&bases, &img.files, &img.slocs, o);
            let mut offs = vec![img.kw, img.name_loc];
            for d in &img.decls {
                offs.push(d.loc);
                match &d.payload {
                    Payload::Function { params, body, inits, .. } => {
                        offs.extend(params.iter().map(|p| p.loc));
                        offs.extend(inits.iter().map(|x| x.loc));
                        if let FnBody::Braces(l, r) = body {
                            offs.extend([*l, *r]);
                        }
                    }
                    Payload::Record { def: Some(df), .. } => {
                        offs.extend(df.bases.iter().map(|b| b.loc));
                    }
                    Payload::Ttp { begin, .. } => offs.push(*begin),
                    Payload::Tttp(t) => tttp::tttp_locs(t, &mut offs),
                    Payload::Template { tloc, using, langle, rangle, .. } => {
                        offs.extend([*tloc, *using, *langle, *rangle]);
                    }
                    Payload::Friend { spec_locs, class_row, .. } => {
                        offs.extend(*spec_locs);
                        if let Some(cr) = class_row {
                            offs.extend([cr.name_loc, cr.qual_loc]);
                            if let Some(h) = &cr.head {
                                offs.extend([h.tloc, h.langle, h.rangle]);
                            }
                        }
                    }
                    _ => {}
                }
            }
            body::body_locs(&img, &mut offs);
            exprs::texpr_locs(&img, &mut offs);
            classtempl::class_spec_locs(&img, &mut offs);
            declocs::decl_loc_offsets(&img, &mut offs);
            extents::extent_offsets(&img, &mut offs);
            clauses::clause_offsets(&img, &mut offs);
            splits::split_offsets(&img, &mut offs);
            refs::refs_offsets(&img, &mut offs);
            explinst::explicit_inst_locs(&img, &mut offs);
            written::explicit_inst_qualifier_locs(&img, &mut offs);
            written::spec_written_args_locs(&img, &mut offs);
            written::explicit_inst_type_locs(&img, &mut offs);
            patinit::pattern_init_locs(&img, &mut offs);
            defcmp::defaulted_cmp_locs(&img, &mut offs);
            latedef::late_head_locs(&img, &mut offs);
            lambdas::lambda_locs(&img, &mut offs);
            for (_, uses) in &img.deferred_default_uses {
                offs.extend(uses.iter().map(|&(_, loc)| loc));
            }
            if img.kw == NONE || img.name_loc == NONE || !offs.into_iter().all(off_ok) {
                return bad("an offset past the end of the module's source");
            }
            match Locs::build(self.diags.sm(), &img.files, &img.slocs, &bases, files) {
                Ok(m) => Ok((img, m)),
                Err(why) => bad(why),
            }
        });
        match checked {
            Ok((img, m)) => {
                // Images carry declarations, not the source's pragma
                // sites or elaborated-tag decisions.
                self.ast.written_refs.abandon_ns_layout();
                self.build_image(&img, &m, files);
            }
            Err(ImageError(why)) => {
                kiln_diag::Diag::new(
                    kiln_diag::DiagId::pp_module_file_corrupt,
                    kiln_source::Span::new(at, at),
                )
                .arg(path)
                .arg(why)
                .emit(self.diags);
            }
        }
    }

    fn build_image(&mut self, img: &Image, main: &Locs, files: &[FileId]) {
        let saved = self.image_texprs_enter(img, main);
        // The matches the records re-run are the unit's: their keys come
        // from the image (spec/ast.md §18.14.5).
        self.key_scopes.image_builds += 1;
        // The records do not say where a class is written (spec/ast.md §6.1).
        let mark = self.ast.image_mark();
        self.build_image_records(img, main, files);
        self.ast.attrs.add_unit_effects(img.attrs.effects);
        self.ast.note_restored_from_image(mark);
        self.key_scopes.image_builds -= 1;
        if self.key_scopes.image_builds == 0 && !self.key_scopes.image_alias_cache.is_empty() {
            let entries = std::mem::take(&mut self.key_scopes.image_alias_cache);
            for (key, deleg) in entries {
                // Trivial as the alias key's own decision reads it (rule P
                // included, spec/ast.md §18.14.11).
                if self.ast.written_refs.subst_delegation_key(deleg).is_none()
                    && !self.delegation_trivial(deleg)
                {
                    let _ = self.inst.alias_cache.remove(&key);
                    let _ = self.written_memos.rhs.remove(&key);
                }
            }
        }
        self.image_texprs = saved;
    }

    #[allow(clippy::too_many_lines)] // one arm per record or type kind, kept together with the format
    fn build_image_records(&mut self, img: &Image, main: &Locs, files: &[FileId]) {
        let lo = |_: &Self, o: u32| main.get(o);
        let tl_from = self.ast.written_refs.token_less_mark();
        let (kw, name_loc) = (lo(self, img.kw), lo(self, img.name_loc));
        // An image without a module name (once a precompiled header's,
        // WP-1036, retired by WP-1397) is built in the global module.
        if img.preamble == NONE && !img.module.is_empty() {
            self.image_module_extent(img, |o| main.get(o));
            self.act_on_module_directive(
                kw,
                true,
                Directive::Module { name: &img.module, partition: None, kw_loc: name_loc },
            );
        }
        let unit = self.module_current_unit();
        let names: Vec<DeclName> =
            img.names.iter().map(|n| DeclName::ident(self.intern(n))).collect();
        let pnames: Vec<DeclName> =
            img.pnames.iter().map(|n| DeclName::ident(self.intern(n))).collect();
        let mut ids: Vec<DeclId> = Vec::with_capacity(img.decls.len());
        let mut tys: Vec<QualType> = Vec::with_capacity(img.types.len());
        let mut open: Option<(DeclId, Option<(QRef, QRef)>)> = None;
        // Parameters in image order; what is attached once the bodies
        // are built: function bodies, variable initializers and values.
        let mut params_all: Vec<DeclId> = Vec::new();
        let mut fbodies: Vec<(DeclId, u32)> = Vec::new();
        let mut inits: Vec<(DeclId, u32, u32)> = Vec::new();
        // Open class definitions (class, end, frozen bits); fields with a
        // width or initializer; constructors with ctor-initializers;
        // defaulted and implicit members to define again once used.
        let mut classes: Vec<(DeclId, usize, u64, usize)> = Vec::new();
        // WP-1344: a pattern whose bases wait for its template.
        // WP-1360: or for the class itself (the record after which they
        // are given, the class's record).
        let mut self_bases: Option<(DeclId, usize, usize)> = None;
        // WP-1360: functions whose `noexcept` operand the bodies give.
        let late_nx: FxHashSet<u32> = img.late_nx.iter().map(|l| l.rec).collect();
        let mut fields: Vec<(DeclId, u32, u32)> = Vec::new();
        let mut enum_inits: Vec<(DeclId, u32)> = Vec::new();
        // WP-1343: (binding, decomposition, holding variable, expression)
        // records, in record order (a decomposition's bindings in order).
        let mut bindings: Vec<(DeclId, u32, u32, u32)> = Vec::new();
        // Static assertions in class templates, completed after the bodies.
        let mut asserts: Vec<(DeclId, u32, u32)> = Vec::new();
        let mut dependent_function_friends = Vec::new();
        let mut asms: Vec<(DeclId, u32)> = Vec::new();
        let mut ctors: Vec<(DeclId, usize)> = Vec::new();
        let mut defaulted: Vec<(DeclId, u8)> = Vec::new();
        // Namespace-scope anonymous-union objects whose default-initialization
        // waits until field default member initializers and bodies are restored.
        let mut anon_vars: Vec<(DeclId, DeclId, Owner)> = Vec::new();
        // Special members defaulted outside their class (WP-1353).
        let mut out_of_line_defaulted: Vec<(DeclId, Loc)> = Vec::new();
        let mut nttp_defaults: Vec<(DeclId, u32, bool)> = Vec::new();
        let mut redecl_templates: Vec<DeclId> = Vec::new();
        // S4: the pattern records, built as the parser builds a pattern.
        let patterns: FxHashSet<u32> = img
            .decls
            .iter()
            .filter_map(|d| match d.payload {
                Payload::Template { pattern, .. } => Some(pattern),
                _ => None,
            })
            .collect();
        let mut attr_exprs = attrs::AttrExprs::new();
        let saved_depth = self.ast.templates.dependent_depth;
        // A pattern's `USED` / `REFERENCED` are set once its template is
        // built: the template takes the pattern's flags as it is made, as
        // the parser makes it before any use (WP-1310).
        let pats = membertempl::template_patterns(img);
        for (i, r) in img.decls.iter().enumerate() {
            // A dependent record (template parameter, pattern, local of a
            // pattern) is built inside a template parameter scope, so the
            // builder marks it (and a pattern's parameters) dependent.
            // A template record is built one scope out of its pattern's
            // (`template_decl` steps out of the head): dependent inside
            // an outer template (a member template, WP-1292).
            self.ast.templates.dependent_depth = saved_depth
                + u32::from(r.flags & DEP != 0)
                + u32::from(matches!(r.payload, Payload::Template { .. }));
            if !matches!(r.payload, Payload::Enumerator { .. })
                && let Some((e, computed)) = open.take()
            {
                self.image_complete_enum(img, &mut tys, &ids, e, computed);
            }
            while let Some(&(c, end, bits, ri)) = classes.last()
                && end <= i
            {
                classes.pop();
                self.image_friends(img, &ids, c, ri);
                self.builder().complete_record_definition(c, DefinitionBits::from_bits(bits));
            }
            let owner = Owner { unit, purview: r.owner & 1 != 0, exported: r.owner & 2 != 0 };
            let next = self.ast.decls.next_id();
            self.ast.modules.set_owner_from(next, owner);
            let at = |x: u32| if x == NONE { None } else { ids.get(x as usize).copied() };
            let ctx = at(r.ctx).unwrap_or(self.ast.tu);
            let name = match r.name {
                NONE => DeclName::EMPTY,
                // Locals name `pnames` (they are not gated, "ODR merging").
                n if body::is_local(img, r)
                    || matches!(
                        r.payload,
                        Payload::Ttp { .. } | Payload::Nttp { .. } | Payload::Tttp(_)
                    ) =>
                {
                    pnames[n as usize]
                }
                // A special member's name: recomputed below.
                n if n >= N_OP => DeclName::EMPTY,
                // A literal operator's (WP-1345).
                n if n >= N_LIT => match self.ast.names.view(names[(n - N_LIT) as usize]) {
                    DeclNameView::Identifier(sym) => DeclName::literal_operator(sym),
                    _ => DeclName::EMPTY,
                },
                n => names[n as usize],
            };
            let mut h = DeclHead::new(ctx, name, lo(self, r.loc));
            if r.flags & DeclFlags::IMPLICIT.bits() != 0 {
                h.flags = DeclFlags::IMPLICIT;
            }
            friend::friend_head(&mut h, r);
            if r.access != 0 {
                h = h.access(access_of(r.access));
            }
            h.lexical = match r.lexical {
                NONE => None,
                LEX_TU => Some(self.ast.tu),
                x => at(x),
            };
            let mut prev = at(r.prev);
            if prev.is_none() && matches!(r.payload, Payload::Enum { .. }) {
                prev = self.image_enum_prev(&h);
            }
            let d = match &r.payload {
                Payload::Namespace => self.image_namespace(img, i as u32, h, prev),
                Payload::Export => self.image_scope(img, i as u32, ctx, h),
                Payload::Function { kind, ty, spec, deferred, params, body, inits: ci, .. } => {
                    // WP-1343: the parameters first, in the declarator's
                    // context, as the parser declares them; the function's
                    // type and later parameters' types may name them.
                    let ps = self.image_prototype_params(img, &mut tys, &ids, ctx, params, main);
                    let mut fty = self.image_ty(img, &mut tys, &ids, *ty);
                    if let Some(t) = self.image_fn_sugar(img, &mut tys, &ids, i as u32, fty) {
                        fty = t;
                    }
                    let spec = fn_spec(*spec).unwrap_or_default();
                    let kind = FN_KINDS[usize::from(*kind)];
                    h.name = self.image_special_name(r.name, kind, ctx, fty).unwrap_or(h.name);
                    if *deferred {
                        // The exception specification names the function
                        // itself (its first declaration).
                        let next = self.ast.decls.next_id();
                        fty = self.with_exc_spec(
                            fty,
                            ExcSpec::Deferred(prev.map_or(next, |p| self.ast.first(p))),
                        );
                    }
                    if patterns.contains(&(i as u32)) {
                        self.ast.templates.pattern_next = true;
                    } else if prev.is_none() && r.flags & DEP == 0 {
                        prev = self.image_global_new_delete_prev(&h, kind, fty);
                    }
                    let (f, matched_params) = if kind == DeclKind::CXXDeductionGuide {
                        (self.builder().deduction_guide(h, fty, spec), ListId::EMPTY)
                    } else if let Some(built) =
                        self.image_fn_spec(img, &mut tys, &ids, i as u32, &h, fty, spec)
                    {
                        built
                    } else {
                        (self.builder().function(h, kind, fty, spec, prev), ListId::EMPTY)
                    };
                    self.ast.templates.pattern_next = false;
                    if *deferred && kind == DeclKind::CXXDestructor && prev.is_none() {
                        // Written without one ([except.spec]/8): a
                        // redeclaration may omit it too (WP-1036).
                        self.implicit_exc_dtors.insert(f);
                    }
                    if !ci.is_empty() {
                        ctors.push((f, i));
                    }
                    if spec.defaulted() == Defaulted::Explicit && prev.is_some() {
                        out_of_line_defaulted.push((f, h.loc));
                    }
                    if spec.defaulted() == Defaulted::Explicit {
                        // Still deferred in the unit (named only in a
                        // template definition, `tag{}` in a template's
                        // body): a reference left it unevaluated, as here
                        // (WP-1300).
                        let referenced = DeclFlags::REFERENCED.bits();
                        defaulted
                            .push((f, if *deferred { r.flags & !referenced } else { r.flags }));
                    }
                    for (k, (p, &pd)) in params.iter().zip(&ps).enumerate() {
                        self.ast.decls.set_param_owner(pd, f);
                        if let Some(q) = p.orig {
                            let o = self.image_ty(img, &mut tys, &ids, q);
                            self.ast.decls.set_param_original_ty(pd, o);
                        }
                        image_flags(self, pd, p.flags);
                        self.image_param_attrs(img, i as u32, k as u32, pd, main);
                    }
                    if !ps.is_empty() {
                        let _ = self.builder().set_params(f, &ps);
                    }
                    self.carry_function_spec_params(f, matched_params);
                    params_all.extend_from_slice(&ps);
                    match *body {
                        FnBody::None => {}
                        FnBody::Braces(lb, rb) => {
                            let (lb, rb) = (lo(self, lb), lo(self, rb));
                            let b = self.builder().compound(&[], lb, rb);
                            let _ = self.builder().set_body(f, b);
                        }
                        FnBody::Stmt(s) => fbodies.push((f, s)),
                    }
                    f
                }
                Payload::Var { ty, spec: spec_bits, init, eval, local_index } => {
                    let vty = self.image_ty(img, &mut tys, &ids, *ty);
                    let spec = var_spec(*spec_bits).unwrap_or_default();
                    if patterns.contains(&(i as u32)) {
                        self.ast.templates.pattern_next = true;
                    }
                    let v = match self
                        .image_var_spec(img, &mut tys, &ids, main, i as u32, h, vty, spec, prev)
                    {
                        Some(v) => v,
                        None => self.builder().var(h, vty, spec, prev),
                    };
                    self.ast.templates.pattern_next = false;
                    if *local_index != NONE {
                        self.ast.decls.set_local_index(v, *local_index);
                    }
                    if *spec_bits & specinit::INIT_SECT != 0 {
                        self.image_init_section(img, &mut tys, &ids, v, *init);
                        inits.push((v, NONE, *eval));
                    } else {
                        inits.push((v, *init, *eval));
                    }
                    v
                }
                Payload::Label => self.image_label(ctx, name, h.loc),
                Payload::Binding { ty, decomp, holding, expr } => {
                    let b = self.builder().binding(h);
                    if let Some(t) = ty {
                        let t = self.image_ty(img, &mut tys, &ids, *t);
                        self.ast.decls.set_ty(b, t);
                    }
                    bindings.push((b, *decomp, *holding, *expr));
                    b
                }
                Payload::Let { ty, extending, index } => {
                    let lty = self.image_ty(img, &mut tys, &ids, *ty);
                    let ext = ids[*extending as usize];
                    self.builder().lifetime_extended_temporary(ext, *index, lty, h.loc)
                }
                Payload::Enum { scoped, fixed, def } => {
                    let fixed = fixed.map(|(a, b)| {
                        (
                            self.image_ty(img, &mut tys, &ids, a),
                            self.image_ty(img, &mut tys, &ids, b),
                        )
                    });
                    let e = self.builder().enumeration(h, u32::from(*scoped), fixed, prev);
                    if let Some(computed) = def {
                        let _ = self.builder().begin_enum_definition(e);
                        open = Some((e, *computed));
                    }
                    e
                }
                Payload::Enumerator { ty, value, init } => {
                    let d = self.builder().enumerator(h, None);
                    if let Some(v) = value {
                        let vty = self.image_ty(img, &mut tys, &ids, *ty);
                        let cv = self.int_const(vty, *v);
                        let _ = self.ast.decls.set_enumerator_value(d, cv);
                    }
                    if *init != NONE {
                        enum_inits.push((d, *init));
                    }
                    d
                }
                Payload::Typedef { alias, underlying } => {
                    let u = self.image_ty(img, &mut tys, &ids, *underlying);
                    let kind = if *alias { DeclKind::TypeAlias } else { DeclKind::Typedef };
                    if patterns.contains(&(i as u32)) {
                        self.ast.templates.pattern_next = true;
                    }
                    let t = self.builder().typedef(h, kind, u, prev);
                    self.ast.templates.pattern_next = false;
                    t
                }
                Payload::Record { tag, def } => {
                    let tag = tag_of(*tag);
                    if patterns.contains(&(i as u32)) {
                        self.ast.templates.pattern_next = true;
                    }
                    // WP-1352: the definition of an explicit
                    // specialization declared before.
                    let c = if let Some(p) = latedef::late_def_of(img, i as u32) {
                        ids[p as usize]
                    } else if classtempl::partial_of(img, i as u32).is_some()
                        || classtempl::explicit_of(img, i as u32).is_some()
                    {
                        self.image_class_spec(img, &mut tys, &ids, main, i as u32, h, tag, prev)
                    } else if def
                        .as_ref()
                        .is_some_and(|df| df.bits & DefinitionBits::LAMBDA.bits() != 0)
                    {
                        // WP-1350: a closure type (lambdas.rs).
                        self.image_closure(h, r.flags & DEP != 0)
                    } else {
                        self.builder().record(h, tag, prev)
                    };
                    self.ast.templates.pattern_next = false;
                    if let Some(df) = def
                        && df.bits & (selfbase::BASES_AFTER | selfbase::BASES_SELF) != 0
                    {
                        let _ = self.builder().begin_record_definition(c);
                        let after = if df.bits & selfbase::BASES_AFTER != 0 {
                            i + 1
                        } else {
                            selfbase::self_bases_at(img, i) - 1
                        };
                        self_bases = Some((c, i, after));
                        let bits = df.bits & !(selfbase::BASES_AFTER | selfbase::BASES_SELF);
                        classes.push((c, df.end as usize, bits, i));
                    } else if let Some(df) = def {
                        let _ = self.builder().begin_record_definition(c);
                        let bases: Vec<kiln_ast::decl::BaseSpec> = df
                            .bases
                            .iter()
                            .map(|b| kiln_ast::decl::BaseSpec {
                                ty: self.image_ty(img, &mut tys, &ids, b.ty),
                                loc: lo(self, b.loc),
                                is_virtual: b.virt,
                                access: access_of(b.access),
                                pack_expansion: b.pack,
                            })
                            .collect();
                        let _ = self.ast.decls.set_bases(c, &bases, &mut self.ast.lists);
                        classes.push((c, df.end as usize, df.bits, i));
                    }
                    c
                }
                Payload::Field { ty, flags, width, init } => {
                    let fty = self.image_ty(img, &mut tys, &ids, *ty);
                    let f = self.builder().field(h, fty, None, *flags);
                    if *init != NONE {
                        let _ = self.special.nsdmi.insert(f);
                    }
                    if *width != NONE || *init != NONE {
                        fields.push((f, *width, *init));
                    }
                    f
                }
                Payload::Access => {
                    let a = access_of(r.access);
                    self.builder().access_spec(ctx, a, h.loc)
                }
                Payload::Assert { cond, msg } => {
                    // A placeholder until the bodies are built: a
                    // specialization the unit completed (and so passed the
                    // assertion) may be instantiated before then.
                    let t = self.builder().bool_literal(QualType::BOOL, true, h.loc);
                    let d = self.builder().static_assert(ctx, h.loc, t, None);
                    asserts.push((d, *cond, *msg));
                    d
                }
                Payload::Asm { string } => {
                    // A placeholder until the bodies are built (WP-1345).
                    let t = self.builder().bool_literal(QualType::BOOL, true, h.loc);
                    let d = self.builder().file_scope_asm(ctx, h.loc, t);
                    asms.push((d, *string));
                    d
                }
                Payload::Friend {
                    target,
                    ty,
                    owned,
                    specs,
                    spec_locs,
                    class_row,
                    fn_found,
                    binding,
                } => {
                    let t = match ty {
                        None => FriendTarget::Decl(ids[*target as usize]),
                        Some(q) => FriendTarget::Type {
                            ty: self.image_ty(img, &mut tys, &ids, *q),
                            owned_tag: at(*owned),
                        },
                    };
                    let fd = self.builder().friend(ctx, h.loc, t);
                    self.write_friend_binding(
                        fd,
                        kiln_ast::FriendBinding {
                            rule: binding.rule().expect("validated friend binding rule"),
                            bound: at(binding.bound),
                            via: at(binding.via),
                            introduces: binding.introduces(),
                            deferred_to_instantiation: binding.deferred_to_instantiation(),
                        },
                    );
                    if let Some(cr) = class_row {
                        let decl_target = ids[*target as usize];
                        let name = self.ast.decls.get(decl_target).name();
                        let mut row = kiln_ast::friend_form::FriendForm::new(
                            kiln_ast::friend_form::FriendFormKind::Class,
                            name,
                            lo(self, cr.name_loc),
                        );
                        if !cr.qual.is_empty() {
                            row.qualifier = self.image_nns(img, &cr.qual, &ids, &mut |s, q| {
                                s.image_ty(img, &mut tys, &ids, q)
                            });
                            row.qualifier_loc = lo(self, cr.qual_loc);
                            if matches!(cr.qual.first(), Some(NnsRec::Global)) {
                                row.flags |= kiln_ast::friend_form::FriendFormFlags::GLOBAL;
                            }
                        }
                        if let Some(fh) = &cr.head {
                            let ps: Vec<DeclId> =
                                fh.params.iter().map(|&p| ids[p as usize]).collect();
                            let (tl, ll, rl) =
                                (lo(self, fh.tloc), lo(self, fh.langle), lo(self, fh.rangle));
                            let list =
                                self.builder().template_param_list(tl, ll, rl, fh.depth, &ps, None);
                            row.heads = self.ast.lists.push(&[list]);
                        }
                        let _ = self.ast.decls.set_friend_form(fd, row);
                    } else if *specs != 0 || fn_found.is_some() {
                        let decl_target = ids[*target as usize];
                        let name = self.ast.decls.get(decl_target).name();
                        let mut row = kiln_ast::friend_form::FriendForm::new(
                            kiln_ast::friend_form::FriendFormKind::Function,
                            name,
                            h.loc,
                        );
                        row.specs = kiln_ast::friend_form::FriendDeclSpecBits::from_bits(*specs);
                        if let Some(info) = self.ast.template_info(decl_target) {
                            let head = info.params;
                            row.heads = self.ast.lists.push(&[head]);
                        }
                        if let Some(lookup) = fn_found {
                            use kiln_ast::friend_form::FriendFormFlags;
                            let mut found: Vec<_> = lookup
                                .found
                                .iter()
                                .map(|&f| self.ast.first(ids[f as usize]))
                                .collect();
                            found.sort_unstable();
                            found.dedup();
                            row.flags |= FriendFormFlags::DEPENDENT;
                            if lookup.complete {
                                row.flags |= FriendFormFlags::FOUND_COMPLETE;
                            }
                            row.entity = at(binding.bound).map(|d| self.ast.first(d));
                            row.found = self.ast.lists.push(&found);
                            dependent_function_friends.push((fd, decl_target));
                        }
                        let locs = kiln_ast::friend_form::FriendDeclSpecLocs {
                            constexpr_loc: lo(self, spec_locs[0]),
                            consteval_loc: lo(self, spec_locs[1]),
                            inline_loc: lo(self, spec_locs[2]),
                        };
                        if self.ast.decls.set_friend_form(fd, row).is_ok() && *specs != 0 {
                            let _ = self.ast.decls.set_friend_spec_locs(fd, locs);
                        }
                    } else {
                        // The image carries no written form (spec/ast.md
                        // §23.5): its row is not known, rather than absent.
                        self.ast.decls.set_friend_form_not_carried(fd);
                    }
                    fd
                }
                Payload::Implicit { kind: scope::BUILTIN_KIND } => {
                    self.image_builtin(img, i as u32)
                }
                Payload::Implicit { kind: scope::GLOBAL_OP_KIND } => {
                    self.image_global_op(img, i as u32)
                }
                Payload::Implicit { kind: scope::ALIGN_VAL_T_KIND } => self.image_align_val_t(),
                Payload::Implicit { kind: predef::VA_RECORD_KIND } => self.image_va_record(),
                Payload::Implicit { kind } if builtintempl::is_kind(*kind) => {
                    self.image_builtin_template(*kind)
                }
                Payload::Implicit { kind } => {
                    let k = crate::class::SpecialKind::ALL[usize::from(*kind).min(5)];
                    // Declaring one implicit member can declare another
                    // that a later record names (a derived class's
                    // default constructor declares its base's, WP-1120):
                    // that record takes the member already declared.
                    let f = if self.implicit_bits(ctx) & k.bit() != 0
                        && let Some(f) = self.ast.members(self.class_def(ctx)).find(|&m| {
                            self.ast.decls.get(m).flags().contains(DeclFlags::IMPLICIT)
                                && self.special_kind_of(m) == Some(k)
                        }) {
                        f
                    } else {
                        self.declare_implicit(ctx, k)
                    };
                    defaulted.push((f, r.flags));
                    f
                }
                Payload::Ttp { depth, index, typename_kw, pack, begin, default } => {
                    let t =
                        self.builder().template_type_parm(h, *depth, *index, *pack, *typename_kw);
                    if *begin != NONE {
                        let _ = self.ast.decls.cold.begin_loc.insert(t, lo(self, *begin));
                    }
                    if let Some(q) = default {
                        let dq = self.image_ty(img, &mut tys, &ids, *q);
                        let _ = self.builder().set_template_default(t, TemplateArg::ty(dq));
                    }
                    t
                }
                Payload::Tttp(t) => self.image_tttp(h, t, &ids, &lo),
                Payload::Nttp { ty, depth, index, pack, default, profile, sect } => {
                    let pty = self.image_ty(img, &mut tys, &ids, *ty);
                    let t = self.builder().non_type_template_parm(h, pty, *depth, *index, *pack);
                    if *sect {
                        self.image_nttp_section_default(img, &mut tys, &ids, t, *default, *profile);
                    } else if *default != NONE {
                        nttp_defaults.push((t, *default, *profile));
                    }
                    t
                }
                Payload::Template { kind, pattern, tloc, using, langle, rangle, depth, params } => {
                    let ps: Vec<DeclId> = params.iter().map(|&p| ids[p as usize]).collect();
                    let (t, l, rr) = (lo(self, *tloc), lo(self, *langle), lo(self, *rangle));
                    let list = self.builder().template_param_list(t, l, rr, *depth, &ps, None);
                    if *kind == constraints::CONCEPT_KIND {
                        // Declared as the parser does, inside its head;
                        // the constraint-expression comes with the bodies.
                        self.ast.templates.dependent_depth = saved_depth + 1;
                        let c = self.builder().concept_deferred(h, list);
                        self.ast.templates.dependent_depth = saved_depth;
                        c
                    } else {
                        let pat = ids[*pattern as usize];
                        let k = match kind {
                            1 => DeclKind::ClassTemplate,
                            2 => DeclKind::TypeAliasTemplate,
                            3 => DeclKind::VarTemplate,
                            _ => DeclKind::FunctionTemplate,
                        };
                        let t = self.builder().template_decl(k, pat, list, prev);
                        image_flags(self, pat, img.decls[*pattern as usize].flags);
                        if prev.is_some() {
                            redecl_templates.push(t);
                        }
                        if *using != NONE {
                            let _ = self.templ.alias_using_loc.insert(pat, lo(self, *using));
                        }
                        t
                    }
                }
                Payload::Spec { .. } => {
                    let loc = lo(self, r.loc);
                    let outer = std::mem::replace(&mut self.bmi.reforming_spec, true);
                    let s = self.image_spec(img, &mut tys, &ids, (i as u32, r), loc);
                    self.bmi.reforming_spec = outer;
                    let s = s.unwrap_or(self.ast.tu);
                    self.image_fn_expl_decl(img, i as u32, s, loc, h.lexical);
                    s
                }
                Payload::Member { .. } => {
                    let outer = std::mem::replace(&mut self.bmi.reforming_spec, true);
                    let m = self.image_member(&ids, r);
                    self.bmi.reforming_spec = outer;
                    let loc = lo(self, r.loc);
                    self.image_member_expl_decl(img, i as u32, m, loc);
                    m
                }
                Payload::Using { steps } => {
                    if let Some(op) = r
                        .name
                        .checked_sub(N_OP)
                        .and_then(|o| u8::try_from(o).ok())
                        .and_then(OverloadedOperator::from_u8)
                    {
                        h.name = DeclName::operator(op);
                    }
                    let nns = self.image_nns(img, steps, &ids, &mut |s, q| {
                        s.image_ty(img, &mut tys, &ids, q)
                    });
                    self.builder().using_decl(h, nns)
                }
                Payload::Shadow { target, .. } => {
                    let t = ids[*target as usize];
                    h.name = self.ast.decls.get(t).name();
                    self.builder().using_shadow(h, t, prev)
                }
                Payload::UsingDir { ns } => self.image_using_directive(h, ids[*ns as usize]),
                Payload::NsAlias { target } => {
                    self.builder().namespace_alias(h, ids[*target as usize], prev)
                }
                Payload::UsingEnum { e } => self.builder().using_enum(h, ids[*e as usize]),
                Payload::DepUsing { .. } => self.image_dep_using(img, r, h, &ids, &mut |s, q| {
                    s.image_ty(img, &mut tys, &ids, q)
                }),
                Payload::AnonObj { rec, is_static } => {
                    let a = (r.access != 0).then(|| access_of(r.access));
                    let d = self.image_anon_obj(&h, ids[*rec as usize], *is_static, a);
                    if self.kind_of(d) == DeclKind::Var {
                        anon_vars.push((ctx, d, owner));
                    }
                    d
                }
                Payload::Indirect { obj } => self.image_indirect(ctx, h.name, ids[*obj as usize]),
            };
            // A builtin function is the importer's own declaration.
            let builtin = matches!(
                r.payload,
                Payload::Implicit {
                    kind: scope::BUILTIN_KIND | scope::GLOBAL_OP_KIND | scope::ALIGN_VAL_T_KIND
                }
            ) || matches!(r.payload, Payload::Implicit { kind } if builtintempl::is_kind(kind));
            if !builtin
                && !matches!(r.payload, Payload::Spec { .. } | Payload::Member { .. })
                && !pats.contains_key(&(i as u32))
            {
                image_flags(self, d, r.flags);
            }
            if !builtin {
                let qt = &mut |s: &mut Self, q| s.image_ty(img, &mut tys, &ids, q);
                self.image_attrs(img, i as u32, d, &ids, main, &mut attr_exprs, qt);
            }
            debug_assert_eq!(ids.len(), i);
            ids.push(d);
            // WP-5557: a later record can complete a specialization that
            // evaluates it.
            self.image_defaulted_cmp(img, i as u32, &ids, main);
            // WP-5134: as sema links it, once declared.
            if let Ok(k) = img.pattern_friend_links.binary_search_by_key(&(i as u32), |&(f, _)| f) {
                let p = ids[img.pattern_friend_links[k].1 as usize];
                let linked = self.ast.link_pattern_friend(d, p);
                debug_assert!(linked, "an image's pattern friend link was refused");
            }
            if let Ok(k) = img.pattern_friend_firsts.binary_search_by_key(&(i as u32), |&(d, _)| d)
            {
                let f = ids[img.pattern_friend_firsts[k].1 as usize];
                let linked = self.ast.link_after_pattern_friend(d, f);
                debug_assert!(linked, "an image's pattern friend first declaration was refused");
            }
            if late_nx.contains(&(i as u32)) {
                self.image_defer_late_nx(d);
            }
            if let Some((c, p, _)) = self_bases.take_if(|&mut (_, _, at)| at == i) {
                self.image_deferred_bases(img, &mut tys, &ids, &|o| main.get(o), c, p);
            }
            self.image_anon_typedef(img, i as u32, &ids);
        }
        self.ast.templates.dependent_depth = saved_depth;
        // WP-2025: each using-declaration's shadows, in record order (the
        // writer's introduction order, `shadow_usings`).
        let mut shadows: Vec<(u32, DeclId)> = img
            .decls
            .iter()
            .enumerate()
            .filter_map(|(i, r)| match r.payload {
                Payload::Shadow { using, .. } if using != NONE => Some((using, ids[i])),
                _ => None,
            })
            .collect();
        shadows.sort_by_key(|&(u, _)| u);
        for group in shadows.chunk_by(|a, b| a.0 == b.0) {
            let list: Vec<DeclId> = group.iter().map(|&(_, d)| d).collect();
            let _ = self.builder().set_using_shadows(ids[group[0].0 as usize], &list);
        }
        // WP-3145: the hidden marks (an implicit assignment operator's
        // declaration above may have set one already).
        for (i, r) in img.decls.iter().enumerate() {
            if let Payload::Shadow { hidden, .. } = r.payload
                && hidden != NONE
            {
                let _ = self.ast.decls.set_hidden_shadow(ids[i], ids[hidden as usize]);
            }
        }
        // WP-3401: the shadow each shadow's lookup found.
        for (i, r) in img.decls.iter().enumerate() {
            if let Payload::Shadow { named, .. } = r.payload
                && named != NONE
            {
                let _ = self.ast.decls.set_shadow_named(ids[i], ids[named as usize]);
            }
        }
        if let Some((e, computed)) = open.take() {
            self.image_complete_enum(img, &mut tys, &ids, e, computed);
        }
        while let Some((c, _, bits, ri)) = classes.pop() {
            self.image_friends(img, &ids, c, ri);
            self.builder().complete_record_definition(c, DefinitionBits::from_bits(bits));
        }
        // WP-5134: the friend class templates that key a later class
        // template of their namespace, in this unit too.
        for &f in &img.pattern_friend_class_firsts {
            self.list_imported_pattern_friend_class(ids[f as usize]);
        }
        self.image_virtuals(img, &ids);
        self.image_decl_locs(img, &ids, |o| main.get(o));
        self.image_extents(img, &ids, None, files, |o| main.get(o));
        self.image_splits(img, |o| main.get(o));
        self.image_local_externs(img, &ids);
        // The requires-expression parameters, which the types of their
        // requirements may name (WP-1343); then every type before the
        // bodies: a type built while they are holds expressions of its own
        // (WP-1300) that would interleave with theirs, whose ids are
        // consecutive.
        let reqs = self.image_requires(img, &mut tys, &ids, main);
        // Their declaration extents, now that they are built (WP-2091).
        self.image_extents(img, &ids, Some(&reqs.params), files, |o| main.get(o));
        self.image_texprs.req_params.clone_from(&reqs.params);
        if let Some(n) = img.types.len().checked_sub(1) {
            let last = QRef { ty: BUILTINS + 1 + n as u32, quals: 0 };
            let _ = self.image_ty(img, &mut tys, &ids, last);
        }
        // WP-1350: the lambdas' captures, before the bodies that name
        // them (lambdas.rs).
        self.image_lambdas(img, &ids, &params_all, main);
        self.image_clauses(img, &ids, |o| main.get(o));
        let built = self.image_bodies(img, &mut tys, &ids, &params_all, reqs, main);
        self.image_attr_exprs(img, &attr_exprs, &built);
        // WP-1369: after the attributes' expressions (`alignas(A)`).
        self.image_fix_aligned();
        self.image_member_classes(img, &ids);
        self.image_constraints(img, &ids, &built);
        for (friend, target) in dependent_function_friends {
            let f = self.pattern_of(target).unwrap_or(target);
            if let Some(&requires) = self.ast.templates.trailing_requires.get(f) {
                self.ast.decls.set_friend_form_requires(friend, requires);
            }
        }
        self.image_member_constraints(img, &ids);
        self.image_seed_lambda_numbers(img, &ids);
        self.image_written(img, &mut tys, &ids, main);
        self.image_nttp_defaults(&nttp_defaults, &built);
        self.image_late_nx(img, &ids, &built);
        self.image_pattern_inits(img, &mut tys, &ids, main, &built);
        self.image_inherited_defaults(&redecl_templates);
        for (d, cond, msg) in asserts {
            let message = (msg != NONE).then(|| built.expr(msg));
            self.ast.decls.set_static_assert_exprs(d, built.expr(cond), message);
        }
        for (d, string) in asms {
            self.ast.decls.set_file_scope_asm_string(d, built.expr(string));
        }
        for (d, init) in enum_inits {
            self.ast.decls.replace_enumerator_init(d, built.expr(init));
        }
        for (f, width, init) in fields {
            if width != NONE {
                let _ = self.ast.decls.set_field_bit_width(f, built.expr(width));
            }
            if init != NONE {
                let _ = self.ast.decls.set_field_init(f, built.expr(init));
            }
        }
        for (f, i) in ctors {
            let Payload::Function { inits: ci, .. } = &img.decls[i].payload else { continue };
            let class = self.ast.decls.get(f).ctx();
            let bases: Vec<u32> = class
                .and_then(|c| self.ast.decls.record(c))
                .map(|r| self.ast.lists.get(r.bases).to_vec())
                .unwrap_or_default();
            let list: Vec<kiln_ast::decl::CtorInit> = ci
                .iter()
                .map(|x| {
                    let kind = init_kind_of(x.kind);
                    let target = match kind {
                        CtorInitKind::Base => bases.get(x.target as usize).map_or(0, |&g| {
                            let q = self.ast.decls.base_spec(g).ty;
                            q.ty().index()
                        }),
                        CtorInitKind::Field | CtorInitKind::IndirectField => {
                            ids[x.target as usize].index()
                        }
                        CtorInitKind::VirtualBase => {
                            let q = QRef { ty: x.target, quals: 0 };
                            self.image_ty(img, &mut tys, &ids, q).ty().index()
                        }
                        CtorInitKind::Delegating => 0,
                    };
                    kiln_ast::decl::CtorInit {
                        target,
                        kind,
                        written_index: x.written,
                        init: built.expr(x.init),
                        loc: lo(self, x.loc),
                    }
                })
                .collect();
            let _ = self.builder().set_ctor_inits(f, &list);
        }
        for (f, s) in fbodies {
            let _ = self.builder().set_body(f, built.stmt(s));
        }
        self.image_lambda_bodies(img, &ids);
        // A virtual destructor defined in the module: the `operator
        // delete` its deleting destructor calls ([class.dtor]/16), as
        // sema finds it at the definition (WP-1120).
        for (i, r) in img.decls.iter().enumerate() {
            if let Payload::Function { kind: 3, body, .. } = r.payload
                && body != FnBody::None
                && let Some(class) = self.ast.decls.get(ids[i]).ctx()
            {
                self.check_destructor_delete(ids[i], class);
            }
        }
        self.image_bindings(&ids, &bindings, &built);
        for (v, init, eval) in inits {
            if init != NONE {
                let _ = self.builder().set_var_init(v, built.expr(init));
            }
            if eval != NONE && self.ast.decls.begin_eval(v).is_ok() {
                let value = (eval != body::NOT_CONST).then(|| built.consts[eval as usize]);
                self.ast.decls.finish_eval(v, value);
            }
        }
        for &(rec, bits) in &img.eval_rejected_decls {
            self.ast.note_var_eval_rejected(ids[rec as usize], bits);
        }
        for &(f, t) in &img.dependent_member_specs {
            let _ = self.templ.dependent_member_specs.insert(ids[f as usize], ids[t as usize]);
        }
        for (g, p) in img
            .decls
            .iter()
            .flat_map(|d| match &d.payload {
                Payload::Function { params, .. } => params.as_slice(),
                _ => &[],
            })
            .enumerate()
        {
            if p.default != NONE {
                let _ = self.ast.decls.set_default_arg(params_all[g], built.expr(p.default));
            }
        }
        self.image_texprs.pending_defaults.clear();
        for (expr_idx, uses) in &img.deferred_default_uses {
            let e = built.expr(*expr_idx);
            let resolved: Vec<(DeclId, Loc)> =
                uses.iter().map(|&(rec, loc)| (ids[rec as usize], lo(self, loc))).collect();
            self.inst.deferred_default_uses.entry(e).or_default().extend(resolved);
        }
        self.image_fp_inits(img, &ids);
        self.image_written_decls(img, &mut tys, &ids);
        self.image_conv_written(img, &mut tys, &ids);
        self.image_decl_qualifiers(img, &mut tys, &ids);
        self.image_explicit_inst_qualifiers(img, &mut tys, &ids, main);
        self.image_spec_written_args(img, &mut tys, &ids, main);
        self.image_explicit_inst_types(img, &mut tys, &ids, main);
        self.image_alias_converted(img, &mut tys, &ids);
        // The unit's written references (entries, pattern nodes,
        // designators, token-less rows) come before the passes below that
        // make its specializations again (default arguments, initializers,
        // explicit instantiations), as a replay records the pattern's rows
        // before it instantiates: those instantiations then find the
        // pattern's nodes, so a specialization the image does not carry
        // that they reach, at any depth, gets its rows again, and a row the
        // pattern's shadows is never recorded (spec/modules.md §11.11,
        // WP-5042, WP-5044).
        let cx = refs::RefsCtx { ids: &ids, params: &params_all, built: &built, main, files };
        let tl_to = self.ast.written_refs.token_less_mark();
        self.image_refs(img, &mut tys, &cx);
        let tl_units = tl_to..self.ast.written_refs.token_less_mark();
        // A section initializer instantiated while the records were read
        // (a member of placeholder type) came before them: a row of it
        // one of the unit's rows shadows is one replay never records
        // (WP-5042; WP-5041 row 16).
        self.drop_shadowed_token_less(tl_from, tl_to);
        self.image_spec_defaults_and_messages(img, &ids, &params_all, main);
        self.image_explicit_insts(img, &mut tys, &ids, main);
        self.image_mark_specs(img, &ids, main);
        self.image_fn_spec_uses(img, &ids, main);
        for (f, loc) in out_of_line_defaulted {
            self.image_out_of_line_defaulted(f, loc);
        }
        // Defaulted and implicit special members the module used are
        // defined again (spec/modules.md §11.11 "Classes").
        for (f, flags) in defaulted {
            let loc =
                self.ast.decls.get(f).ctx().map_or(Loc::INVALID, |c| self.ast.decls.get(c).loc());
            if flags & DeclFlags::USED.bits() != 0 {
                self.mark_function_referenced_as(f, loc, kiln_ast::odr_uses::OdrUseKind::Imported);
            } else if flags & DeclFlags::REFERENCED.bits() != 0 {
                self.exc_spec_needed(f, loc);
            }
        }
        // Namespace-scope anonymous-union objects are default-initialized once
        // field default member initializers, bodies and implicit special
        // members are restored.
        for (ctx, v, owner) in anon_vars {
            if !self.ast.decls.get(v).has(DeclFlags::INVALID) {
                let next = self.ast.decls.next_id();
                self.ast.modules.set_owner_from(next, owner);
                let saved = std::mem::replace(&mut self.ctx, ctx);
                self.act_on_uninit(v);
                self.ctx = saved;
            }
        }
        // Source-location builtin calls get their values once every
        // declaration and body is built (the function names they need).
        for i in 0..img.bodies.exprs.len() as u32 {
            let e = built.expr(i);
            if self.ast.exprs.get(e).kind() == kiln_ast::expr::ExprKind::SourceLocExpr {
                self.image_source_loc(e);
            }
        }
        for (e, at, ctx, location) in std::mem::take(&mut self.srcloc.image_uses) {
            self.image_source_loc_use(e, at, ctx, location);
        }
        self.image_diagnose_if_rechecks(&built, img.bodies.exprs.len() as u32);
        // Every specialization the unit completed is complete, and its
        // defaulted comparisons are checked: the unit's own row for a
        // member has the routes too (WP-5557).
        self.drop_repeated_cmp_rows(tl_from, tl_units);
        self.module_owner_changed();
    }

    /// The virtual function relations of the image's classes (WP-1120):
    /// the functions each first declaration overrides (a redeclaration
    /// shares its first declaration's list, as `finish_virtual_decl`
    /// does) and each class's key function. Implicit members computed
    /// their own when declared.
    fn image_virtuals(&mut self, img: &Image, ids: &[DeclId]) {
        for (i, r) in img.decls.iter().enumerate() {
            match &r.payload {
                Payload::Function { overrides, .. } if !overrides.is_empty() => {
                    let os: Vec<DeclId> =
                        overrides.iter().map(|&o| self.ast.first(ids[o as usize])).collect();
                    let _ = self.builder().set_overrides(ids[i], &os);
                }
                Payload::Record { def: Some(df), .. } if df.key != NONE => {
                    let _ = self.ast.decls.cold.key_function.insert(ids[i], ids[df.key as usize]);
                }
                _ => {}
            }
        }
        for (i, r) in img.decls.iter().enumerate() {
            if let Payload::Function { .. } = r.payload
                && r.prev != NONE
            {
                let f = ids[i];
                let first = self.ast.first(f);
                if let Some(&l) = self.ast.decls.cold.overrides.get(first)
                    && !self.ast.decls.cold.overrides.contains(f)
                {
                    let _ = self.ast.decls.cold.overrides.insert(f, l);
                }
            }
        }
    }

    /// The constructor, destructor or conversion function name of a
    /// function of kind `kind` in class `ctx` with type `fty`, or an
    /// operator's name, for the special name words; `None` otherwise.
    fn image_special_name(
        &mut self,
        word: u32,
        kind: DeclKind,
        ctx: DeclId,
        fty: QualType,
    ) -> Option<DeclName> {
        let class = || self.ast.decls.get(ctx).ty().map(|q| self.ast.types.canonical(q).ty());
        match word {
            N_CTOR if kind == DeclKind::CXXConstructor => {
                Some(self.ast.names.constructor(class()?))
            }
            N_DTOR if kind == DeclKind::CXXDestructor => Some(self.ast.names.destructor(class()?)),
            N_GUIDE if kind == DeclKind::CXXDeductionGuide => {
                let t = guided_template(&self.ast, Some(fty))?;
                Some(self.ast.names.deduction_guide(t))
            }
            N_CONV if kind == DeclKind::CXXConversion => {
                let ret = match self.ast.types.view(fty.ty()) {
                    TypeView::Function(p) => p.ret(),
                    _ => return None,
                };
                let ret = self.ast.types.canonical(ret);
                Some(self.ast.names.conversion(ret))
            }
            n if (N_OP..N_CTOR).contains(&n) => {
                let op = OverloadedOperator::from_u8(u8::try_from(n - N_OP).ok()?)?;
                Some(DeclName::operator(op))
            }
            _ => None,
        }
    }

    fn image_complete_enum(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        e: DeclId,
        computed: Option<(QRef, QRef)>,
    ) {
        let computed = computed
            .map(|(a, b)| (self.image_ty(img, tys, ids, a), self.image_ty(img, tys, ids, b)));
        let _ = self.builder().complete_enum_definition(e, computed);
    }

    /// Restores the sparse `TypeContext::alias_converted` entries carried by
    /// `img` (WP-5197). An entry whose converted arguments fail to rebuild is
    /// skipped alone.
    fn image_alias_converted(&mut self, img: &Image, tys: &mut Vec<QualType>, ids: &[DeclId]) {
        let error = TemplateArg::ty(QualType::ERROR);
        for row in &img.alias_converted {
            let spec_q = self.image_ty(img, tys, ids, QRef { ty: BUILTINS + 1 + row.ty, quals: 0 });
            let TypeView::TemplateSpecialization {
                args: spec_written,
                underlying: Some(_),
                alias: true,
                ..
            } = self.ast.types.view(spec_q.ty())
            else {
                continue;
            };
            for a in &row.args {
                if let ArgRec::Expr(i, _) = *a {
                    let _ = self.image_texpr_build(img, tys, ids, i);
                }
            }
            let Some(args) = self.image_args_with_packs(img, tys, ids, &row.args, false) else {
                continue;
            };
            let has_error = |l: kiln_ast::ArgListId| self.ast.types.args(l).contains(&error);
            if has_error(args)
                || self.ast.types.args(args).iter().any(|a| match a.view() {
                    kiln_ast::types::ArgView::Pack(l) => has_error(l),
                    _ => false,
                })
            {
                continue;
            }
            let canon = self.ast.types.canonical_args(args);
            self.ast.types.note_alias_converted(
                spec_q.ty(),
                spec_written,
                canon,
                usize::from(row.written),
            );
        }
    }

    /// The type `q` names, building image types in order up to it (each
    /// refers only to earlier ones and to records already built, which
    /// [`decode`] checked).
    fn image_ty(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        q: QRef,
    ) -> QualType {
        let base = if q.ty <= BUILTINS {
            BuiltinType::from_index(q.ty).map_or(QualType::INT, BuiltinType::qual_type)
        } else {
            let j = (q.ty - BUILTINS - 1) as usize;
            while tys.len() <= j {
                self.image_texprs_of(img, tys, ids, tys.len());
                let t = self.image_build_ty(img, &img.types[tys.len()], tys, ids);
                tys.push(t);
            }
            tys[j]
        };
        if q.quals == 0 { base } else { self.ast.types.qualify(base, Quals::from_bits(q.quals)) }
    }

    /// S6: a using-directive nominating namespace `ns` (a first
    /// declaration), as [`Sema::using_directive`] makes one at namespace
    /// scope: in its context's member list and in the lookup tables of
    /// the namespace (or translation unit) it appears in.
    fn image_using_directive(&mut self, h: DeclHead, ns: DeclId) -> DeclId {
        let d = self.ast.decls.push(
            kiln_ast::decl::NewDecl {
                kind: DeclKind::UsingDirective,
                flags: h.flags,
                misc: kiln_ast::decl::DeclMisc::default(),
                name: DeclName::EMPTY,
                ctx: Some(h.ctx),
                loc: h.loc,
                ty: None,
            },
            kiln_ast::decl::Payload::None(kiln_ast::ids::RawId::raw(ns)),
        );
        if self.ast.decls.member_list(h.ctx).is_some() {
            self.ast.decls.append_member(h.ctx, d);
        }
        // An `export` block is transparent: the directive is the
        // enclosing namespace's.
        let mut at = h.ctx;
        for _ in 0..1024 {
            if self.ast.decls.get(at).kind() != DeclKind::Export {
                break;
            }
            match self.ast.decls.get(at).ctx() {
                Some(c) => at = c,
                None => break,
            }
        }
        // A block-scope directive (WP-1343) is the block's, as the
        // parser's: not the function's for later lookups.
        if !self.ast.decls.get(at).kind().is_function() {
            self.ast.add_using_directive(at, ns);
            self.written_walk_prov.udir_decls.clear();
        }
        d
    }

    /// The nested-name-specifier of qualifier `steps`; `ty` builds a
    /// type step's type.
    fn image_nns(
        &mut self,
        img: &Image,
        steps: &[NnsRec],
        ids: &[DeclId],
        ty: &mut dyn FnMut(&mut Self, QRef) -> QualType,
    ) -> Option<NnsId> {
        let mut cur: Option<NnsId> = None;
        for st in steps {
            let n = match *st {
                NnsRec::Global => Nns::Global,
                NnsRec::Ns(d) => match ids.get(d as usize) {
                    Some(&ns) => Nns::Namespace { prefix: cur, ns },
                    None => Nns::Global,
                },
                NnsRec::Ty(q, template_kw) => {
                    Nns::Type { prefix: cur, ty: ty(self, q), template_kw }
                }
                // S6: an alias step, over the namespace it denotes.
                NnsRec::Alias(d) => match ids.get(d as usize) {
                    Some(&alias) => Nns::NamespaceAlias {
                        prefix: cur,
                        alias,
                        ns: self.ast.resolve_alias(alias),
                    },
                    None => Nns::Global,
                },
                NnsRec::Ident(i) => Nns::Identifier {
                    prefix: cur,
                    name: self.intern(img.pnames.get(i as usize).map_or("", String::as_str)),
                },
            };
            cur = Some(self.ast.types.nns(n));
        }
        cur
    }

    /// An exception-specification byte: 5 and 6 are `noexcept(true)` and
    /// `noexcept(false)` with a bool literal, the rest [`exc_spec`]'s.
    fn image_exc_spec(&mut self, exc: u8) -> ExcSpec {
        match exc {
            5 | 6 => {
                let v = exc == 5;
                let lit = self.builder().bool_literal(QualType::BOOL, v, Loc::INVALID);
                let cv = self.int_const(QualType::BOOL, i128::from(v));
                let expr = self.builder().constant_expr(lit, Some(cv));
                let value = if v { NoexceptValue::True } else { NoexceptValue::False };
                ExcSpec::NoexceptExpr { expr, value }
            }
            e => exc_spec(e).unwrap_or_default(),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn image_build_ty(
        &mut self,
        img: &Image,
        t: &TyRec,
        tys: &[QualType],
        ids: &[DeclId],
    ) -> QualType {
        let qt = |s: &mut Self, q: QRef| -> QualType {
            let base = if q.ty <= BUILTINS {
                BuiltinType::from_index(q.ty).map_or(QualType::INT, BuiltinType::qual_type)
            } else {
                tys[(q.ty - BUILTINS - 1) as usize]
            };
            if q.quals == 0 { base } else { s.ast.types.qualify(base, Quals::from_bits(q.quals)) }
        };
        let decl_ty = |s: &Self, d: u32| {
            ids.get(d as usize).and_then(|&x| s.ast.decls.get(x).ty()).unwrap_or(QualType::INT)
        };
        match t {
            TyRec::Pointer(q) => {
                let q = qt(self, *q);
                self.ast.types.pointer_to(q)
            }
            TyRec::LRef(q) => {
                let q = qt(self, *q);
                self.ast.types.lvalue_ref_to(q)
            }
            TyRec::RRef(q) => {
                let q = qt(self, *q);
                self.ast.types.rvalue_ref_to(q)
            }
            TyRec::CArray(q, n) => {
                let q = qt(self, *q);
                self.ast.types.constant_array(q, *n, None)
            }
            TyRec::IArray(q) => {
                let q = qt(self, *q);
                self.ast.types.incomplete_array(q)
            }
            TyRec::Paren(q) => {
                let q = qt(self, *q);
                self.ast.types.paren_type(q)
            }
            TyRec::Elab(k, q) => {
                let q = qt(self, *q);
                let k = tag_keyword(*k).unwrap_or_default();
                self.ast.types.elaborated(k, None, q)
            }
            TyRec::ElabQ(k, steps, q) => {
                let cur = self.image_nns(img, steps, ids, &mut |s, q| qt(s, q));
                let q = qt(self, *q);
                let k = tag_keyword(*k).unwrap_or_default();
                self.ast.types.elaborated(k, cur, q)
            }
            TyRec::Func { ret, params, info, exc, nx, abis } => {
                let r = qt(self, *ret);
                let ps: Vec<QualType> = params.iter().map(|&p| qt(self, p)).collect();
                let exc = self.image_func_exc(*exc, *nx);
                let mut info = FuncInfo::from_bits(*info);
                if !abis.is_empty() {
                    let list: Vec<ParamAbi> = abis.iter().map(|&a| ParamAbi::from_u8(a)).collect();
                    info = info.with_param_abis(self.ast.types.intern_param_abis(&list));
                }
                self.fn_type(r, &ps, info, exc)
            }
            TyRec::Enum(d) | TyRec::Typedef(d) | TyRec::Record(d) | TyRec::Ttp(d) => {
                decl_ty(self, *d)
            }
            TyRec::QArray(c, q) => {
                let q = qt(self, *q);
                self.ast.types.qualify(q, Quals::from_bits(*c))
            }
            TyRec::Sugar(k) if *k >= predef::SUGAR_VA_RECORD => self.image_predef_sugar(*k),
            TyRec::Sugar(k) => {
                self.image_sugar()[usize::from(*k).min(5)].unwrap_or(QualType::ERROR)
            }
            TyRec::Tst { template, args, under } => {
                let args: Vec<TemplateArg> = args
                    .iter()
                    .map(|a| {
                        let ty = qt(self, a.q());
                        self.image_targ(ids, ty, a)
                    })
                    .collect();
                let under = under.map(|u| qt(self, u));
                let tmpl = ids.get(*template as usize).copied().unwrap_or(self.ast.tu);
                let alias = self.ast.decls.get(tmpl).kind() == DeclKind::TypeAliasTemplate;
                let name = self.image_tst_name(tmpl);
                let list = self.ast.types.arg_list(&args);
                self.ast.types.template_specialization(name, list, under, alias)
            }
            TyRec::Injected(t) => match ids.get(*t as usize) {
                // A partial specialization's (WP-1283).
                Some(&p) if self.ast.partial_spec_info(p).is_some() => {
                    self.partial_injected_type(p).unwrap_or(QualType::INT)
                }
                Some(&t) => self.injected_type_of(t).unwrap_or(QualType::INT),
                None => QualType::INT,
            },
            TyRec::Pack(q) => {
                let q = qt(self, *q);
                self.ast.types.pack_expansion(q, None)
            }
            TyRec::Complex(q) => {
                let q = qt(self, *q);
                self.ast.types.complex(q)
            }
            TyRec::CanonTtp(depth, index, pack) => {
                QualType::unqual(self.ast.types.canon_template_type_parm(*depth, *index, *pack))
            }
            TyRec::Auto(k) => {
                let kw = if *k & 1 != 0 { AutoKeyword::DecltypeAuto } else { AutoKeyword::Auto };
                let deduced = (*k & 2 != 0).then_some(QualType::DEPENDENT);
                self.ast.types.auto_type(kw, deduced, None, None, false)
            }
            TyRec::Placeholder { k, deduced, concept, args } => {
                let kw = if *k & 1 != 0 { AutoKeyword::DecltypeAuto } else { AutoKeyword::Auto };
                let deduced = deduced
                    .map(|q| if q == DEDUCED_DEP { QualType::DEPENDENT } else { qt(self, q) });
                let concept =
                    (*concept != NONE).then(|| ids.get(*concept as usize).copied()).flatten();
                let args = (concept.is_some() && !args.is_empty()).then(|| {
                    let args: Vec<TemplateArg> = args
                        .iter()
                        .map(|a| {
                            let ty = qt(self, a.q());
                            self.image_arg(ty, a)
                        })
                        .collect();
                    self.ast.types.arg_list(&args)
                });
                self.ast.types.auto_type(kw, deduced, concept, args, *k & 2 != 0)
            }
            TyRec::Atomic(q) => {
                let q = qt(self, *q);
                self.ast.types.atomic(q)
            }
            TyRec::TypedefAs(d, q) => {
                let q = qt(self, *q);
                match ids.get(*d as usize) {
                    Some(&x) => QualType::unqual(self.ast.types.typedef_type(x, q)),
                    None => QualType::ERROR,
                }
            }
            TyRec::Subst { repl, assoc, index, pack } => {
                let r = qt(self, *repl);
                let a = ids.get(*assoc as usize).copied().unwrap_or(self.ast.tu);
                let pack = pack.checked_sub(1);
                self.ast.types.subst_template_type_parm(r, a, *index, pack)
            }
            TyRec::Dep(d) => self.image_dep_ty(img, d, ids, &mut |s, q| qt(s, q)),
            TyRec::Ex(x) => self.image_ex_ty(x, &mut |s, q| qt(s, q)),
        }
    }
}

/// Restores the monotone flags an image carries for `d`. A `USED` bit is
/// the image's use mark, replayed on the declaration it marked
/// (spec/sema.md §5.2 "Odr-use records": kind `Imported`).
fn image_flags(s: &mut Sema<'_, '_>, d: DeclId, flags: u8) {
    if flags & DeclFlags::USED.bits() != 0 {
        s.mark_used_on(d, None, kiln_ast::odr_uses::OdrUseKind::Imported);
    }
    if flags & DeclFlags::REFERENCED.bits() != 0 {
        s.ast.decls.set_flags(d, DeclFlags::REFERENCED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_lines)] // a literal image covering every record and type kind
    pub(super) fn sample() -> Image {
        let q = |ty| QRef { ty, quals: 0 };
        let int = BuiltinType::Int as u32;
        Image {
            main: "m.cppm".into(),
            files: vec![FileRec {
                name: "m.cppm".into(),
                path: "/m.cppm".into(),
                len: 4096,
                hash: 0,
                system: false,
                text: None,
                lines: Vec::new(),
            }],
            slocs: vec![SlocRec::File { file: 0, from: NONE, marks: Vec::new() }],
            module: "m".into(),
            kw: 0,
            name_loc: 7,
            preamble: NONE,
            names: ["ns", "f", "E", "a", "T", "v", "g"].map(String::from).to_vec(),
            gated: Vec::new(),
            pnames: ["x", "p", "y", "L"].map(String::from).to_vec(),
            types: vec![
                TyRec::Func {
                    ret: q(int),
                    params: vec![q(int)],
                    info: 0,
                    exc: 0,
                    nx: NONE,
                    abis: Vec::new(),
                },
                TyRec::Enum(3),
                TyRec::Pointer(QRef { ty: BUILTINS + 2, quals: 1 }),
            ],
            decls: vec![
                DeclRec {
                    flags: 0,
                    owner: 1,
                    access: 0,
                    name: 0,
                    ctx: NONE,
                    lexical: NONE,
                    loc: 20,
                    prev: NONE,
                    payload: Payload::Namespace,
                },
                DeclRec {
                    flags: 0,
                    owner: 1,
                    access: 0,
                    name: NONE,
                    ctx: 0,
                    lexical: NONE,
                    loc: 30,
                    prev: NONE,
                    payload: Payload::Export,
                },
                DeclRec {
                    flags: 4,
                    owner: 3,
                    access: 0,
                    name: 1,
                    ctx: 1,
                    lexical: NONE,
                    loc: 40,
                    prev: NONE,
                    payload: Payload::Function {
                        kind: 0,
                        deferred: false,
                        inits: vec![],
                        overrides: vec![],
                        ty: q(BUILTINS + 1),
                        spec: 0,
                        params: vec![ParamRec {
                            name: 0,
                            loc: 46,
                            ty: q(int),
                            pflags: 0x100,
                            flags: 0,
                            default: NONE,
                            orig: None,
                        }],
                        body: FnBody::Braces(50, 51),
                    },
                },
                DeclRec {
                    flags: 0,
                    owner: 3,
                    access: 0,
                    name: 2,
                    ctx: 1,
                    lexical: NONE,
                    loc: 60,
                    prev: NONE,
                    payload: Payload::Enum {
                        scoped: 1,
                        fixed: Some((q(int), q(int))),
                        def: Some(None),
                    },
                },
                DeclRec {
                    flags: 0,
                    owner: 3,
                    access: 0,
                    name: 3,
                    ctx: 3,
                    lexical: NONE,
                    loc: 70,
                    prev: NONE,
                    payload: Payload::Enumerator { ty: q(int), value: Some(-3), init: NONE },
                },
                DeclRec {
                    flags: 0,
                    owner: 3,
                    access: 0,
                    name: 4,
                    ctx: 1,
                    lexical: NONE,
                    loc: 80,
                    prev: NONE,
                    payload: Payload::Typedef { alias: true, underlying: q(BUILTINS + 3) },
                },
                DeclRec {
                    flags: 0,
                    owner: 1,
                    access: 0,
                    name: 5,
                    ctx: 0,
                    lexical: LEX_TU,
                    loc: 90,
                    prev: NONE,
                    payload: Payload::Var {
                        ty: q(BUILTINS + 3),
                        spec: 2,
                        init: NONE,
                        eval: NONE,
                        local_index: NONE,
                    },
                },
                // constexpr int g(int p = 7) { int y = p; return 7 + y; } L:
                DeclRec {
                    flags: 0,
                    owner: 3,
                    access: 0,
                    name: 6,
                    ctx: 1,
                    lexical: NONE,
                    loc: 100,
                    prev: NONE,
                    payload: Payload::Function {
                        kind: 0,
                        deferred: false,
                        inits: vec![],
                        overrides: vec![],
                        ty: q(BUILTINS + 1),
                        spec: 0x18,
                        params: vec![ParamRec {
                            name: 1,
                            loc: 102,
                            ty: q(int),
                            pflags: 0x100,
                            flags: 4,
                            default: 0,
                            orig: None,
                        }],
                        body: FnBody::Stmt(2),
                    },
                },
                DeclRec {
                    flags: 4,
                    owner: 3,
                    access: 0,
                    name: 2,
                    ctx: 7,
                    lexical: NONE,
                    loc: 106,
                    prev: NONE,
                    payload: Payload::Var {
                        ty: q(int),
                        spec: 0,
                        init: 1,
                        eval: NONE,
                        local_index: 0,
                    },
                },
                DeclRec {
                    flags: 0,
                    owner: 3,
                    access: 0,
                    name: 3,
                    ctx: 7,
                    lexical: NONE,
                    loc: 130,
                    prev: NONE,
                    payload: Payload::Label,
                },
            ],
            bodies: Bodies {
                consts: vec![body::ConstRec::Int {
                    ty: q(int),
                    signed: true,
                    width: 32,
                    words: vec![7],
                }],
                strings: vec![(0, b"hi".to_vec())],
                exprs: vec![
                    // 7 (a wide literal)
                    body::ExprRec {
                        kind: 0,
                        bits: 0x10,
                        aux: 0,
                        cold: 0,
                        deps: 0,
                        ty: q(int),
                        loc: 101,
                        words: vec![0],
                    },
                    // p
                    body::ExprRec {
                        kind: 7,
                        bits: 1,
                        aux: 0,
                        cold: 1,
                        deps: 0,
                        ty: q(int),
                        loc: 107,
                        words: vec![body::PARAM, 0, NONE, 0, 108],
                    },
                    // 7 + y (the operands' shapes only matter to Sema)
                    body::ExprRec {
                        kind: 10,
                        bits: 0,
                        aux: 0,
                        cold: 0,
                        deps: 0,
                        ty: q(int),
                        loc: 110,
                        words: vec![0, 1],
                    },
                ],
                stmts: vec![
                    body::StmtRec { kind: 1, aux: 0, loc: 105, words: vec![1, 8] },
                    body::StmtRec { kind: 14, aux: 0, loc: 109, words: vec![2, NONE] },
                    body::StmtRec { kind: 0, aux: 0, loc: 104, words: vec![2, 0, 1, 120] },
                ],
                fp: Vec::new(),
                stmt_opers: Vec::new(),
            },
            attrs: attrs::Attrs::default(),
            scopes: scope::Scopes::default(),
            cspecs: classtempl::ClassSpecs::default(),
            declocs: declocs::DeclLocs::default(),
            extents: extents::Extents::default(),
            clauses: clauses::Clauses::default(),
            splits: Vec::new(),
            eval_rejected_decls: Vec::new(),
            dependent_member_specs: Vec::new(),
            pattern_friend_links: Vec::new(),
            pattern_friend_firsts: Vec::new(),
            pattern_friend_class_firsts: Vec::new(),
            deferred_default_uses: Vec::new(),
            alias_converted: Vec::new(),
            refs: refs::Refs::default(),
            explinsts: explinst::ExplInsts::default(),
            patinits: patinit::PatInits::default(),
            defcmps: defcmp::DefCmps::default(),
            lheads: latedef::LateHeads::default(),
            fexpl: varspec::FnExplDecls::default(),
            fsuses: fnspec::FnSpecUses::default(),
            dedup: dedup::Dedup::default(),
            lambdas: lambdas::Lambdas::default(),
            psels: psel::PartialSels::default(),
            fsugar: fnsugar::FnSugars::default(),
            mclasses: specbase::MemberClasses::default(),
            fp_inits: Vec::new(),
            written_decls: Vec::new(),
            conv_written: Vec::new(),
            decl_qualifiers: Vec::new(),
            explicit_inst_qualifiers: Vec::new(),
            spec_written_args: Vec::new(),
            explicit_inst_types: Vec::new(),
            cons: constraints::Constraints::default(),
            reqs: requires::ReqBodies::default(),
            written: Vec::new(),
            nested: Vec::new(),
            lexterns: localexterns::LocalExterns::default(),
            texprs: Vec::new(),
            late_nx: Vec::new(),
        }
    }

    #[test]
    fn round_trip() {
        let mut img = sample();
        img.gated = gated_names(&img);
        assert!(!img.gated.is_empty());
        let bytes = encode(&img);
        assert_eq!(decode(&bytes), Ok(img));
        // Version 225, without the candidates of successful calls (WP-5763).
        let old = [&225u32.to_le_bytes()[..], &bytes[4..]].concat();
        assert_eq!(decode(&old), bad("unsupported version"));
    }

    #[test]
    fn rejects_out_of_order_references() {
        let mut img = sample();
        // A type naming a record that follows its first user.
        img.decls.swap(2, 3);
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        img.decls[4].ctx = 2; // an enumerator outside its enumeration
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        img.decls[2].prev = 1; // a function redeclaring an export
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        img.bodies.exprs[2].words = vec![2, 1]; // an operand naming itself
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        img.bodies.stmts[0].words = vec![1, 6]; // a declaration statement of a global
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        img.bodies.stmts[2].words = vec![2, 0, 2, 120]; // a block containing itself
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        if let Payload::Function { body, .. } = &mut img.decls[7].payload {
            *body = FnBody::Stmt(1); // not a compound statement
        }
        assert!(decode(&encode(&img)).is_err());
        let mut img = sample();
        img.decls[9].ctx = 0; // a label outside a function
        assert!(decode(&encode(&img)).is_err());
    }

    /// Stage S3: `sample` plus classes. `struct B {}; struct S : B { int m;
    /// S() : B(), m(7) {} };` with S's implicit destructor, and a
    /// variable of type `ns::S`.
    fn class_sample() -> Image {
        let q = |ty| QRef { ty, quals: 0 };
        let int = BuiltinType::Int as u32;
        let void = BuiltinType::Void as u32;
        let mut img = sample();
        let base = img.names.len() as u32;
        img.names.extend(["B", "S", "m", "w"].map(String::from));
        let t = BUILTINS + 1 + img.types.len() as u32;
        img.types.extend([
            TyRec::Record(10),
            TyRec::Record(11),
            TyRec::Func {
                ret: q(void),
                params: vec![],
                info: 0,
                exc: 0,
                nx: NONE,
                abis: Vec::new(),
            },
            TyRec::ElabQ(0, vec![NnsRec::Ns(0)], q(t + 1)),
        ]);
        let head = |name, ctx, access, loc, payload| DeclRec {
            flags: 0,
            owner: 3,
            access,
            name,
            ctx,
            lexical: NONE,
            loc,
            prev: NONE,
            payload,
        };
        let def = |end, bases| Payload::Record {
            tag: 0,
            def: Some(RecDef { bits: 0, end, key: NONE, bases, friends: vec![] }),
        };
        img.decls.extend([
            head(base, 1, 0, 200, def(11, vec![])),
            head(
                base + 1,
                1,
                0,
                210,
                def(14, vec![BaseRec { ty: q(t), loc: 212, access: 0, virt: false, pack: false }]),
            ),
            head(
                base + 2,
                11,
                1,
                214,
                Payload::Field { ty: q(int), flags: 0, width: NONE, init: NONE },
            ),
            head(
                N_CTOR,
                11,
                1,
                216,
                Payload::Function {
                    kind: 2,
                    deferred: false,
                    overrides: vec![],
                    inits: vec![
                        InitRec { kind: 0, target: 0, written: 0, init: 0, loc: 220 },
                        InitRec { kind: 2, target: 12, written: 1, init: 0, loc: 224 },
                    ],
                    ty: q(t + 2),
                    spec: 0,
                    params: vec![],
                    body: FnBody::Braces(230, 231),
                },
            ),
            head(NONE, 11, 1, 210, Payload::Implicit { kind: 5 }),
            head(
                base + 3,
                1,
                0,
                240,
                Payload::Var { ty: q(t + 3), spec: 0, init: NONE, eval: NONE, local_index: NONE },
            ),
        ]);
        img
    }

    #[test]
    fn class_round_trip() {
        let img = class_sample();
        assert_eq!(decode(&encode(&img)), Ok(img));
    }

    /// [special]/6 (WP-1109, WP-1119): a class's `NONTRIVIAL_*` bits
    /// (57-61) and a special member's `not_selected` round-trip; a class
    /// bit past them is still an error.
    #[test]
    fn carries_eligibility_bits() {
        use kiln_ast::decl::DefinitionBits as B;
        let nontrivial = B::NONTRIVIAL_DEFAULT_CTOR.bits()
            | B::NONTRIVIAL_COPY_CTOR.bits()
            | B::NONTRIVIAL_MOVE_CTOR.bits()
            | B::NONTRIVIAL_COPY_ASSIGN.bits()
            | B::NONTRIVIAL_MOVE_ASSIGN.bits();
        assert_eq!(DEF_BITS & nontrivial, nontrivial);
        let set_bits = |i: &mut Image, v: u64| {
            if let Payload::Record { def: Some(d), .. } = &mut i.decls[11].payload {
                d.bits = v;
            }
        };
        let spec = FnSpec::new().with_not_selected(true);
        assert_eq!(fn_spec(spec.bits()), Some(spec));
        // A computed exception specification (WP-2505).
        let computed = FnSpec::new().with_exc_spec_computed(true);
        assert_eq!(fn_spec(computed.bits()), Some(computed));
        let spec = spec.with_written_attrs(true).with_other_written_attrs(true);
        assert_eq!(fn_spec(spec.bits()), Some(spec));
        assert_eq!(fn_spec(1 << 28), None, "an uncarried bit");
        let mut img = class_sample();
        set_bits(&mut img, nontrivial | B::TRIVIAL_DEFAULT_CTOR.bits());
        if let Payload::Function { spec: s, .. } = &mut img.decls[13].payload {
            *s = spec.bits();
        }
        assert_eq!(decode(&encode(&img)), Ok(img));
        let mut img = class_sample();
        // A bit the image never carries (bits 62 and 63 are its own,
        // `selfbase::BASES_SELF` and `BASES_AFTER`, since WP-1360).
        set_bits(&mut img, B::BEING_DEFINED.bits());
        assert!(decode(&encode(&img)).is_err());
    }

    /// spec/ast.md §18.9.1 (WP-3919): the `conv_written` section's rows
    /// are function records in ascending order, each once; anything else
    /// is an error.
    #[test]
    fn rejects_corrupt_conv_written() {
        let int = QRef { ty: BuiltinType::Int as u32, quals: 0 };
        let mut img = sample();
        img.conv_written = vec![(2, int), (7, int)];
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let corrupt: [(&str, Vec<(u32, QRef)>); 4] = [
            ("out of order", vec![(7, int), (2, int)]),
            ("twice", vec![(2, int), (2, int)]),
            ("not a function", vec![(2, int), (6, int)]),
            ("record out of range", vec![(2, int), (NONE, int)]),
        ];
        for (what, rows) in corrupt {
            let mut img = sample();
            img.conv_written = rows;
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    /// spec/modules.md §11.11 "Part 2a" (stage S3): a class record that
    /// is malformed or inconsistent with its class is an error.
    #[test]
    fn rejects_corrupt_class_records() {
        type Corrupt = (&'static str, fn(&mut Image));
        let corrupt: [Corrupt; 13] = [
            ("implicit kind", |i| i.decls[14].payload = Payload::Implicit { kind: 7 }),
            ("duplicate implicit", |i| {
                let d = i.decls[14].clone();
                i.decls.insert(15, d);
            }),
            ("implicit inside its class", |i| i.decls[13].payload = Payload::Implicit { kind: 0 }),
            ("field outside a class", |i| i.decls[12].ctx = 1),
            ("namespace-scope access", |i| i.decls[10].access = 1),
            ("end before the record", |i| set_end(i, 11, 11)),
            ("end past the parent", |i| set_end(i, 11, 99)),
            ("base access", |i| set_base(i, |b| b.access = 4)),
            ("base not a class", |i| set_base(i, |b| b.ty.ty = BuiltinType::Int as u32)),
            ("base of itself", |i| set_base(i, |b| b.ty.ty = BUILTINS + 1 + 4)),
            ("base init position", |i| set_init(i, 0, 1)),
            ("field init target", |i| set_init(i, 1, 10)),
            ("constructor name", |i| i.decls[13].name = i.names.len() as u32 - 1),
        ];
        for (what, f) in corrupt {
            let mut img = class_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
        // A qualifier naming a class as a namespace, and `::` after
        // another step.
        let mut img = class_sample();
        img.types[6] = TyRec::ElabQ(0, vec![NnsRec::Ns(10)], QRef { ty: BUILTINS + 5, quals: 0 });
        assert!(decode(&encode(&img)).is_err());
        let mut img = class_sample();
        img.types[6] = TyRec::ElabQ(
            0,
            vec![NnsRec::Ns(0), NnsRec::Global],
            QRef { ty: BUILTINS + 5, quals: 0 },
        );
        assert!(decode(&encode(&img)).is_err());
    }

    /// `class_sample` with S's constructor turned into a virtual member
    /// function `w` (WP-1120): S's key function, overriding the implicit
    /// destructor record (any first declaration of a method, destructor
    /// or implicit destructor is a valid target), over a virtual base.
    fn virtual_sample() -> Image {
        let mut img = class_sample();
        let w = img.names.len() as u32 - 1;
        img.decls[13].name = w;
        if let Payload::Function { kind, inits, overrides, spec, .. } = &mut img.decls[13].payload {
            *kind = 1;
            inits.clear();
            *overrides = vec![14];
            *spec = FnSpec::new().with_virtual(true).with_override(true).bits();
        }
        if let Payload::Record { def: Some(df), .. } = &mut img.decls[11].payload {
            df.key = 13;
            df.bases[0].virt = true;
        }
        img
    }

    /// [class.virtual], [class.mi]/4 (WP-1120): virtual functions, the
    /// functions they override, a key function and a virtual base
    /// round-trip, with the virt-specifier and `pure` bits; a malformed
    /// relation is an error.
    #[test]
    fn carries_virtual_records() {
        type Corrupt = (&'static str, fn(&mut Image));
        fn set_key(i: &mut Image, k: u32) {
            if let Payload::Record { def: Some(df), .. } = &mut i.decls[11].payload {
                df.key = k;
            }
        }
        fn set_ovr(i: &mut Image, o: Vec<u32>) {
            if let Payload::Function { overrides, .. } = &mut i.decls[13].payload {
                *overrides = o;
            }
        }
        let spec = FnSpec::new()
            .with_virtual(true)
            .with_pure(true)
            .with_override(true)
            .with_final(true)
            .with_virtual_written(true);
        assert_eq!(fn_spec(spec.bits()), Some(spec));
        let img = virtual_sample();
        assert_eq!(decode(&encode(&img)), Ok(img));
        let corrupt: [Corrupt; 6] = [
            ("key outside the class", |i| set_key(i, 14)),
            ("key not a function", |i| set_key(i, 12)),
            ("overrides itself", |i| set_ovr(i, vec![13])),
            ("overrides a field", |i| set_ovr(i, vec![12])),
            ("overrides past the image", |i| set_ovr(i, vec![99])),
            ("overrides on a redeclaration", |i| i.decls[13].prev = 0),
        ];
        for (what, f) in corrupt {
            let mut img = virtual_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
        // A virtual base flag byte other than 0 or 1.
        let mut bytes = encode(&virtual_sample());
        let good = bytes.clone();
        let mut img = virtual_sample();
        set_base(&mut img, |b| b.virt = false);
        let plain = encode(&img);
        let at = good.iter().zip(&plain).position(|(a, b)| a != b).unwrap();
        bytes[at] = 2;
        assert!(decode(&bytes).is_err());
    }

    fn set_end(img: &mut Image, r: usize, end: u32) {
        if let Payload::Record { def: Some(df), .. } = &mut img.decls[r].payload {
            df.end = end;
        }
    }

    fn set_base(img: &mut Image, f: fn(&mut BaseRec)) {
        if let Payload::Record { def: Some(df), .. } = &mut img.decls[11].payload {
            f(&mut df.bases[0]);
        }
    }

    fn set_init(img: &mut Image, k: usize, target: u32) {
        if let Payload::Function { inits, .. } = &mut img.decls[13].payload {
            inits[k].target = target;
        }
    }

    /// [module.import] / spec/modules.md §11.11 "Part 2a": a damaged image
    /// (truncated, flipped bytes, corrupt lengths) is an error, never a
    /// panic.
    #[test]
    fn fuzz_never_panics() {
        fuzz(&encode(&sample()));
        fuzz(&encode(&class_sample()));
        fuzz(&encode(&template_sample()));
        fuzz(&encode(&extents_sample()));
    }

    fn extents_sample() -> Image {
        let mut img = sample();
        img.files = vec![FileRec {
            name: "m.cppm".to_owned(),
            path: "/tmp/m.cppm".to_owned(),
            len: 200,
            hash: 1,
            system: false,
            text: None,
            lines: Vec::new(),
        }];
        img.slocs = vec![
            SlocRec::File { file: 0, from: NONE, marks: Vec::new() },
            SlocRec::Macro { spelling: 10, len: 5, exp: [20, 25], name: [20, 22] },
        ];
        let mut locs = [NONE; 11];
        locs[0] = 10;
        locs[1] = 40;
        locs[10] = 35;
        img.extents.entries = vec![
            (0, NONE, locs, 1, extents::RangeVerdict::OkSameAsFull),
            (1, NONE, locs, 1, extents::RangeVerdict::Ok { file: 0, start: 50, end: 90 }),
            (2, NONE, locs, 1, extents::RangeVerdict::SpansFiles),
            (3, NONE, locs, 1, extents::RangeVerdict::Imported),
            (4, NONE, locs, 1, extents::RangeVerdict::StaleFile),
        ];
        img
    }

    #[test]
    fn extent_verdicts_compact_encoding_and_validation() {
        type Corrupt = (&'static str, fn(&mut Image));
        let img = extents_sample();
        let encoded = encode(&img);
        assert_eq!(decode(&encoded), Ok(img.clone()));

        // `OkSameAsFull` saves 12 bytes compared to explicit `Ok { file, start, end }`.
        let mut explicit = img.clone();
        explicit.extents.entries[0].4 = extents::RangeVerdict::Ok { file: 0, start: 10, end: 40 };
        assert_eq!(encode(&explicit).len(), encoded.len() + 12);

        // Corrupt `OkSameAsFull` cases must all be rejected cleanly.
        let cases: [Corrupt; 4] = [
            ("full is NONE", |i| {
                i.extents.entries[0].2[0] = NONE;
            }),
            ("full lo > hi", |i| {
                i.extents.entries[0].2[0] = 50;
                i.extents.entries[0].2[1] = 20;
            }),
            ("full crosses past file len into macro sloc", |i| {
                i.extents.entries[0].2[0] = 190;
                i.extents.entries[0].2[1] = 202;
            }),
            ("full lies in a macro sloc", |i| {
                // Record 0 covers 0..=200, so record 1 (Macro) starts at 201.
                i.extents.entries[0].2[0] = 201;
                i.extents.entries[0].2[1] = 204;
            }),
        ];
        for (why, mutate) in cases {
            let mut bad = img.clone();
            mutate(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{why}");
        }
    }

    /// Stage S6: `sample` plus, at global scope, `export using ns::f;`
    /// (with its shadow), `export namespace na = ns;`, `export using
    /// enum ns::E;`, `using namespace ns;`, `export using na::v;` (an
    /// alias step) and a shadow of the first shadow.
    fn using_sample() -> Image {
        let mut img = sample();
        let na = img.names.len() as u32;
        img.names.push("na".into());
        let rec = |name, payload| DeclRec {
            flags: 0,
            owner: 3,
            access: 0,
            name,
            ctx: NONE,
            lexical: NONE,
            loc: 200,
            prev: NONE,
            payload,
        };
        img.decls.extend([
            rec(1, Payload::Using { steps: vec![NnsRec::Ns(0)] }),
            rec(1, Payload::Shadow { target: 2, using: 10, hidden: NONE, named: NONE }),
            rec(na, Payload::NsAlias { target: 0 }),
            rec(2, Payload::UsingEnum { e: 3 }),
            rec(NONE, Payload::UsingDir { ns: 0 }),
            rec(5, Payload::Using { steps: vec![NnsRec::Global, NnsRec::Alias(12)] }),
            rec(5, Payload::Shadow { target: 6, using: 15, hidden: NONE, named: NONE }),
            rec(1, Payload::Shadow { target: 11, using: NONE, hidden: NONE, named: 11 }),
        ]);
        img.decls[14].owner = 1;
        img.gated = gated_names(&img);
        img
    }

    /// The shadows of function 2 (`f`): 19 of `using na::f;` (18), found
    /// through the namespace-scope shadow 11, and 21 of `using na::v;`
    /// (20), found through 16. 23 is the shadow of enumerator `a` that
    /// `using enum E;` (22) of the same function makes. 24 and 25 are
    /// `using na::f;` and its shadow in function 7 (`g`).
    fn local_sample() -> Image {
        let mut img = using_sample();
        assert_eq!(img.decls.len(), 18);
        let at = img.pnames.len() as u32;
        img.pnames.extend(["f", "v", "E", "a"].map(String::from));
        let rec = |name: u32, ctx, payload| DeclRec {
            flags: 0,
            owner: 3,
            access: 0,
            name: at + name,
            ctx,
            lexical: NONE,
            loc: 210,
            prev: NONE,
            payload,
        };
        let using = || Payload::Using { steps: vec![NnsRec::Ns(0)] };
        let shadow = |target, using, named| Payload::Shadow { target, using, hidden: NONE, named };
        img.decls.extend([
            rec(0, 2, using()),
            rec(0, 2, shadow(2, 18, 11)),
            rec(1, 2, using()),
            rec(1, 2, shadow(6, 20, 16)),
            rec(2, 2, Payload::UsingEnum { e: 3 }),
            rec(3, 2, shadow(4, 22, NONE)),
            rec(0, 7, using()),
            rec(0, 7, shadow(2, 24, NONE)),
        ]);
        img
    }

    /// The links of a block-scope shadow (WP-6501): its using-declaration,
    /// the namespace-scope shadow its lookup found, no previous declaration
    /// and no hiding member. A damaged one is an error.
    #[test]
    fn local_shadow_links() {
        type Corrupt = (&'static str, fn(&mut Image));
        /// The links of the shadow of `using na::v;`.
        fn set(i: &mut Image, using: u32, named: u32) {
            i.decls[21].payload = Payload::Shadow { target: 6, using, hidden: NONE, named };
        }
        let img = local_sample();
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        // No list: a shadow without its using-declaration.
        let mut img = local_sample();
        img.decls[21].payload =
            Payload::Shadow { target: 6, using: NONE, hidden: NONE, named: NONE };
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let corrupt: [Corrupt; 24] = [
            ("using: another name of the function", |i| set(i, 18, 16)),
            ("using: itself", |i| set(i, 21, 16)),
            ("using: a later one", |i| set(i, 22, 16)),
            ("using: a later one of the name", |i| {
                // `using na::v;` again and its shadow.
                i.decls[22].name = i.decls[20].name;
                i.decls[22].payload = Payload::Using { steps: vec![NnsRec::Ns(0)] };
                i.decls[23].name = i.decls[20].name;
                i.decls[23].payload =
                    Payload::Shadow { target: 6, using: 22, hidden: NONE, named: 16 };
                assert_eq!(decode(&encode(i)).as_ref(), Ok(&*i));
                set(i, 22, 16);
            }),
            ("using: another function's", |i| {
                i.decls[25].payload =
                    Payload::Shadow { target: 2, using: 18, hidden: NONE, named: NONE };
            }),
            ("using: a namespace's", |i| set(i, 15, 16)),
            ("using: a shadow", |i| set(i, 19, 16)),
            ("using: no record", |i| set(i, 4000, 16)),
            ("using: an enumeration's, not of an enumerator", |i| {
                // The using-enum-declaration, its shadow, then `v`'s two.
                i.decls[20..24].rotate_left(2);
                i.decls[21].payload =
                    Payload::Shadow { target: 4, using: 20, hidden: NONE, named: NONE };
                i.decls[23].payload =
                    Payload::Shadow { target: 6, using: 22, hidden: NONE, named: NONE };
                assert_eq!(decode(&encode(i)).as_ref(), Ok(&*i));
                i.decls[23].payload =
                    Payload::Shadow { target: 6, using: 20, hidden: NONE, named: NONE };
            }),
            ("named: another name", |i| set(i, 20, 11)),
            ("named: itself", |i| set(i, 20, 21)),
            ("named: a later one", |i| set(i, 20, 23)),
            ("named: a later one of the name", |i| {
                let again = i.decls[16].clone();
                i.decls.push(again);
                assert_eq!(decode(&encode(i)).as_ref(), Ok(&*i));
                set(i, 20, 26);
            }),
            ("named: another function's of the name", |i| {
                // `f` has one index in `pnames` and in `names`.
                let at = i.names.len().max(i.pnames.len());
                i.names.resize(at + 1, "f".to_owned());
                i.pnames.resize(at + 1, "f".to_owned());
                for d in [18, 19, 24, 25] {
                    i.decls[d].name = at as u32;
                }
                assert_eq!(decode(&encode(i)).as_ref(), Ok(&*i));
                i.decls[25].payload =
                    Payload::Shadow { target: 2, using: 24, hidden: NONE, named: 19 };
            }),
            ("named: another function's", |i| {
                i.decls[25].payload =
                    Payload::Shadow { target: 2, using: 24, hidden: NONE, named: 19 };
            }),
            ("named: one of the function", |i| {
                i.decls[23].payload =
                    Payload::Shadow { target: 4, using: 22, hidden: NONE, named: 19 };
            }),
            ("named: no shadow", |i| set(i, 20, 6)),
            ("named: no record", |i| set(i, 20, 4000)),
            ("named: without a using-declaration", |i| set(i, NONE, 16)),
            ("prev: a shadow of the function", |i| i.decls[21].prev = 19),
            ("prev: a namespace-scope shadow", |i| i.decls[21].prev = 16),
            ("prev: itself", |i| i.decls[21].prev = 21),
            ("prev: a later one", |i| i.decls[21].prev = 23),
            ("hidden", |i| {
                i.decls[21].payload =
                    Payload::Shadow { target: 6, using: 20, hidden: 2, named: 16 };
            }),
        ];
        for (what, f) in corrupt {
            let mut img = local_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    /// [namespace.udecl], [enum.udecl], [namespace.alias],
    /// [namespace.udir] (S6, WP-1068): the using family round-trips; a
    /// record naming the wrong kind of target, a later one, or carrying
    /// the wrong name is an error.
    #[test]
    fn carries_a_preamble() {
        // S6: the preamble word and a partition's key round-trip (the
        // preprocessor's read of the header is checked by the driver's
        // kind2_declaration_image_imports; spec/modules.md §11.11
        // "Imports, partitions and using-declarations").
        let mut img = using_sample();
        img.module = "m:p".to_owned();
        img.preamble = 40;
        let bytes = encode(&img);
        assert_eq!(decode(&bytes), Ok(img.clone()));
        // A truncated header is corrupt, not a panic.
        for n in [0, 4, 12, 20] {
            assert!(decode(&bytes[..n.min(bytes.len())]).is_err());
        }
    }

    #[test]
    fn carries_using_records() {
        type Corrupt = (&'static str, fn(&mut Image));
        let img = using_sample();
        assert!(img.gated.contains(&(img.names.len() as u32 - 1)));
        assert_eq!(decode(&encode(&img)), Ok(img));
        let corrupt: [Corrupt; 17] = [
            ("shadow naming itself", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 2, using: 10, hidden: NONE, named: 11 }
            }),
            ("shadow naming a non-shadow", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 2, using: 10, hidden: NONE, named: 2 }
            }),
            ("hidden shadow outside a class", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 2, using: 10, hidden: 2, named: NONE }
            }),
            ("shadow of a later declaration", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 16, using: 10, hidden: NONE, named: NONE }
            }),
            ("shadow of itself", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 11, using: 10, hidden: NONE, named: NONE }
            }),
            ("shadow of a namespace", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 0, using: 10, hidden: NONE, named: NONE }
            }),
            ("shadow of a later using-declaration", |i| {
                i.decls[11].payload =
                    Payload::Shadow { target: 2, using: 15, hidden: NONE, named: NONE }
            }),
            ("shadow whose using-declaration is an alias", |i| {
                i.decls[16].payload =
                    Payload::Shadow { target: 6, using: 12, hidden: NONE, named: NONE }
            }),
            ("shadow under another name", |i| i.decls[11].name = 2),
            ("directive naming an export block", |i| {
                i.decls[14].payload = Payload::UsingDir { ns: 1 };
            }),
            ("directive with a name", |i| i.decls[14].name = 0),
            ("alias of a function", |i| i.decls[12].payload = Payload::NsAlias { target: 2 }),
            ("alias of a later alias", |i| i.decls[12].payload = Payload::NsAlias { target: 12 }),
            ("using-enum of a typedef", |i| i.decls[13].payload = Payload::UsingEnum { e: 5 }),
            ("using-enum under another name", |i| i.decls[13].name = 0),
            ("alias step naming a namespace", |i| {
                i.decls[15].payload = Payload::Using { steps: vec![NnsRec::Alias(0)] };
            }),
            ("namespace step naming an alias", |i| {
                i.decls[15].payload = Payload::Using { steps: vec![NnsRec::Ns(12)] };
            }),
        ];
        for (what, f) in corrupt {
            let mut img = using_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
        // A global step after the first is not a qualifier.
        let mut img = using_sample();
        img.decls[15].payload = Payload::Using { steps: vec![NnsRec::Alias(12), NnsRec::Global] };
        assert!(decode(&encode(&img)).is_err());
        fuzz(&encode(&using_sample()));
    }

    /// Stage S4: `sample` plus `namespace ns { template <class T, int N>
    /// T tf(T x); }`: the two parameter records, the pattern (dependent,
    /// unlisted) and the template record claiming them.
    pub(super) fn template_sample() -> Image {
        let q = |ty| QRef { ty, quals: 0 };
        let mut img = sample();
        let name = img.names.len() as u32;
        img.names.push("tf".into());
        let pname = img.pnames.len() as u32;
        img.pnames.extend(["T", "N"].map(String::from));
        let t = BUILTINS + 1 + img.types.len() as u32;
        img.types.extend([
            TyRec::Ttp(10),
            TyRec::Func {
                ret: q(t),
                params: vec![q(t)],
                info: 0,
                exc: 0,
                nx: NONE,
                abis: Vec::new(),
            },
        ]);
        let head = |flags, name, loc, payload| DeclRec {
            flags,
            owner: 3,
            access: 0,
            name,
            ctx: 1,
            lexical: NONE,
            loc,
            prev: NONE,
            payload,
        };
        img.decls.extend([
            head(
                DEP,
                pname,
                302,
                Payload::Ttp {
                    depth: 0,
                    index: 0,
                    typename_kw: false,
                    pack: false,
                    begin: 296,
                    default: None,
                },
            ),
            head(
                DEP,
                pname + 1,
                308,
                Payload::Nttp {
                    ty: q(BuiltinType::Int as u32),
                    depth: 0,
                    index: 1,
                    pack: false,
                    default: NONE,
                    profile: false,
                    sect: false,
                },
            ),
            head(
                DEP,
                name,
                314,
                Payload::Function {
                    kind: 0,
                    deferred: false,
                    inits: vec![],
                    overrides: vec![],
                    ty: q(t + 1),
                    spec: 0,
                    params: vec![ParamRec {
                        name: 0,
                        loc: 318,
                        ty: q(t),
                        pflags: 0x100,
                        flags: DEP,
                        default: NONE,
                        orig: None,
                    }],
                    body: FnBody::Braces(320, 321),
                },
            ),
            head(
                0,
                name,
                314,
                Payload::Template {
                    kind: 0,
                    pattern: 12,
                    tloc: 290,
                    using: NONE,
                    langle: 294,
                    rangle: 310,
                    depth: 0,
                    params: vec![10, 11],
                },
            ),
        ]);
        img
    }

    #[test]
    fn template_round_trip() {
        let img = template_sample();
        assert_eq!(decode(&encode(&img)), Ok(img));
    }

    /// spec/modules.md §11.11 "Templates as patterns" (stage S4): every
    /// dependent record belongs to exactly one template, whose pattern
    /// and parameters are well formed; anything else is an error.
    #[test]
    fn rejects_corrupt_template_records() {
        fn set_tpl(i: &mut Image, f: fn(&mut u32, &mut Vec<u32>)) {
            if let Payload::Template { pattern, params, .. } = &mut i.decls[13].payload {
                f(pattern, params);
            }
        }
        type Corrupt = (&'static str, fn(&mut Image));
        let corrupt: [Corrupt; 11] = [
            ("unclaimed parameter", |i| set_tpl(i, |_, p| p.truncate(1))),
            ("parameter order", |i| set_tpl(i, |_, p| p.swap(0, 1))),
            ("parameter twice", |i| set_tpl(i, |_, p| p[1] = 10)),
            ("pattern not dependent", |i| set_tpl(i, |p, _| *p = 7)),
            ("pattern is a parameter", |i| set_tpl(i, |p, _| *p = 11)),
            ("no template", |i| {
                i.decls.pop();
            }),
            ("dependent template", |i| i.decls[13].flags = DEP),
            ("independent parameter", |i| i.decls[10].flags = 0),
            ("pattern name", |i| i.decls[12].name = 0),
            ("pattern claimed twice", |i| {
                let t = i.decls[13].clone();
                i.decls.push(t);
            }),
            ("parameter depth", |i| {
                i.decls[11].payload = Payload::Nttp {
                    ty: QRef { ty: 1, quals: 0 },
                    depth: 1,
                    index: 1,
                    pack: false,
                    default: NONE,
                    profile: false,
                    sect: false,
                };
            }),
        ];
        for (what, f) in corrupt {
            let mut img = template_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    /// spec/modules.md §11.11 "Deduction guides" (WP-1284): an explicit
    /// guide is a function record of kind `FN_GUIDE` named `N_GUIDE`, at
    /// namespace scope, as a template's pattern or alone; any other
    /// pairing of the name and the kind is an error.
    #[test]
    fn guide_records() {
        fn set_fn(i: &mut Image, name: u32, k: u8) {
            i.decls[12].name = name;
            i.decls[13].name = name;
            if let Payload::Function { kind, .. } = &mut i.decls[12].payload {
                *kind = k;
            }
        }
        let mut img = template_sample();
        set_fn(&mut img, N_GUIDE, FN_GUIDE);
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        for (what, name, kind) in
            [("named guide", 0, FN_GUIDE), ("guide name", N_GUIDE, 0), ("ctor", N_GUIDE, 2)]
        {
            let mut img = template_sample();
            set_fn(&mut img, name, kind);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    /// Stage S4b: `template_sample` plus `namespace ns { template <class
    /// T = int> struct Box { T v; T w; }; Box<int> bx; }` and a use of the
    /// specialization's `v`: the pattern, the class template record
    /// just after it, the specialization and member reference records,
    /// and the specialization, injected-class-name and substituted
    /// parameter types.
    #[allow(clippy::too_many_lines)] // one sample image, its records in format order
    pub(super) fn class_template_sample() -> Image {
        let q = |ty| QRef { ty, quals: 0 };
        let int = BuiltinType::Int as u32;
        let mut img = template_sample();
        let name = img.names.len() as u32;
        img.names.extend(["Box", "v", "w", "bx"].map(String::from));
        let pname = img.pnames.len() as u32;
        img.pnames.push("T".into());
        let t = BUILTINS + 1 + img.types.len() as u32;
        img.types.extend([
            TyRec::Ttp(14),
            TyRec::Injected(16),
            TyRec::Pointer(q(t + 1)),
            TyRec::Record(19),
            TyRec::Tst { template: 16, args: vec![ArgRec::Type(q(int))], under: Some(q(t + 3)) },
            TyRec::Subst { repl: q(int), assoc: 16, index: 0, pack: 0 },
        ]);
        let head = |flags, name, ctx, access, loc, payload| DeclRec {
            flags,
            owner: 3,
            access,
            name,
            ctx,
            lexical: NONE,
            loc,
            prev: NONE,
            payload,
        };
        let field = |ty| Payload::Field { ty, flags: 0, width: NONE, init: NONE };
        img.decls.extend([
            head(
                DEP,
                pname,
                1,
                0,
                402,
                Payload::Ttp {
                    depth: 0,
                    index: 0,
                    typename_kw: false,
                    pack: false,
                    begin: 396,
                    default: Some(q(int)),
                },
            ),
            head(
                DEP,
                name,
                1,
                0,
                420,
                Payload::Record {
                    tag: 0,
                    def: Some(RecDef {
                        bits: 0,
                        end: 19,
                        key: NONE,
                        bases: vec![],
                        friends: vec![],
                    }),
                },
            ),
            head(
                0,
                name,
                1,
                0,
                420,
                Payload::Template {
                    kind: 1,
                    pattern: 15,
                    tloc: 390,
                    using: NONE,
                    langle: 394,
                    rangle: 410,
                    depth: 0,
                    params: vec![14],
                },
            ),
            head(DEP, name + 1, 15, 1, 430, field(q(t))),
            head(DEP, name + 2, 15, 1, 440, field(q(t + 2))),
            head(
                0,
                NONE,
                NONE,
                0,
                450,
                Payload::Spec { template: 16, complete: true, args: vec![ArgRec::Type(q(int))] },
            ),
            head(0, NONE, NONE, 0, NONE, Payload::Member { spec: 19, pattern: 17 }),
            head(
                0,
                name + 3,
                1,
                0,
                450,
                Payload::Var { ty: q(t + 4), spec: 0, init: NONE, eval: NONE, local_index: NONE },
            ),
            head(
                0,
                name + 3,
                1,
                0,
                460,
                Payload::Var { ty: q(t + 5), spec: 0, init: NONE, eval: NONE, local_index: NONE },
            ),
        ]);
        // A pattern body's `T{}.member`: a dependent construction and a
        // dependent member access (its name in `pnames`, its operator's
        // location a cold annotation).
        let e = img.bodies.exprs.len() as u32;
        img.pnames.push("member".into());
        img.bodies.exprs.extend([
            body::ExprRec {
                kind: 47,
                bits: 0,
                aux: 1,
                cold: 0,
                deps: 7,
                ty: q(t),
                loc: 470,
                words: vec![0],
            },
            body::ExprRec {
                kind: 48,
                bits: 1,
                aux: 0,
                cold: 16,
                deps: 7,
                ty: q(t),
                loc: 474,
                words: vec![e, pname + 1, 473],
            },
        ]);
        img
    }

    /// WP-5134: `pattern_friend_class_firsts` names friend class records
    /// without `prev`, ascending; an empty table round-trips.
    #[test]
    fn rejects_bad_pattern_friend_class_firsts() {
        let img = class_template_sample();
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        let record = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Record { .. }) && friend::kind_bits(d) == 0)
            .expect("a class record") as u32;
        let function = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        let n = img.decls.len() as u32;
        for rows in [vec![n], vec![function], vec![record], vec![record, record]] {
            let mut bad_img = img.clone();
            bad_img.pattern_friend_class_firsts = rows.clone();
            assert!(decode(&encode(&bad_img)).is_err(), "{rows:?}");
        }
    }

    /// WP-4977: `deferred_default_uses` carries ascending expression indices
    /// with non-empty value-declaration use lists.
    #[test]
    fn deferred_default_uses_round_trip_and_validation() {
        let img = class_template_sample();
        let function = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Function { .. }))
            .expect("a function record") as u32;
        let record = img
            .decls
            .iter()
            .position(|d| matches!(d.payload, Payload::Record { .. }))
            .expect("a class record") as u32;
        let mut ok_img = img.clone();
        ok_img.deferred_default_uses = vec![(0, vec![(function, 10)])];
        assert_eq!(decode(&encode(&ok_img)), Ok(ok_img));
        let ne = img.bodies.exprs.len() as u32;
        let nd = img.decls.len() as u32;
        for rows in [
            vec![(0, vec![])],
            vec![(ne, vec![(function, 10)])],
            vec![(0, vec![(nd, 10)])],
            vec![(0, vec![(record, 10)])],
            vec![(1, vec![(function, 10)]), (0, vec![(function, 10)])],
            vec![(0, vec![(function, 10)]), (0, vec![(function, 10)])],
        ] {
            let mut bad_img = img.clone();
            bad_img.deferred_default_uses = rows.clone();
            assert!(decode(&encode(&bad_img)).is_err(), "{rows:?}");
        }
    }

    /// WP-5197: `alias_converted` names substituted alias template
    /// specialization types in ascending order with valid arguments and
    /// `written <= logical_arg_count`.
    #[test]
    #[allow(clippy::too_many_lines, reason = "builds sample alias image and validation matrix")]
    fn rejects_bad_alias_converted_rows() {
        let q = |ty| QRef { ty, quals: 0 };
        let head = |flags, name, ctx, access, loc, payload| DeclRec {
            flags,
            owner: 3,
            access,
            name,
            ctx,
            lexical: NONE,
            loc,
            prev: NONE,
            payload,
        };
        let mut img = class_template_sample();
        let int = BuiltinType::Int as u32;
        let name = img.names.len() as u32;
        img.names.push("A".into());
        let pname = img.pnames.len() as u32;
        img.pnames.push("T".into());
        let p_rec = img.decls.len() as u32;
        let pat_rec = p_rec + 1;
        let tmpl_rec = p_rec + 2;
        let t_ttp = BUILTINS + 1 + img.types.len() as u32;
        img.types.push(TyRec::Ttp(p_rec));
        let alias_ty_idx = img.types.len() as u32;
        img.types.push(TyRec::Tst {
            template: tmpl_rec,
            args: vec![ArgRec::Type(q(int))],
            under: Some(q(int)),
        });
        img.decls.extend([
            head(
                DEP,
                pname,
                1,
                0,
                500,
                Payload::Ttp {
                    depth: 0,
                    index: 0,
                    typename_kw: false,
                    pack: false,
                    begin: 500,
                    default: None,
                },
            ),
            head(DEP, name, 1, 0, 510, Payload::Typedef { alias: true, underlying: q(t_ttp) }),
            head(
                0,
                name,
                1,
                0,
                510,
                Payload::Template {
                    kind: 2,
                    pattern: pat_rec,
                    tloc: 495,
                    using: 505,
                    langle: 498,
                    rangle: 502,
                    depth: 0,
                    params: vec![p_rec],
                },
            ),
        ]);
        // Valid row with a pack + type round-trips cleanly.
        let mut ok_img = img.clone();
        ok_img.alias_converted = vec![AliasConvRec {
            ty: alias_ty_idx,
            written: 1,
            args: vec![ArgRec::Type(q(int)), ArgRec::Pack(1), ArgRec::Type(q(int))],
        }];
        assert_eq!(decode(&encode(&ok_img)), Ok(ok_img));

        let bad_cases: Vec<(&str, Vec<AliasConvRec>)> = vec![
            (
                "non-alias type index",
                vec![AliasConvRec { ty: 0, written: 0, args: vec![ArgRec::Type(q(int))] }],
            ),
            (
                "type index out of range",
                vec![AliasConvRec {
                    ty: img.types.len() as u32,
                    written: 0,
                    args: vec![ArgRec::Type(q(int))],
                }],
            ),
            (
                "written exceeds logical arg count (pack counts as one)",
                vec![AliasConvRec {
                    ty: alias_ty_idx,
                    written: 3,
                    args: vec![
                        ArgRec::Type(q(int)),
                        ArgRec::Pack(2),
                        ArgRec::Type(q(int)),
                        ArgRec::Type(q(int)),
                    ],
                }],
            ),
            (
                "truncated pack",
                vec![AliasConvRec {
                    ty: alias_ty_idx,
                    written: 0,
                    args: vec![ArgRec::Pack(2), ArgRec::Type(q(int))],
                }],
            ),
            (
                "duplicate / non-ascending type index",
                vec![
                    AliasConvRec { ty: alias_ty_idx, written: 1, args: vec![ArgRec::Type(q(int))] },
                    AliasConvRec { ty: alias_ty_idx, written: 1, args: vec![ArgRec::Type(q(int))] },
                ],
            ),
        ];
        for (why, rows) in bad_cases {
            let mut bad_img = img.clone();
            bad_img.alias_converted = rows;
            assert!(decode(&encode(&bad_img)).is_err(), "{why}");
        }
    }

    #[test]
    fn class_template_round_trip() {
        let img = class_template_sample();
        assert_eq!(decode(&encode(&img)), Ok(img.clone()));
        fuzz(&encode(&img));
    }

    /// spec/modules.md §11.11 "Class templates" and "Specialization
    /// references" (S4b): the class template follows its pattern, which
    /// claims its members; a specialization names a carried class
    /// template; a member reference names a specialization and a member
    /// of its template's pattern; anything else is an error.
    #[test]
    fn rejects_corrupt_class_template_records() {
        fn payload(i: &mut Image, r: usize, p: Payload) {
            i.decls[r].payload = p;
        }
        type Corrupt = (&'static str, fn(&mut Image));
        let corrupt: [Corrupt; 17] = [
            ("template not after its pattern", |i| i.decls.swap(16, 17)),
            ("member name out of range", |i| {
                let n = i.bodies.exprs.len();
                i.bodies.exprs[n - 1].words[1] = i.pnames.len() as u32;
            }),
            ("member access without its operator location", |i| {
                let n = i.bodies.exprs.len();
                i.bodies.exprs[n - 1].cold = 0;
            }),
            ("dependent member flags out of range", |i| {
                let n = i.bodies.exprs.len();
                i.bodies.exprs[n - 1].aux = 4;
            }),
            ("construction argument out of range", |i| {
                let n = i.bodies.exprs.len();
                i.bodies.exprs[n - 2].words = vec![1, n as u32];
            }),
            ("independent member", |i| i.decls[17].flags = 0),
            ("spec of a function template", |i| {
                let p = Payload::Spec { template: 13, complete: true, args: vec![] };
                payload(i, 19, p);
            }),
            ("spec of a non-template", |i| {
                let p = Payload::Spec { template: 15, complete: false, args: vec![] };
                payload(i, 19, p);
            }),
            ("spec after its use", |i| {
                let p = Payload::Spec { template: 21, complete: false, args: vec![] };
                payload(i, 19, p);
            }),
            ("member of a non-spec", |i| payload(i, 20, Payload::Member { spec: 16, pattern: 17 })),
            ("member of a non-pattern", |i| {
                payload(i, 20, Payload::Member { spec: 19, pattern: 12 });
            }),
            ("member pattern of another template", |i| {
                payload(i, 20, Payload::Member { spec: 19, pattern: 11 });
            }),
            ("spec type naming a function template", |i| {
                let n = i.types.len();
                if let TyRec::Tst { template, .. } = &mut i.types[n - 2] {
                    *template = 13;
                }
            }),
            ("injected type of a function template", |i| {
                let n = i.types.len();
                i.types[n - 5] = TyRec::Injected(13);
            }),
            ("subst type naming a non-template", |i| {
                let n = i.types.len();
                i.types[n - 1] =
                    TyRec::Subst { repl: QRef { ty: 1, quals: 0 }, assoc: 15, index: 0, pack: 0 };
            }),
            ("default argument above its parameter", |i| {
                if let Payload::Ttp { default, .. } = &mut i.decls[14].payload {
                    *default = Some(QRef { ty: BUILTINS + 1 + i.types.len() as u32 - 1, quals: 0 });
                }
            }),
            ("spec argument out of range", |i| {
                if let Payload::Spec { args, .. } = &mut i.decls[19].payload {
                    args.push(ArgRec::Type(QRef { ty: u32::MAX - 1, quals: 0 }));
                }
            }),
        ];
        for (what, f) in corrupt {
            let mut img = class_template_sample();
            f(&mut img);
            assert!(decode(&encode(&img)).is_err(), "{what}");
        }
    }

    fn fuzz(bytes: &[u8]) {
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_err(), "prefix {n} decoded");
        }
        for i in 0..bytes.len() {
            for x in [0x01u8, 0x80, 0xff, 0x7f, 0x10] {
                let mut b = bytes.to_vec();
                b[i] ^= x;
                let _ = decode(&b);
            }
        }
        for i in 0..bytes.len().saturating_sub(3) {
            for v in [u32::MAX, u32::MAX / 2, 0x0100_0000, 0, NONE - 1] {
                let mut b = bytes.to_vec();
                b[i..i + 4].copy_from_slice(&v.to_le_bytes());
                let _ = decode(&b);
            }
        }
        let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..4000 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let mut b = bytes.to_vec();
            let i = (s as usize) % b.len();
            b[i] = (s >> 32) as u8;
            let j = ((s >> 16) as usize) % b.len();
            b.truncate(j.max(i));
            let _ = decode(&b);
        }
    }

    #[test]
    fn carries_and_validates_var_local_index() {
        let mut img = sample();
        // Local var `y` (decl 8) carries local_index 0; top-level var (decl 6) carries NONE.
        let decoded = decode(&encode(&img)).expect("sample image decodes");
        assert!(matches!(decoded.decls[6].payload, Payload::Var { local_index: NONE, .. }));
        assert!(matches!(decoded.decls[8].payload, Payload::Var { local_index: 0, .. }));
        // A top-level variable carrying a non-NONE local_index must be rejected.
        if let Payload::Var { local_index, .. } = &mut img.decls[6].payload {
            *local_index = 0;
        }
        assert!(decode(&encode(&img)).is_err());
    }
}
