//! Replacement-list qualifier edits next to a pasted terminal (WP-5163,
//! [cpp.concat] and [cpp.subst]).

use kiln_driver::{
    LandingReason, OpeningWrapSegment, SplitSide, placement_certificate,
    respell_admissible_projected,
};

use super::*;

const SOURCE: &str = concat!(
    "namespace legacy {\n",
    "namespace X86 { constexpr int get_A() { return 1; } constexpr int get_B() { return 2; } }\n",
    "#define GET(N) X86::get_##N()\n",
    "constexpr int moving() { return GET(A); }\n",
    "constexpr int staying() { return GET(B); }\n",
    "}\n",
    "int main() { return legacy::moving() + legacy::staying() - 3; }\n",
);

fn split<'s, 'a>(fe: &'s FrontEnd<'a, '_>, src: &str) -> RequalSession<'s, 'a> {
    let loc = |text| {
        let offset = u32::try_from(src.find(text).unwrap()).unwrap();
        fe.sm.loc(fe.main_file.unwrap(), offset)
    };
    let ast = fe.ast;
    let opening = ns(ast, &["legacy"]);
    let moving = loc("constexpr int moving");
    let staying = loc("constexpr int staying");
    let segment = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        &[
            segment(None, Some(moving), SplitSide::Retained),
            segment(Some(moving), Some(staying), SplitSide::Moved),
            segment(Some(staying), None, SplitSide::Retained),
        ],
        ast.symbols().intern("acme"),
        &[],
    )
    .unwrap()
}

#[test]
fn pasted_terminal_preserves_the_plain_prefix_at_each_landing() {
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", SOURCE);
    for compat in [19, 22] {
        let rewritten = parse_at_compat(&path, SOURCE, compat, |fe, _, _| {
            let session = split(fe, SOURCE);
            let rows =
                ["GET(A)", "GET(B)"].map(|inv| row(fe, SOURCE.find(inv).unwrap(), RefRole::Expr));
            let target = session.projected_ref_owner(rows[0]).unwrap();
            let mut edit = None;
            for terminal in rows {
                // Replace the existing qualifier and preserve the paste operands.
                let path = respell_admissible_projected(&session, terminal, 1, true).unwrap();
                assert_eq!(spell(fe.ast, &path, true), "::legacy::X86::");
                let cert = placement_certificate(&session, terminal, 1, target, true).unwrap();
                assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
                assert_eq!(
                    cert.landings.iter().map(|landing| landing.row).collect::<Vec<_>>(),
                    rows.map(Some),
                );
                assert_eq!(cert.site.file, fe.main_file.unwrap());
                let extent = cert.site.lo as usize..cert.site.hi as usize;
                assert_eq!(&SOURCE[extent.clone()], "X86::");
                edit = Some((extent, spell(fe.ast, &path, true)));
            }
            let (extent, prefix) = edit.unwrap();
            let mut program = SOURCE.to_owned();
            program.replace_range(extent, &prefix);
            assert!(program.contains("#define GET(N) ::legacy::X86::get_##N()"));
            program
                .replace("constexpr int moving", "}\nnamespace acme {\nconstexpr int moving")
                .replace("constexpr int staying", "}\nnamespace legacy {\nconstexpr int staying")
                .replace("legacy::moving()", "acme::moving()")
        });
        let rewritten =
            format!("{rewritten}\nstatic_assert(acme::moving() == 1 && legacy::staying() == 2);\n");
        let applied = scratch.write("applied.cpp", &rewritten);
        parse_at_compat(&applied, &rewritten, compat, |_, _, _| {});
    }
}

#[test]
fn pasted_qualifier_head_refuses() {
    let scratch = Scratch::new();
    for (definition, head_arg) in [
        ("#define GET(N) X##86::get_A()", ""),
        ("#define GET(N) X##86::get_##N()", ""),
        ("#define GET(H, N) H::get_##N()", "X86, "),
        ("#define GET(X86, N) X86::get_##N()", "X86, "),
        ("#define GET(P, N) X86 P::get_##N()", ", "),
    ] {
        let moving_call = format!("GET({head_arg}A)");
        let staying_call = format!("GET({head_arg}B)");
        let source = SOURCE
            .replace("#define GET(N) X86::get_##N()", definition)
            .replace("GET(A)", &moving_call)
            .replace("GET(B)", &staying_call);
        let path = scratch.write("test.cpp", &source);
        for compat in [19, 22] {
            parse_at_compat(&path, &source, compat, |fe, _, _| {
                let session = split(fe, &source);
                let terminal = row(fe, source.find(&moving_call).unwrap(), RefRole::Expr);
                let target = session.projected_ref_owner(terminal).unwrap();
                let refusal = RequalReason::Landing(LandingReason::Pasted);
                assert_eq!(
                    placement_certificate(&session, terminal, 1, target, true),
                    Err(refusal.clone()),
                    "{definition}, compatibility {compat}",
                );
                assert_eq!(
                    respell_admissible_projected(&session, terminal, 1, true),
                    Err(refusal),
                    "{definition}, compatibility {compat}",
                );
            });
        }
    }
}

#[test]
fn pasted_terminal_still_checks_lookup_at_other_expansions() {
    let source = format!(
        "{SOURCE}\nnamespace other {{\n\
            namespace X86 {{ constexpr int get_B() {{ return 9; }} }}\n\
            constexpr int extra() {{ return GET(B); }} }}\n",
    );
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", &source);
    for compat in [19, 22] {
        parse_at_compat(&path, &source, compat, |fe, _, _| {
            let session = split(fe, &source);
            let terminal = row(fe, source.find("GET(A)").unwrap(), RefRole::Expr);
            let target = session.projected_ref_owner(terminal).unwrap();
            let cert = placement_certificate(&session, terminal, 1, target, true).unwrap();
            assert_eq!(
                cert.landings.iter().map(|landing| landing.verdict.clone()).collect::<Vec<_>>(),
                [Ok(()), Ok(()), Err(RequalReason::QualifierUnstable)],
                "{cert:?}",
            );
            assert_eq!(
                respell_admissible_projected(&session, terminal, 1, true),
                Err(RequalReason::QualifierUnstable),
            );
        });
    }
}
