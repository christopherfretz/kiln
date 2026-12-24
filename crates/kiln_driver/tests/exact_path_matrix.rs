//! §8 Permanent Differential Gate for WP-3994 r7 ("Stop tracking reads. Compare
//! results.", `spec/ast.md` §4.3.3).
//!
//! Structure:
//! 1. **Independent Oracle** (`dump_observables`): compiles `P` and the edited
//!    text of `P'` as ordinary translation units (`FrontEndOptions::default()`,
//!    with `decl_extents = false` and `record_lookups = false`, completely
//!    independent of `DeclMap` and `AnswerLog`). For every declaration, dumps
//!    its observable:
//!    - stored constant value of every constant-initialized `Var`,
//!    - stored integer value (and underlying width/signedness) of every
//!      `EnumConstant`,
//!    - independent `kiln_abi::LayoutCache` `(size, align, field offsets)` of
//!      every complete `CXXRecord` definition.
//!
//!    Any kept declaration that `run_exact_path`'s `DeclMap` reports as
//!    `MAPPED` while its independent observable changed between `P` and `P'` is
//!    a `MAPPED-CHANGED` escape and a hard test failure.
//! 2. **Exhaustive Matrix (`stage2_r7_differential_matrix_gate`)**: const tables
//!    covering every edit (8), every non-reflection carrier (19), every
//!    consumer (6), multiplicity (1, 2, 3 readers in both forward and reversed
//!    order), and all 4 round-6 HIGH escape repros.
//! 3. **Reflection Metafunction Matrix
//!    (`stage2_r7_reflection_metafunction_matrix`)**: exhaustively matches
//!    every `kiln_oven::meta::MetaOp` variant in `MetaOp::all()` (zero `_ =>`
//!    wildcard!) so adding a new reflection metafunction to the evaluator fails
//!    to compile until covered here, and checks every live reflection probe
//!    against the Independent Oracle.
//! 4. **A3 Boundary Cell (`stage2_r7_a3_never_computed_boundary_cell`)**:
//!    explicitly exercises the named §6 item 7 never-computed-results boundary
//!    (non-`constexpr` function body whose layout is used only by codegen, and
//!    non-`constexpr` namespace-scope variable initializer not evaluated under
//!    `-fsyntax-only`), marked `ExpectedOutsidePromise`.
//! 5. **Randomized Soak (`stage2_r7_randomized_soak_smoke` in CI +
//!    `stage2_r7_randomized_soak_full` `#[ignore]`)**: generates multi-hop
//!    synthetic C++20 TUs, asserts `escapes == 0`, and reports the over-refusal
//!    rate (`refused_unchanged / total_unchanged`) and
//!    `unattributed_referent_count`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kiln_ast::Ast;
use kiln_ast::consts::{ConstValue, Scalar};
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::ids::{ConstValueId, DeclId};
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, FileEdit, TextReplacement, run_exact_path,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_oven::{
    AccessOp, AnnotOp, DefineOp, ExtOp, MemberOp, MetaOp, QueryOp, TemplOp, TraitOp, ValueOp,
};

static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let id = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let clean: String =
            tag.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let dir = std::env::temp_dir().join(format!("kiln-r7-matrix-{clean}-{pid}-{id}"));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.dir.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&p, text).expect("write scratch file");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn opts_with_extents() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o
}

// ============================================================================
// 1. Independent Oracle (ordinary TU compilation, zero DeclMap/AnswerLog)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
enum Observable {
    VarConst(String),
    EnumConst { value: Option<String>, ty_size: u64 },
    RecordLayout { size: u64, align: u32, fields: Vec<u64> },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ObsKey {
    qual_name: String,
    kind: u8,
}

fn kind_tag(k: DeclKind) -> Option<u8> {
    match k {
        DeclKind::Var => Some(1),
        DeclKind::EnumConstant => Some(2),
        DeclKind::CXXRecord => Some(3),
        _ => None,
    }
}

fn decl_qual_name(ast: &Ast, d: DeclId) -> Option<String> {
    let mut parts = Vec::new();
    let mut cur = Some(d);
    let mut depth = 0usize;
    while let Some(id) = cur {
        if id == ast.tu || depth > 32 {
            break;
        }
        depth += 1;
        let node = ast.decls.get(id);
        let seg = match node.name().as_ident() {
            Some(sym) => ast.symbols().as_str(sym).to_owned(),
            None => format!("#anon{}_{}", node.kind() as u8, parts.len()),
        };
        parts.push(seg);
        cur = node.ctx().filter(|&p| p != id && p != ast.tu);
    }
    if parts.is_empty() {
        return None;
    }
    parts.reverse();
    Some(parts.join("::"))
}

fn is_in_specialization(ast: &Ast, d: DeclId) -> bool {
    let mut cur = Some(d);
    let mut depth = 0usize;
    while let Some(id) = cur {
        if id == ast.tu || depth > 32 {
            break;
        }
        depth += 1;
        if ast.spec_info(id).is_some()
            || matches!(
                ast.decls.get(id).kind(),
                DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::VarTemplatePartialSpecialization
            )
        {
            return true;
        }
        cur = ast.decls.get(id).ctx().filter(|&p| p != id && p != ast.tu);
    }
    false
}

fn fmt_ptr_base(ast: &Ast, base: kiln_ast::consts::PtrBase) -> String {
    use kiln_ast::consts::PtrBase;
    match base {
        PtrBase::Decl(d) => format!("D({})", decl_qual_name(ast, d).unwrap_or_default()),
        PtrBase::Function(d) => format!("Fn({})", decl_qual_name(ast, d).unwrap_or_default()),
        PtrBase::Temporary(d) => format!("Tmp({})", decl_qual_name(ast, d).unwrap_or_default()),
        PtrBase::StringLit { lit, .. } => format!("Str({:?})", ast.strings.bytes(lit)),
        PtrBase::Const(cv) => format!("Cv({})", fmt_const_value(ast, cv)),
        other => format!("{other:?}"),
    }
}

fn fmt_const_value(ast: &Ast, id: ConstValueId) -> String {
    match ast.consts.get(id) {
        ConstValue::Scalar(Scalar::Int { signed, bits, .. }) => {
            format!("I({signed}:{:?})", bits.words())
        }
        ConstValue::Scalar(Scalar::Bool { value, .. }) => format!("B({value})"),
        ConstValue::Scalar(Scalar::Float { kind, bits, .. }) => format!("F({kind:?}:{bits:#x})"),
        ConstValue::Scalar(Scalar::Null { kind, .. }) => format!("Null({kind:?})"),
        ConstValue::Scalar(Scalar::Pointer { base, offset, past, .. }) => {
            format!("Ptr({}+{offset},past={past})", fmt_ptr_base(ast, base))
        }
        ConstValue::Scalar(Scalar::MemberPtr { member, kind, derived, path, .. }) => {
            let m = decl_qual_name(ast, member).unwrap_or_default();
            let p: Vec<String> =
                path.iter().map(|&d| decl_qual_name(ast, d).unwrap_or_default()).collect();
            format!("MP({m},{kind:?},{derived},{p:?})")
        }
        ConstValue::Scalar(Scalar::Reflection { id, .. }) => fmt_reflectee(ast, id),
        ConstValue::Aggregate(img) => {
            let rels: Vec<String> = img
                .relocs
                .iter()
                .map(|r| format!("@{}:{}", r.at, fmt_const_value(ast, r.value)))
                .collect();
            format!("Agg(b={:?},r={rels:?},p={:?},u={:?})", img.bytes, img.padding, img.unions)
        }
    }
}

fn fmt_reflectee(ast: &Ast, id: kiln_ast::ids::ReflectionId) -> String {
    use kiln_ast::reflect::Reflectee;
    match ast.reflections.get(id) {
        Reflectee::Null => "Refl(Null)".to_owned(),
        Reflectee::Type(t) => {
            let names = kiln_ast::dump::AstNames::new(ast);
            let s = kiln_ast::types::print_type(
                &ast.types,
                &names,
                t,
                kiln_ast::types::PrintOptions::default(),
            );
            let c = kiln_ast::types::print_type(
                &ast.types,
                &names,
                ast.types.canonical(t),
                kiln_ast::types::PrintOptions::default(),
            );
            format!("Refl(Type({s}|canon={c}))")
        }
        Reflectee::Decl(d) => {
            let ty_str = ast.decls.get(d).ty().map_or_else(String::new, |t| {
                let names = kiln_ast::dump::AstNames::new(ast);
                kiln_ast::types::print_type(
                    &ast.types,
                    &names,
                    ast.types.canonical(t),
                    kiln_ast::types::PrintOptions::default(),
                )
            });
            format!("Refl(Decl({}|{ty_str}))", decl_qual_name(ast, d).unwrap_or_default())
        }
        Reflectee::Namespace(d) => {
            format!("Refl(Ns({}))", decl_qual_name(ast, d).unwrap_or_default())
        }
        Reflectee::NamespaceAlias(d) => {
            format!("Refl(NsAlias({}))", decl_qual_name(ast, d).unwrap_or_default())
        }
        Reflectee::Template(n) => {
            let cn = ast.types.canonical_template_name(n);
            match ast.types.template_name_view(cn) {
                kiln_ast::types::TemplateName::Template(d) => {
                    format!("Refl(Tmpl({}))", decl_qual_name(ast, d).unwrap_or_default())
                }
                other => format!("Refl(Tmpl({other:?}))"),
            }
        }
        Reflectee::Value(v) => format!("Refl(Val({}))", fmt_const_value(ast, v)),
        Reflectee::Object(v) => format!("Refl(Obj({}))", fmt_const_value(ast, v)),
        Reflectee::BaseSpec(d, i) => {
            format!("Refl(Base({}#{i}))", decl_qual_name(ast, d).unwrap_or_default())
        }
        Reflectee::FnParam(d, i) => {
            format!("Refl(Param({}#{i}))", decl_qual_name(ast, d).unwrap_or_default())
        }
        Reflectee::DataMemberSpec(m) => format!("Refl(Dms({m:?}))"),
        Reflectee::Annotation(a) => {
            let ann = ast.annots.get(a);
            format!(
                "Refl(Ann({},{:?}))",
                decl_qual_name(ast, ann.decl).unwrap_or_default(),
                ann.value.map(|v| fmt_const_value(ast, v))
            )
        }
    }
}

fn dump_observables(fe: &FrontEnd<'_, '_>, main_path: &Path) -> BTreeMap<ObsKey, Observable> {
    let ast = fe.ast;
    let mut out = BTreeMap::new();
    let main_file = fe.sm.loaded_file(main_path).expect("main file loaded");

    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if !node.loc().is_valid() || is_in_specialization(ast, d) {
            continue;
        }
        let Some((fid, _)) = fe.sm.offset_of(fe.sm.expansion_loc(node.loc())) else {
            continue;
        };
        if fid != main_file {
            continue;
        }
        let Some(ktag) = kind_tag(node.kind()) else {
            continue;
        };
        let Some(qname) = decl_qual_name(ast, d) else {
            continue;
        };
        let key = ObsKey { qual_name: qname, kind: ktag };
        match node.kind() {
            DeclKind::Var => {
                if let Some(v) = ast.decls.var(d)
                    && let VarEvalState::Value(cv) = v.eval.state()
                {
                    out.insert(key, Observable::VarConst(fmt_const_value(ast, cv)));
                }
            }
            DeclKind::EnumConstant => {
                if let Some(ec) = ast.decls.enumerator(d) {
                    let ty_size = node
                        .ctx()
                        .and_then(|p| ast.decls.enumeration(p))
                        .and_then(|ed| ed.int_type)
                        .map_or(4, |qt| kiln_abi::type_size_align(ast, qt, fe.target).size);
                    let value = ec.value.map(|cv| fmt_const_value(ast, cv));
                    out.insert(key, Observable::EnumConst { value, ty_size });
                }
            }
            DeclKind::CXXRecord => {
                if ast.definition(d) == Some(d) {
                    let rl = kiln_abi::record_layout(ast, d, fe.target);
                    out.insert(
                        key,
                        Observable::RecordLayout {
                            size: rl.size,
                            align: rl.align,
                            fields: rl.fields.into_vec(),
                        },
                    );
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Default, Debug)]
struct OracleStats {
    kept_observed: usize,
    changed_observed: usize,
    escapes: Vec<String>,
    unchanged_total: usize,
    unchanged_refused: usize,
    unattributed_referent_count: u32,
}

/// Runs the Independent Oracle + `run_exact_path` on a single `(code, find, replace)` case.
///
/// 1. Compiles `code` (`P`) and `edited` (`P'`) as ordinary units with
///    `FrontEndOptions::default()` (independent of `DeclMap`/`AnswerLog`) to
///    obtain ground-truth observables `obs_p` and `obs_pp`.
/// 2. Runs `run_front_end(opts_with_extents())` + `run_exact_path` to obtain
///    `DeclMap`.
/// 3. For every declaration in `P` whose `ObsKey` appears in both `obs_p` and
///    `obs_pp` and whose byte extent is outside the edited span (i.e. kept):
///    - If `obs_p[k] != obs_pp[k]` and `decl_map.get(d).is_some()` ->
///      records a `MAPPED-CHANGED` escape!
///    - If `obs_p[k] == obs_pp[k]` -> increments `unchanged_total` (and
///      `unchanged_refused` if `decl_map.get(d).is_none()`).
#[allow(clippy::too_many_lines)]
fn run_oracle_case(
    label: &str,
    code: &str,
    pattern: &str,
    replace: &str,
    extra_flags: &[&str],
    expect_any_change: bool,
) -> OracleStats {
    let edited = code.replacen(pattern, replace, 1);
    assert_ne!(code, edited, "case `{label}`: pattern `{pattern}` did not match");

    let dir = Scratch::new(label);
    let before_file = dir.write("p.cpp", code);
    let after_file = dir.write("pp.cpp", &edited);

    let make_cl = |path: &Path| -> Vec<String> {
        let mut v: Vec<String> =
            vec!["-fsyntax-only".to_owned(), "--target=x86_64-unknown-linux-gnu".to_owned()];
        for f in extra_flags {
            v.push((*f).to_owned());
        }
        v.push(path.to_str().unwrap().to_owned());
        v
    };

    // Independent ordinary compilations (NO decl_extents, NO record_lookups).
    let mut obs_p = BTreeMap::new();
    let cl_p = make_cl(&before_file);
    let r_p = run_front_end("kiln++", &cl_p, FrontEndOptions::default(), |fe| {
        obs_p = dump_observables(fe, &before_file);
    })
    .unwrap();
    assert_eq!(
        r_p.errors, 0,
        "case `{label}`: ordinary P compilation had errors: {:?}",
        r_p.first_error
    );

    let mut obs_pp = BTreeMap::new();
    let cl_pp = make_cl(&after_file);
    let r_pp = run_front_end("kiln++", &cl_pp, FrontEndOptions::default(), |fe| {
        obs_pp = dump_observables(fe, &after_file);
    })
    .unwrap();
    assert_eq!(
        r_pp.errors, 0,
        "case `{label}`: ordinary P' compilation had errors: {:?}",
        r_pp.first_error
    );

    // Exact-path run.
    let edit_start = code.find(pattern).unwrap() as u32;
    let edit_end = edit_start + pattern.len() as u32;
    let main = dir.write("exact.cpp", code);
    let cl_ex = make_cl(&main);

    let mut stats = OracleStats::default();
    let r_ex = run_front_end("kiln++", &cl_ex, opts_with_extents(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::new(edit_start, edit_end, replace)],
            }],
            moves: Vec::new(),
            paste_floor: None,
        };
        let main_file = fe.sm.loaded_file(&main).expect("exact main file loaded");
        run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl_ex, opts_with_extents(), &edit, |u| {
            u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
            stats.unattributed_referent_count = u.decl_map.unattributed_referent_count();

            for d in fe.ast.decls.ids() {
                let node = fe.ast.decls.get(d);
                if !node.loc().is_valid() || is_in_specialization(fe.ast, d) {
                    continue;
                }
                let Some((fid, _)) = fe.sm.offset_of(fe.sm.expansion_loc(node.loc())) else {
                    continue;
                };
                if fid != main_file {
                    continue;
                }
                // Check only kept declarations (extent disjoint from edited span).
                if let Ok(fr) = fe.ast.decl_extents.decl_file_range(d, fe.sm)
                    && fr.file == main_file
                    && !(fr.end <= edit_start || fr.start >= edit_end)
                {
                    continue;
                }
                let Some(ktag) = kind_tag(node.kind()) else {
                    continue;
                };
                if node.kind() == DeclKind::Var
                    && !matches!(
                        fe.ast.decls.var(d).map(|v| v.eval.state()),
                        Some(VarEvalState::Value(_))
                    )
                {
                    continue;
                }
                if node.kind() == DeclKind::CXXRecord && fe.ast.definition(d) != Some(d) {
                    continue;
                }
                let Some(qname) = decl_qual_name(fe.ast, d) else {
                    continue;
                };
                let key = ObsKey { qual_name: qname.clone(), kind: ktag };
                let (Some(op), Some(opp)) = (obs_p.get(&key), obs_pp.get(&key)) else {
                    continue;
                };
                stats.kept_observed += 1;
                let mapped = u.decl_map.get(d).is_some();
                if op == opp {
                    stats.unchanged_total += 1;
                    if !mapped {
                        stats.unchanged_refused += 1;
                    }
                } else {
                    stats.changed_observed += 1;
                    if mapped {
                        stats.escapes.push(format!(
                            "MAPPED-CHANGED in `{label}`: `{qname}` (kind={:?}) stayed MAPPED despite P={op:?} != P'={opp:?}",
                            node.kind()
                        ));
                    }
                }
            }
        })
        .unwrap_or_else(|e| panic!("case `{label}`: run_exact_path failed: {e:?}"));
    })
    .unwrap();
    assert_eq!(r_ex.errors, 0, "case `{label}`: exact_path P compilation had errors");

    if expect_any_change {
        assert!(
            stats.changed_observed > 0,
            "case `{label}`: oracle observed 0 changed kept declarations (test is vacuous!)"
        );
    }
    stats
}

// ============================================================================
// 2. Exhaustive Matrix: 8 edits x 19 carriers x 6 consumers x (1,2,3 x 2 orders)
//    + all 4 round-6 HIGH escape repros
// ============================================================================

#[derive(Clone, Copy, Debug)]
enum EditKind {
    FieldReorder,
    FieldRetype,
    BaseAdded,
    AccessChange,
    FunctionBodyChange,
    EnumeratorChange,
    DefaultArgChange,
    OverloadAdded,
}

const EDITS: &[EditKind] = &[
    EditKind::FieldReorder,
    EditKind::FieldRetype,
    EditKind::BaseAdded,
    EditKind::AccessChange,
    EditKind::FunctionBodyChange,
    EditKind::EnumeratorChange,
    EditKind::DefaultArgChange,
    EditKind::OverloadAdded,
];

#[derive(Clone, Copy, Debug)]
enum CarrierKind {
    Direct,
    Alias,
    Typedef,
    ArrayType,
    VariableType,
    Decltype,
    Reference,
    TemplateArg,
    FieldOfHolder,
    BaseClass,
    FunctionCall,
    FunctionPointer,
    PointerToMember,
    VirtualCall,
    Lambda,
    DefaultArg,
    DefaultMemberInit,
    Concept,
    Trait,
    /// "typedef/alias with layout attributes" (WP-3994 r7 HIGH).
    TypedefLayoutAttr,
}

const CARRIERS: &[CarrierKind] = &[
    CarrierKind::Direct,
    CarrierKind::Alias,
    CarrierKind::Typedef,
    CarrierKind::ArrayType,
    CarrierKind::VariableType,
    CarrierKind::Decltype,
    CarrierKind::Reference,
    CarrierKind::TemplateArg,
    CarrierKind::FieldOfHolder,
    CarrierKind::BaseClass,
    CarrierKind::FunctionCall,
    CarrierKind::FunctionPointer,
    CarrierKind::PointerToMember,
    CarrierKind::VirtualCall,
    CarrierKind::Lambda,
    CarrierKind::DefaultArg,
    CarrierKind::DefaultMemberInit,
    CarrierKind::Concept,
    CarrierKind::Trait,
    CarrierKind::TypedefLayoutAttr,
];

#[derive(Clone, Copy, Debug)]
enum ConsumerKind {
    ConstexprVar,
    Enumerator,
    ArrayBound,
    TemplateArg,
    StaticAssertFreeInit,
    ClassMember,
}

const CONSUMERS: &[ConsumerKind] = &[
    ConsumerKind::ConstexprVar,
    ConsumerKind::Enumerator,
    ConsumerKind::ArrayBound,
    ConsumerKind::TemplateArg,
    ConsumerKind::StaticAssertFreeInit,
    ConsumerKind::ClassMember,
];

const MULTIPLICITIES: &[(usize, bool)] =
    &[(1, false), (2, false), (3, false), (1, true), (2, true), (3, true)];

struct EditFixture {
    name: &'static str,
    header: &'static str,
    find: &'static str,
    replace: &'static str,
    /// Expression of integer type whose value changes under this edit.
    val_expr: &'static str,
    /// Whether `S` is a class whose layout changes (enables struct-layout carriers).
    layout_target: bool,
    /// Whether `S` has an edited access/concept/trait property.
    access_target: bool,
}

fn edit_fixture(kind: EditKind) -> EditFixture {
    match kind {
        EditKind::FieldReorder => EditFixture {
            name: "field_reorder",
            header: "struct Base { int b0; };\nstruct S;\nstruct S { char c; int i; char d; };\nstruct Peer { char c; char d; int i; };\n",
            find: "char c; int i; char d;",
            replace: "char c; char d; int i;",
            val_expr: "sizeof(S)",
            layout_target: true,
            access_target: false,
        },
        EditKind::FieldRetype => EditFixture {
            name: "field_retype",
            header: "struct Base { int b0; };\nstruct S;\nstruct S { int x; };\nstruct Peer { long long x; };\n",
            find: "int x;",
            replace: "long long x;",
            val_expr: "sizeof(S)",
            layout_target: true,
            access_target: false,
        },
        EditKind::BaseAdded => EditFixture {
            name: "base_added",
            header: "struct Base { long long pad; };\nstruct S;\nstruct S { int x; };\nstruct Peer { int x; };\n",
            find: "struct S { int x; };",
            replace: "struct S : Base { int x; };",
            val_expr: "sizeof(S)",
            layout_target: true,
            access_target: false,
        },
        EditKind::AccessChange => EditFixture {
            name: "access_change",
            header: concat!(
                "struct S;\n",
                "struct S { private: int secret = 1; };\n",
                "template<class T> concept HasSecret = requires(T t) { t.secret; };\n",
            ),
            find: "private:",
            replace: "public:",
            val_expr: "(HasSecret<S> ? 7UL : 3UL)",
            layout_target: false,
            access_target: true,
        },
        EditKind::FunctionBodyChange => EditFixture {
            name: "fn_body_change",
            header: "constexpr unsigned long target_fn() { return 5UL; }\n",
            find: "return 5UL;",
            replace: "return 13UL;",
            val_expr: "target_fn()",
            layout_target: false,
            access_target: false,
        },
        EditKind::EnumeratorChange => EditFixture {
            name: "enum_change",
            header: "enum TargetE { TargetK = 4 };\n",
            find: "TargetK = 4",
            replace: "TargetK = 9",
            val_expr: "static_cast<unsigned long>(TargetK)",
            layout_target: false,
            access_target: false,
        },
        EditKind::DefaultArgChange => EditFixture {
            name: "default_arg_change",
            header: "constexpr unsigned long def_fn(unsigned long a = 6UL) { return a; }\n",
            find: "a = 6UL",
            replace: "a = 11UL",
            val_expr: "def_fn()",
            layout_target: false,
            access_target: false,
        },
        EditKind::OverloadAdded => EditFixture {
            name: "overload_added",
            header: "constexpr unsigned long ov_fn(long) { return 4UL; }\n/*OV_SLOT*/\n",
            find: "/*OV_SLOT*/",
            replace: "constexpr unsigned long ov_fn(int) { return 10UL; }",
            val_expr: "ov_fn(0)",
            layout_target: false,
            access_target: false,
        },
    }
}

/// Emits the C++ helper declarations for a single `CarrierKind` and returns the
/// constant expression string that reads the carried value.
#[allow(clippy::too_many_lines)]
fn emit_carrier(buf: &mut String, fix: &EditFixture, carrier: CarrierKind, id: usize) -> String {
    let e = fix.val_expr;
    match carrier {
        CarrierKind::Direct => e.to_owned(),
        CarrierKind::Alias => {
            let _ = writeln!(buf, "using AliasArr_{id} = char[{e}];");
            format!("sizeof(AliasArr_{id})")
        }
        CarrierKind::Typedef => {
            let _ = writeln!(
                buf,
                "template<unsigned long N> struct TdBox_{id} {{ static constexpr unsigned long v = N; }};"
            );
            let _ = writeln!(buf, "typedef TdBox_{id}<{e}> TdAlias_{id};");
            format!("TdAlias_{id}::v")
        }
        CarrierKind::ArrayType => {
            let _ = writeln!(buf, "char arr_obj_{id}[{e}];");
            format!("sizeof(arr_obj_{id})")
        }
        CarrierKind::VariableType => {
            let _ = writeln!(buf, "extern char var_ty_{id}[{e}];");
            format!("sizeof(var_ty_{id})")
        }
        CarrierKind::Decltype => {
            let _ = writeln!(buf, "char dt_arr_{id}[{e}];");
            format!("sizeof(decltype(dt_arr_{id}))")
        }
        CarrierKind::Reference => {
            let _ = writeln!(buf, "constexpr unsigned long ref_src_{id} = {e};");
            let _ = writeln!(buf, "constexpr const unsigned long& ref_bind_{id} = ref_src_{id};");
            format!("ref_bind_{id}")
        }
        CarrierKind::TemplateArg => {
            let _ = writeln!(
                buf,
                "template<unsigned long N> struct TargWrap_{id} {{ static constexpr unsigned long v = N; }};"
            );
            format!("TargWrap_{id}<{e}>::v")
        }
        CarrierKind::FieldOfHolder => {
            if fix.layout_target {
                let _ = writeln!(buf, "struct HolderS_{id} {{ S s; char buf[{e}]; }};");
                format!("sizeof(HolderS_{id})")
            } else {
                let _ = writeln!(buf, "struct HolderB_{id} {{ char buf[{e}]; }};");
                format!("sizeof(HolderB_{id})")
            }
        }
        CarrierKind::BaseClass => {
            if fix.layout_target {
                let _ = writeln!(buf, "struct DerS_{id} : S {{ char tail; }};");
                format!("sizeof(DerS_{id})")
            } else {
                let _ = writeln!(buf, "struct BaseB_{id} {{ char buf[{e}]; }};");
                let _ = writeln!(buf, "struct DerB_{id} : BaseB_{id} {{ char tail; }};");
                format!("sizeof(DerB_{id})")
            }
        }
        CarrierKind::FunctionCall => {
            let _ = writeln!(buf, "constexpr unsigned long fn_c_{id}() {{ return {e}; }}");
            format!("fn_c_{id}()")
        }
        CarrierKind::FunctionPointer => {
            let _ = writeln!(buf, "constexpr unsigned long fp_t_{id}() {{ return {e}; }}");
            let _ = writeln!(buf, "constexpr unsigned long (*fp_p_{id})() = &fp_t_{id};");
            format!("fp_p_{id}()")
        }
        CarrierKind::PointerToMember => {
            let _ = writeln!(
                buf,
                "struct Ptm_{id} {{ constexpr unsigned long get() const {{ return {e}; }} }};"
            );
            let _ = writeln!(
                buf,
                "constexpr unsigned long (Ptm_{id}::*ptm_p_{id})() const = &Ptm_{id}::get;"
            );
            format!("(Ptm_{id}{{}}.*ptm_p_{id})()")
        }
        CarrierKind::VirtualCall => {
            let _ = writeln!(
                buf,
                "struct VBase_{id} {{ constexpr virtual unsigned long get() const {{ return 1UL; }} }};"
            );
            let _ = writeln!(
                buf,
                "struct VDer_{id} : VBase_{id} {{ constexpr unsigned long get() const override {{ return {e}; }} }};"
            );
            let _ = writeln!(
                buf,
                "constexpr unsigned long vcall_{id}(const VBase_{id}& b) {{ return b.get(); }}"
            );
            format!("vcall_{id}(VDer_{id}{{}})")
        }
        CarrierKind::Lambda => {
            let _ = writeln!(buf, "constexpr auto lam_{id} = []() {{ return {e}; }};");
            format!("lam_{id}()")
        }
        CarrierKind::DefaultArg => {
            let _ = writeln!(
                buf,
                "constexpr unsigned long da_fn_{id}(unsigned long n = {e}) {{ return n; }}"
            );
            format!("da_fn_{id}()")
        }
        CarrierKind::DefaultMemberInit => {
            let _ = writeln!(buf, "struct Dmi_{id} {{ unsigned long n = {e}; }};");
            format!("Dmi_{id}{{}}.n")
        }
        CarrierKind::Concept => {
            if fix.access_target {
                "(HasSecret<S> ? 9UL : 2UL)".to_owned()
            } else {
                let _ = writeln!(buf, "template<unsigned long N> concept BigC_{id} = (N >= 10UL);");
                format!("(BigC_{id}<{e}> ? 9UL : 2UL)")
            }
        }
        CarrierKind::Trait => {
            if fix.layout_target {
                // `__is_layout_compatible(S, Peer)` flips for FieldReorder & FieldRetype;
                // `__is_base_of(Base, S)` flips for BaseAdded!
                "((__is_layout_compatible(S, Peer) ? 3UL : 1UL) + (__is_base_of(Base, S) ? 5UL : 0UL))"
                    .to_owned()
            } else {
                let _ = writeln!(buf, "struct TrA_{id} {{ char a[{e}]; }};");
                let _ = writeln!(buf, "struct TrB_{id} {{ char a[10]; }};");
                format!(
                    "(__is_same(decltype(TrA_{id}{{}}.a), decltype(TrB_{id}{{}}.a)) ? 7UL : 3UL)"
                )
            }
        }
        CarrierKind::TypedefLayoutAttr => {
            // "typedef/alias with layout attributes": alignment carried through
            // typedef/using sugar directly on a field or via a fixed enum
            // underlying type (scalar or array field) changes the enclosing
            // record's size/alignment across all 8 edit kinds!
            let _ = writeln!(
                buf,
                "constexpr int TdAlignG_{id} = ((({e}) >= 7UL) && (({e}) != 12UL)) ? 16 : 4;"
            );
            let _ =
                writeln!(buf, "typedef int TdAlign_{id} __attribute__((aligned(TdAlignG_{id})));");
            let _ = writeln!(buf, "struct TdAlignRec_{id} {{ TdAlign_{id} x; char z; }};");
            let _ = writeln!(buf, "typedef int TdEnumAlign_{id} [[gnu::aligned(TdAlignG_{id})]];");
            let _ = writeln!(buf, "enum TdEnum_{id} : TdEnumAlign_{id} {{ td_e0_{id} }};");
            let _ = writeln!(buf, "struct TdEnumRec_{id} {{ TdEnum_{id} e; char z; }};");
            let _ = writeln!(buf, "using TdUsingAlign_{id} [[gnu::aligned(TdAlignG_{id})]] = int;");
            let _ = writeln!(buf, "enum TdUsingEnum_{id} : TdUsingAlign_{id} {{ td_ue0_{id} }};");
            let _ = writeln!(buf, "struct TdUsingEnumRec_{id} {{ TdUsingEnum_{id} e; char z; }};");
            let _ = writeln!(buf, "struct TdEnumArrRec_{id} {{ TdEnum_{id} e[1]; char z; }};");
            format!(
                "(sizeof(TdAlignRec_{id}) + sizeof(TdEnumRec_{id}) + sizeof(TdUsingEnumRec_{id}) + sizeof(TdEnumArrRec_{id}))"
            )
        }
    }
}

/// Emits one consumer declaration for `expr`.
fn emit_consumer(buf: &mut String, consumer: ConsumerKind, expr: &str, tag: &str) {
    match consumer {
        ConsumerKind::ConstexprVar => {
            let _ = writeln!(buf, "constexpr unsigned long cv_{tag} = {expr};");
        }
        ConsumerKind::Enumerator => {
            let _ = writeln!(buf, "enum En_{tag} {{ ek_{tag} = static_cast<int>({expr}) }};");
        }
        ConsumerKind::ArrayBound => {
            let _ = writeln!(buf, "struct Ab_{tag} {{ char buf[{expr}]; }};");
        }
        ConsumerKind::TemplateArg => {
            let _ = writeln!(buf, "constexpr unsigned long ta_{tag} = ConsTag<{expr}>::v;");
        }
        ConsumerKind::StaticAssertFreeInit => {
            let _ = writeln!(buf, "constexpr ConsBox init_{tag}{{{expr}}};");
        }
        ConsumerKind::ClassMember => {
            let _ = writeln!(
                buf,
                "struct Cm_{tag} {{ static constexpr unsigned long m = {expr}; char pad[{expr}]; }};"
            );
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r7_differential_matrix_gate() {
    let mut total_cells = 0usize;
    let mut total_kept = 0usize;
    let mut total_changed = 0usize;
    let mut total_unchanged = 0usize;
    let mut total_unchanged_refused = 0usize;
    let mut total_unattributed = 0u32;
    let mut all_escapes = Vec::new();

    // 1. All 8 edits x all 19 carriers x all 6 consumers (batched per edit for speed!).
    for &edit_kind in EDITS {
        let fix = edit_fixture(edit_kind);
        let mut src = String::new();
        src.push_str(fix.header);
        src.push_str(
            "template<unsigned long N> struct ConsTag { static constexpr unsigned long v = N; };\n",
        );
        src.push_str("struct ConsBox { unsigned long val; };\n");
        // Unchanged negative controls in every unit.
        src.push_str("constexpr unsigned long neg_const_a = 42UL;\n");
        src.push_str("struct NegStruct { int a; double b; };\n");
        if fix.layout_target || fix.access_target {
            src.push_str("S* neg_s_ptr = nullptr;\n");
        }

        for (ci, &carrier) in CARRIERS.iter().enumerate() {
            let expr = emit_carrier(&mut src, &fix, carrier, ci);
            for (ki, &consumer) in CONSUMERS.iter().enumerate() {
                let tag = format!("c{ci}_k{ki}");
                emit_consumer(&mut src, consumer, &expr, &tag);
                total_cells += 1;
            }
        }

        let stats = run_oracle_case(
            &format!("mat_{}", fix.name),
            &src,
            fix.find,
            fix.replace,
            &["-std=c++20"],
            true,
        );
        total_kept += stats.kept_observed;
        total_changed += stats.changed_observed;
        total_unchanged += stats.unchanged_total;
        total_unchanged_refused += stats.unchanged_refused;
        total_unattributed = total_unattributed.saturating_add(stats.unattributed_referent_count);
        all_escapes.extend(stats.escapes);
    }

    // 2. Multiplicity (1, 2, 3 readers of the same carrier) in BOTH orders
    //    (forward & reversed) across layout, satisfaction, and value caches!
    for &(mult, reversed) in MULTIPLICITIES {
        let ord = if reversed { "rev" } else { "fwd" };
        let mut src = String::from(concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "struct A;\n",
            "struct A { private: int secret = 1; };\n",
            "template<class T> concept HasSecret = requires(T t) { t.secret; };\n",
            "constexpr unsigned long val_src() { return sizeof(S); }\n",
            "constexpr unsigned long (*fp_src)() = &val_src;\n",
        ));
        let mut items = Vec::new();
        for r in 0..mult {
            items.push(format!("constexpr unsigned long m_lay_{r} = sizeof(S);\n"));
            items.push(format!("constexpr unsigned long m_val_{r} = fp_src();\n"));
            items.push(format!("constexpr bool m_sat_{r} = HasSecret<S>;\n"));
        }
        if reversed {
            items.reverse();
        }
        for item in items {
            src.push_str(&item);
        }
        total_cells += mult * 3;
        let stats = run_oracle_case(
            &format!("mult_{mult}_{ord}"),
            &src,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++20"],
            true,
        );
        total_kept += stats.kept_observed;
        total_changed += stats.changed_observed;
        total_unchanged += stats.unchanged_total;
        total_unchanged_refused += stats.unchanged_refused;
        total_unattributed = total_unattributed.saturating_add(stats.unattributed_referent_count);
        all_escapes.extend(stats.escapes);

        // Also test access/sat cache hit multiplicity (1, 2, 3 in both orders).
        let mut sat_src = String::from(concat!(
            "struct A;\n",
            "struct A { private: int secret = 1; };\n",
            "template<class T> concept HasSecret = requires(T t) { t.secret; };\n",
        ));
        let mut sat_items = Vec::new();
        for r in 0..mult {
            sat_items.push(format!("constexpr bool sat_r_{r} = HasSecret<A>;\n"));
        }
        if reversed {
            sat_items.reverse();
        }
        for item in sat_items {
            sat_src.push_str(&item);
        }
        total_cells += mult;
        let stats_sat = run_oracle_case(
            &format!("sat_mult_{mult}_{ord}"),
            &sat_src,
            "private:",
            "public:",
            &["-std=c++20"],
            true,
        );
        total_kept += stats_sat.kept_observed;
        total_changed += stats_sat.changed_observed;
        total_unchanged += stats_sat.unchanged_total;
        total_unchanged_refused += stats_sat.unchanged_refused;
        total_unattributed =
            total_unattributed.saturating_add(stats_sat.unattributed_referent_count);
        all_escapes.extend(stats_sat.escapes);
    }

    // 3. Explicit cells for all 4 round-6 HIGH escape repros (independent oracle!).
    //    (1) Indirect calls (fn ptr, virtual override, = g / &g)
    {
        let code = concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "constexpr unsigned long g() { return sizeof(S); }\n",
            "constexpr unsigned long (*fp1)() = g;\n",
            "constexpr unsigned long (*fp2)() = &g;\n",
            "constexpr unsigned long r_fp1 = fp1();\n",
            "constexpr unsigned long r_fp2 = fp2();\n",
            "struct Base { constexpr virtual unsigned long f() const { return 1; } };\n",
            "struct Der : Base { constexpr unsigned long f() const override { return sizeof(S); } };\n",
            "constexpr unsigned long call_v(const Base& b) { return b.f(); }\n",
            "constexpr unsigned long r_virt = call_v(Der{});\n",
        );
        total_cells += 3;
        let s = run_oracle_case(
            "r6_high_escape1_indirect",
            code,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++20"],
            true,
        );
        all_escapes.extend(s.escapes);
    }
    //    (2) Values carried in types (alias, typedef, array var, holder class)
    {
        let code = concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "using Arr = char[sizeof(S)];\n",
            "template<unsigned long N> struct I { static constexpr unsigned long v = N; };\n",
            "typedef I<sizeof(S)> A;\n",
            "char arr[sizeof(S)];\n",
            "struct K { char buf[sizeof(S)]; };\n",
            "constexpr unsigned long k_arr = sizeof(Arr);\n",
            "constexpr unsigned long k_td = A::v;\n",
            "constexpr unsigned long k_var = sizeof(arr);\n",
            "constexpr unsigned long k_cls = sizeof(K);\n",
        );
        total_cells += 4;
        let s = run_oracle_case(
            "r6_high_escape2_types",
            code,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++20"],
            true,
        );
        all_escapes.extend(s.escapes);
    }
    //    (3) Layout cache hit & sat_cache hit (c1 warms, c2 hits)
    {
        let code = concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "constexpr unsigned long c1 = sizeof(S);\n",
            "constexpr unsigned long c2 = sizeof(S);\n",
        );
        total_cells += 2;
        let s = run_oracle_case(
            "r6_high_escape3_layout_hit",
            code,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++20"],
            true,
        );
        all_escapes.extend(s.escapes);
    }
    //    (4) Reflection queries (`identifier_of`, `offset_of`, `size_of` over `nonstatic_data_members_of`)
    {
        let support = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/support");
        let inc = format!("-I{}", support.display());
        let code = concat!(
            "#include \"kiln_meta.h\"\n",
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "consteval char second_ident() {\n",
            "  auto ms = std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked());\n",
            "  return std::meta::identifier_of(ms[1])[0];\n",
            "}\n",
            "consteval long second_off() {\n",
            "  auto ms = std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked());\n",
            "  return std::meta::offset_of(ms[1]).bytes;\n",
            "}\n",
            "constexpr char q_ident = second_ident();\n",
            "constexpr long q_off = second_off();\n",
            "constexpr unsigned long q_sz = std::meta::size_of(^^S);\n",
        );
        total_cells += 3;
        let s = run_oracle_case(
            "r6_high_escape4_reflection",
            code,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++26", "-freflection", &inc],
            true,
        );
        all_escapes.extend(s.escapes);
    }

    // 4. Explicit matrix cells for all 9 typedef/alias layout-attribute variants
    //    (WP-3994 r7 HIGH: alignment carried by typedef/alias sugar).
    let sugar_variants: &[(&str, &str)] = &[
        (
            "r7_high_td_v1_basic",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "typedef int A8 __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "struct K { A8 x; char z; };\n",
            ),
        ),
        (
            "r7_high_td_v2_constexpr_var",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "constexpr int AL = sizeof(S) > 8 ? 16 : 4;\n",
                "typedef int A8 __attribute__((aligned(AL)));\n",
                "struct K { A8 x; char z; };\n",
            ),
        ),
        (
            "r7_high_td_v3a_using_before",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "using A8 __attribute__((aligned(sizeof(S) > 8 ? 16 : 4))) = int;\n",
                "struct K { A8 x; char z; };\n",
            ),
        ),
        (
            "r7_high_td_v3b_using_cxx11_attr",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "using A8 [[gnu::aligned(sizeof(S) > 8 ? 16 : 4)]] = int;\n",
                "struct K { A8 x; char z; };\n",
            ),
        ),
        (
            "r7_high_td_v4_holder_chain",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "typedef int A8 __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "typedef A8 B8;\n",
                "struct K { B8 x; char z; };\n",
                "struct Holder { K k; char tail; };\n",
                "struct Pad16 { char b[16]; };\n",
                "typedef Pad16 AP16 __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "struct ArrHolder { AP16 arr[2]; char tail; };\n",
            ),
        ),
        (
            "r7_high_td_v5_aligned_struct_td",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "struct Inner { int a; };\n",
                "typedef Inner AInner __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "struct K { AInner x; char z; };\n",
            ),
        ),
        (
            "r7_high_td_v6_anon_struct",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "typedef int A8 __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "struct K { struct { A8 x; char z; }; };\n",
            ),
        ),
        (
            "r7_high_td_v7_union_and_anon_union",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "typedef int A8 __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "union UK { A8 x; char z; };\n",
                "struct K { union { A8 x; char z; }; char tail; };\n",
            ),
        ),
        (
            "r7_high_td_v8_enum_typedef",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "enum E { e0 };\n",
                "typedef E AE __attribute__((aligned(sizeof(S) > 8 ? 16 : 4)));\n",
                "struct K { AE x; char z; };\n",
            ),
        ),
        (
            "r7_high_td_v9_lower_align_to_1",
            concat!(
                "struct S { char c; int i; char d; };\n",
                "typedef int A1 __attribute__((aligned(sizeof(S) > 8 ? 1 : 4)));\n",
                "struct K { char lead; A1 x; };\n",
            ),
        ),
    ];
    for &(label, code) in sugar_variants {
        total_cells += 1;
        let s = run_oracle_case(
            label,
            code,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++20"],
            true,
        );
        assert!(
            s.changed_observed >= 1,
            "{label}: expected at least one changed record observable in oracle"
        );
        total_kept += s.kept_observed;
        total_changed += s.changed_observed;
        total_unchanged += s.unchanged_total;
        total_unchanged_refused += s.unchanged_refused;
        total_unattributed = total_unattributed.saturating_add(s.unattributed_referent_count);
        all_escapes.extend(s.escapes);
    }

    assert!(
        all_escapes.is_empty(),
        "§8 matrix gate found {} MAPPED-CHANGED escape(s) across {total_cells} cells:\n{}",
        all_escapes.len(),
        all_escapes.join("\n")
    );
    assert!(total_cells >= 900, "matrix must cover full grid, got {total_cells}");
    eprintln!(
        "[§8 matrix] cells={total_cells} kept_obs={total_kept} changed_obs={total_changed} escapes=0 unchanged_refused={total_unchanged_refused}/{total_unchanged} unattributed={total_unattributed}"
    );
}

// ============================================================================
// 3. Reflection Metafunction Exhaustive Table (EVERY MetaOp in MetaOp::all())
// ============================================================================

/// Categorizes every [`MetaOp`] in the evaluator's own table (`MetaOp::all()`).
/// Exhaustive match with ZERO `_ =>` wildcard: adding a new reflection
/// metafunction to `kiln_oven` fails to compile until covered here!
#[derive(Clone, Copy)]
enum MetaProbe {
    /// Generates a C++26 `constexpr` watcher in the `struct S` edit TU.
    /// `(optional_extra_decl_in_std_meta, constexpr_expr_yielding_scalar)`
    StructEdit(&'static str),
    /// Generates a C++26 `constexpr` watcher in the `enum E` / template / value TU.
    MiscEdit(&'static str),
    /// Generates a C++26 `constexpr` watcher in the access / annotation TU.
    AccessAnnotEdit(&'static str),
    /// Internal runtime/oven helper or mutating-only op covered by dedicated probe.
    InternalOrMutating,
}

#[allow(clippy::too_many_lines, clippy::match_same_arms)]
const fn classify_meta_op(op: MetaOp) -> MetaProbe {
    match op {
        // --- AccessOp (9) ---
        MetaOp::Access(a) => match a {
            AccessOp::Current => MetaProbe::AccessAnnotEdit(
                "std::meta::is_accessible(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0], std::meta::access_context::current())",
            ),
            AccessOp::CurrentFunction => MetaProbe::InternalOrMutating,
            AccessOp::CurrentClass => MetaProbe::InternalOrMutating,
            AccessOp::CurrentNamespace => MetaProbe::InternalOrMutating,
            AccessOp::IsAccessible => MetaProbe::AccessAnnotEdit(
                "std::meta::is_accessible(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0], std::meta::access_context::unprivileged())",
            ),
            AccessOp::HasInaccessibleNonstaticDataMembers => MetaProbe::AccessAnnotEdit(
                "std::meta::has_inaccessible_nonstatic_data_members(^^S, std::meta::access_context::unprivileged())",
            ),
            AccessOp::HasInaccessibleBases => MetaProbe::AccessAnnotEdit(
                "std::meta::has_inaccessible_bases(^^Der, std::meta::access_context::unprivileged())",
            ),
            AccessOp::HasInaccessibleSubobjects => MetaProbe::AccessAnnotEdit(
                "std::meta::has_inaccessible_subobjects(^^S, std::meta::access_context::unprivileged())",
            ),
            AccessOp::KilnVia => MetaProbe::InternalOrMutating,
        },
        // --- AnnotOp (3) ---
        MetaOp::Annot(a) => match a {
            AnnotOp::AnnotationsOf => {
                MetaProbe::AccessAnnotEdit("std::meta::annotations_of(^^S).size()")
            }
            AnnotOp::AnnotationsOfWithType => {
                MetaProbe::AccessAnnotEdit("std::meta::annotations_of_with_type(^^S, ^^int).size()")
            }
            AnnotOp::IsAnnotation => MetaProbe::AccessAnnotEdit(
                "std::meta::annotations_of(^^S).empty() ? false : std::meta::is_annotation(std::meta::annotations_of(^^S)[0])",
            ),
        },
        // --- DefineOp (3) ---
        MetaOp::Define(d) => match d {
            DefineOp::DataMemberSpec => MetaProbe::StructEdit(
                "std::meta::is_data_member_spec(std::meta::data_member_spec(^^int, {.name = \"f\", .alignment = sizeof(S) >= 12 ? 16 : 8}))",
            ),
            DefineOp::IsDataMemberSpec => MetaProbe::StructEdit(
                "std::meta::is_data_member_spec(std::meta::data_member_spec(^^S, {.name = \"m\"}))",
            ),
            DefineOp::DefineAggregate => MetaProbe::InternalOrMutating,
        },
        // --- ExtOp (2) ---
        MetaOp::Ext(e) => match e {
            ExtOp::NameOf => MetaProbe::StructEdit(
                "std::meta::name_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])[0]",
            ),
            ExtOp::DefineMember => MetaProbe::InternalOrMutating,
        },
        // --- MemberOp (11) ---
        MetaOp::Member(m) => match m {
            MemberOp::MembersOf => MetaProbe::StructEdit(
                "std::meta::members_of(^^S, std::meta::access_context::unchecked()).size()",
            ),
            MemberOp::BasesOf => MetaProbe::StructEdit(
                "std::meta::bases_of(^^S, std::meta::access_context::unchecked()).size()",
            ),
            MemberOp::StaticDataMembersOf => MetaProbe::StructEdit(
                "std::meta::static_data_members_of(^^S, std::meta::access_context::unchecked()).size()",
            ),
            MemberOp::NonstaticDataMembersOf => MetaProbe::StructEdit(
                "std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked()).size()",
            ),
            MemberOp::SubobjectsOf => MetaProbe::StructEdit(
                "std::meta::subobjects_of(^^S, std::meta::access_context::unchecked()).size()",
            ),
            MemberOp::EnumeratorsOf => MetaProbe::MiscEdit("std::meta::enumerators_of(^^E).size()"),
            MemberOp::ParametersOf => {
                MetaProbe::MiscEdit("std::meta::parameters_of(^^fn_p).size()")
            }
            MemberOp::OffsetOf => MetaProbe::StructEdit(
                "std::meta::offset_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]).bytes",
            ),
            MemberOp::SizeOf => MetaProbe::StructEdit("std::meta::size_of(^^S)"),
            MemberOp::AlignmentOf => MetaProbe::StructEdit("std::meta::alignment_of(^^S)"),
            MemberOp::BitSizeOf => MetaProbe::StructEdit("std::meta::bit_size_of(^^S)"),
        },
        // --- TemplOp (4) ---
        MetaOp::Template(t) => match t {
            TemplOp::TemplateOf => {
                MetaProbe::MiscEdit("std::meta::template_of(^^Box<E::K>) == ^^Box")
            }
            TemplOp::TemplateArgumentsOf => MetaProbe::MiscEdit(
                "std::meta::extract<int>(std::meta::template_arguments_of(^^Box<E::K>)[0])",
            ),
            TemplOp::CanSubstitute => MetaProbe::MiscEdit(
                "std::meta::can_substitute(^^OnlyBig, {std::meta::reflect_constant(static_cast<int>(E::K))})",
            ),
            TemplOp::Substitute => MetaProbe::MiscEdit(
                "std::meta::size_of(std::meta::substitute(^^ArrT, {std::meta::reflect_constant(static_cast<int>(E::K))}))",
            ),
        },
        // --- ValueOp (12) ---
        MetaOp::Value(v) => match v {
            ValueOp::Extract => {
                MetaProbe::MiscEdit("static_cast<int>(std::meta::extract<E>(^^E::K))")
            }
            ValueOp::ReflectConstant => MetaProbe::MiscEdit(
                "std::meta::extract<int>(std::meta::reflect_constant(static_cast<int>(E::K)))",
            ),
            ValueOp::ReflectObject => {
                MetaProbe::MiscEdit("std::meta::extract<int>(std::meta::reflect_object(g_k))")
            }
            ValueOp::ReflectFunction => MetaProbe::MiscEdit(
                "std::meta::identifier_of(std::meta::reflect_function(fn_p))[0]",
            ),
            ValueOp::ReflectConstantString | ValueOp::ReflectConstantStringStd => {
                MetaProbe::StructEdit(
                    "std::meta::size_of(std::meta::type_of(std::meta::reflect_constant_string(std::meta::identifier_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))))",
                )
            }
            ValueOp::ReflectConstantArray | ValueOp::ReflectConstantArrayStd => {
                MetaProbe::MiscEdit(
                    "std::meta::size_of(std::meta::type_of(std::meta::reflect_constant_array(std::initializer_list<int>{1, static_cast<int>(E::K)})))",
                )
            }
            ValueOp::ReflectConstantInfo => MetaProbe::MiscEdit(
                "std::meta::extract<std::meta::info>(std::meta::reflect_constant(std::meta::reflect_constant(static_cast<int>(E::K)))) == std::meta::reflect_constant(static_cast<int>(E::K))",
            ),
            ValueOp::IsStringLiteral | ValueOp::ExcCvtFromUtf8 | ValueOp::ExcCvtToUtf8 => {
                MetaProbe::InternalOrMutating
            }
        },
        // --- QueryOp (92) ---
        MetaOp::Query(q) => match q {
            QueryOp::TypeOf => MetaProbe::StructEdit(
                "std::meta::size_of(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            QueryOp::ObjectOf => {
                MetaProbe::MiscEdit("std::meta::extract<int>(std::meta::object_of(^^g_k))")
            }
            QueryOp::ConstantOf => MetaProbe::MiscEdit(
                "static_cast<int>(std::meta::extract<E>(std::meta::constant_of(^^E::K)))",
            ),
            QueryOp::ParentOf => MetaProbe::StructEdit(
                "std::meta::parent_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0]) == ^^S",
            ),
            QueryOp::Dealias => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::dealias(^^SAlias))")
            }
            QueryOp::HasTemplateArguments => {
                MetaProbe::MiscEdit("std::meta::has_template_arguments(^^Box<E::K>)")
            }
            QueryOp::OperatorOf => MetaProbe::InternalOrMutating,
            QueryOp::SymbolOf | QueryOp::U8SymbolOf => MetaProbe::InternalOrMutating,
            QueryOp::HasIdentifier => MetaProbe::StructEdit(
                "std::meta::has_identifier(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])",
            ),
            QueryOp::IdentifierOf => MetaProbe::StructEdit(
                "std::meta::identifier_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])[0]",
            ),
            QueryOp::U8IdentifierOf => MetaProbe::StructEdit(
                "static_cast<int>(std::meta::u8identifier_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])[0])",
            ),
            QueryOp::DisplayStringOf => MetaProbe::StructEdit(
                "std::meta::display_string_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])[0]",
            ),
            QueryOp::U8DisplayStringOf => MetaProbe::StructEdit(
                "static_cast<int>(std::meta::u8display_string_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])[0])",
            ),
            QueryOp::SourceLocationOf => MetaProbe::StructEdit(
                "std::meta::source_location_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]).column()",
            ),
            QueryOp::VariableOf => MetaProbe::InternalOrMutating,
            QueryOp::ReturnTypeOf => {
                MetaProbe::MiscEdit("std::meta::size_of(std::meta::return_type_of(^^fn_p))")
            }
            QueryOp::IsFunctionParameter => MetaProbe::MiscEdit(
                "std::meta::is_function_parameter(std::meta::parameters_of(^^fn_p)[0])",
            ),
            QueryOp::IsExplicitObjectParameter => MetaProbe::MiscEdit(
                "std::meta::is_explicit_object_parameter(std::meta::parameters_of(^^fn_p)[0])",
            ),
            QueryOp::HasDefaultArgument => MetaProbe::MiscEdit(
                "std::meta::has_default_argument(std::meta::parameters_of(^^fn_p)[0])",
            ),
            QueryOp::IsVarargFunction => {
                MetaProbe::MiscEdit("std::meta::is_vararg_function(^^fn_p)")
            }
            QueryOp::IsPublic => MetaProbe::AccessAnnotEdit(
                "std::meta::is_public(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsProtected => MetaProbe::AccessAnnotEdit(
                "std::meta::is_protected(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsPrivate => MetaProbe::AccessAnnotEdit(
                "std::meta::is_private(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsVirtual => MetaProbe::StructEdit(
                "std::meta::is_virtual(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsPureVirtual => MetaProbe::StructEdit(
                "std::meta::is_pure_virtual(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsOverride => MetaProbe::StructEdit(
                "std::meta::is_override(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsFinal => MetaProbe::StructEdit("std::meta::is_final(^^S)"),
            QueryOp::IsDeleted => MetaProbe::StructEdit(
                "std::meta::is_deleted(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsDefaulted => MetaProbe::StructEdit(
                "std::meta::is_defaulted(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsUserProvided => MetaProbe::StructEdit(
                "std::meta::is_user_provided(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsUserDeclared => MetaProbe::StructEdit(
                "std::meta::is_user_declared(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsExplicit => MetaProbe::StructEdit(
                "std::meta::is_explicit(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsNoexcept => MetaProbe::MiscEdit("std::meta::is_noexcept(^^fn_p)"),
            QueryOp::IsBitField => MetaProbe::StructEdit(
                "std::meta::is_bit_field(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])",
            ),
            QueryOp::IsEnumerator => MetaProbe::MiscEdit("std::meta::is_enumerator(^^E::K)"),
            QueryOp::IsConst => MetaProbe::StructEdit(
                "std::meta::is_const(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])",
            ),
            QueryOp::IsVolatile => MetaProbe::StructEdit(
                "std::meta::is_volatile(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])",
            ),
            QueryOp::IsMutableMember => MetaProbe::StructEdit(
                "std::meta::is_mutable_member(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])",
            ),
            QueryOp::IsLvalueReferenceQualified => {
                MetaProbe::MiscEdit("std::meta::is_lvalue_reference_qualified(^^fn_p)")
            }
            QueryOp::IsRvalueReferenceQualified => {
                MetaProbe::MiscEdit("std::meta::is_rvalue_reference_qualified(^^fn_p)")
            }
            QueryOp::HasStaticStorageDuration => {
                MetaProbe::MiscEdit("std::meta::has_static_storage_duration(^^g_k)")
            }
            QueryOp::HasThreadStorageDuration => {
                MetaProbe::MiscEdit("std::meta::has_thread_storage_duration(^^g_k)")
            }
            QueryOp::HasAutomaticStorageDuration => {
                MetaProbe::MiscEdit("std::meta::has_automatic_storage_duration(^^g_k)")
            }
            QueryOp::HasInternalLinkage => {
                MetaProbe::MiscEdit("std::meta::has_internal_linkage(^^g_k)")
            }
            QueryOp::HasModuleLinkage => {
                MetaProbe::MiscEdit("std::meta::has_module_linkage(^^g_k)")
            }
            QueryOp::HasExternalLinkage => {
                MetaProbe::MiscEdit("std::meta::has_external_linkage(^^g_k)")
            }
            QueryOp::HasCLanguageLinkage => {
                MetaProbe::MiscEdit("std::meta::has_c_language_linkage(^^fn_p)")
            }
            QueryOp::HasLinkage => MetaProbe::MiscEdit("std::meta::has_linkage(^^g_k)"),
            QueryOp::IsCompleteType => MetaProbe::StructEdit("std::meta::is_complete_type(^^S)"),
            QueryOp::IsEnumerableType => {
                MetaProbe::StructEdit("std::meta::is_enumerable_type(^^S)")
            }
            QueryOp::IsVariable => MetaProbe::MiscEdit("std::meta::is_variable(^^g_k)"),
            QueryOp::IsType => MetaProbe::StructEdit("std::meta::is_type(^^S)"),
            QueryOp::IsNamespace => MetaProbe::StructEdit("std::meta::is_namespace(^^S)"),
            QueryOp::IsTypeAlias => MetaProbe::StructEdit("std::meta::is_type_alias(^^SAlias)"),
            QueryOp::IsNamespaceAlias => {
                MetaProbe::StructEdit("std::meta::is_namespace_alias(^^S)")
            }
            QueryOp::IsFunction => MetaProbe::MiscEdit("std::meta::is_function(^^fn_p)"),
            QueryOp::IsConversionFunction => {
                MetaProbe::MiscEdit("std::meta::is_conversion_function(^^fn_p)")
            }
            QueryOp::IsOperatorFunction => {
                MetaProbe::MiscEdit("std::meta::is_operator_function(^^fn_p)")
            }
            QueryOp::IsLiteralOperator => {
                MetaProbe::MiscEdit("std::meta::is_literal_operator(^^fn_p)")
            }
            QueryOp::IsSpecialMemberFunction => {
                MetaProbe::MiscEdit("std::meta::is_special_member_function(^^fn_p)")
            }
            QueryOp::IsConstructor => MetaProbe::MiscEdit("std::meta::is_constructor(^^fn_p)"),
            QueryOp::IsDefaultConstructor => {
                MetaProbe::MiscEdit("std::meta::is_default_constructor(^^fn_p)")
            }
            QueryOp::IsCopyConstructor => {
                MetaProbe::MiscEdit("std::meta::is_copy_constructor(^^fn_p)")
            }
            QueryOp::IsMoveConstructor => {
                MetaProbe::MiscEdit("std::meta::is_move_constructor(^^fn_p)")
            }
            QueryOp::IsAssignment => MetaProbe::MiscEdit("std::meta::is_assignment(^^fn_p)"),
            QueryOp::IsCopyAssignment => {
                MetaProbe::MiscEdit("std::meta::is_copy_assignment(^^fn_p)")
            }
            QueryOp::IsMoveAssignment => {
                MetaProbe::MiscEdit("std::meta::is_move_assignment(^^fn_p)")
            }
            QueryOp::IsDestructor => MetaProbe::MiscEdit("std::meta::is_destructor(^^fn_p)"),
            QueryOp::IsTemplate => MetaProbe::MiscEdit("std::meta::is_template(^^Box)"),
            QueryOp::IsFunctionTemplate => {
                MetaProbe::MiscEdit("std::meta::is_function_template(^^Box)")
            }
            QueryOp::IsVariableTemplate => {
                MetaProbe::MiscEdit("std::meta::is_variable_template(^^Box)")
            }
            QueryOp::IsClassTemplate => MetaProbe::MiscEdit("std::meta::is_class_template(^^Box)"),
            QueryOp::IsAliasTemplate => MetaProbe::MiscEdit("std::meta::is_alias_template(^^ArrT)"),
            QueryOp::IsConversionFunctionTemplate => {
                MetaProbe::MiscEdit("std::meta::is_conversion_function_template(^^Box)")
            }
            QueryOp::IsOperatorFunctionTemplate => {
                MetaProbe::MiscEdit("std::meta::is_operator_function_template(^^Box)")
            }
            QueryOp::IsLiteralOperatorTemplate => {
                MetaProbe::MiscEdit("std::meta::is_literal_operator_template(^^Box)")
            }
            QueryOp::IsConstructorTemplate => {
                MetaProbe::MiscEdit("std::meta::is_constructor_template(^^Box)")
            }
            QueryOp::IsConcept => MetaProbe::MiscEdit("std::meta::is_concept(^^Box)"),
            QueryOp::IsStructuredBinding => {
                MetaProbe::MiscEdit("std::meta::is_structured_binding(^^g_k)")
            }
            QueryOp::IsValue => {
                MetaProbe::MiscEdit("std::meta::is_value(std::meta::reflect_constant(E::K))")
            }
            QueryOp::IsObject => {
                MetaProbe::MiscEdit("std::meta::is_object(std::meta::reflect_object(g_k))")
            }
            QueryOp::IsClassMember => MetaProbe::StructEdit(
                "std::meta::is_class_member(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsNamespaceMember => {
                MetaProbe::StructEdit("std::meta::is_namespace_member(^^S)")
            }
            QueryOp::IsNonstaticDataMember => MetaProbe::StructEdit(
                "std::meta::is_nonstatic_data_member(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsStaticMember => MetaProbe::StructEdit(
                "std::meta::is_static_member(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::IsBase => MetaProbe::StructEdit(
                "std::meta::is_base(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[0])",
            ),
            QueryOp::HasDefaultMemberInitializer => MetaProbe::StructEdit(
                "std::meta::has_default_member_initializer(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])",
            ),
            QueryOp::HasParent => MetaProbe::StructEdit("std::meta::has_parent(^^S)"),
            QueryOp::KilnReflectionRange
            | QueryOp::KilnMemberOffset
            | QueryOp::KilnAccessContext => MetaProbe::InternalOrMutating,
        },
        // --- TraitOp (124) ---
        MetaOp::Trait(tr) => match tr {
            TraitOp::IsVoidType => MetaProbe::StructEdit(
                "std::meta::is_void_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            TraitOp::IsNullPointerType => {
                MetaProbe::StructEdit("std::meta::is_null_pointer_type(^^S)")
            }
            TraitOp::IsIntegralType => MetaProbe::StructEdit(
                "std::meta::is_integral_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            TraitOp::IsFloatingPointType => MetaProbe::StructEdit(
                "std::meta::is_floating_point_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            TraitOp::IsArrayType => MetaProbe::StructEdit("std::meta::is_array_type(^^SArr)"),
            TraitOp::IsPointerType => MetaProbe::StructEdit("std::meta::is_pointer_type(^^S)"),
            TraitOp::IsLvalueReferenceType => {
                MetaProbe::StructEdit("std::meta::is_lvalue_reference_type(^^S)")
            }
            TraitOp::IsRvalueReferenceType => {
                MetaProbe::StructEdit("std::meta::is_rvalue_reference_type(^^S)")
            }
            TraitOp::IsMemberObjectPointerType => {
                MetaProbe::StructEdit("std::meta::is_member_object_pointer_type(^^S)")
            }
            TraitOp::IsMemberFunctionPointerType => {
                MetaProbe::StructEdit("std::meta::is_member_function_pointer_type(^^S)")
            }
            TraitOp::IsEnumType => MetaProbe::MiscEdit("std::meta::is_enum_type(^^E)"),
            TraitOp::IsUnionType => MetaProbe::StructEdit("std::meta::is_union_type(^^S)"),
            TraitOp::IsClassType => MetaProbe::StructEdit("std::meta::is_class_type(^^S)"),
            TraitOp::IsFunctionType => MetaProbe::StructEdit("std::meta::is_function_type(^^S)"),
            TraitOp::IsReflectionType => {
                MetaProbe::StructEdit("std::meta::is_reflection_type(^^S)")
            }
            TraitOp::IsReferenceType => MetaProbe::StructEdit("std::meta::is_reference_type(^^S)"),
            TraitOp::IsArithmeticType => MetaProbe::StructEdit(
                "std::meta::is_arithmetic_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            TraitOp::IsFundamentalType => {
                MetaProbe::StructEdit("std::meta::is_fundamental_type(^^S)")
            }
            TraitOp::IsObjectType => MetaProbe::StructEdit("std::meta::is_object_type(^^S)"),
            TraitOp::IsScalarType => MetaProbe::StructEdit("std::meta::is_scalar_type(^^S)"),
            TraitOp::IsCompoundType => MetaProbe::StructEdit("std::meta::is_compound_type(^^S)"),
            TraitOp::IsMemberPointerType => {
                MetaProbe::StructEdit("std::meta::is_member_pointer_type(^^S)")
            }
            TraitOp::IsConstType => MetaProbe::StructEdit("std::meta::is_const_type(^^S)"),
            TraitOp::IsVolatileType => MetaProbe::StructEdit("std::meta::is_volatile_type(^^S)"),
            TraitOp::IsTriviallyCopyableType => {
                MetaProbe::StructEdit("std::meta::is_trivially_copyable_type(^^S)")
            }
            TraitOp::IsStandardLayoutType => {
                MetaProbe::StructEdit("std::meta::is_standard_layout_type(^^S)")
            }
            TraitOp::IsEmptyType => MetaProbe::StructEdit("std::meta::is_empty_type(^^S)"),
            TraitOp::IsPolymorphicType => {
                MetaProbe::StructEdit("std::meta::is_polymorphic_type(^^S)")
            }
            TraitOp::IsAbstractType => MetaProbe::StructEdit("std::meta::is_abstract_type(^^S)"),
            TraitOp::IsFinalType => MetaProbe::StructEdit("std::meta::is_final_type(^^S)"),
            TraitOp::IsAggregateType => MetaProbe::StructEdit("std::meta::is_aggregate_type(^^S)"),
            TraitOp::IsStructuralType => {
                MetaProbe::StructEdit("std::meta::is_structural_type(^^S)")
            }
            TraitOp::IsSignedType => MetaProbe::StructEdit(
                "std::meta::is_signed_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            TraitOp::IsUnsignedType => MetaProbe::StructEdit(
                "std::meta::is_unsigned_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]))",
            ),
            TraitOp::IsBoundedArrayType => {
                MetaProbe::StructEdit("std::meta::is_bounded_array_type(^^SArr)")
            }
            TraitOp::IsUnboundedArrayType => {
                MetaProbe::StructEdit("std::meta::is_unbounded_array_type(^^SArr)")
            }
            TraitOp::IsScopedEnumType => MetaProbe::MiscEdit("std::meta::is_scoped_enum_type(^^E)"),
            TraitOp::IsConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_constructible_type(^^S, {})")
            }
            TraitOp::IsDefaultConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_default_constructible_type(^^S)")
            }
            TraitOp::IsCopyConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_copy_constructible_type(^^S)")
            }
            TraitOp::IsMoveConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_move_constructible_type(^^S)")
            }
            TraitOp::IsAssignableType => {
                MetaProbe::StructEdit("std::meta::is_assignable_type(^^S&, ^^S)")
            }
            TraitOp::IsCopyAssignableType => {
                MetaProbe::StructEdit("std::meta::is_copy_assignable_type(^^S)")
            }
            TraitOp::IsMoveAssignableType => {
                MetaProbe::StructEdit("std::meta::is_move_assignable_type(^^S)")
            }
            TraitOp::IsSwappableWithType => {
                MetaProbe::StructEdit("std::meta::is_swappable_with_type(^^S&, ^^S&)")
            }
            TraitOp::IsSwappableType => MetaProbe::StructEdit("std::meta::is_swappable_type(^^S)"),
            TraitOp::IsDestructibleType => {
                MetaProbe::StructEdit("std::meta::is_destructible_type(^^S)")
            }
            TraitOp::IsTriviallyConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_trivially_constructible_type(^^S, {})")
            }
            TraitOp::IsTriviallyDefaultConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_trivially_default_constructible_type(^^S)")
            }
            TraitOp::IsTriviallyCopyConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_trivially_copy_constructible_type(^^S)")
            }
            TraitOp::IsTriviallyMoveConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_trivially_move_constructible_type(^^S)")
            }
            TraitOp::IsTriviallyAssignableType => {
                MetaProbe::StructEdit("std::meta::is_trivially_assignable_type(^^S&, ^^S)")
            }
            TraitOp::IsTriviallyCopyAssignableType => {
                MetaProbe::StructEdit("std::meta::is_trivially_copy_assignable_type(^^S)")
            }
            TraitOp::IsTriviallyMoveAssignableType => {
                MetaProbe::StructEdit("std::meta::is_trivially_move_assignable_type(^^S)")
            }
            TraitOp::IsTriviallyDestructibleType => {
                MetaProbe::StructEdit("std::meta::is_trivially_destructible_type(^^S)")
            }
            TraitOp::IsNothrowConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_constructible_type(^^S, {})")
            }
            TraitOp::IsNothrowDefaultConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_default_constructible_type(^^S)")
            }
            TraitOp::IsNothrowCopyConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_copy_constructible_type(^^S)")
            }
            TraitOp::IsNothrowMoveConstructibleType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_move_constructible_type(^^S)")
            }
            TraitOp::IsNothrowAssignableType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_assignable_type(^^S&, ^^S)")
            }
            TraitOp::IsNothrowCopyAssignableType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_copy_assignable_type(^^S)")
            }
            TraitOp::IsNothrowMoveAssignableType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_move_assignable_type(^^S)")
            }
            TraitOp::IsNothrowSwappableWithType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_swappable_with_type(^^S&, ^^S&)")
            }
            TraitOp::IsNothrowSwappableType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_swappable_type(^^S)")
            }
            TraitOp::IsNothrowDestructibleType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_destructible_type(^^S)")
            }
            TraitOp::IsImplicitLifetimeType => {
                MetaProbe::StructEdit("std::meta::is_implicit_lifetime_type(^^S)")
            }
            TraitOp::HasVirtualDestructor => {
                MetaProbe::StructEdit("std::meta::has_virtual_destructor(^^S)")
            }
            TraitOp::HasUniqueObjectRepresentations => {
                MetaProbe::StructEdit("std::meta::has_unique_object_representations(^^S)")
            }
            TraitOp::ReferenceConstructsFromTemporary => MetaProbe::StructEdit(
                "std::meta::reference_constructs_from_temporary(^^const S&, ^^S)",
            ),
            TraitOp::ReferenceConvertsFromTemporary => MetaProbe::StructEdit(
                "std::meta::reference_converts_from_temporary(^^const S&, ^^S)",
            ),
            TraitOp::Rank => MetaProbe::StructEdit("std::meta::rank(^^SArr)"),
            TraitOp::Extent => MetaProbe::StructEdit("std::meta::extent(^^SArr, 0)"),
            TraitOp::IsSameType => MetaProbe::StructEdit(
                "std::meta::is_same_type(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1]), ^^int)",
            ),
            TraitOp::IsBaseOfType => MetaProbe::StructEdit("std::meta::is_base_of_type(^^S, ^^S)"),
            TraitOp::IsVirtualBaseOfType => {
                MetaProbe::StructEdit("std::meta::is_virtual_base_of_type(^^S, ^^S)")
            }
            TraitOp::IsConvertibleType => {
                MetaProbe::StructEdit("std::meta::is_convertible_type(^^S, ^^S)")
            }
            TraitOp::IsNothrowConvertibleType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_convertible_type(^^S, ^^S)")
            }
            TraitOp::IsLayoutCompatibleType => {
                MetaProbe::StructEdit("std::meta::is_layout_compatible_type(^^S, ^^Peer)")
            }
            TraitOp::IsPointerInterconvertibleBaseOfType => MetaProbe::StructEdit(
                "std::meta::is_pointer_interconvertible_base_of_type(^^S, ^^S)",
            ),
            TraitOp::IsInvocableType => {
                MetaProbe::StructEdit("std::meta::is_invocable_type(^^S, {})")
            }
            TraitOp::IsInvocableRType => {
                MetaProbe::StructEdit("std::meta::is_invocable_r_type(^^int, ^^S, {})")
            }
            TraitOp::IsNothrowInvocableType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_invocable_type(^^S, {})")
            }
            TraitOp::IsNothrowInvocableRType => {
                MetaProbe::StructEdit("std::meta::is_nothrow_invocable_r_type(^^int, ^^S, {})")
            }
            TraitOp::RemoveConst => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::remove_const(^^const S))")
            }
            TraitOp::RemoveVolatile => MetaProbe::StructEdit(
                "std::meta::size_of(std::meta::remove_volatile(^^volatile S))",
            ),
            TraitOp::RemoveCv => MetaProbe::StructEdit(
                "std::meta::size_of(std::meta::remove_cv(^^const volatile S))",
            ),
            TraitOp::AddConst => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::add_const(^^S))")
            }
            TraitOp::AddVolatile => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::add_volatile(^^S))")
            }
            TraitOp::AddCv => MetaProbe::StructEdit("std::meta::size_of(std::meta::add_cv(^^S))"),
            TraitOp::RemoveReference => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::remove_reference(^^S&))")
            }
            TraitOp::AddLvalueReference => {
                MetaProbe::StructEdit("std::meta::add_lvalue_reference(^^S) == ^^S&")
            }
            TraitOp::AddRvalueReference => {
                MetaProbe::StructEdit("std::meta::add_rvalue_reference(^^S) == ^^S&&")
            }
            TraitOp::MakeSigned => MetaProbe::StructEdit(
                "std::meta::size_of(std::meta::make_signed(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])))",
            ),
            TraitOp::MakeUnsigned => MetaProbe::StructEdit(
                "std::meta::size_of(std::meta::make_unsigned(std::meta::type_of(std::meta::nonstatic_data_members_of(^^S, std::meta::access_context::unchecked())[1])))",
            ),
            TraitOp::RemoveExtent => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::remove_extent(^^SArr))")
            }
            TraitOp::RemoveAllExtents => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::remove_all_extents(^^SArr))")
            }
            TraitOp::RemovePointer => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::remove_pointer(^^S*))")
            }
            TraitOp::AddPointer => MetaProbe::StructEdit("std::meta::add_pointer(^^S) == ^^S*"),
            TraitOp::RemoveCvref => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::remove_cvref(^^const S&))")
            }
            TraitOp::Decay => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::decay(^^const S&))")
            }
            TraitOp::CommonType => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::common_type({^^S, ^^S}))")
            }
            TraitOp::CommonReference => MetaProbe::StructEdit(
                "std::meta::size_of(std::meta::remove_cvref(std::meta::common_reference({^^S, ^^S})))",
            ),
            TraitOp::UnderlyingType => {
                MetaProbe::MiscEdit("std::meta::size_of(std::meta::underlying_type(^^E))")
            }
            TraitOp::InvokeResult => MetaProbe::MiscEdit(
                "std::meta::size_of(std::meta::invoke_result(^^decltype(&fn_p), {^^int}))",
            ),
            TraitOp::UnwrapReference => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::unwrap_reference(^^S))")
            }
            TraitOp::UnwrapRefDecay => {
                MetaProbe::StructEdit("std::meta::size_of(std::meta::unwrap_ref_decay(^^const S&))")
            }
            TraitOp::TupleSize
            | TraitOp::TupleElement
            | TraitOp::VariantSize
            | TraitOp::VariantAlternative
            | TraitOp::TypeOrder
            | TraitOp::IsConstructibleTypeN
            | TraitOp::IsTriviallyConstructibleTypeN
            | TraitOp::IsNothrowConstructibleTypeN
            | TraitOp::IsInvocableTypeN
            | TraitOp::IsInvocableRTypeN
            | TraitOp::IsNothrowInvocableTypeN
            | TraitOp::IsNothrowInvocableRTypeN
            | TraitOp::InvokeResultN
            | TraitOp::CommonTypeN
            | TraitOp::CommonReferenceN
            | TraitOp::IsApplicableType
            | TraitOp::IsNothrowApplicableType
            | TraitOp::ApplyResult => MetaProbe::InternalOrMutating,
        },
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r7_reflection_metafunction_matrix() {
    const LIB_TRAIT_PRELUDE: &str = concat!(
        "namespace std {\n",
        "template<class, class> struct is_swappable_with { static constexpr bool value = true; };\n",
        "template<class> struct is_swappable { static constexpr bool value = true; };\n",
        "template<class, class> struct is_nothrow_swappable_with { static constexpr bool value = true; };\n",
        "template<class> struct is_nothrow_swappable { static constexpr bool value = true; };\n",
        "template<class T> struct unwrap_reference { using type = T; };\n",
        "template<class T> struct unwrap_ref_decay { using type = __remove_cvref(T); };\n",
        "template<class, class...> struct is_invocable { static constexpr bool value = false; };\n",
        "template<class, class...> struct is_nothrow_invocable { static constexpr bool value = false; };\n",
        "template<class, class, class...> struct is_invocable_r { static constexpr bool value = false; };\n",
        "template<class, class, class...> struct is_nothrow_invocable_r { static constexpr bool value = false; };\n",
        "template<class F, class... A> struct invoke_result { using type = int; };\n",
        "template<class T, class...> struct common_type { using type = T; };\n",
        "template<class T, class...> struct common_reference { using type = T; };\n",
        "}\n",
    );

    let support = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/support");
    let inc = format!("-I{}", support.display());

    let mut struct_watchers = Vec::new();
    let mut misc_watchers = Vec::new();
    let mut acc_watchers = Vec::new();

    let mut total_ops = 0usize;
    let mut live_ops = 0usize;
    for (idx, op) in MetaOp::all().enumerate() {
        total_ops += 1;
        match classify_meta_op(op) {
            MetaProbe::StructEdit(expr) => {
                live_ops += 1;
                struct_watchers.push((idx, expr));
            }
            MetaProbe::MiscEdit(expr) => {
                live_ops += 1;
                misc_watchers.push((idx, expr));
            }
            MetaProbe::AccessAnnotEdit(expr) => {
                live_ops += 1;
                acc_watchers.push((idx, expr));
            }
            MetaProbe::InternalOrMutating => {}
        }
    }
    assert!(total_ops >= 250, "expected full MetaOp table, got {total_ops}");
    assert!(live_ops >= 200, "expected >=200 live reflection watchers, got {live_ops}");

    let mut all_escapes = Vec::new();

    // TU 1: Struct field reorder covering all StructEdit metafunctions.
    {
        let mut src = String::from(concat!(
            "#include \"kiln_meta.h\"\n",
            "#include \"kiln_meta_queries.h\"\n",
            "#include \"kiln_meta_traits.h\"\n",
        ));
        src.push_str(LIB_TRAIT_PRELUDE);
        src.push_str(concat!(
            "struct S;\n",
            "struct S { char c; int i; char d; };\n",
            "struct Peer { char c; char d; int i; };\n",
            "using SAlias = S;\n",
            "using SArr = char[sizeof(S)];\n",
        ));
        for (idx, expr) in &struct_watchers {
            let _ = writeln!(src, "constexpr auto mw_{idx} = {expr};");
        }
        let s = run_oracle_case(
            "meta_struct_edit",
            &src,
            "char c; int i; char d;",
            "char c; char d; int i;",
            &["-std=c++26", "-freflection", &inc],
            true,
        );
        all_escapes.extend(s.escapes);
    }

    // TU 2: Enum + template + value edit covering all MiscEdit metafunctions.
    {
        let mut src = String::from(concat!(
            "#include \"kiln_meta.h\"\n",
            "#include \"kiln_meta_queries.h\"\n",
            "#include \"kiln_meta_traits.h\"\n",
        ));
        src.push_str(LIB_TRAIT_PRELUDE);
        src.push_str(concat!(
            "enum E { K = 4, K2 = 8 };\n",
            "constexpr int g_k = E::K;\n",
            "constexpr int fn_p(int a = 1) { return a; }\n",
            "template<int N> struct Box { char buf[N]; };\n",
            "template<int N> requires (N >= 6) struct OnlyBig {};\n",
            "template<int N> using ArrT = char[N];\n",
        ));
        for (idx, expr) in &misc_watchers {
            let _ = writeln!(src, "constexpr auto mm_{idx} = {expr};");
        }
        let s = run_oracle_case(
            "meta_misc_edit",
            &src,
            "K = 4",
            "K = 9",
            &["-std=c++26", "-freflection", &inc],
            true,
        );
        all_escapes.extend(s.escapes);
    }

    // TU 3: Access + annotation edit covering all AccessAnnotEdit metafunctions.
    {
        let mut src = String::from(concat!(
            "#include \"kiln_meta.h\"\n",
            "#include \"kiln_meta_queries.h\"\n",
            "#include \"kiln_meta_traits.h\"\n",
            "struct Base { int b; };\n",
            "struct [[=1]] S;\n",
            "struct [[=1]] S { private: int x; };\n",
            "struct Der : private Base { int y; };\n",
        ));
        for (idx, expr) in &acc_watchers {
            let _ = writeln!(src, "constexpr auto ma_{idx} = {expr};");
        }
        let s = run_oracle_case(
            "meta_access_annot_edit",
            &src,
            "private: int x;",
            "public: int x;",
            &["-std=c++26", "-freflection", &inc],
            true,
        );
        all_escapes.extend(s.escapes);
    }

    assert!(
        all_escapes.is_empty(),
        "reflection metafunction matrix found {} escape(s):\n{}",
        all_escapes.len(),
        all_escapes.join("\n")
    );
    eprintln!(
        "[§8 reflection matrix] total_meta_ops={total_ops} live_watchers={live_ops} escapes=0"
    );
}

// ============================================================================
// 4. A3 Boundary Cell: Named §6 item 7 never-computed-results boundary
// ============================================================================

/// Client Amendment A3: explicit matrix boundary cell where a semantic result
/// changes *strictly* at the §6 item 7 never-computed-results boundary under
/// `-fsyntax-only` (marked `ExpectedOutsidePromise`):
/// 1. A non-`constexpr` namespace-scope variable `int g_runtime = f();`, whose
///    stored verdict (WP-5584, spec/ast.md §25.1) no constant expression reads
///    and which is not part of its identity.
/// 2. A non-`constexpr` function body `int fn_local_s() { S s; (void)s; return 0; }`
///    whose stack-frame layout of `S` is computed only by codegen, never by
///    `Sema` under `-fsyntax-only`.
///
/// By contrast, a `constexpr` variable `constexpr int g_const = f();` and a
/// `sizeof(S)` consumer in the SAME TU *do* have their results computed under
/// `-fsyntax-only` and MUST be evicted!
#[test]
fn stage2_r7_a3_never_computed_boundary_cell() {
    let dir = Scratch::new("a3-boundary-cell");
    let code = concat!(
        "struct S;\n",
        "struct S { char c; int i; char d; };\n",
        "constexpr int f() { return 1; }\n",
        "// ExpectedOutsidePromise (A3 / §6 item 7): value read by no constant expression\n",
        "int g_runtime = f();\n",
        "int fn_local_s() { S s; (void)s; return 0; }\n",
        "// Inside the promise: evaluated under -fsyntax-only -> MUST be evicted\n",
        "constexpr int g_const = f();\n",
        "constexpr unsigned long s_sz = sizeof(S);\n",
    );
    let main = dir.write("a3.cpp", code);
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++20",
        "--target=x86_64-unknown-linux-gnu",
        main.to_str().unwrap(),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();

    let find_by = |ast: &Ast, kind: DeclKind, name: &str| -> DeclId {
        ast.decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == kind
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("decl `{name}` not found"))
    };

    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let g_runtime = find_by(fe.ast, DeclKind::Var, "g_runtime");
        let fn_local_s = find_by(fe.ast, DeclKind::Function, "fn_local_s");
        let g_const = find_by(fe.ast, DeclKind::Var, "g_const");
        let s_sz = find_by(fe.ast, DeclKind::Var, "s_sz");

        // `g_runtime` holds the value of its initializer, which is not compared.
        assert!(
            matches!(fe.ast.decls.var(g_runtime).unwrap().eval.state(), VarEvalState::Value(_)),
            "A3 precondition: non-constexpr `g_runtime` holds the value taken at its declaration"
        );

        let f1 = "char c; int i; char d;";
        let s1 = code.find(f1).unwrap() as u32;
        let f2 = "return 1;";
        let s2 = code.find(f2).unwrap() as u32;
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![
                    TextReplacement::new(s1, s1 + f1.len() as u32, "char c; char d; int i;"),
                    TextReplacement::new(s2, s2 + f2.len() as u32, "return 2;"),
                ],
            }],
            moves: Vec::new(),
            paste_floor: None,
        };
        run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
            u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
            // Inside the promise: MUST be unmapped.
            assert!(
                u.decl_map.get(g_const).is_none(),
                "inside promise: `constexpr int g_const = f()` MUST be evicted"
            );
            assert!(
                u.decl_map.get(s_sz).is_none(),
                "inside promise: `constexpr unsigned long s_sz = sizeof(S)` MUST be evicted"
            );
            // ExpectedOutsidePromise (A3 / §6 item 7): never computed under -fsyntax-only
            // or read by no constant expression, so `DeclMap` leaves them MAPPED (named non-promise in spec/ast.md & spec/driver.md).
            assert!(
                u.decl_map.get(g_runtime).is_some(),
                "A3 boundary cell (ExpectedOutsidePromise): non-constexpr `g_runtime` stays MAPPED"
            );
            assert!(
                u.decl_map.get(fn_local_s).is_some(),
                "A3 boundary cell (ExpectedOutsidePromise): non-constexpr `fn_local_s` stays MAPPED"
            );
        })
        .expect("A3 boundary cell exact_path must succeed");
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

// ============================================================================
// 5. Randomized Soak (fast smoke in CI + full `#[ignore]` soak)
// ============================================================================

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn pick(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
}

#[allow(clippy::cast_precision_loss)]
fn run_randomized_soak(seed: u64, count: usize) {
    let mut rng = SplitMix64(seed);
    let mut total_kept = 0usize;
    let mut total_changed = 0usize;
    let mut total_unchanged = 0usize;
    let mut total_unchanged_refused = 0usize;
    let mut total_unattributed = 0u32;
    let mut all_escapes = Vec::new();

    for i in 0..count {
        let edit_kind = EDITS[rng.pick(EDITS.len())];
        let fix = edit_fixture(edit_kind);
        let mut src = String::new();
        src.push_str(fix.header);
        src.push_str(
            "template<unsigned long N> struct ConsTag { static constexpr unsigned long v = N; };\n",
        );
        src.push_str("struct ConsBox { unsigned long val; };\n");

        // Random 3..6 carrier chains (1..3 hops each) feeding random consumers.
        let n_chains = 3 + rng.pick(4);
        for c in 0..n_chains {
            let carrier = CARRIERS[rng.pick(CARRIERS.len())];
            let mut expr = emit_carrier(&mut src, &fix, carrier, c);
            // Optional 2nd hop (wrapper constexpr fn, alias, or holder struct).
            let hops = rng.pick(3);
            for h in 0..hops {
                let hop_id = c * 10 + h;
                match rng.pick(4) {
                    0 => {
                        let _ = writeln!(
                            src,
                            "constexpr unsigned long hop_fn_{hop_id}() {{ return {expr} + 1UL; }}"
                        );
                        expr = format!("hop_fn_{hop_id}()");
                    }
                    1 => {
                        let _ = writeln!(src, "using HopArr_{hop_id} = char[{expr} + 1UL];");
                        expr = format!("sizeof(HopArr_{hop_id})");
                    }
                    2 => {
                        let _ =
                            writeln!(src, "struct HopHold_{hop_id} {{ char b[{expr} + 1UL]; }};");
                        expr = format!("sizeof(HopHold_{hop_id})");
                    }
                    _ => {
                        let _ = writeln!(
                            src,
                            "constexpr auto hop_lam_{hop_id} = []() {{ return {expr} + 1UL; }};"
                        );
                        expr = format!("hop_lam_{hop_id}()");
                    }
                }
            }
            let n_readers = 1 + rng.pick(3);
            for r in 0..n_readers {
                let cons = CONSUMERS[rng.pick(CONSUMERS.len())];
                emit_consumer(&mut src, cons, &expr, &format!("s{i}_c{c}_r{r}"));
            }
        }

        // Unchanged negative controls (to measure true over-refusal rate!).
        let n_neg = 4 + rng.pick(4);
        for n in 0..n_neg {
            let _ = writeln!(src, "constexpr unsigned long neg_v_{i}_{n} = {}UL;", 100 + n * 7);
            let _ = writeln!(src, "enum NegE_{i}_{n} {{ neg_ek_{i}_{n} = {} }};", 20 + n);
            let _ = writeln!(src, "struct NegRec_{i}_{n} {{ int a; long long b; }};");
        }
        if fix.layout_target || fix.access_target {
            let _ = writeln!(src, "S* neg_ptr_{i} = nullptr;");
        }

        let stats = run_oracle_case(
            &format!("soak_{i}_{}", fix.name),
            &src,
            fix.find,
            fix.replace,
            &["-std=c++20"],
            false,
        );
        total_kept += stats.kept_observed;
        total_changed += stats.changed_observed;
        total_unchanged += stats.unchanged_total;
        total_unchanged_refused += stats.unchanged_refused;
        total_unattributed = total_unattributed.saturating_add(stats.unattributed_referent_count);
        all_escapes.extend(stats.escapes);
    }

    let over_refusal_pct = if total_unchanged > 0 {
        (total_unchanged_refused as f64) * 100.0 / (total_unchanged as f64)
    } else {
        0.0
    };
    eprintln!(
        "[§8 soak seed={seed:#x} programs={count}] kept_obs={total_kept} changed_obs={total_changed} escapes={} over_refusal={total_unchanged_refused}/{total_unchanged} ({over_refusal_pct:.2}%) unattributed_referent_count={total_unattributed}",
        all_escapes.len()
    );
    assert!(
        all_escapes.is_empty(),
        "randomized soak found {} MAPPED-CHANGED escape(s):\n{}",
        all_escapes.len(),
        all_escapes.join("\n")
    );
}

#[test]
fn stage2_r7_randomized_soak_smoke() {
    run_randomized_soak(0x0000_0007_3994_0001, 12);
}

#[test]
#[ignore = "nightly/tag randomized soak for WP-3994 r7; run with --ignored --nocapture"]
fn stage2_r7_randomized_soak_full() {
    run_randomized_soak(0x0000_0007_3994_CAFE, 100);
}

#[cfg(target_os = "linux")]
fn proc_status_kib(key: &str) -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn proc_status_kib(_key: &str) -> Option<u64> {
    None
}

/// §5.4 Cost Measurement on real LLVM-19 (`llvmorg-19.1.7` `lib/Support`:
/// `StringRef.cpp`, `CommandLine.cpp`, `APInt.cpp`) when `/build/llvm-19` is
/// warm on disk. Measures plain parse time, exact-path parse time, full
/// `run_exact_path` time, `DeclMap` / `AnswerLog` sizes, peak RSS (`VmHWM`),
/// and `unattributed_referent_count`.
#[test]
#[ignore = "§5.4 LLVM-19 lib/Support cost benchmark; run with --ignored --nocapture"]
#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
fn stage2_r7_llvm19_support_cost_benchmark() {
    let llvm_src = std::env::var_os("KILN_LLVM19_SRC")
        .map_or_else(|| PathBuf::from("/build/llvm-19/llvm"), PathBuf::from);
    let llvm_bld = std::env::var_os("KILN_LLVM19_BUILD")
        .map_or_else(|| PathBuf::from("/build/llvm-19-build"), PathBuf::from);
    if !llvm_src.exists() || !llvm_bld.exists() {
        assert!(
            std::env::var("KILN_REQUIRE_LLVM19_TREE").as_deref() != Ok("1"),
            "[§5.4 bench] LLVM-19 source ({}) or build ({}) tree not present and KILN_REQUIRE_LLVM19_TREE=1",
            llvm_src.display(),
            llvm_bld.display(),
        );
        eprintln!(
            "[§5.4 bench] {} / {} not present on disk; skipping",
            llvm_src.display(),
            llvm_bld.display()
        );
        return;
    }

    let units = ["StringRef.cpp", "CommandLine.cpp", "APInt.cpp"];
    let base_flags: Vec<String> = vec![
        "-fsyntax-only".to_owned(),
        "-DGTEST_HAS_RTTI=0".to_owned(),
        "-D_GNU_SOURCE".to_owned(),
        "-D__STDC_CONSTANT_MACROS".to_owned(),
        "-D__STDC_FORMAT_MACROS".to_owned(),
        "-D__STDC_LIMIT_MACROS".to_owned(),
        format!("-I{}", llvm_bld.join("lib/Support").display()),
        format!("-I{}", llvm_src.join("lib/Support").display()),
        format!("-I{}", llvm_bld.join("include").display()),
        format!("-I{}", llvm_src.join("include").display()),
        "-fPIC".to_owned(),
        "-fno-semantic-interposition".to_owned(),
        "-fvisibility-inlines-hidden".to_owned(),
        "-std=c++17".to_owned(),
        "-fno-exceptions".to_owned(),
        "-fno-rtti".to_owned(),
    ];

    for unit in units {
        let path = llvm_src.join("lib/Support").join(unit);
        let bytes = std::fs::read(&path).expect("read llvm unit");
        let eof = u32::try_from(bytes.len()).expect("file fits u32");
        let mut cl = base_flags.clone();
        cl.push(path.to_str().unwrap().to_owned());

        let t0 = std::time::Instant::now();
        let r_plain = run_front_end("kiln++", &cl, FrontEndOptions::default(), |_fe| {}).unwrap();
        let plain_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(r_plain.errors, 0, "{unit} plain parse failed: {:?}", r_plain.first_error);

        let rss_before = proc_status_kib("VmRSS:").unwrap_or(0);
        let t1 = std::time::Instant::now();
        let mut exact_ms = 0.0;
        let mut decls_total = 0usize;
        let mut decls_mapped = 0usize;
        let mut decls_unmapped = 0usize;
        let mut unattributed = 0u32;
        let mut answer_entries = 0usize;
        let mut answer_val_ids = 0usize;

        let r_ext = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let p_ext_ms = t1.elapsed().as_secs_f64() * 1000.0;
            decls_total = fe.ast.decls.len();
            answer_entries = fe.answers.by_decl.len();
            answer_val_ids = fe.answers.by_decl.values().map(|a| a.val_ids.len()).sum();

            let cfg = ExactPathConfig::from_front_end(fe);
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: path.clone(),
                    replacements: vec![TextReplacement::insert(
                        eof,
                        "\nnamespace kiln_r7_bench { int bench_probe_fn(int x) { return x + 1; } }\n",
                    )],
                }],
                moves: Vec::new(),
                paste_floor: None,
            };
            let t2 = std::time::Instant::now();
            let rep = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    decls_mapped = u.decl_map.mapped_len();
                    decls_unmapped = u.decl_map.unmapped_len();
                    unattributed = u.decl_map.unattributed_referent_count();
                },
            )
            .unwrap_or_else(|e| panic!("{unit} run_exact_path failed: {e:?}"));
            exact_ms = t2.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(rep.report.errors, 0);
            let rss_after = proc_status_kib("VmRSS:").unwrap_or(0);
            let hwm = proc_status_kib("VmHWM:").unwrap_or(0);
            eprintln!(
                "[§5.4 llvm-19 {unit}] plain_parse={plain_ms:.1}ms extents_parse={p_ext_ms:.1}ms exact_path={exact_ms:.1}ms decls={decls_total} mapped={decls_mapped} unmapped={decls_unmapped} unattributed={unattributed} answers={answer_entries} val_ids={answer_val_ids} rss_delta={:.1}MiB peak_hwm={:.1}MiB",
                (rss_after as f64 - rss_before as f64) / 1024.0,
                (hwm as f64) / 1024.0,
            );
        })
        .unwrap();
        assert_eq!(r_ext.errors, 0, "{unit} extents parse failed: {:?}", r_ext.first_error);
        let _ = exact_ms;
    }
}

/// MED-1: C++26 reflection values (`Scalar::Reflection`) are projected across
/// `P` and `P'` under `DeclMap`:
/// - Positive: `^^int`, `^^S`, `^^f`, `^^Alias`, `^^NS`, `^^Box` stay MAPPED
///   when unrelated code is edited.
/// - Negative: editing the reflected entity (`S`, `f`, `Alias`) or changing the
///   reflected type evicts the watcher (`escapes == 0`).
#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r7_reflection_value_projection() {
    let base_code = concat!(
        "namespace NS { int ns_v = 1; }\n",
        "template<class T> struct Box { T v; };\n",
        "struct S { int a; };\n",
        "using Alias = int;\n",
        "int f(int x) { return x; }\n",
        "constexpr int unrelated = 10;\n",
        "constexpr auto kr = ^^int;\n",
        "constexpr auto ks = ^^S;\n",
        "constexpr auto kf = ^^f;\n",
        "constexpr auto ka = ^^Alias;\n",
        "constexpr auto kns = ^^NS;\n",
        "constexpr auto kt = ^^Box;\n",
    );

    // 1. Positive: edit `unrelated`, verify ALL reflection watchers stay MAPPED!
    {
        let scratch = Scratch::new("refl_proj_pos");
        let path = scratch.write("main.cpp", base_code);
        let cl: Vec<String> = vec![
            "-fsyntax-only".into(),
            "-std=c++26".into(),
            "-freflection".into(),
            path.to_str().unwrap().into(),
        ];
        let pos = base_code.find("unrelated = 10").unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: path.clone(),
                replacements: vec![TextReplacement::new(
                    pos as u32,
                    (pos + "unrelated = 10".len()) as u32,
                    "unrelated = 99",
                )],
            }],
            moves: Vec::new(),
            paste_floor: None,
        };
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let find_var = |name: &str| -> DeclId {
                fe.ast
                    .decls
                    .ids()
                    .find(|&d| {
                        fe.ast.decls.get(d).kind() == DeclKind::Var
                            && decl_qual_name(fe.ast, d).as_deref() == Some(name)
                    })
                    .unwrap_or_else(|| panic!("missing var {name}"))
            };
            let watchers: Vec<(&str, DeclId)> = ["kr", "ks", "kf", "ka", "kns", "kt"]
                .into_iter()
                .map(|n| (n, find_var(n)))
                .collect();
            let cfg = ExactPathConfig::from_front_end(fe);
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                for &(name, d) in &watchers {
                    assert!(
                        u.decl_map.get(d).is_some(),
                        "MED-1 positive: `{name}` MUST stay MAPPED on unrelated edit, got {:?}",
                        u.decl_map.unmapped_reason(d)
                    );
                }
            })
            .expect("reflection positive exact_path must succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 2. Negative A: edit `S` -> `ks` MUST be evicted while `kr`/`kf`/`ka` stay MAPPED!
    {
        let scratch = Scratch::new("refl_proj_neg_s");
        let path = scratch.write("main.cpp", base_code);
        let cl: Vec<String> = vec![
            "-fsyntax-only".into(),
            "-std=c++26".into(),
            "-freflection".into(),
            path.to_str().unwrap().into(),
        ];
        let pos = base_code.find("struct S { int a; };").unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: path.clone(),
                replacements: vec![TextReplacement::new(
                    pos as u32,
                    (pos + "struct S { int a; };".len()) as u32,
                    "struct S { long a; };",
                )],
            }],
            moves: Vec::new(),
            paste_floor: None,
        };
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let find_var = |name: &str| -> DeclId {
                fe.ast
                    .decls
                    .ids()
                    .find(|&d| {
                        fe.ast.decls.get(d).kind() == DeclKind::Var
                            && decl_qual_name(fe.ast, d).as_deref() == Some(name)
                    })
                    .unwrap()
            };
            let kr = find_var("kr");
            let ks = find_var("ks");
            let kf = find_var("kf");
            let ka = find_var("ka");
            let cfg = ExactPathConfig::from_front_end(fe);
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                assert!(
                    u.decl_map.get(ks).is_none(),
                    "MED-1 negative: `ks` (^^S) MUST be evicted when S changes"
                );
                assert!(u.decl_map.get(kr).is_some(), "unrelated `kr` (^^int) should stay MAPPED");
                assert!(u.decl_map.get(kf).is_some(), "unrelated `kf` (^^f) should stay MAPPED");
                assert!(
                    u.decl_map.get(ka).is_some(),
                    "unrelated `ka` (^^Alias) should stay MAPPED"
                );
            })
            .expect("reflection neg S exact_path must succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 3. Negative B: edit `Alias` underlying type -> `ka` MUST be evicted, `escapes == 0`!
    {
        let s = run_oracle_case(
            "refl_proj_neg_alias",
            base_code,
            "using Alias = int;",
            "using Alias = long;",
            &["-std=c++26", "-freflection"],
            true,
        );
        assert!(s.escapes.is_empty(), "MED-1 alias edit escaped: {:?}", s.escapes);
    }

    // 4. Negative C: edit `f` signature -> `kf` MUST be evicted, `escapes == 0`!
    {
        let s = run_oracle_case(
            "refl_proj_neg_fn",
            base_code,
            "int f(int x) { return x; }",
            "long f(int x) { return x; }",
            &["-std=c++26", "-freflection"],
            true,
        );
        assert!(s.escapes.is_empty(), "MED-1 fn edit escaped: {:?}", s.escapes);
    }
}

/// Fast CI regression test for MED-3 patterns: no-op edit must produce ZERO
/// `R-equal` / `R-record` evictions on records containing `extern template`
/// specializations, synthesized nested member classes (e.g. `_Vector_impl`),
/// macro-expanded fields, and pointer fields to macro-namespace classes.
#[test]
fn stage2_r7_med3_noop_record_stability() {
    let code = concat!(
        "#define BEGIN_NS namespace __v2 {\n",
        "#define END_NS }\n",
        "#define MY_UINT unsigned int\n",
        "BEGIN_NS\n",
        "class Category { public: virtual ~Category(); };\n",
        "END_NS\n",
        "template<class T> struct VecBase {\n",
        "    struct VecImpl { T* start; T* finish; };\n",
        "    VecImpl impl;\n",
        "};\n",
        "template<class T> struct Vec : VecBase<T> {};\n",
        "template<class C> struct BasicIos { C* buf; };\n",
        "extern template struct BasicIos<char>;\n",
        "struct ErrCode { int val; const __v2::Category* cat; };\n",
        "struct MbState { int count; union { MY_UINT wch; char wchb[4]; } val; };\n",
        "struct Tzdb { Vec<int> zones; BasicIos<char> ios; ErrCode err; MbState mb; };\n",
        "int sentinel_fn(int x) { return x + 1; }\n",
    );
    let scratch = Scratch::new("med3_noop_fast");
    let path = scratch.write("main.cpp", code);
    let eof = u32::try_from(code.len()).unwrap();
    let cl: Vec<String> =
        vec!["-fsyntax-only".into(), "-std=c++20".into(), path.to_str().unwrap().into()];
    let edit = ExactPathEdit {
        file_edits: vec![FileEdit {
            path: path.clone(),
            replacements: vec![TextReplacement::insert(eof, "\n// no-op\n")],
        }],
        moves: Vec::new(),
        paste_floor: None,
    };
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let find_rec = |name: &str| -> DeclId {
            fe.ast
                .decls
                .ids()
                .find(|&d| {
                    fe.ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && fe.ast.definition(d) == Some(d)
                        && decl_qual_name(fe.ast, d).as_deref() == Some(name)
                })
                .unwrap_or_else(|| panic!("missing record {name}"))
        };
        let recs: Vec<(&str, DeclId)> =
            ["ErrCode", "MbState", "Tzdb"].into_iter().map(|n| (n, find_rec(n))).collect();
        run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
            for &(name, d) in &recs {
                assert!(
                    u.decl_map.get(d).is_some(),
                    "MED-3 fast regression: `{name}` MUST stay MAPPED on no-op edit, got {:?}",
                    u.decl_map.unmapped_reason(d)
                );
            }
            for (&d, &reason) in u.decl_map.unmapped() {
                if let kiln_ast::exact_map::UnmappedReason::ReferentUnmapped { read, .. } = reason {
                    assert_eq!(
                        read,
                        kiln_ast::exact_map::ReferentReadKind::Signature,
                        "MED-3 fast regression: unexpected non-Signature eviction on {d:?}: {reason:?}"
                    );
                }
            }
        })
        .expect("MED-3 fast regression exact_path must succeed");
    })
    .unwrap();
    assert_eq!(r.errors, 0);
}

/// MED-3 positive controls: prove that a REAL layout/field/vtable edit in EACH
/// relaxed record class (macro-expanded field decl, synthesized nested member
/// record, `extern template` / explicitly instantiated member record both with
/// and without a vtable, and direct body edit inside an `extern template`
/// class) IS still caught with `escapes == 0`, evicting dependent records and
/// layout watchers.
#[test]
#[allow(clippy::too_many_lines)]
fn stage2_r7_med3_positive_edit_controls() {
    struct Case {
        label: &'static str,
        code: &'static str,
        find: &'static str,
        replace: &'static str,
    }

    let cases = [
        // 1a. Macro-expanded field declaration: change field type via macro invocation.
        Case {
            label: "med3_pos_macro_field_arg",
            code: concat!(
                "#define MY_FIELD(T, N) T N;\n",
                "struct MbState { int count; union { MY_FIELD(unsigned int, wch) char wchb[4]; } val; };\n",
                "struct Holder { MbState mb; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "MY_FIELD(unsigned int, wch)",
            replace: "MY_FIELD(unsigned long long, wch)",
        },
        // 1b. Macro-expanded field declaration: add a macro-expanded field inside record.
        Case {
            label: "med3_pos_macro_field_add",
            code: concat!(
                "#define MY_FIELD(T, N) T N;\n",
                "struct MacroRec { MY_FIELD(int, a) char tail; };\n",
                "struct Holder { MacroRec r; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "MY_FIELD(int, a)",
            replace: "MY_FIELD(int, a) MY_FIELD(double, b)",
        },
        // 1c. Untouched macro-expanded field decl whose by-value type changes layout
        //     (MbState itself is kept and must be evicted purely via R-record).
        Case {
            label: "med3_pos_macro_field_kept_record",
            code: concat!(
                "struct Inner { int a; };\n",
                "#define MY_INNER Inner\n",
                "struct MbState { int count; union { MY_INNER wch; char wchb[4]; } val; };\n",
                "struct Holder { MbState mb; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "struct Inner { int a; };",
            replace: "struct Inner { int a; double b; };",
        },
        // 2. Synthesized nested member record inside an implicitly instantiated class template.
        Case {
            label: "med3_pos_synth_nested_member",
            code: concat!(
                "template<class T> struct VecBase {\n",
                "    struct VecImpl { T* start; T* finish; };\n",
                "    VecImpl impl;\n",
                "};\n",
                "template<class T> struct Vec : VecBase<T> {};\n",
                "struct Tzdb { Vec<int> zones; char z; };\n",
                "constexpr unsigned long sz = sizeof(Tzdb);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "struct VecImpl { T* start; T* finish; };",
            replace: "struct VecImpl { T* start; T* finish; T* cap; };",
        },
        // 3a. `extern template` member record WITHOUT a vtable (field edit).
        Case {
            label: "med3_pos_extern_templ_member_no_vtable",
            code: concat!(
                "template<class C> struct BasicIos {\n",
                "    struct State { C* buf; };\n",
                "    State st;\n",
                "};\n",
                "extern template struct BasicIos<char>;\n",
                "struct Holder { BasicIos<char> ios; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "struct State { C* buf; };",
            replace: "struct State { C* buf; long long extra; };",
        },
        // 3b. `extern template` member record WITH a vtable (field edit).
        Case {
            label: "med3_pos_extern_templ_member_with_vtable_field",
            code: concat!(
                "template<class C> struct BasicIosV {\n",
                "    struct State {\n",
                "        virtual ~State() {}\n",
                "        C* buf;\n",
                "    };\n",
                "    State st;\n",
                "};\n",
                "extern template struct BasicIosV<char>;\n",
                "struct Holder { BasicIosV<char> ios; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "C* buf;",
            replace: "C* buf; long long extra;",
        },
        // 3c. `extern template` member record gaining a vtable (adding virtual method).
        Case {
            label: "med3_pos_extern_templ_member_add_vtable",
            code: concat!(
                "template<class C> struct BasicIosGainV {\n",
                "    struct State {\n",
                "        int tag;\n",
                "        int ping() { return tag; }\n",
                "    };\n",
                "    State st;\n",
                "};\n",
                "extern template struct BasicIosGainV<char>;\n",
                "struct Holder { BasicIosGainV<char> ios; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "int ping() { return tag; }",
            replace: "virtual int ping() { return tag; }",
        },
        // 3d. Explicitly instantiated member record WITHOUT a vtable.
        Case {
            label: "med3_pos_expl_inst_member_no_vtable",
            code: concat!(
                "template<class C> struct ExplBox {\n",
                "    struct Inner { C* p; };\n",
                "    Inner in;\n",
                "};\n",
                "template struct ExplBox<char>;\n",
                "struct Holder { ExplBox<char> box; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "struct Inner { C* p; };",
            replace: "struct Inner { C* p; long long q; };",
        },
        // 3e. Explicitly instantiated member record WITH a vtable.
        Case {
            label: "med3_pos_expl_inst_member_with_vtable",
            code: concat!(
                "template<class C> struct ExplBoxV {\n",
                "    struct Inner {\n",
                "        virtual int kind() { return 1; }\n",
                "        C* p;\n",
                "    };\n",
                "    Inner in;\n",
                "};\n",
                "template struct ExplBoxV<char>;\n",
                "struct Holder { ExplBoxV<char> box; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "C* p;",
            replace: "C* p; long long q;",
        },
        // 4a. Direct body edit inside an `extern template` class (without vtable).
        Case {
            label: "med3_pos_extern_templ_direct_body",
            code: concat!(
                "template<class C> struct DirectIos { C* buf; int flags; };\n",
                "extern template struct DirectIos<char>;\n",
                "struct Holder { DirectIos<char> ios; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "C* buf; int flags;",
            replace: "C* buf; long long flags; int extra;",
        },
        // 4b. Direct body edit inside an `extern template` class (with vtable).
        Case {
            label: "med3_pos_extern_templ_direct_body_vtable",
            code: concat!(
                "template<class C> struct DirectIosV {\n",
                "    virtual ~DirectIosV() {}\n",
                "    C* buf;\n",
                "};\n",
                "extern template struct DirectIosV<char>;\n",
                "struct Holder { DirectIosV<char> ios; char z; };\n",
                "constexpr unsigned long sz = sizeof(Holder);\n",
                "struct Unrelated { int a; };\n",
            ),
            find: "C* buf;",
            replace: "C* buf; long long extra;",
        },
    ];

    for case in &cases {
        let stats =
            run_oracle_case(case.label, case.code, case.find, case.replace, &["-std=c++20"], true);
        assert!(
            stats.escapes.is_empty(),
            "MED-3 positive control `{}` escaped:\n{}",
            case.label,
            stats.escapes.join("\n")
        );
        assert!(
            stats.changed_observed >= 2,
            "MED-3 positive control `{}` expected at least 2 changed kept observables \
             (dependent record + constexpr watcher), got {}",
            case.label,
            stats.changed_observed
        );
    }
}

/// MED-3 + LOW-5: No-op edit on `#include <bits/stdc++.h>` under debug builds
/// (with all `debug_assert!`s active, including the unframed-answer assertion)
/// must produce ZERO `R-equal` / `R-record` evictions and never fire any debug
/// assertion.
#[test]
#[ignore = "slow (~40s debug) <bits/stdc++.h> no-op + LOW-5 debug_assert check; run with --ignored --nocapture"]
#[allow(clippy::too_many_lines)]
fn stage2_r7_bits_stdcpp_noop_zero_evictions() {
    let code = "#include <bits/stdc++.h>\nint sentinel_fn(int x) { return x + 1; }\n";
    let scratch = Scratch::new("bits_stdcpp_noop");
    let path = scratch.write("main.cpp", code);
    let eof = u32::try_from(code.len()).unwrap();
    let cl: Vec<String> =
        vec!["-fsyntax-only".into(), "-std=c++20".into(), path.to_str().unwrap().into()];
    let edit = ExactPathEdit {
        file_edits: vec![FileEdit {
            path: path.clone(),
            replacements: vec![TextReplacement::insert(eof, "\n// no-op comment\n")],
        }],
        moves: Vec::new(),
        paste_floor: None,
    };
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let rep = run_exact_path(
            fe.ast,
            fe.sm,
            &cfg,
            "kiln++",
            &cl,
            opts_with_extents(),
            &edit,
            |u| {
                let mut non_sig_evictions: Vec<String> = Vec::new();
                let mut sig_unattr = 0usize;
                let mut lay_count = 0usize;
                let mut val_count = 0usize;
                let mut sat_count = 0usize;
                for (&d, &reason) in u.decl_map.unmapped() {
                    if let kiln_ast::exact_map::UnmappedReason::ReferentUnmapped {
                        referent,
                        read,
                    } = reason
                    {
                        match read {
                            kiln_ast::exact_map::ReferentReadKind::Signature => {
                                if matches!(
                                    referent,
                                    kiln_ast::exact_map::UnmappedReferent::Unattributed
                                ) {
                                    sig_unattr += 1;
                                }
                            }
                            kiln_ast::exact_map::ReferentReadKind::Layout => {
                                lay_count += 1;
                                let qname =
                                    decl_qual_name(fe.ast, d).unwrap_or_else(|| format!("{d:?}"));
                                let kind = fe.ast.decls.get(d).kind();
                                let o_ans = fe.answers.get(d);
                                let blame_detail = match referent {
                                    kiln_ast::exact_map::UnmappedReferent::Decl(b) => {
                                        let bk = fe.ast.decls.get(b).kind();
                                        let bn = decl_qual_name(fe.ast, b)
                                            .unwrap_or_else(|| format!("{b:?}"));
                                        let br = u.decl_map.unmapped_reason(b);
                                        format!(" blame={b:?}({bk:?} `{bn}` => {br:?})")
                                    }
                                    kiln_ast::exact_map::UnmappedReferent::Unattributed => {
                                        let fields_info: Vec<String> = fe
                                            .ast
                                            .members(d)
                                            .filter(|&m| {
                                                fe.ast.decls.get(m).kind() == DeclKind::Field
                                            })
                                            .map(|m| {
                                                let mn = decl_qual_name(fe.ast, m)
                                                    .unwrap_or_default();
                                                let mr = u.decl_map.unmapped_reason(m);
                                                let ty_str = fe.ast.decls.get(m).ty().map(|t| {
                                                    let names =
                                                        kiln_ast::dump::AstNames::new(fe.ast);
                                                    kiln_ast::types::print_type(
                                                        &fe.ast.types,
                                                        &names,
                                                        t,
                                                        kiln_ast::types::PrintOptions::default(),
                                                    )
                                                });
                                                format!("{m:?} `{mn}`:{ty_str:?}=>{mr:?}")
                                            })
                                            .collect();
                                        format!(" fields=[{}]", fields_info.join(", "))
                                    }
                                };
                                non_sig_evictions.push(format!(
                                    "{d:?} ({kind:?} `{qname}`): {reason:?} (ans_lay={:#x}){blame_detail}",
                                    o_ans.map_or(0, |a| a.layout_digest)
                                ));
                            }
                            kiln_ast::exact_map::ReferentReadKind::ConstantValue => {
                                val_count += 1;
                                let qname =
                                    decl_qual_name(fe.ast, d).unwrap_or_else(|| format!("{d:?}"));
                                let kind = fe.ast.decls.get(d).kind();
                                non_sig_evictions.push(format!(
                                    "{d:?} ({kind:?} `{qname}`): {reason:?}"
                                ));
                            }
                            kiln_ast::exact_map::ReferentReadKind::AccessOrSatisfaction => {
                                sat_count += 1;
                                let qname =
                                    decl_qual_name(fe.ast, d).unwrap_or_else(|| format!("{d:?}"));
                                let kind = fe.ast.decls.get(d).kind();
                                non_sig_evictions.push(format!(
                                    "{d:?} ({kind:?} `{qname}`): {reason:?}"
                                ));
                            }
                        }
                    }
                }
                eprintln!(
                    "[MED-3/LOW-5 <bits/stdc++.h> no-op] mapped={} unmapped_total={} lay={lay_count} val={val_count} sat={sat_count} sig_unattr={sig_unattr} unattributed={}",
                    u.decl_map.mapped_len(),
                    u.decl_map.unmapped_len(),
                    u.decl_map.unattributed_referent_count()
                );
                assert!(
                    non_sig_evictions.is_empty(),
                    "MED-3: no-op edit on <bits/stdc++.h> had {} R-equal/R-record eviction(s):\n{}",
                    non_sig_evictions.len(),
                    non_sig_evictions.join("\n")
                );
            },
        )
        .expect("<bits/stdc++.h> no-op exact_path must succeed");
        assert_eq!(rep.report.errors, 0);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "<bits/stdc++.h> parse failed: {:?}", r.first_error);
}
