use std::fmt::Write as _;
use std::time::Instant;

use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsRef, view_steps};
use kiln_ast::written_refs::RefRole;
use kiln_driver::{RequalReason, RequalSession, respell_admissible};

use super::{Scratch, ns, parse, parse_at_compat, row, spell};

#[derive(Clone, Copy)]
enum CarryShape {
    MemberTemplates,
    MemberTemplatesWithDefaults,
    FriendTemplates,
    FriendTemplatesDistinct,
}

impl CarryShape {
    fn tag(self) -> &'static str {
        match self {
            Self::MemberTemplates => "member-templates",
            Self::MemberTemplatesWithDefaults => "member-templates-defaults",
            Self::FriendTemplates => "friend-templates",
            Self::FriendTemplatesDistinct => "friend-templates-distinct",
        }
    }

    fn emit_member(self, out: &mut String, i: usize, j: usize) {
        match self {
            Self::MemberTemplates => {
                let _ = writeln!(out, "  template<class T> void f{j}(T);");
            }
            Self::MemberTemplatesWithDefaults => {
                let _ = writeln!(out, "  template<class T = int> void f{j}(T);");
            }
            Self::FriendTemplates => {
                let _ = writeln!(out, "  template<class T> friend void f{j}(T);");
            }
            Self::FriendTemplatesDistinct => {
                let _ = writeln!(out, "  template<class T> friend void f{i}_{j}(T);");
            }
        }
    }
}

fn measure_shape(scratch: &Scratch, shape: CarryShape, classes: usize) -> (u64, u64, u128) {
    let mut source = String::from("namespace M {\n");
    for i in 0..classes {
        let _ = writeln!(source, "struct S{i} {{");
        for j in 0..20 {
            shape.emit_member(&mut source, i, j);
        }
        source.push_str("};\n");
    }
    source.push_str("}\nnamespace N { void g(); }\nvoid N::g() {}\n");
    let tag = shape.tag();
    let file = scratch.write(&format!("wp4784-{tag}-{classes}.cpp"), &source);
    parse_at_compat(&file, &source, 22, |fe, _, _| {
        let ast = fe.ast;
        let m_decl = ns(ast, &["M"]);
        let n_decl = ns(ast, &["N"]);
        let m_ns = NsRef::Real(m_decl);
        let n_ns = NsRef::Real(n_decl);
        let mut remove = Vec::with_capacity(classes);
        let mut add = Vec::with_capacity(classes);
        for d in ast.members(m_decl) {
            if ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::CXXRecord {
                remove.push((m_ns, d));
                add.push((n_ns, d));
            }
        }
        assert_eq!(remove.len(), classes);
        let def_id = row(fe, source.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };

        let _ = view_steps();
        let lookup = NamespaceLookupAt::new(ast, fe.sm, &cf).unwrap();
        lookup.check_added_conflicts().unwrap();
        let view_only_steps = view_steps();

        let _ = view_steps();
        let t0 = Instant::now();
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let plain = respell_admissible(&session, def_id, 1, n_ns, false)
            .unwrap_or_else(|r| panic!("wp4784 {tag} K={classes}: {r:?}"));
        let elapsed_ms = t0.elapsed().as_millis();
        let steps = view_steps();
        assert_eq!(spell(ast, &plain, false), "N::");
        (view_only_steps, steps, elapsed_ms)
    })
}

/// WP-4784 cost gate (`spec/ast.md` §Cost): moving `K` classes `M -> N` in one
/// unplaced view, each carrying 20 member templates or 20 friend templates,
/// scales linearly in both `view_steps` (including requalification's written
/// template-scope indexing) and wall time across 4x (`K = 50 -> 200`) and 8x
/// (`K = 50 -> 400`) growth, not quadratically.
#[test]
fn wp4784_carried_member_and_friend_templates_linear_scaling() {
    let scratch = Scratch::new();
    for shape in [
        CarryShape::MemberTemplates,
        CarryShape::MemberTemplatesWithDefaults,
        CarryShape::FriendTemplates,
        CarryShape::FriendTemplatesDistinct,
    ] {
        let tag = shape.tag();
        let (view_small, steps_small, ms_small) = measure_shape(&scratch, shape, 50);
        let (_, steps_mid, ms_mid) = measure_shape(&scratch, shape, 200);
        let (_, steps_large, ms_large) = measure_shape(&scratch, shape, 400);

        // Verify requalification's template-scope indexing is charged to view_steps.
        assert!(
            steps_small > view_small + 50 * 20,
            "{tag}: expected requalification template-scope steps to be charged: \
             view_only={view_small}, requal={steps_small}"
        );
        // Linear scaling in view_steps across 4x (K=50 -> 200) and 8x (K=50 -> 400).
        assert!(
            steps_mid * 10 <= steps_small * 48,
            "{tag}: superlinear view_steps across 4x input: \
             K=50 -> {steps_small} ({ms_small} ms), K=200 -> {steps_mid} ({ms_mid} ms)"
        );
        assert!(
            steps_large * 10 <= steps_small * 96,
            "{tag}: superlinear view_steps across 8x input: \
             K=50 -> {steps_small} ({ms_small} ms), K=400 -> {steps_large} ({ms_large} ms)"
        );
        // Generous wall-time guard across 8x input: linear is ~8x, quadratic is ~64x.
        assert!(
            ms_large <= ms_small.max(30) * 24,
            "{tag}: superlinear wall time across 8x input: \
             K=50 -> {ms_small} ms ({steps_small} steps), K=400 -> {ms_large} ms ({steps_large} steps)"
        );
        eprintln!(
            "wp4784 scale ({tag}): K=50 -> {steps_small} steps ({ms_small} ms), \
             K=200 -> {steps_mid} steps ({ms_mid} ms), K=400 -> {steps_large} steps ({ms_large} ms)"
        );
    }
}

/// Regression test verifying that linear-sweep template-parameter scope
/// construction preserves exact shadowing verdicts for member templates,
/// friend templates, and declarations outside those template scopes.
#[test]
fn wp4784_written_template_param_shadow_verdicts() {
    let src = "\
namespace Target { struct T {}; void g(); }
namespace Old {
struct S {
  template<class Target>
  void member_shadow(Target, ::Target::T);

  template<class Target>
  friend void friend_shadow(Target, ::Target::T);
};
}
void Target::g() {}
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let target_ns = NsRef::Real(ns(ast, &["Target"]));
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

        // Inside `member_shadow`, an unrooted `Target::T` is shadowed by the
        // member template's parameter `Target`, whereas rooted `::Target::T` is fine.
        let mem_t =
            row(fe, src.find("member_shadow(Target, ::Target::T)").unwrap() + 32, RefRole::Type);
        assert_eq!(
            respell_admissible(&session, mem_t, 1, target_ns, false),
            Err(RequalReason::QualifierUnstable)
        );
        assert_eq!(
            spell(ast, &respell_admissible(&session, mem_t, 1, target_ns, true).unwrap(), true),
            "::Target::"
        );

        // Inside `friend_shadow`, an unrooted `Target::T` is shadowed by the
        // friend template's parameter `Target`.
        let fr_t =
            row(fe, src.find("friend_shadow(Target, ::Target::T)").unwrap() + 32, RefRole::Type);
        assert_eq!(
            respell_admissible(&session, fr_t, 1, target_ns, false),
            Err(RequalReason::QualifierUnstable)
        );
        assert_eq!(
            spell(ast, &respell_admissible(&session, fr_t, 1, target_ns, true).unwrap(), true),
            "::Target::"
        );

        // Outside `Old::S`, `Target::g` is NOT shadowed by the earlier template
        // parameters named `Target`.
        let g_def = row(fe, src.find("Target::g()").unwrap() + 8, RefRole::Redecl);
        assert_eq!(
            spell(ast, &respell_admissible(&session, g_def, 1, target_ns, false).unwrap(), false),
            "Target::"
        );
    });
}
