//! Throwaway: every block-scope or friend declaration of a function or variable with a WRITTEN attribute (inherited copies are skipped).
use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_ast::ids::RawId as _;
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, PayloadClass, VarStorage};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn main() {
    let cl: Vec<String> = std::env::args().skip(1).collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let em = Emit::new(ast, EmissionOpts::default());
        let mut out = String::new();
        let (mut blocks, mut friends, mut copies) = (0, 0, 0);
        let mut pattern: std::collections::HashMap<(u32, Option<kiln_ast::DeclId>), String> = std::collections::HashMap::new();
        for pass in 0..2 {
        if pass == 1 { copies = 0; blocks = 0; friends = 0; out.clear(); }
        for r in ast.decls.ids() {
            let n = ast.decls.get(r);
            let k = n.kind();
            let func = k.is_function() && k != DeclKind::CXXDeductionGuide;
            if !func && !matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization) {
                continue;
            }
            // the innermost function or class around the declaration, lexically
            let mut c = ast.decls.lexical_ctx(r);
            let mut f = None;
            while let Some(x) = c {
                let xk = ast.decls.get(x).kind();
                if xk.is_function() { f = Some(x); break; }
                if xk.payload() == PayloadClass::Record || matches!(xk, DeclKind::TranslationUnit | DeclKind::Namespace) { break; }
                c = ast.decls.lexical_ctx(x);
            }
            let friend = n.misc().friend() != FriendKind::None;
            let block = f.is_some() && (func || ast.decls.var(r).is_some_and(|v| v.spec.storage() == VarStorage::Extern));
            if !friend && !block { continue; }
            if block { blocks += 1 } else { friends += 1 }
            let mut kinds: Vec<&str> = Vec::new();
            for a in ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r)).map(|a| *ast.attrs.get(a)) {
                if a.flags & AttrNode::INHERITED != 0 { continue; }
                for (x, s) in [(AttrKind::ASM_LABEL, "asm"), (AttrKind::SECTION, "section"), (AttrKind::WEAK, "weak"), (AttrKind::VISIBILITY, "visibility"), (AttrKind::CONSTRUCTOR, "constructor"), (AttrKind::DESTRUCTOR, "destructor"), (AttrKind::USED, "used"), (AttrKind::RETAIN, "retain"), (AttrKind::TLS_MODEL, "tls_model")] {
                    if a.kind == x { kinds.push(s); }
                }
            }
            let owner = if block { f } else { ast.decls.lexical_ctx(r) };
            let templated = n.has(DeclFlags::DEPENDENT_CTX) || owner.is_some_and(|o| ast.decls.get(o).has(DeclFlags::DEPENDENT_CTX) || (ast.decls.get(o).kind().is_function() && em.is_templated(o)) || (ast.decls.get(o).kind().payload() == PayloadClass::Record && em.class_is_templated_or_instantiated(o) && ast.described_template(o).is_some()));
            let inst = !templated && owner.is_some_and(|o| ast.instantiated_from(ast.first(o)).is_some() || ast.spec_info(o).is_some_and(|(_, i)| i.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization));
            // attributes the instantiation does not copy (visibility, a block-scope label) are found by the pattern's place
            if inst { copies += 1; }
            if templated && !kinds.is_empty() { pattern.insert((n.loc().to_raw(), None), kinds.join("+")); }
            let by_place = if inst { pattern.get(&(n.loc().to_raw(), None)).cloned() } else { None };
            if kinds.is_empty() && by_place.is_none() { continue; }
            let own = kinds.join("+");
            let kinds: Vec<&str> = match &by_place { Some(k) => vec![k.as_str()], None => kinds };
            let l = fe.sm.expansion_loc(n.loc());
            let at = match (fe.sm.offset_of(l), fe.sm.line_col(l)) { (Some((x, _)), Some(c)) => format!("{}:{}", fe.sm.file_name(x), format!("{}:{}", c.line, c.col)), _ => "?".into() };
            let name = n.name().as_ident().map_or(String::from("-"), |s| ast.symbols().as_str(s).to_string());
            out += &format!("bit\t{}\t{}\t{}\t{}\t{}\tothers={}\t{name}\t{at}\t{}\t{}\t{}\town={own}\n", if func { "fn" } else { "var" }, if block { "block" } else { "friend" }, kinds.join("+"), if templated { "templated" } else if inst { "instantiated" } else { "plain" }, if fe.sm.file_kind(l).is_system() { "system" } else { "user" }, ast.redecls_of(r).count() - 1, ast.first(r).index(), if ast.decls.function(r).is_some_and(|x| x.body.is_some() || x.spec.defaulted() != kiln_ast::decl::Defaulted::No) || ast.instantiated_from(r).is_some_and(|p| ast.decls.function(p).is_some_and(|x| x.body.is_some())) { "defines" } else { "no-body" }, if ast.redecls_of(r).any(|x| ast.decls.function(x).is_some_and(|x| x.body.is_some()) || ast.is_var_definition(x)) { "defined-here" } else { "not-defined" });
        }
        }
        out + &format!("blocks\t{blocks}\nfriends\t{friends}\ncopies\t{copies}\n")
    });
    match r {
        Ok(r) => print!("errors\t{}\n{}", r.errors, r.value.unwrap_or_default()),
        Err(e) => { println!("ERR {e:?}"); std::process::exit(1) }
    }
}
