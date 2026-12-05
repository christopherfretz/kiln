//! The final translation unit's [basic.def.odr] bits, compared with Clang
//! and read directly from Kiln's first declarations (spec/sema.md §5.2).

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

const SOURCE: &str = include_str!("odr_used/cases.cpp");

fn clang_ast(compiler: &str, filter: &str) -> String {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/odr_used/cases.cpp");
    let out = Command::new(compiler)
        .args([
            "--target=x86_64-unknown-linux-gnu",
            "-std=c++20",
            "-w",
            "-fsyntax-only",
            "-Xclang",
            "-ast-dump",
            "-Xclang",
            &format!("-ast-dump-filter={filter}"),
        ])
        .arg(fixture)
        .output()
        .unwrap_or_else(|err| panic!("{compiler}: {err}"));
    assert!(out.status.success(), "{compiler}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("Clang AST dump is UTF-8")
}

fn clang_declarations<'a>(dump: &'a str, name: &str) -> Vec<&'a str> {
    dump.lines()
        .filter_map(|line| {
            let line = line.trim_start_matches([' ', '|', '`', '-']);
            let (kind, _) = line.split_once(' ')?;
            if !matches!(
                kind,
                "FunctionDecl"
                    | "CXXMethodDecl"
                    | "CXXConversionDecl"
                    | "CXXConstructorDecl"
                    | "CXXDestructorDecl"
                    | "VarDecl"
                    | "ParmVarDecl"
                    | "VarTemplateSpecializationDecl"
                    | "FieldDecl"
            ) {
                return None;
            }
            let (head, _) = line.split_once(" '")?;
            head.strip_suffix(name)?.ends_with(' ').then_some(head)
        })
        .collect()
}

fn kiln_declarations(ast: &Ast) -> BTreeMap<String, Vec<DeclId>> {
    let names = AstNames::new(ast);
    let mut decls: BTreeMap<String, Vec<DeclId>> = BTreeMap::new();
    for raw in 1..ast.decls.next_id().index() {
        let d = DeclId::new(raw);
        let node = ast.decls.get(d);
        if !node.kind().is_function()
            && !matches!(
                node.kind(),
                DeclKind::Var
                    | DeclKind::ParmVar
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::Field
            )
        {
            continue;
        }
        let mut qualified = String::new();
        if let Some(ctx) = node.ctx().filter(|&c| ast.decls.get(c).kind().is_function()) {
            names.write_name(ctx, &mut qualified);
            qualified.push_str("::");
            names.write_name(d, &mut qualified);
        } else {
            names.write_qualified_name(d, &mut qualified);
        }
        let mut bare = String::new();
        names.write_name(d, &mut bare);
        if bare != qualified {
            decls.entry(bare).or_default().push(d);
        }
        decls.entry(qualified).or_default().push(d);
    }
    decls
}

fn check_instantiation_uses(ast: &Ast, decls: &BTreeMap<String, Vec<DeclId>>, version: u32) {
    for (name, has_definition) in [
        ("run_template", true),
        ("ExternTemplate::inside", true),
        ("ExternTemplate::outside", false),
    ] {
        let mut specializations = 0;
        for &d in &decls[name] {
            let first = ast.first(d);
            let used = ast.decls.get(first).has(DeclFlags::USED);
            let instantiated =
                ast.spec_info(first).is_some() || ast.instantiated_from(first).is_some();
            assert_eq!(used, instantiated, "Kiln {version} {name} pattern versus specialization");
            if instantiated {
                specializations += 1;
                assert_eq!(ast.definition(d).is_some(), has_definition, "Kiln {version} {name}");
            }
        }
        assert_eq!(specializations, 1, "Kiln {version} {name}");
    }
}

#[test]
fn used_on_first_decl_matches_clang() {
    let checks = SOURCE
        .lines()
        .filter_map(|line| {
            let (code, marker) = line.split_once("// ")?;
            if code.trim().is_empty() {
                return None;
            }
            let (flag, name) = marker.split_once(' ')?;
            match flag {
                "+" | "-" | "r" | "n" | "d" | "m" | "o" | "c" | "s" => Some((name, flag)),
                _ => None,
            }
        })
        .collect::<Vec<_>>();
    let mut mismatches = Vec::new();
    for version in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("odr_used.cpp", SOURCE.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let dopts = DiagOptions { clang_compat: version, ..DiagOptions::default() };
        let engine = DiagEngine::new(&sm, &dopts, sink.clone());
        let opts =
            ParseOptions { clang_compat: version, std: Std::Cxx20, ..ParseOptions::default() };
        let ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
        let errors: Vec<_> = sink
            .take()
            .into_iter()
            .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
            .collect();
        assert!(errors.is_empty(), "Kiln {version}: {errors:#?}");
        let decls = kiln_declarations(&ast);
        let compiler = format!("clang++-{version}");
        let have_clang = Command::new(&compiler).arg("--version").output().is_ok();
        assert!(
            have_clang || std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
            "{compiler} is required"
        );
        let mut clang_dumps = BTreeMap::new();
        for &(selector, flag) in &checks {
            let expected = flag == "+";
            let (filter, name) = selector
                .split_once("::")
                .map_or((selector, selector), |(f, _)| (f, selector.rsplit_once("::").unwrap().1));
            if have_clang {
                let dump =
                    clang_dumps.entry(filter).or_insert_with(|| clang_ast(&compiler, filter));
                let rows = clang_declarations(dump, name);
                let used = rows.iter().any(|r| r.split_whitespace().any(|w| w == "used"));
                let referenced =
                    rows.iter().any(|r| r.split_whitespace().any(|w| w == "referenced"));
                let clang_used =
                    expected || matches!(flag, "o" | "c") || flag == "d" && version == 19;
                if rows.is_empty()
                    || used != clang_used
                    || (matches!(flag, "r" | "m" | "s") || flag == "d" && version == 22)
                        && !referenced
                    || flag == "n" && referenced
                {
                    mismatches
                        .push(format!("Clang {version} {selector}: expected {flag}, got {rows:?}"));
                }
            }
            let matching = decls.get(selector).map_or(&[][..], Vec::as_slice);
            let used = matching.iter().any(|&d| ast.decls.get(ast.first(d)).has(DeclFlags::USED));
            let kiln_used = expected || matches!(flag, "m" | "s");
            if matching.is_empty() || used != kiln_used {
                mismatches.push(format!("Kiln {version} {selector}: expected {kiln_used}, got {used} with {} declarations", matching.len()));
            }
            let referenced = matching.iter().any(|&d| ast.decls.get(d).has(DeclFlags::REFERENCED));
            if matches!(flag, "r" | "d" | "c") && !referenced || flag == "n" && referenced {
                mismatches.push(format!(
                    "Kiln {version} {selector}: expected {flag}, got referenced={referenced}"
                ));
            }
            for &d in matching {
                if d != ast.first(d) && ast.decls.get(d).has(DeclFlags::USED) {
                    mismatches.push(format!(
                        "Kiln {version} {selector}: used is set on later redeclaration {d:?}"
                    ));
                }
            }
        }
        check_instantiation_uses(&ast, &decls, version);
    }
    eprintln!("{} used-bit checks per compatibility level", checks.len());
    assert!(mismatches.is_empty(), "\n{}", mismatches.join("\n"));
}
