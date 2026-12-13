//! PROTOTYPE probe (WP-5216 design review, not for commit).
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::RawId;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::SourceManager;

fn same_or_instantiated_from(ast: &Ast, d_r: DeclId, d_p: DeclId) -> bool {
    let nr = ast.decls.get(d_r);
    let np = ast.decls.get(d_p);
    if nr.kind() == np.kind() && nr.name() == np.name() && nr.loc() == np.loc() {
        return true;
    }
    let target = ast.first(d_p);
    let target_pat = ast.template_info(target).and_then(|ti| ti.pattern).map(|p| ast.first(p));
    let mut cur = d_r;
    for _ in 0..32 {
        let cf = ast.first(cur);
        if cf == target || target_pat == Some(cf) {
            return true;
        }
        if let Some(p) = ast.instantiated_from(cur) {
            cur = p;
            continue;
        }
        if cf != cur
            && let Some(p) = ast.instantiated_from(cf)
        {
            cur = p;
            continue;
        }
        if let Some((_, info)) = ast.spec_info(cf) {
            let tf = ast.first(info.from);
            if tf == target || target_pat == Some(tf) {
                return true;
            }
            if let Some(ti) = ast.template_info(tf)
                && ti.pattern.is_some_and(|p| ast.first(p) == target)
            {
                return true;
            }
            if tf != cf {
                cur = tf;
                continue;
            }
        }
        break;
    }
    false
}

fn at(ast: &Ast, sm: &SourceManager, e: ExprId) -> String {
    let loc = ast.exprs.get(e).loc();
    let lc = sm.line_col(loc).map_or_else(|| "-".to_owned(), |lc| format!("{}:{}", lc.line, lc.col));
    format!("{:?}@{}{}", ast.exprs.get(e).kind(), lc, if loc.is_macro() { "m" } else { "" })
}

fn analyze(ast: &Ast, sm: &SourceManager, label: &str, verbose: bool) -> String {
    let t0 = std::time::Instant::now();
    let orphans = ast.unreachable_exprs();
    let orphan_copies: Vec<ExprId> =
        orphans.iter().copied().filter(|&e| ast.copy_origin(e).is_some()).collect();
    let mut pat_friends = Vec::new();
    let mut inst_friends = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() != DeclKind::Friend {
            continue;
        }
        let Some(c) = n.ctx() else { continue };
        if ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX) {
            pat_friends.push(d);
        } else if ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some() {
            inst_friends.push(d);
        }
    }
    let mut pat_exprs = BTreeSet::new();
    let mut by_key: BTreeMap<(u32, u32), Vec<ExprId>> = BTreeMap::new();
    let mut by_loc: BTreeMap<u32, Vec<ExprId>> = BTreeMap::new();
    for &fd in &pat_friends {
        for r in ast.decl_reachable_exprs(fd) {
            if !r.is_copy && pat_exprs.insert(r.expr) {
                let n = ast.exprs.get(r.expr);
                by_key.entry((n.loc().to_raw(), n.kind() as u32)).or_default().push(r.expr);
                by_loc.entry(n.loc().to_raw()).or_default().push(r.expr);
            }
        }
    }
    // Pattern-side ambiguity of (kind, loc) and of loc alone (written kinds).
    let wrapper = |k: ExprKind| {
        matches!(
            k,
            ExprKind::ImplicitCastExpr
                | ExprKind::ConstantExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
        )
    };
    let pat_dup_kind_loc = by_key.values().filter(|v| v.len() > 1 && !wrapper(ast.exprs.get(v[0]).kind())).count();
    let pat_dup_loc = by_loc
        .values()
        .filter(|v| v.iter().filter(|&&e| !wrapper(ast.exprs.get(e).kind())).count() > 1)
        .count();
    let (mut copies, mut unaccounted, mut bad_origin, mut bad_dre, mut imprecise) =
        (0usize, Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut seen = BTreeSet::new();
    let mut synth = 0usize;
    for &fd in &inst_friends {
        for r in ast.decl_reachable_exprs(fd) {
            if !seen.insert(r.expr) {
                continue;
            }
            let Some(orig) = r.copy_origin else {
                if kiln_ast::expr::copy_proto::is_synth(r.expr.raw()) {
                    synth += 1;
                } else if !pat_exprs.contains(&r.expr) {
                    unaccounted.push(r.expr);
                }
                continue;
            };
            copies += 1;
            if !pat_exprs.contains(&orig) || ast.copy_origin(orig).is_some() {
                bad_origin.push((r.expr, orig));
                continue;
            }
            let n = ast.exprs.get(r.expr);
            let names = |k: ExprKind| matches!(k, ExprKind::DeclRefExpr | ExprKind::MemberExpr);
            if n.kind() == ExprKind::DeclRefExpr
                && ast.exprs.get(orig).kind() == ExprKind::DeclRefExpr
                && !same_or_instantiated_from(ast, ast.exprs.decl(r.expr), ast.exprs.decl(orig))
            {
                bad_dre.push((r.expr, orig));
            }
            // A pattern node of the same kind at the same location exists
            // (decl-compatible for names) but the origin is another node.
            if let Some(c) = by_key.get(&(n.loc().to_raw(), n.kind() as u32)) {
                let ok: Vec<ExprId> = c
                    .iter()
                    .copied()
                    .filter(|&p| {
                        !names(n.kind())
                            || same_or_instantiated_from(
                                ast,
                                ast.exprs.decl(r.expr),
                                ast.exprs.decl(p),
                            )
                    })
                    .collect();
                if !ok.is_empty() && !ok.contains(&orig) && !wrapper(n.kind()) {
                    imprecise.push((r.expr, orig));
                }
            }
        }
    }
    let mut out = format!(
        "{label}: synth={synth} exprs={} pat_friends={} inst_friends={} copies={} unaccounted={} orphan_copies={} unreachable={} bad_origin={} bad_dre={} imprecise={} pat_dup(kind,loc)={} pat_dup(loc)={} analyze_ms={}\n",
        ast.exprs.len(),
        pat_friends.len(),
        inst_friends.len(),
        copies,
        unaccounted.len(),
        orphan_copies.len(),
        orphans.len(),
        bad_origin.len(),
        bad_dre.len(),
        imprecise.len(),
        pat_dup_kind_loc,
        pat_dup_loc,
        t0.elapsed().as_millis()
    );
    if verbose {
        for &e in unaccounted.iter().take(25) {
            out += &format!("   unaccounted e{} {}\n", e.raw(), at(ast, sm, e));
        }
        for &e in orphan_copies.iter().take(25) {
            out += &format!(
                "   orphan e{} {} -> {}\n",
                e.raw(),
                at(ast, sm, e),
                at(ast, sm, ast.copy_origin(e).unwrap())
            );
        }
        for &(e, o) in bad_origin.iter().take(25) {
            out += &format!("   bad_origin e{} {} -> e{} {}\n", e.raw(), at(ast, sm, e), o.raw(), at(ast, sm, o));
        }
        for &(e, o) in bad_dre.iter().take(25) {
            out += &format!("   bad_dre e{} {} -> e{} {}\n", e.raw(), at(ast, sm, e), o.raw(), at(ast, sm, o));
        }
        for &(e, o) in imprecise.iter().take(25) {
            out += &format!("   imprecise e{} {} -> e{} {}\n", e.raw(), at(ast, sm, e), o.raw(), at(ast, sm, o));
        }
        if std::env::var_os("PROBE_DUMP").is_some() {
            let mut seen = BTreeSet::new();
            for &fd in &inst_friends {
                for r in ast.decl_reachable_exprs(fd) {
                    if seen.insert(r.expr) {
                        out += &format!(
                            "   node e{} {} -> {}\n",
                            r.expr.raw(),
                            at(ast, sm, r.expr),
                            r.copy_origin.map_or_else(|| "(shared)".to_owned(), |o| format!("e{} {}", o.raw(), at(ast, sm, o)))
                        );
                    }
                }
            }
        }
    }
    out
}

#[test]
fn probe() {
    let dir = std::env::var("PROBE_DIR")
        .unwrap_or_else(|_| "/Volumes/AgentWork/kiln-helper/.build/wp5216-design/cases".to_owned());
    let only = std::env::var("PROBE_ONLY").ok();
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".cpp"))
        .filter(|n| only.as_ref().is_none_or(|o| o.split(',').any(|x| n.starts_with(x))))
        .collect();
    files.sort();
    let cfgs: &[(&str, &str)] = if std::env::var_os("PROBE_ALLCFG").is_some() {
        &[("c++20", "19"), ("c++20", "22"), ("c++26", "19"), ("c++26", "22")]
    } else {
        &[("c++20", "19"), ("c++26", "22")]
    };
    for f in &files {
        for &(std_v, compat) in cfgs {
            let mut o = FrontEndOptions::default();
            o.working_directory = Some(Path::new(&dir).to_owned());
            let args: Vec<String> = [
                format!("-std={std_v}"),
                format!("-fclang-compat={compat}"),
                "-fsyntax-only".to_owned(),
                f.clone(),
            ]
            .to_vec();
            let label = format!("{f} {std_v}/{compat}");
            let _ = kiln_ast::expr::copy_proto::take_stats();
            kiln_ast::expr::copy_proto::reset();
            let t0 = std::time::Instant::now();
            let r = run_front_end("kiln++", &args, o, |fe| {
                let fe_ms = t0.elapsed().as_millis();
                (fe.diags.error_count(), format!("{}   front_end_ms={fe_ms}", analyze(fe.ast, fe.sm, &label, true)))
            });
            match r {
                Ok(rep) => {
                    let Some((errs, text)) = rep.value else {
                        println!("{label}: no parse (errors={})", rep.errors);
                        continue;
                    };
                    let st = kiln_ast::expr::copy_proto::take_stats();
                    println!("{text} errors={errs}");
                    if kiln_ast::expr::copy_proto::on() {
                        println!(
                            "   pass: passes={} skipped={} reached_new={} r1_root={} r2_unique={} r2_ambiguous={} r3_wrapper={} r4_parent={} rootless={} in_hole={} r1_foreign={} cleared={} pat_nodes={} pass_ms={:.2}",
                            st.passes, st.skipped, st.reached_new, st.r1_root, st.r2_unique, st.r2_ambiguous,
                            st.r3_wrapper, st.r4_parent, st.rootless, st.in_hole, st.r1_foreign, st.cleared, st.pat_nodes,
                            st.nanos as f64 / 1e6
                        );
                        for s in &st.samples {
                            println!("     {s}");
                        }
                    }
                }
                Err(e) => println!("{label}: front end failed: {e:?}"),
            }
        }
    }
}
