//! Evidence independent of the verdict. Only pairs equal in core need
//! the extra parse with declaration extents.
use std::collections::{BTreeSet, HashMap};

use kiln_ast::ExprId;
use kiln_ast::builtin_literals::TokenClass;
use kiln_ast::expr::ExprKind;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::outcome::Comparison;
use kiln_lex::{LexOptions, Lexer, Std};
use kiln_source::Loc;

use crate::{AnonIds, Map, RowKind, Side, facts, ir};

#[derive(Default)]
pub(super) struct Evidence {
    // Indices in Comparison::rows, common to both parses.
    pub symbols: HashMap<String, usize>,
    pub texts: Vec<String>,
}

fn spelling(fe: &FrontEnd<'_, '_>, loc: Loc) -> Option<String> {
    let sm = fe.sm;
    let (file, at) = sm.file_and_offset(sm.spelling_loc(loc))?;
    let end = u32::try_from(sm.text(file).len()).ok()?;
    let opts = LexOptions::new(Std::Cxx26);
    let mut lexer = Lexer::new_in_range(sm, fe.ast.symbols(), file, at..end, sm.loc(file, 0), opts);
    Some(kiln_lex::spelling(sm, &lexer.next(), &opts).to_string())
}

impl Evidence {
    pub fn read(
        fe: &FrontEnd<'_, '_>,
        c: &Comparison,
        side: &Side,
        map: &Map,
    ) -> Result<Self, String> {
        let ast = fe.ast;
        let mut out = Self::default();
        if side.table {
            out.sites(fe);
        }
        let mut rows = HashMap::new();
        let symbol = |s: &str| match map {
            Map::Rename { from, to } => ir::renamed(s, &from[from.len() - 1], &to[to.len() - 1]),
            _ => s.to_owned(),
        };
        for (i, row) in c.rows.iter().enumerate().filter(|(_, r)| r.live) {
            let d = row
                .key
                .and_then(|key| side.outcome.rows.get(&key))
                .ok_or_else(|| format!("cannot recover live row {:?}", row.key))?
                .decl;
            rows.insert(ast.first(d), i);
            if let Some(f) = side.facts.get(&d) {
                for s in &f.symbols {
                    out.symbols.insert(symbol(s), i);
                }
            }
        }
        // A local class's members and lambda call operators have no
        // separate row. Follow the same owners as the touched check.
        let mut ids = AnonIds::new().with_clang_compat(fe.parse_options.clang_compat);
        for d in ast.decls.ids() {
            if rows.contains_key(&ast.first(d))
                || ast.is_block_scope_extern(d)
                || !(ast.decls.function(d).is_some_and(|f| f.body.is_some())
                    || ast.decls.var(d).is_some() && ast.is_static_local(d))
            {
                continue;
            }
            let mut cur = d;
            while let Some(parent) = ast.closure_owner(cur).or_else(|| ast.semantic_parent(cur)) {
                cur = ast.first(parent);
                if let Some(&i) = rows.get(&cur) {
                    if matches!(
                        c.rows[i].kind,
                        RowKind::Function | RowKind::Variable | RowKind::MemberInit
                    ) {
                        for s in facts(ast, &mut ids, RowKind::Function, d).symbols {
                            out.symbols.entry(symbol(&s)).or_insert(i);
                        }
                    }
                    break;
                }
            }
        }
        Ok(out)
    }

    fn sites(&mut self, fe: &FrontEnd<'_, '_>) {
        let ast = fe.ast;
        // The writer of a token and the row using it may be different
        // entities. Count the written token once even after instantiation.
        let mut seen = BTreeSet::new();
        for index in 1..=u32::try_from(ast.exprs.len()).expect("expression index") {
            let e = ExprId::new(index);
            let n = ast.exprs.get(e);
            if n.kind() == ExprKind::StringLiteral {
                for loc in ast.string_token_locs(e) {
                    if let Some(t) = ast.builtin_literals.token(loc)
                        && matches!(t.class(), TokenClass::Text)
                        && seen.insert(loc)
                        && let Some(token) = spelling(fe, loc)
                    {
                        self.texts.push(token);
                    }
                }
            }
        }
    }
}
