//! Throwaway: one command line. The call's answer against the option's, and
//! how many of the rows are trivially constructed objects that had no
//! verdict when the parse ended, by form.
use kiln_ast::decl::VarEvalState;
use kiln_driver::front_end::{FrontEndOptions, run_front_end_unit};
use std::collections::{BTreeMap, HashMap};
fn main() {
    let mut cl: Vec<String> = std::env::args().skip(1).collect();
    let names = cl.first().is_some_and(|a| a == "names");
    if names {
        cl.remove(0);
    }
    let ask = |option: bool| {
        let mut o = FrontEndOptions::default();
        o.static_init_facts = option;
        o.call_on_cut_short = true;
        run_front_end_unit("kiln++", &cl, o, |u| {
            let mut forms = HashMap::new();
            {
                let ast = u.front_end().ast;
                for d in ast.decls.ids() {
                    let Some(v) = ast.decls.var(d) else { continue };
                    let (Some(e), Some(ty)) = (v.init, ast.decls.get(d).ty()) else { continue };
                    if ast.decls.get(d).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
                        || !ast.is_trivial_default_construction(e)
                        || ast.needs_destruction(ty)
                        || v.eval.state() != VarEvalState::NotEvaluated
                    {
                        continue;
                    }
                    let mut f = Vec::new();
                    if ast.is_function_local(d) { f.push("local") }
                    if ast.types.is_array(ty) { f.push("array") }
                    if ast.spec_info(d).is_some() || ast.member_spec_info(ast.first(d)).is_some() { f.push("template") }
                    if v.spec.is_inline() { f.push("inline") }
                    if f.is_empty() { f.push("plain") }
                    let n = ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s));
                    forms.insert(d, (f.join("+"), n.to_owned()));
                }
            }
            (forms, u.into_static_init_facts())
        })
        .map(|r| r.value)
    };
    match (ask(false), ask(true)) {
        (Ok(Some((forms, call))), Ok(Some((_, option)))) => {
            let mut c: BTreeMap<String, u32> = BTreeMap::new();
            if let Ok(f) = &call {
                for v in &f.variables {
                    if let Some((form, n)) = forms.get(&v.decl) {
                        *c.entry(format!("{form}:{:?}/{:?}", v.init, v.destruction)).or_default() += 1;
                        if names { println!("{n} {form} {:?} {:?}", v.init, v.destruction) }
                    }
                }
                if names { println!("rows={} order={}", f.variables.len(), f.start_order.len()) }
            }
            println!("{}\t{}\t{c:?}", if call == option { "EQUAL" } else { "DIFFERENT" }, call.is_ok());
        }
        (a, b) => println!("NOVALUE\t{}\t{}", a.is_ok(), b.is_ok()),
    }
}
