//! Throwaway: one row per definition with the emission class and the attributes read from the finished tree.
use kiln_abi::emission::{Always, Elsewhere, Emission, EmissionOpts, Emit, NoSymbol, OnUse, Unknown, VariableInstantiation};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind, TlsKind};
use kiln_ast::static_init::{StaticDestruction, StaticInit};
use kiln_ast::visibility::{VisibilityOptions, VisibilityQuery};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn var_emission(ast: &Ast, em: &Emit<'_>, d: DeclId) -> Emission {
    if ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX) || em.is_templated(d) {
        return Emission::NoSymbol(NoSymbol::Dependent);
    }
    if ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::INVALID)) {
        return Emission::Unknown(Unknown::Invalid);
    }
    if ast.alias_definition(d).is_some() || ast.weakref_target(d).is_some() {
        return Emission::Unknown(Unknown::Attribute);
    }
    if ast.is_immediate_var(d) {
        return Emission::NoSymbol(NoSymbol::Immediate);
    }
    if em.elsewhere_reason(d) == Some(Elsewhere::ExplicitInstDeclaration) {
        return Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration);
    }
    let Some(def) = ast.redecls_of(d).find(|&r| ast.is_var_definition(r)) else {
        return Emission::Elsewhere(Elsewhere::NoDefinition);
    };
    let inst = em.var_instantiation_linkage(d);
    if em.discardable_var(def) {
        let retained = ast.inherited_attr(def, AttrKind::USED).is_some()
            || ast.static_init_fact(def).is_some_and(|fact| {
                fact.destruction == Some(StaticDestruction::Registered)
                    || fact.init == StaticInit::Dynamic
                        && ast.decls.var(def).and_then(|v| v.init).is_some_and(|i| em.may_have_side_effects(i))
            });
        return if retained {
            Emission::Always(Always::Retained)
        } else if mangle::is_internal_symbol(ast, d) {
            Emission::OnUse(OnUse::Internal)
        } else if inst.is_some() {
            Emission::OnUse(OnUse::ImplicitInstantiation)
        } else {
            Emission::OnUse(OnUse::Inline)
        };
    }
    Emission::Always(if ast.is_weak_decl(d) {
        Always::Weak
    } else if inst == Some(VariableInstantiation::Explicit) || ast.is_selectany(d) || em.var_strong_inline(d) {
        Always::WeakOdr
    } else {
        Always::Strong
    })
}

fn main() {
    let cl: Vec<String> = std::env::args().skip(1).collect();
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let ast = fe.ast;
        let po = fe.parse_options;
        let em = Emit::new(ast, EmissionOpts { c: ast.lang_c, gnu89_inline: po.gnu89_inline, clang_compat: po.clang_compat });
        let vis = VisibilityQuery::new(ast, VisibilityOptions { clang_compat: po.clang_compat, ..VisibilityOptions::default() });
        let mut anon = AnonIds::new().with_clang_compat(po.clang_compat);
        let mut out = String::new();
        for d in ast.decls.ids() {
            let k = ast.decls.get(d).kind();
            if k == DeclKind::FileScopeAsm {
                out += "row\tasm\t-\tasm\t\n";
                continue;
            }
            if ast.first(d) != d {
                continue;
            }
            let func = k.is_function() && k != DeclKind::CXXDeductionGuide;
            let (kind, e) = if func {
                ("fn", em.function(d))
            } else if matches!(k, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization) {
                ("vt", em.class(d))
            } else if matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization) {
                if ast.is_function_local(d) && !ast.is_static_local(d) && ast.decls.var(d).is_none_or(|v| v.spec.storage() != kiln_ast::decl::VarStorage::Extern) {
                    continue;
                }
                (if ast.is_static_local(d) { "sl" } else { "var" }, var_emission(ast, &em, d))
            } else {
                continue;
            };
            if e == Emission::NoSymbol(NoSymbol::Dependent) || (kind == "vt" && matches!(e, Emission::NoSymbol(_))) {
                continue;
            }
            if e == Emission::Unknown(Unknown::Invalid) {
                let f = ast.redecls_of(d).map(|r| format!("{:?}", ast.decls.subst_failed(r))).collect::<Vec<_>>().join("+");
                let used = ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::USED));
                let referenced = ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::REFERENCED));
                let body = ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|x| x.body.is_some()));
                let spec = ast.spec_info(d).map(|(_, s)| s.kind);
                let l = fe.sm.expansion_loc(ast.decls.get(d).loc());
                let at = match (fe.sm.offset_of(l), fe.sm.line_col(l)) { (Some((f, _)), Some(c)) => format!("{}:{}", fe.sm.file_name(f), c.line), _ => "?".into() };
                let name = ast.decls.get(d).name().as_ident().map_or(String::from("-"), |s| ast.symbols().as_str(s).to_string());
                out += &format!("invalid\t{kind}\t{k:?}\tfailed={f}\tspec={spec:?}\tinst={}\tused={used}\tref={referenced}\tbody={body}\t{name}\t{at}\n", ast.instantiated_from(d).is_some());
                continue;
            }
            let names: Vec<String> = if e == Emission::NoSymbol(NoSymbol::Incomplete) || e == Emission::NoSymbol(NoSymbol::Builtin) || kind == "sl" {
                Vec::new()
            } else if kind == "vt" {
                vec![mangle::mangle_class_special(ast, &mut anon, "_ZTV", d)]
            } else {
                match k {
                    DeclKind::CXXConstructor => [Structor::Complete, Structor::Base].map(|v| mangle::mangle_structor(ast, &mut anon, d, v)).to_vec(),
                    DeclKind::CXXDestructor => [Structor::Complete, Structor::Base, Structor::Deleting].map(|v| mangle::mangle_structor(ast, &mut anon, d, v)).to_vec(),
                    _ => vec![mangle::mangle_decl(ast, &mut anon, d)],
                }
            };
            anon.take_unmangleable();
            // the definition's own class, for the linkage of a retained one
            let def = if func {
                ast.redecls_of(d).find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()))
            } else {
                ast.redecls_of(d).find(|&r| ast.is_var_definition(r))
            };
            let base = match (e, def) {
                (Emission::Always(Always::Retained), Some(x)) if func => em.definition(x),
                _ => e,
            };
            let mut facts: Vec<String> = Vec::new();
            let internal = if kind == "vt" { false } else { mangle::is_internal_symbol(ast, d) };
            if internal { facts.push("internal".into()); }
            if kind == "vt" {
                facts.push(format!("vis={:?}", vis.class_lv(d).vis));
            } else {
                facts.push(format!("vis={:?}", vis.value_lv(def.unwrap_or(d)).vis));
                if ast.is_weak_decl(d) { facts.push("weak".into()); }
                if let Some(s) = ast.section_of(d) { facts.push(format!("section={}", String::from_utf8_lossy(ast.strings.bytes(s)))); }
                if ast.inherited_attr(def.unwrap_or(d), AttrKind::PRAGMA_CLANG_SECTION).is_some() { facts.push("pragma-section".into()); }
                if ast.inherited_attr(def.unwrap_or(d), AttrKind::USED).is_some() { facts.push("used".into()); }
                if ast.inherited_attr(def.unwrap_or(d), AttrKind::RETAIN).is_some() { facts.push("retain".into()); }
                for (a, n) in [(AttrKind::CONSTRUCTOR, "ctor"), (AttrKind::DESTRUCTOR, "dtor")] {
                    let of = |r: DeclId| ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r)).map(|x| *ast.attrs.get(x)).find(|x| x.kind == a && x.flags & AttrNode::PRIORITY_DEPENDENT == 0).map(|x| x.a);
                    if let Some(p) = of(def.unwrap_or(d)).or_else(|| ast.redecls_of(d).find_map(of)) { facts.push(format!("{n}={p}")); }
                }
                if let Some(v) = ast.decls.var(d) && v.spec.tls() != TlsKind::None {
                    facts.push(format!("tls={}", ast.inherited_attr(def.unwrap_or(d), AttrKind::TLS_MODEL).map_or(1, |n| n.a)));
                }
                if let Some(p) = ast.inherited_attr(def.unwrap_or(d), AttrKind::INIT_PRIORITY) { facts.push(format!("prio={}", p.a)); }
            }
            let used = ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::USED));
            if used { facts.push("unit-used".into()); }
            out += &format!("row\t{kind}\t{}\t{e:?}\t{base:?}\t{}\n", if names.is_empty() { "-".to_string() } else { names.join(" ") }, facts.join(" "));
        }
        out
    });
    match r {
        Ok(r) => print!("errors\t{}\n{}", r.errors, r.value.unwrap_or_default()),
        Err(e) => {
            println!("ERR {e:?}");
            std::process::exit(1)
        }
    }
}
