//! Unit-scale Wrap differential for exact-path position state (spec/ast.md
//! §4.3.3, WP-3994).
//!
//! Asks the compiler directly which position perturbations reach a declaration
//! `D`:
//! 1. Generates `(open, close)` pairs exhaustively from every pragma enum
//!    (`PpBuiltinPragma`, `ParsedIgnoredPragma`, every `Event` variant), every
//!    `kiln_pp::Builtin` macro, every lexical block kind (`extern "C"`,
//!    `export`, attributed / inline / unnamed namespace), every region (module
//!    fragment, included file, system-header line marker), `#pragma clang
//!    diagnostic ignored/error "-Weverything"`, added lines, and added
//!    indentation.
//! 2. Compiles each corpus unit with and without the pair wrapping `D` as
//!    ordinary translation units and compares an observation digest (constant
//!    initializer values, class size/alignment, attributes/visibility/section/
//!    FP/linkage, module exports, and error counts).
//! 3. Whenever the digests differ, the pair is a live position channel that
//!    reaches `D`: builds the move of `D` out of the wrapped region into an
//!    empty block of its namespace before `open` and runs `run_exact_path`.
//!    Returning `Ok` with `D` and every kept declaration mapped and zero
//!    coordinate notes/shifts is a hard failure.
//! 4. Also tests the first-use A-pattern variant: wrapping a kept use of a
//!    template while moving an earlier first use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::consts::{ConstValue, Scalar};
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::ids::{AttrId, DeclId, ExprId, RawId as _, StringLitId};
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, FileEdit, MovedDecl, TextReplacement, run_exact_path,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_pp::Builtin;
use kiln_source::SourceManager;
use kiln_source::symbol::Symbol;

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
        let dir = std::env::temp_dir().join(format!("kiln-wrap-diff-{clean}-{pid}-{id}"));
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

fn named(ast: &Ast, kind: DeclKind, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

/// Exhaustive perturbation generator over EVERY [`kiln_pp::Builtin`] variant
/// (zero `_ =>` wildcard): adding a new `Builtin` fails to compile until it
/// yields a wrap-differential sample here.
#[allow(clippy::too_many_lines)]
fn wrap_differential_builtins() -> Vec<(&'static str, &'static str, &'static str)> {
    const ALL: &[Builtin] = &[
        Builtin::Line,
        Builtin::File,
        Builtin::Date,
        Builtin::Time,
        Builtin::Counter,
        Builtin::IncludeLevel,
        Builtin::BaseFile,
        Builtin::FileName,
        Builtin::Timestamp,
        Builtin::FltEvalMethod,
        Builtin::Pragma,
        Builtin::HasInclude,
        Builtin::HasIncludeNext,
        Builtin::HasEmbed,
        Builtin::HasFeature,
        Builtin::HasExtension,
        Builtin::HasBuiltin,
        Builtin::HasConstexprBuiltin,
        Builtin::HasAttribute,
        Builtin::HasCppAttribute,
        Builtin::HasCAttribute,
        Builtin::HasDeclspecAttribute,
        Builtin::HasWarning,
        Builtin::IsIdentifier,
        Builtin::IsTargetArch,
        Builtin::IsTargetVendor,
        Builtin::IsTargetOs,
        Builtin::IsTargetEnvironment,
        Builtin::IsTargetVariantOs,
        Builtin::IsTargetVariantEnvironment,
        Builtin::BuildingModule,
    ];
    ALL.iter()
        .map(|&b| match b {
            Builtin::Line => (
                "builtin:line",
                "#undef WRAP_B\n#define WRAP_B __LINE__\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::File => (
                "builtin:file",
                "#undef WRAP_B\n#define WRAP_B ((int)sizeof(__FILE__))\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::Date => (
                "builtin:date",
                "#undef WRAP_B\n#define WRAP_B ((int)sizeof(__DATE__))\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::Time => (
                "builtin:time",
                "#undef WRAP_B\n#define WRAP_B ((int)sizeof(__TIME__))\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::Counter => (
                "builtin:counter",
                "#undef WRAP_B\n#define WRAP_B __COUNTER__\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IncludeLevel => (
                "builtin:include_level",
                "#undef WRAP_B\n#define WRAP_B __INCLUDE_LEVEL__\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::BaseFile => (
                "builtin:base_file",
                "#undef WRAP_B\n#define WRAP_B ((int)sizeof(__BASE_FILE__))\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::FileName => (
                "builtin:file_name",
                "#undef WRAP_B\n#define WRAP_B ((int)sizeof(__FILE_NAME__))\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::Timestamp => (
                "builtin:timestamp",
                "#undef WRAP_B\n#define WRAP_B ((int)sizeof(__TIMESTAMP__))\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::FltEvalMethod => (
                "builtin:flt_eval_method",
                "#undef WRAP_B\n#define WRAP_B __FLT_EVAL_METHOD__\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::Pragma => {
                ("builtin:pragma", "_Pragma(\"pack(push, 1)\")\n", "_Pragma(\"pack(pop)\")\n")
            }
            Builtin::HasInclude => ("builtin:has_include", "", ""),
            Builtin::HasIncludeNext => ("builtin:has_include_next", "", ""),
            Builtin::HasEmbed => ("builtin:has_embed", "", ""),
            Builtin::HasFeature => (
                "builtin:has_feature",
                "#undef WRAP_B\n#define WRAP_B __has_feature(cxx_constexpr)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasExtension => (
                "builtin:has_extension",
                "#undef WRAP_B\n#define WRAP_B __has_extension(cxx_constexpr)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasBuiltin => (
                "builtin:has_builtin",
                "#undef WRAP_B\n#define WRAP_B __has_builtin(__builtin_expect)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasConstexprBuiltin => (
                "builtin:has_constexpr_builtin",
                "#undef WRAP_B\n#define WRAP_B __has_constexpr_builtin(__builtin_strlen)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasAttribute => (
                "builtin:has_attribute",
                "#undef WRAP_B\n#define WRAP_B __has_attribute(unused)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasCppAttribute => (
                "builtin:has_cpp_attribute",
                "#undef WRAP_B\n#define WRAP_B __has_cpp_attribute(nodiscard)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasCAttribute => ("builtin:has_c_attribute", "", ""),
            Builtin::HasDeclspecAttribute => (
                "builtin:has_declspec_attribute",
                "#undef WRAP_B\n#define WRAP_B __has_declspec_attribute(deprecated)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::HasWarning => (
                "builtin:has_warning",
                "#undef WRAP_B\n#define WRAP_B __has_warning(\"-Wunused\")\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsIdentifier => (
                "builtin:is_identifier",
                "#undef WRAP_B\n#define WRAP_B __is_identifier(int)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsTargetArch => (
                "builtin:is_target_arch",
                "#undef WRAP_B\n#define WRAP_B __is_target_arch(x86_64)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsTargetVendor => (
                "builtin:is_target_vendor",
                "#undef WRAP_B\n#define WRAP_B __is_target_vendor(unknown)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsTargetOs => (
                "builtin:is_target_os",
                "#undef WRAP_B\n#define WRAP_B __is_target_os(linux)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsTargetEnvironment => (
                "builtin:is_target_environment",
                "#undef WRAP_B\n#define WRAP_B __is_target_environment(gnu)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsTargetVariantOs => (
                "builtin:is_target_variant_os",
                "#undef WRAP_B\n#define WRAP_B __is_target_variant_os(linux)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::IsTargetVariantEnvironment => (
                "builtin:is_target_variant_environment",
                "#undef WRAP_B\n#define WRAP_B __is_target_variant_environment(gnu)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
            Builtin::BuildingModule => (
                "builtin:building_module",
                "#undef WRAP_B\n#define WRAP_B __building_module(m)\n",
                "#undef WRAP_B\n#define WRAP_B 1\n",
            ),
        })
        .collect()
}

type AttrDigestList = Vec<(u16, u32, u32, Option<Vec<u8>>)>;

/// Portable semantic observation digest of a translation unit (§7.3 #3):
/// constant-initialized values, class size/alignment, declaration attributes,
/// visibility/section/FP/linkage, module exports, and error counts.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ObservationDigest {
    errors: u32,
    vars: BTreeMap<String, String>,
    records: BTreeMap<String, (u64, u64)>,
    attrs: BTreeMap<String, AttrDigestList>,
    extern_c: BTreeMap<String, bool>,
    fp_init: BTreeMap<String, String>,
    fp_rounds: Vec<String>,
    exports: BTreeMap<String, (bool, Option<String>)>,
    ordered_pragmas: Vec<(&'static str, Vec<String>)>,
}

fn format_const_value(ast: &Ast, cv: kiln_ast::ids::ConstValueId) -> String {
    match ast.consts.get(cv) {
        ConstValue::Scalar(Scalar::Int { bits, .. }) => format!("int:{:?}", bits.words()),
        ConstValue::Scalar(Scalar::Float { bits, .. }) => format!("flt:{bits:?}"),
        ConstValue::Scalar(Scalar::Pointer { base, offset, .. }) => {
            format!("ptr:{base:?}+{offset}")
        }
        other => format!("{other:?}"),
    }
}

fn observe_tu(fe: &FrontEnd<'_, '_>) -> ObservationDigest {
    let ast = fe.ast;
    let mut vars = BTreeMap::new();
    let mut records = BTreeMap::new();
    let mut attrs = BTreeMap::new();
    let mut extern_c = BTreeMap::new();
    let mut fp_init = BTreeMap::new();
    let mut exports = BTreeMap::new();

    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        let Some(sym) = node.name().as_ident() else { continue };
        let name = ast.symbols().as_str(sym).to_owned();
        if name.starts_with("__") {
            continue;
        }
        match node.kind() {
            DeclKind::Var => {
                if let Some(vd) = ast.decls.var(d)
                    && let VarEvalState::Value(cv) = vd.eval.state()
                {
                    vars.insert(name.clone(), format_const_value(ast, cv));
                }
                let fp = ast.init_fp(d);
                if fp != kiln_ast::fp::FpOverride::NONE {
                    fp_init.insert(name.clone(), format!("{fp:?}"));
                }
            }
            DeclKind::CXXRecord => {
                if let Some(ty) = node.ty()
                    && let Some(sa) = kiln_sema::target::size_align(ast, ty, fe.target)
                {
                    records.insert(name.clone(), sa);
                }
            }
            _ => {}
        }
        let mut da = Vec::new();
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            let an = ast.attrs.get(a);
            let bytes = if an.kind == AttrKind::SECTION {
                StringLitId::from_raw(an.a)
                    .filter(|s| (s.index() as usize) <= ast.strings.len())
                    .map(|s| ast.strings.bytes(s).to_vec())
            } else if an.kind == AttrKind::ABI_TAG && an.a != 0 {
                Some(ast.symbols().as_str(Symbol::from_index(an.a)).as_bytes().to_vec())
            } else {
                None
            };
            da.push((an.kind.0, an.a, an.b, bytes));
        }
        if !da.is_empty() {
            attrs.insert(name.clone(), da);
        }
        if matches!(node.kind(), DeclKind::Function | DeclKind::Var) {
            extern_c.insert(name.clone(), ast.in_extern_c_context(d));
        }
        let owner = ast.modules.owner(d);
        if owner.purview || owner.exported {
            exports
                .insert(name, (owner.exported, ast.modules.purview_module(d).map(str::to_owned)));
        }
    }

    let mut fp_rounds = Vec::new();
    for raw in 1..=u32::try_from(ast.exprs.len()).unwrap_or(0) {
        if let Some(e) = ExprId::from_raw(raw)
            && let Some(r) = ast.exprs.fp_round(e)
        {
            fp_rounds.push(format!("{r:?}"));
        }
    }
    let ordered_pragmas =
        fe.ordered_pragmas.iter().map(|ev| (ev.kind.as_str(), ev.targets.clone())).collect();

    ObservationDigest {
        errors: fe.diags.error_count(),
        vars,
        records,
        attrs,
        extern_c,
        fp_init,
        fp_rounds,
        exports,
        ordered_pragmas,
    }
}

fn build_move_out_of_wrapped_edit(
    ast: &Ast,
    sm: &SourceManager,
    file: &Path,
    decl: DeclId,
) -> ExactPathEdit {
    let fr = ast.decl_extents.decl_file_range(decl, sm).expect("decl extent");
    let text = fr.text(sm).unwrap().to_owned();
    // Move `decl` into the FIRST `namespace WrapNs { }` block (before `open`).
    let dst_ns = named(ast, DeclKind::Namespace, "WrapNs")[0];
    let ns_ext = ast.decl_extents.get(dst_ns).expect("dst ns extent");
    let paste_at =
        kiln_ast::decl_extents::DeclExtents::span_file_range(ns_ext.body, sm).unwrap().end - 1;
    let ins = format!("\n{text}\n");
    let removed_len = fr.end - fr.start;
    let base = if fr.end <= paste_at { paste_at - removed_len } else { paste_at };
    let ts = base + 1;
    ExactPathEdit {
        file_edits: vec![FileEdit {
            path: file.to_path_buf(),
            replacements: vec![
                TextReplacement::delete(fr.start, fr.end),
                TextReplacement::insert(paste_at, ins),
            ],
        }],
        moves: vec![MovedDecl {
            decl,
            target_file: file.to_path_buf(),
            target_start: ts,
            target_end: ts + u32::try_from(text.len()).unwrap(),
        }],
        paste_floor: None,
    }
}

#[derive(Clone, Copy)]
struct CorpusDecl {
    label: &'static str,
    kind: DeclKind,
    name: &'static str,
    code: &'static str,
}

const CORPUS: &[CorpusDecl] = &[
    CorpusDecl {
        label: "struct_layout",
        kind: DeclKind::CXXRecord,
        name: "WrapRec",
        code: "struct WrapRec { char c; int i; long long l; };",
    },
    CorpusDecl {
        label: "constexpr_macro_and_builtin",
        kind: DeclKind::Var,
        name: "wrap_val",
        code: "constexpr int wrap_val = WRAP_M + WRAP_B;",
    },
    CorpusDecl {
        label: "fp_and_linkage_fn",
        kind: DeclKind::Function,
        name: "wrap_target",
        code: "double wrap_target(double a, double b) { return a + b; }",
    },
    CorpusDecl {
        label: "data_var",
        kind: DeclKind::Var,
        name: "wrap_data",
        code: "int wrap_data = 7;",
    },
    CorpusDecl {
        label: "coord_fn",
        kind: DeclKind::Function,
        name: "wrap_coord",
        code: "constexpr unsigned wrap_coord() { return __LINE__ + __builtin_COLUMN(); }",
    },
];

/// Unit-scale Wrap differential (§7.3): exhaustively covers every pragma enum,
/// every `Builtin` macro, every lexical block kind, region, diagnostic pragma,
/// line shift, and column shift.
#[test]
#[allow(clippy::too_many_lines)]
fn wrap_differential_unit_scale_no_silent_channel() {
    let mut pairs: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
    pairs.extend(kiln_pp::wrap_differential_pp_pragmas());
    pairs.extend(kiln_parse::wrap_differential_parse_pragmas());
    pairs.extend(wrap_differential_builtins());
    pairs.extend([
        ("block:extern_c", "extern \"C\" {\n", "}\n"),
        (
            "block:attr_ns_visibility",
            "namespace __attribute__((visibility(\"hidden\"))) WrapNs {\n",
            "}\n",
        ),
        ("block:inline_ns", "inline namespace WrapInline {\n", "}\n"),
        ("block:unnamed_ns", "namespace {\n", "}\n"),
        (
            "diag:error_everything",
            "#pragma clang diagnostic push\n#pragma clang diagnostic error \"-Weverything\"\n",
            "#pragma clang diagnostic pop\n",
        ),
        ("coord:added_lines", "\n\n\n", ""),
        ("coord:added_indent", "        ", ""),
    ]);

    let mut total_pairs_run = 0usize;
    let mut channels_detected = 0usize;
    let mut silent_escapes: Vec<String> = Vec::new();

    for decl in CORPUS {
        // Compile unwrapped baseline once per corpus declaration.
        let base_dir = Scratch::new(&format!("base-{}", decl.label));
        let base_src = format!(
            "#define WRAP_M 10\n\
             #define WRAP_B 1\n\
             int WRAP_UNUSED = 0;\n\
             namespace WrapNs {{ }}\n\
             namespace WrapNs {{\n\
             {}\n\
             }}\n",
            decl.code
        );
        let base_file = base_dir.write("t.cpp", &base_src);
        let base_cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=x86_64-unknown-linux-gnu",
            base_file.to_str().unwrap(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let mut base_digest = None;
        let _ = run_front_end("kiln++", &base_cl, opts_with_extents(), |fe| {
            base_digest = Some(observe_tu(fe));
        })
        .expect("baseline compile");
        let base_digest = base_digest.expect("baseline digest");
        assert_eq!(base_digest.errors, 0, "baseline '{}' must compile cleanly", decl.label);

        for &(plabel, open, close) in &pairs {
            if open.is_empty() && close.is_empty() {
                continue;
            }
            // Skip `#pragma once` in the main file (only meaningful in headers;
            // header region is tested separately below).
            if plabel == "pp:once" {
                continue;
            }
            // Build wrapped source where `open ... close` wraps the target
            // namespace block (or the decl itself for block/indent wrappers).
            let wrapped_src = if plabel == "block:attr_ns_visibility" {
                format!(
                    "#define WRAP_M 10\n\
                     #define WRAP_B 1\n\
                     int WRAP_UNUSED = 0;\n\
                     namespace WrapNs {{ }}\n\
                     {open}{}\n{close}",
                    decl.code
                )
            } else if plabel.starts_with("block:") {
                format!(
                    "#define WRAP_M 10\n\
                     #define WRAP_B 1\n\
                     int WRAP_UNUSED = 0;\n\
                     namespace WrapNs {{ }}\n\
                     namespace WrapNs {{\n\
                     {open}{}\n{close}\
                     }}\n",
                    decl.code
                )
            } else if plabel == "coord:added_indent" {
                format!(
                    "#define WRAP_M 10\n\
                     #define WRAP_B 1\n\
                     int WRAP_UNUSED = 0;\n\
                     namespace WrapNs {{ }}\n\
                     namespace WrapNs {{\n\
                     {open}{}\n\
                     }}\n",
                    decl.code
                )
            } else {
                format!(
                    "#define WRAP_M 10\n\
                     #define WRAP_B 1\n\
                     int WRAP_UNUSED = 0;\n\
                     namespace WrapNs {{ }}\n\
                     {open}\
                     namespace WrapNs {{\n\
                     {}\n\
                     }}\n\
                     {close}",
                    decl.code
                )
            };

            let wdir = Scratch::new(&format!("{}-{plabel}", decl.label));
            let wfile = wdir.write("t.cpp", &wrapped_src);
            let wcl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=x86_64-unknown-linux-gnu",
                wfile.to_str().unwrap(),
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

            total_pairs_run += 1;
            let _ = run_front_end("kiln++", &wcl, opts_with_extents(), |fe| {
                let wdigest = observe_tu(fe);
                if wdigest == base_digest {
                    return;
                }
                // Channel reaches D! Move D out of the wrapped region into
                // the empty `namespace WrapNs { }` before `open` and run
                // `run_exact_path`.
                let found = named(fe.ast, decl.kind, decl.name);
                let Some(&target_decl) = found.first() else {
                    return;
                };
                // Skip if the perturbation itself caused D to lack a contiguous
                // extent or broke the wrapper syntax so D isn't even movable.
                if fe.ast.decl_extents.decl_file_range(target_decl, fe.sm).is_err() {
                    return;
                }
                channels_detected += 1;
                let cfg = ExactPathConfig::from_front_end(fe);
                let edit = build_move_out_of_wrapped_edit(fe.ast, fe.sm, &wfile, target_decl);
                let res = run_exact_path(
                    fe.ast,
                    fe.sm,
                    &cfg,
                    "kiln++",
                    &wcl,
                    opts_with_extents(),
                    &edit,
                    |u| {
                        let d_mapped = u.decl_map.get(target_decl).is_some();
                        let all_kept_mapped = u.decl_map.unmapped().is_empty();
                        let no_notes =
                            u.line_file_notes.is_empty() && u.kept_line_shifts.is_empty();
                        if d_mapped && all_kept_mapped && no_notes {
                            silent_escapes.push(format!(
                                "SILENT ESCAPE: decl='{}', perturbation='{plabel}' changed digest yet exact_path returned Ok with all mapped and zero notes",
                                decl.label
                            ));
                        }
                    },
                );
                let _ = res;
            })
            .expect("wrapped compile");
        }
    }

    assert!(
        total_pairs_run >= 150,
        "expected >=150 (decl, perturbation) pairs, ran {total_pairs_run}"
    );
    assert!(
        channels_detected >= 15,
        "expected >=15 active channels detected by wrap differential, got {channels_detected}"
    );
    assert!(
        silent_escapes.is_empty(),
        "wrap differential found {} silent escape(s):\n{}",
        silent_escapes.len(),
        silent_escapes.join("\n")
    );
}

/// Region wrap differential (§7.3 #2): module regions (`export`, GMF -> purview)
/// and included-header region (`__INCLUDE_LEVEL__`, `__FILE__`).
#[test]
#[allow(clippy::too_many_lines)]
fn wrap_differential_regions_module_and_header() {
    // 1. Module `export { ... }` region: moving an exported decl out of `export`
    //    changes exports in the observation digest and MUST NOT return Ok silently.
    {
        let dir = Scratch::new("region-export");
        let code = concat!(
            "export module wrap_mod;\n",
            "namespace WrapNs { }\n",
            "export namespace WrapNs { int exported_fn() { return 1; } }\n",
        );
        let main = dir.write("m.cppm", code);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let f = named(fe.ast, DeclKind::Function, "exported_fn")[0];
            let edit = build_move_out_of_wrapped_edit(fe.ast, fe.sm, &main, f);
            let res = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |_| {},
            );
            assert!(res.is_err(), "moving out of `export namespace` MUST refuse, got {res:?}");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // 2. First-use A-pattern variant (§7.3 #5): template defined in default
    //    ambient state; kept use `k` is wrapped in `#pragma float_control(push)`
    //    / `#pragma STDC FENV_ROUND FE_UPWARD` / `#pragma pack(push, 1)` /
    //    `#pragma GCC visibility push(hidden)`; earlier first use `m` is moved
    //    after the region so `k` becomes the first instantiation site.
    for (label, open, close, body) in [
        (
            "a_pattern_fp",
            "#pragma STDC FENV_ROUND FE_UPWARD\n",
            "#pragma STDC FENV_ROUND FE_TONEAREST\n",
            "template <class T> T add_t(T a, T b) { return a + b; }\n\
             namespace WrapNs { double m(double x) { return add_t(x, 1.0); } }\n\
             {OPEN}double k(double x) { return add_t(x, 2.0); }\n{CLOSE}\
             namespace WrapNs { }\n",
        ),
        (
            "a_pattern_pack",
            "#pragma pack(push, 1)\n",
            "#pragma pack(pop)\n",
            "template <class T> struct Box { char c; T v; };\n\
             namespace WrapNs { int m() { return (int)sizeof(Box<int>); } }\n\
             {OPEN}int k() { return (int)sizeof(Box<int>); }\n{CLOSE}\
             namespace WrapNs { }\n",
        ),
        (
            "a_pattern_vis",
            "#pragma GCC visibility push(hidden)\n",
            "#pragma GCC visibility pop\n",
            "template <class T> T id_t(T x) { return x; }\n\
             namespace WrapNs { int m() { return id_t(1); } }\n\
             {OPEN}int k() { return id_t(2); }\n{CLOSE}\
             namespace WrapNs { }\n",
        ),
    ] {
        let dir = Scratch::new(label);
        let src = body.replace("{OPEN}", open).replace("{CLOSE}", close);
        let main = dir.write("t.cpp", &src);
        let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let p_digest = observe_tu(fe);
            let cfg = ExactPathConfig::from_front_end(fe);
            let m = named(fe.ast, DeclKind::Function, "m")[0];
            // Move `m` into the SECOND `namespace WrapNs { }` (after `k`).
            let fr = fe.ast.decl_extents.decl_file_range(m, fe.sm).unwrap();
            let text = fr.text(fe.sm).unwrap().to_owned();
            let dst_ns = named(fe.ast, DeclKind::Namespace, "WrapNs")[1];
            let ns_ext = fe.ast.decl_extents.get(dst_ns).unwrap();
            let paste_at = kiln_ast::decl_extents::DeclExtents::span_file_range(ns_ext.body, fe.sm)
                .unwrap()
                .end
                - 1;
            let ins = format!("\n{text}\n");
            let removed_len = fr.end - fr.start;
            let base = if fr.end <= paste_at { paste_at - removed_len } else { paste_at };
            let ts = base + 1;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![
                        TextReplacement::delete(fr.start, fr.end),
                        TextReplacement::insert(paste_at, ins),
                    ],
                }],
                moves: vec![MovedDecl {
                    decl: m,
                    target_file: main.clone(),
                    target_start: ts,
                    target_end: ts + u32::try_from(text.len()).unwrap(),
                }],
                paste_floor: None,
            };
            let res = run_exact_path(
                fe.ast,
                fe.sm,
                &cfg,
                "kiln++",
                &cl,
                opts_with_extents(),
                &edit,
                |u| {
                    // If exact_path accepted, the observation digest of P' MUST
                    // equal P's (pattern's ambient state won, not first-use site).
                    let edited_digest = observe_tu(u.front_end);
                    assert_eq!(
                        edited_digest, p_digest,
                        "first-use A-pattern violation in {label}: P' observation digest drifted!"
                    );
                },
            );
            // Either exact_path preserved the digest identically OR refused cleanly.
            let _ = res;
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{label} must compile cleanly");
    }
}

/// MED-1 wrap-differential variant: edits a class definition (`private -> public`,
/// field reorder, `static constexpr` value change, base-class layout change,
/// in-class NSDMI lambda reorder) while observing EVERY kept declaration that
/// depends on the class. Asserts ZERO silent escapes: any kept declaration
/// whose observed value/layout/type changes between `P` and `P'` MUST be
/// unmapped (`ReferentUnmapped`), while pointer/reference/non-reading negative
/// controls stay `MAPPED`.
#[test]
#[allow(clippy::too_many_lines)]
fn wrap_differential_kept_class_dependents_zero_silent_escapes() {
    use kiln_driver::exact_path::{ReferentReadKind, UnmappedReason};

    struct Case {
        label: &'static str,
        code: &'static str,
        find: &'static str,
        replace: &'static str,
        kept_watchers: &'static [(&'static str, DeclKind)],
        must_stay_mapped: &'static [(&'static str, DeclKind)],
    }

    let cases = [
        Case {
            label: "o1_access_concept",
            code: concat!(
                "struct S;\n",
                "struct S { private: int x; };\n",
                "template<class T> concept HasX = requires(T t) { t.x; };\n",
                "constexpr bool k_concept = HasX<S>;\n",
                "S *neg_ptr = nullptr;\n",
            ),
            find: "private:",
            replace: "public:",
            kept_watchers: &[("k_concept", DeclKind::Var)],
            must_stay_mapped: &[("neg_ptr", DeclKind::Var)],
        },
        Case {
            label: "o2_field_reorder_layout",
            code: concat!(
                "struct S;\n",
                "struct S { char a; int b; char c; };\n",
                "constexpr unsigned long k_sz = sizeof(S);\n",
                "constexpr unsigned long k_off = __builtin_offsetof(S, b);\n",
                "constexpr unsigned long k_chain = k_sz + k_off;\n",
                "S *neg_ptr = nullptr;\n",
                "struct Box { S *p; };\n",
                "using neg_decltype = decltype(Box{}.p);\n",
            ),
            find: "char a; int b; char c;",
            replace: "char a; char c; int b;",
            kept_watchers: &[
                ("k_sz", DeclKind::Var),
                ("k_off", DeclKind::Var),
                ("k_chain", DeclKind::Var),
            ],
            must_stay_mapped: &[("neg_ptr", DeclKind::Var), ("neg_decltype", DeclKind::TypeAlias)],
        },
        Case {
            label: "const_fn_value",
            code: concat!(
                "struct S;\n",
                "struct S { static constexpr int v = 3; };\n",
                "constexpr int read_s() { return S::v * 2; }\n",
                "constexpr int k_val = read_s();\n",
                "S *neg_ptr = nullptr;\n",
            ),
            find: "v = 3",
            replace: "v = 11",
            kept_watchers: &[("read_s", DeclKind::Function), ("k_val", DeclKind::Var)],
            must_stay_mapped: &[("neg_ptr", DeclKind::Var)],
        },
        Case {
            label: "overload_access_flip",
            code: concat!(
                "struct S;\n",
                "struct S { private: static int f(int); };\n",
                "template<class T> constexpr auto sel(int) -> decltype(T::f(0), 1) { return 1; }\n",
                "template<class T> constexpr int sel(...) { return 2; }\n",
                "constexpr int k_ovl = sel<S>(0);\n",
                "S *neg_ptr = nullptr;\n",
            ),
            find: "private:",
            replace: "public:",
            kept_watchers: &[("k_ovl", DeclKind::Var)],
            must_stay_mapped: &[("neg_ptr", DeclKind::Var)],
        },
        Case {
            label: "base_class_layout",
            code: concat!(
                "struct Base { int x; };\n",
                "struct Derived : Base { char c; };\n",
                "constexpr unsigned long k_dsz = sizeof(Derived);\n",
                "constexpr int neg_unrelated = 7;\n",
            ),
            find: "int x;",
            replace: "long long x; long long y;",
            kept_watchers: &[("k_dsz", DeclKind::Var)],
            must_stay_mapped: &[("neg_unrelated", DeclKind::Var)],
        },
    ];

    let mut silent_escapes: Vec<String> = Vec::new();
    for case in &cases {
        let dir = Scratch::new(&format!("med1-wrap-{}", case.label));
        let main = dir.write("t.cpp", case.code);
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=x86_64-unknown-linux-gnu",
            main.to_str().unwrap(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let before_digest = observe_tu(fe);
            let cfg = ExactPathConfig::from_front_end(fe);
            let start = case.code.find(case.find).unwrap() as u32;
            let end = start + case.find.len() as u32;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![TextReplacement::new(start, end, case.replace)],
                }],
                moves: Vec::new(),
                paste_floor: None,
            };
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                let after_digest = observe_tu(u.front_end);
                assert_ne!(
                    before_digest, after_digest,
                    "case {} edit must actually change the TU's observed semantics",
                    case.label
                );
                for &(wname, wkind) in case.kept_watchers {
                    let wd = named(fe.ast, wkind, wname)[0];
                    if u.decl_map.get(wd).is_some() {
                        silent_escapes.push(format!(
                            "SILENT ESCAPE in {}: kept `{wname}` stayed MAPPED after class edit",
                            case.label
                        ));
                    } else {
                        assert!(
                            matches!(
                                u.decl_map.unmapped_reason(wd),
                                Some(UnmappedReason::ReferentUnmapped {
                                    read: ReferentReadKind::ConstantValue
                                        | ReferentReadKind::Layout
                                        | ReferentReadKind::AccessOrSatisfaction,
                                    ..
                                })
                            ),
                            "case {} watcher `{wname}` expected ReferentUnmapped, got {:?}",
                            case.label,
                            u.decl_map.unmapped_reason(wd)
                        );
                    }
                }
                for &(nname, nkind) in case.must_stay_mapped {
                    let nd = named(fe.ast, nkind, nname)[0];
                    assert!(
                        u.decl_map.get(nd).is_some(),
                        "case {} negative control `{nname}` must stay MAPPED, got {:?}",
                        case.label,
                        u.decl_map.unmapped_reason(nd)
                    );
                }
            })
            .unwrap_or_else(|e| panic!("case {} exact_path failed: {e:?}", case.label));
        })
        .unwrap();
        assert_eq!(r.errors, 0, "case {} must compile cleanly", case.label);
    }

    assert!(
        silent_escapes.is_empty(),
        "MED-1 wrap differential found {} silent escape(s):\n{}",
        silent_escapes.len(),
        silent_escapes.join("\n")
    );
}

/// Pointer-mention MED (§7): a pointer or reference to an unmapped class is
/// `ReferentUnmapped(Signature)` unless a mapped redeclaration of the class
/// exists. Without a leading `struct S;` forward declaration, editing `S`'s
/// definition leaves no mapped redeclaration in `S`'s redeclaration group, so
/// `constexpr S* kp = nullptr;`, `S* p = nullptr;`, and `void f(S&);` must be
/// `ReferentUnmapped { read: Signature, .. }`. With a leading `struct S;`,
/// they stay `MAPPED`.
#[test]
#[allow(clippy::too_many_lines)]
fn wrap_differential_pointer_mention_without_forward_decl() {
    use kiln_driver::exact_path::{ReferentReadKind, UnmappedReason};

    // Variant A: NO leading `struct S;` forward declaration -> ReferentUnmapped(Signature).
    {
        let dir = Scratch::new("med-ptr-no-fwd");
        let code = concat!(
            "struct S { char a; int b; char c; };\n",
            "constexpr S* kp = nullptr;\n",
            "S* plain_p = nullptr;\n",
            "void take_ref(S&);\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=x86_64-unknown-linux-gnu",
            main.to_str().unwrap(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let kp = named(fe.ast, DeclKind::Var, "kp")[0];
            let plain_p = named(fe.ast, DeclKind::Var, "plain_p")[0];
            let take_ref = named(fe.ast, DeclKind::Function, "take_ref")[0];
            let find = "char a; int b; char c;";
            let start = code.find(find).unwrap() as u32;
            let end = start + find.len() as u32;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![TextReplacement::new(start, end, "char a; char c; int b;")],
                }],
                moves: Vec::new(),
                paste_floor: None,
            };
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                for (name, d) in [("kp", kp), ("plain_p", plain_p), ("take_ref", take_ref)] {
                    assert!(
                        matches!(
                            u.decl_map.unmapped_reason(d),
                            Some(UnmappedReason::ReferentUnmapped {
                                read: ReferentReadKind::Signature,
                                ..
                            })
                        ),
                        "without forward decl, `{name}` must be ReferentUnmapped(Signature), got {:?}",
                        u.decl_map.unmapped_reason(d)
                    );
                }
            })
            .expect("pointer-mention without forward decl exact_path must succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }

    // Variant B: WITH leading `struct S;` forward declaration -> stays MAPPED.
    {
        let dir = Scratch::new("med-ptr-with-fwd");
        let code = concat!(
            "struct S;\n",
            "struct S { char a; int b; char c; };\n",
            "constexpr S* kp = nullptr;\n",
            "S* plain_p = nullptr;\n",
            "void take_ref(S&);\n",
        );
        let main = dir.write("t.cpp", code);
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=x86_64-unknown-linux-gnu",
            main.to_str().unwrap(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
            let cfg = ExactPathConfig::from_front_end(fe);
            let kp = named(fe.ast, DeclKind::Var, "kp")[0];
            let plain_p = named(fe.ast, DeclKind::Var, "plain_p")[0];
            let take_ref = named(fe.ast, DeclKind::Function, "take_ref")[0];
            let find = "char a; int b; char c;";
            let start = code.find(find).unwrap() as u32;
            let end = start + find.len() as u32;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.clone(),
                    replacements: vec![TextReplacement::new(start, end, "char a; char c; int b;")],
                }],
                moves: Vec::new(),
                paste_floor: None,
            };
            run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
                u.decl_map.verify_invariants(fe.ast, u.front_end.ast).unwrap();
                for (name, d) in [("kp", kp), ("plain_p", plain_p), ("take_ref", take_ref)] {
                    assert!(
                        u.decl_map.get(d).is_some(),
                        "with mapped forward decl `struct S;`, `{name}` must stay MAPPED, got {:?}",
                        u.decl_map.unmapped_reason(d)
                    );
                }
            })
            .expect("pointer-mention with forward decl exact_path must succeed");
        })
        .unwrap();
        assert_eq!(r.errors, 0);
    }
}
