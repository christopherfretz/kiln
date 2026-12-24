//! Throwaway: the functions and variables with no body in the unit, by what `Ast::odr_use` answers.
use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::odr_uses::{OdrUseKind, OdrUseState};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use std::collections::BTreeMap;

fn main() {
    let cl: Vec<String> = std::env::args().skip(1).collect();
    let mut o = FrontEndOptions::default();
    o.odr_uses = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let ast = fe.ast;
        let em = Emit::new(ast, EmissionOpts { c: ast.lang_c, gnu89_inline: fe.parse_options.gnu89_inline, clang_compat: fe.parse_options.clang_compat });
        let mut anon = AnonIds::new().with_clang_compat(fe.parse_options.clang_compat);
        let mut n: BTreeMap<String, u64> = BTreeMap::new();
        let mut out = String::new();
        for d in ast.decls.ids() {
            let k = ast.decls.get(d).kind();
            let func = k.is_function() && k != DeclKind::CXXDeductionGuide;
            if !(func || matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization)) || ast.first(d) != d {
                continue;
            }
            if ast.redecls_of(d).all(|r| ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX)) || em.is_templated(d) { continue; }
            if ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::INVALID)) { continue; }
            if !func && ast.is_function_local(d) && ast.decls.var(d).is_none_or(|v| v.spec.storage() != kiln_ast::decl::VarStorage::Extern) { continue; }
            let defined = ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.body.is_some() || f.spec.is_deleted() || f.spec.defaulted() != kiln_ast::decl::Defaulted::No) || !func && ast.is_var_definition(r));
            if defined { *n.entry("with a definition here".into()).or_default() += 1; continue; }
            let Some(u) = ast.odr_use(d) else { continue };
            let builtin = ast.decls.builtin_id(d).is_some();
            let implicit = ast.redecls_of(d).all(|r| ast.decls.get(r).has(DeclFlags::IMPLICIT));
            let flag = ast.redecls_of(d).any(|r| ast.decls.get(r).has(DeclFlags::USED));
            let pure_ = func && ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.spec.is_pure()));
            let consteval = func && ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.spec.is_immediate()));
            let class = if builtin { "builtin " } else if implicit { "implicit " } else if pure_ { "pure " } else if consteval { "consteval " } else { "" };
            let st = match u.state { OdrUseState::Used => "used", OdrUseState::NotUsed => "not-used", OdrUseState::Unknown(_) => "unknown" };
            let bit = ast.redecls_of(d).any(|r| ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r)).map(|a| *ast.attrs.get(a)).any(|a| a.flags & AttrNode::INHERITED == 0 && a.kind != AttrKind::ASM_LABEL && a.kind == AttrKind::WEAK));
            let direct = [OdrUseKind::Named, OdrUseKind::Implicit, OdrUseKind::DefaultArg, OdrUseKind::DefaultMemberInit, OdrUseKind::Reflection].into_iter().any(|k| u.kinds.contains(k));
            let how = if st != "used" { "" } else if direct { " by a use" } else { " derived only" };
            *n.entry(format!("no body: {class}{st}{how}{}", if flag { ", USED flag" } else { "" })).or_default() += 1;
            let _ = bit;
            if st == "used" && !builtin {
                let name = match k {
                    DeclKind::CXXConstructor => mangle::mangle_structor(ast, &mut anon, d, Structor::Complete) + " " + &mangle::mangle_structor(ast, &mut anon, d, Structor::Base),
                    DeclKind::CXXDestructor => [Structor::Complete, Structor::Base, Structor::Deleting].map(|v| mangle::mangle_structor(ast, &mut anon, d, v)).join(" "),
                    _ => mangle::mangle_decl(ast, &mut anon, d),
                };
                anon.take_unmangleable();
                out += &format!("undef\t{}\t{class}{}\t{flag}\t{name}\t{}\n", if func { "fn" } else { "var" }, if direct { "use" } else { "derived" }, OdrUseKind::ALL.into_iter().filter(|&k| u.kinds.contains(k)).map(|k| format!("{k:?}")).collect::<Vec<_>>().join("+"));
            }
        }
        for (k, v) in n { out += &format!("count\t{k}\t{v}\n"); }
        out
    });
    match r {
        Ok(r) => print!("errors\t{}\n{}", r.errors, r.value.unwrap_or_default()),
        Err(e) => { println!("ERR {e:?}"); std::process::exit(1) }
    }
}
