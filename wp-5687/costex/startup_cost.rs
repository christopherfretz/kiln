//! Throwaway: MODE(off|opt|call|view) then a command line.
use kiln_driver::front_end::{FrontEndOptions, run_front_end_unit};
fn main() {
    let mut a = std::env::args().skip(1);
    let mode = a.next().unwrap();
    let cl: Vec<String> = a.collect();
    let mut o = FrontEndOptions::default();
    o.static_init_facts = mode == "opt" || mode == "optcall";
    o.call_on_cut_short = true;
    let r = run_front_end_unit("kiln++", &cl, o, |u| {
        if mode == "list" {
            let names: std::collections::HashMap<_, _> = {
                let ast = u.front_end().ast;
                let mut anon = kiln_abi::mangle::AnonIds::default();
                let v = ast.decls.ids().filter(|&d| ast.decls.var(d).is_some());
                v.map(|d| {
                    let n = if ast.is_function_local(d) || ast.decls.get(d).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
                        format!("local {}", ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s)))
                    } else {
                        kiln_abi::mangle::mangle_decl(ast, &mut anon, d)
                    };
                    (d, n)
                })
                .collect()
            };
            return match u.into_static_init_facts() {
                Err(e) => format!("refused: {e}"),
                Ok(f) => {
                    for v in &f.variables {
                        println!("var {} {:?} {:?}", names[&v.decl], v.init, v.destruction);
                    }
                    for e in &f.start_order {
                        println!("start {} {:?} {:?}", names[&e.decl], e.phase, e.emission);
                    }
                    String::new()
                }
            };
        }
        if mode.ends_with("call") {
            let t = std::time::Instant::now();
            let f = u.into_static_init_facts();
            let us = t.elapsed().as_micros();
            match f {
                Ok(f) => {
                    format!("vars={} order={} us={us}", f.variables.len(), f.start_order.len())
                }
                Err(e) => format!("refused: {e}"),
            }
        } else {
            String::new()
        }
    });
    match r {
        Ok(r) => println!("{:?}", r.value),
        Err(e) => println!("{e:?}"),
    }
}
