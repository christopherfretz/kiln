//! `reaches_late` with a client that gives only the two answers it must
//! (spec/ast.md §25.1).

mod common;

use common::{INT, builtin, new_ast};
use kiln_ast::decl::{DefinitionBits, TagKind, VarSpec};
use kiln_ast::dump::{Late, reaches_late};
use kiln_ast::names::DeclName;
use kiln_ast::{Ast, DeclHead, DeclId, QualType};
use kiln_source::Loc;

/// Nothing is seen too late; constants of instantiations are not followed.
struct Never;

impl Late for Never {
    fn loc(&mut self, _: Loc) -> bool {
        false
    }
    fn decl(&mut self, _: DeclId) -> bool {
        false
    }
}

fn head(ast: &Ast, s: &str) -> DeclHead {
    DeclHead::new(ast.tu, DeclName::ident(ast.symbols().intern(s)), Loc::INVALID)
}

/// The answer for `T v{};`.
fn late(ast: &mut Ast, ty: QualType) -> bool {
    let h = head(ast, "v");
    let v = ast.builder().var(h, ty, VarSpec::new(), None);
    let init = ast.builder().implicit_value_init(ty);
    ast.builder().set_var_init(v, init).unwrap();
    reaches_late(ast, v, init, 1000, &mut Never)
}

/// For a class written in the source no constant was computed that the walk
/// does not see: only a specialization is late for a client that does not
/// follow such constants.
#[test]
fn only_an_instantiated_class_is_late() {
    let mut ast = new_ast();
    assert!(!late(&mut ast, builtin(INT)));
    let h = head(&ast, "S");
    let s = ast.builder().record(h, TagKind::Struct, None);
    let args = ast.types.arg_list(&[]);
    let spec = ast.builder().class_spec(s, args, args, TagKind::Struct);
    for d in [s, spec] {
        ast.builder().begin_record_definition(d).unwrap();
        ast.builder().complete_record_definition(d, DefinitionBits::empty());
    }
    let written = QualType::unqual(ast.types.record_type(s));
    assert!(!late(&mut ast, written));
    let made = QualType::unqual(ast.types.record_type(spec));
    assert!(late(&mut ast, made));
}
