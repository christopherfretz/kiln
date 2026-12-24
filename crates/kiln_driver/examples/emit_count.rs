//! Throwaway count of the emission classes of a unit's definitions.
use kiln_abi::emission::{Elsewhere, Emission, EmissionOpts, Emit, NoSymbol, OnUse, Always, Unknown};
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclFlags, DeclKind, PayloadClass};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::linkage_names::linkage_names;
use std::collections::{BTreeMap, HashMap};

fn class(e: Emission) -> &'static str {
    match e {
        Emission::Always(_) => "always",
        Emission::OnUse(_) => "if-used",
        Emission::Elsewhere(_) => "elsewhere",
        Emission::NoSymbol(_) => "no-symbol",
        Emission::Unknown(_) => "cannot-tell",
    }
}

fn at_loc(sm: &kiln_source::SourceManager, l: kiln_source::Loc) -> String {
    let l = sm.expansion_loc(l);
    match (sm.offset_of(l), sm.line_col(l)) {
        (Some((f, _)), Some(c)) => format!("{}:{}", sm.file_name(f), c.line),
        _ => "?".into(),
    }
}

fn main() {
    let cl: Vec<String> = std::env::args().skip(1).collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let o = fe.parse_options;
        let em = Emit::new(
            ast,
            EmissionOpts { c: ast.lang_c, gnu89_inline: o.gnu89_inline, clang_compat: o.clang_compat },
        );
        let tu = linkage_names(fe, None);
        let refined: HashMap<_, _> =
            tu.entities.iter().map(|e| (e.decl, (e.emission, e.symbols.as_ref().err().copied()))).collect();
        let mut n: BTreeMap<String, usize> = BTreeMap::new();
        let mut add = |k: String| *n.entry(k).or_default() += 1;
        for d in ast.decls.ids() {
            let k = ast.decls.get(d).kind();
            if k == DeclKind::FileScopeAsm {
                add("file-scope-asm".into());
                println!("asm\t{}", at_loc(fe.sm, ast.decls.get(d).loc()));
                continue;
            }
            if ast.first(d) != d {
                continue;
            }
            let (kind, raw, has_def) = if k.is_function() && k != DeclKind::CXXDeductionGuide {
                let b = ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.body.is_some()));
                ("function", em.function(d), b)
            } else if matches!(k, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization) {
                let e = em.class(d);
                ("vtable", e, !matches!(e, Emission::NoSymbol(_)))
            } else if matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization) {
                if ast.is_function_local(d) && !ast.is_static_local(d) && !ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|v| v.spec.storage() == kiln_ast::decl::VarStorage::Extern)) {
                    continue;
                }
                let def = ast.redecls_of(d).find(|&r| ast.is_var_definition(r));
                let e = if ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX) || em.is_templated(d) {
                    Emission::NoSymbol(NoSymbol::Dependent)
                } else if ast.alias_definition(d).is_some() || ast.weakref_target(d).is_some() {
                    Emission::Unknown(Unknown::Attribute)
                } else if ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::INVALID)) {
                    Emission::Unknown(Unknown::Invalid)
                } else if ast.is_immediate_var(d) {
                    Emission::NoSymbol(NoSymbol::Immediate)
                } else if em.elsewhere_reason(d) == Some(Elsewhere::ExplicitInstDeclaration) {
                    Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration)
                } else if let Some(x) = def {
                    if em.discardable_var(x) { Emission::OnUse(OnUse::Inline) } else { Emission::Always(Always::Strong) }
                } else {
                    Emission::Elsewhere(Elsewhere::NoDefinition)
                };
                (if ast.is_function_local(d) { "static-local" } else { "variable" }, e, def.is_some())
            } else {
                continue;
            };
            let r = refined.get(&d).copied();
            let e = r.map_or(raw, |x| x.0);
            let int = !matches!(ast.linkage(d), kiln_ast::linkage::Linkage::External | kiln_ast::linkage::Linkage::Module);
            let scope = if int { "internal" } else { "linkage" };
            add(format!("{kind} {scope} {}", class(e)));
            if matches!(e, Emission::Always(_) | Emission::OnUse(_)) || (matches!(e, Emission::Unknown(_)) && has_def) {
                add(format!("TOTAL definitions {scope}"));
            }
            let at = || {
                let l = ast.decls.get(d).loc();
                let name = ast.decls.get(d).name().as_ident().map_or(String::from("-"), |s| ast.symbols().as_str(s).to_string());
                format!("{name}\t{}", at_loc(fe.sm, l))
            };
            if matches!(raw, Emission::Unknown(_)) || matches!(e, Emission::Unknown(_)) {
                let mut why = Vec::new();
                for (a, s) in [(AttrKind::ALIAS, "alias"), (AttrKind::IFUNC, "ifunc"), (AttrKind::WEAKREF, "weakref"), (AttrKind::TARGET_CLONES, "target_clones"), (AttrKind::TARGET_VERSION, "target_version"), (AttrKind::CPU_DISPATCH, "cpu_dispatch"), (AttrKind::CPU_SPECIFIC, "cpu_specific")] {
                    if em.has_fn_attr(d, a) { why.push(s); }
                }
                if ast.is_multiversion(d) { why.push("multiversion"); }
                println!("cannot\t{kind}\t{scope}\tdef={has_def}\traw={raw:?}\trefined={:?}\t{why:?}\t{}", r.map(|x| x.0), at());
                if matches!(e, Emission::Unknown(_)) { add(format!("CANNOT {kind} {scope} def={has_def} {e:?} {why:?}")); }
            }
            if let Some((e, Some(u))) = r {
                if matches!(e, Emission::Always(_) | Emission::OnUse(_)) {
                    add(format!("NAME-UNKNOWN {kind} {u:?}"));
                    println!("name\t{kind}\t{u:?}\t{}", at());
                }
            }
            if ast.decls.get(d).kind().payload() != PayloadClass::Record && (em.has_fn_attr(d, AttrKind::ASM_LABEL)) && !matches!(e, Emission::NoSymbol(_)) {
                add(format!("asm-label {kind} def={has_def}"));
            }
        }
        n
    });
    match r {
        Ok(r) => {
            println!("errors\t{}", r.errors);
            for (k, v) in r.value.unwrap_or_default() {
                println!("count\t{k}\t{v}");
            }
        }
        Err(e) => { println!("ERR {e:?}"); std::process::exit(1) }
    }
}
