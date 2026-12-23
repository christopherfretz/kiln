 use kiln_driver::front_end::{FrontEndOptions, run_front_end_unit};
fn main(){
 let _ = run_front_end_unit("kiln++", &[], FrontEndOptions::default(), |unit| {
     let facts = unit.into_static_init_facts();
     let declarations = unit.front_end().ast.decls.len();
     (facts, declarations)
 });
}
