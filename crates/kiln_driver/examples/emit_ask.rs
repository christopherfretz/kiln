//! Throwaway: for every function and variable the rule's answer, the linkage-names query's, and the names; --count: only totals and the entities with mixed dependence.
use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::linkage_names::linkage_names;
use std::collections::{BTreeMap, HashMap};
fn main() {
    let mut cl: Vec<String> = std::env::args().skip(1).collect();
    let count = cl.first().is_some_and(|a| a == "--count");
    if count { cl.remove(0); }
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let ast = fe.ast;
        let po = fe.parse_options;
        let em = Emit::new(ast, EmissionOpts { c: ast.lang_c, gnu89_inline: po.gnu89_inline, clang_compat: po.clang_compat });
        let tu = linkage_names(fe, None);
        let q: HashMap<_, _> = tu.entities.iter().map(|e| (e.decl, format!("{:?}{}", e.emission, if e.defined_here { "+here" } else { "" }))).collect();
        let mut anon = AnonIds::new().with_clang_compat(po.clang_compat);
        let mut n: BTreeMap<String, usize> = BTreeMap::new();
        let mut out = String::new();
        for d in ast.decls.ids() {
            let node = ast.decls.get(d);
            let k = node.kind();
            let func = k.is_function() && k != DeclKind::CXXDeductionGuide;
            let var = matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization) && !(ast.is_function_local(d) && ast.decls.var(d).is_none_or(|v| v.spec.storage() != kiln_ast::decl::VarStorage::Extern));
            if ast.first(d) != d || !(func || var) || node.loc().to_raw() == 0 { continue; }
            let dep = |r| ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX) || em.is_templated(r);
            let chain: String = ast.redecls_of(d).map(|r| {
                let def = if func { ast.decls.function(r).is_some_and(|x| x.body.is_some()) } else { ast.is_var_definition(r) };
                match (dep(r), def) { (true, true) => 'D', (true, false) => 'd', (false, true) => 'F', (false, false) => 'f' }
            }).collect();
            let low = chain.to_lowercase();
            let mixed = low.contains('d') && low.contains('f');
            let rule = if func { format!("{:?}", em.function(d)) } else { "-".into() };
            let ask = q.get(&d).cloned().unwrap_or_else(|| "no entry".into());
            *n.entry(format!("{} {}", if func { "fn" } else { "var" }, if mixed { "mixed" } else if low.contains('d') { "templated" } else { "plain" })).or_default() += 1;
            if mixed { *n.entry(format!("MIXED {} {chain} rule={rule} query={ask}", if func { "fn" } else { "var" })).or_default() += 1; }
            if count && !mixed { continue; }
            if !mixed && low.contains('d') && !count { let nm = node.name().as_ident().map_or("-", |s| ast.symbols().as_str(s)); out += &format!("ask\t{}\t{nm}\t{chain}\t{rule}\t{ask}\n", if func { "fn" } else { "var" }); continue; }
            let names = match k {
                DeclKind::CXXConstructor => mangle::mangle_structor(ast, &mut anon, d, Structor::Complete),
                DeclKind::CXXDestructor => mangle::mangle_structor(ast, &mut anon, d, Structor::Complete),
                _ => mangle::mangle_decl(ast, &mut anon, d),
            };
            anon.take_unmangleable();
            let l = fe.sm.expansion_loc(node.loc());
            let at = match (fe.sm.offset_of(l), fe.sm.line_col(l)) { (Some((f, _)), Some(c)) => format!("{}:{}", fe.sm.file_name(f), c.line), _ => "?".into() };
            out += &format!("ask\t{}\t{names}\t{chain}\t{rule}\t{ask}\t{at}\n", if func { "fn" } else { "var" });
        }
        if !count {
            for e in &tu.entities {
                for s in e.symbols.as_deref().unwrap_or_default() {
                    out += &format!("sym\t{}\t{:?}{}\t{}\n", s.name, s.emission, if s.defined_here { "+here" } else { "" }, e.qualified_name);
                }
            }
        }
        for (k, v) in n { out += &format!("count\t{k}\t{v}\n"); }
        out
    });
    match r {
        Ok(r) => { print!("{}", r.value.unwrap_or_default()); println!("errors\t{}", r.errors); }
        Err(e) => { println!("ERR {e:?}"); std::process::exit(1) }
    }
}
