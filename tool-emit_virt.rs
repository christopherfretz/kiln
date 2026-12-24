//! Throwaway: every member function of a class that is not dependent, its mangled name, whether kiln's odr-use record has the kind Virtual, and why it may not.
use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::odr_uses::{OdrUseKind, OdrUseState};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
fn main() {
    let cl: Vec<String> = std::env::args().skip(1).collect();
    let mut o = FrontEndOptions::default();
    o.odr_uses = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let ast = fe.ast;
        let em = Emit::new(ast, EmissionOpts { c: ast.lang_c, gnu89_inline: fe.parse_options.gnu89_inline, clang_compat: fe.parse_options.clang_compat });
        let mut anon = AnonIds::new().with_clang_compat(fe.parse_options.clang_compat);
        let mut out = String::new();
        for d in ast.decls.ids() {
            let k = ast.decls.get(d).kind();
            if !matches!(k, DeclKind::CXXMethod | DeclKind::CXXDestructor | DeclKind::CXXConversion) || ast.first(d) != d { continue; }
            if ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX) || em.is_templated(d) { continue; }
            let Some(spec) = ast.decls.function(d).map(|f| f.spec) else { continue };
            let u = ast.odr_use(d);
            let has = u.as_ref().is_some_and(|u| u.kinds.contains(OdrUseKind::Virtual));
            let used = u.as_ref().is_some_and(|u| u.state != OdrUseState::NotUsed);
            if !spec.is_virtual() && !has { continue; }
            let name = if k == DeclKind::CXXDestructor { mangle::mangle_structor(ast, &mut anon, d, Structor::Complete) } else { mangle::mangle_decl(ast, &mut anon, d) };
            anon.take_unmangleable();
            out += &format!("{}\t{name}\t{}{}{}\n", if spec.is_pure() { "pure" } else { "virt" }, if has { "recorded" } else if used { "used, kind missing" } else { "NOT USED" },
                if ast.decls.get(d).has(DeclFlags::IMPLICIT) { " implicit" } else { "" }, if ast.decls.get(d).has(DeclFlags::INVALID) { " invalid" } else { "" });
        }
        out
    });
    match r {
        Ok(r) => { print!("{}", r.value.unwrap_or_default()); println!("errors\t{}", r.errors); }
        Err(e) => { println!("ERR {e:?}"); std::process::exit(1) }
    }
}
