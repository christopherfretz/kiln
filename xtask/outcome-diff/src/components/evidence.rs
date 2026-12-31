//! Evidence independent of the verdict. Only pairs equal in core need
//! the extra parse with declaration extents.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use kiln_ast::attr::AttrKind;
use kiln_ast::builtin_literals::{PlaceMacro, TokenClass};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::RawId;
use kiln_ast::{AttrId, DeclId, ExprId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::outcome::{Comparison, RowVerdict};
use kiln_lex::{LexOptions, Lexer, Std};
use kiln_source::{FileId, Loc};

use crate::{AnonIds, Map, RowKind, Side, facts, ir};

#[derive(Default)]
pub(super) struct Evidence {
    // Indices in Comparison::rows, common to both parses.
    pub symbols: HashMap<String, usize>,
    pub texts: BTreeMap<usize, Vec<String>>,
    pub lines: BTreeSet<u32>,
    pub columns: BTreeSet<u32>,
    pub files: BTreeSet<String>,
    // Annotated field, by the line and literal that codegen emits.
    pub fields: BTreeMap<(u32, String), BTreeSet<(usize, String)>>,
}

fn spelling(fe: &FrontEnd<'_, '_>, loc: Loc) -> Option<String> {
    let sm = fe.sm;
    let (file, at) = sm.file_and_offset(sm.spelling_loc(loc))?;
    let end = u32::try_from(sm.text(file).len()).ok()?;
    let opts = LexOptions::new(Std::Cxx26);
    let mut lexer = Lexer::new_in_range(sm, fe.ast.symbols(), file, at..end, sm.loc(file, 0), opts);
    Some(kiln_lex::spelling(sm, &lexer.next(), &opts).to_string())
}

struct Text {
    file: FileId,
    at: u32,
    token: String,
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
        let texts = if side.table { out.sites(fe) } else { Vec::new() };
        let mut rows = HashMap::new();
        let symbol = |s: &str| match map {
            Map::Rename { from, to } => {
                format!("@{}", ir::renamed(s, &from[from.len() - 1], &to[to.len() - 1]))
            }
            _ => format!("@{s}"),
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
            let RowVerdict::EqualInCore(mask) = row.verdict else { continue };
            if mask.spelled_text && side.table {
                let values = out.texts.entry(i).or_default();
                for decl in ast.redecls_of(d) {
                    if let Ok(r) = ast.decl_file_range(decl, fe.sm) {
                        values.extend(
                            texts
                                .iter()
                                .filter(|t| t.file == r.file && (r.start..r.end).contains(&t.at))
                                .map(|t| t.token.clone()),
                        );
                    }
                }
            }
        }
        // A local class's members and lambda call operators have no
        // separate row. Follow the same owners as the touched check.
        let mut ids = AnonIds::new().with_clang_compat(fe.parse_options.clang_compat);
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            if ast
                .lists
                .iter::<AttrId>(ast.attrs.of_decl(d))
                .any(|a| ast.attrs.get(a).kind == AttrKind::ANNOTATE)
                && let Some(p) = fe.sm.presumed_line_col(n.loc())
            {
                out.lines.insert(p.line);
            }
            if n.kind() == DeclKind::Field
                && let Some(owner) = ast.semantic_parent(d)
                && let Some(&i) = rows.get(&ast.first(owner))
                && matches!(c.rows[i].verdict, RowVerdict::EqualInCore(m) if m.position)
            {
                out.field(fe, d, i);
            }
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

    fn sites(&mut self, fe: &FrontEnd<'_, '_>) -> Vec<Text> {
        let ast = fe.ast;
        let mut texts = Vec::new();
        for (_, site) in ast.contract_sites.iter() {
            self.lines.insert(site.line);
            self.columns.insert(site.column);
        }
        for index in 1..=u32::try_from(ast.exprs.len()).expect("expression index") {
            let e = ExprId::new(index);
            let n = ast.exprs.get(e);
            if let Some(v) = ast.exprs.source_loc_values(e) {
                self.lines.insert(v.line);
                self.columns.insert(v.column);
            }
            if n.kind() == ExprKind::StringLiteral {
                for loc in ast.string_token_locs(e) {
                    if let Some(t) = ast.builtin_literals.token(loc) {
                        match t.class() {
                            TokenClass::Text => {
                                if let Some((file, at)) =
                                    fe.sm.file_and_offset(fe.sm.expansion_loc(loc))
                                    && let Some(token) = spelling(fe, loc)
                                {
                                    texts.push(Text { file, at, token });
                                }
                            }
                            TokenClass::Place(_, _) => {
                                self.files.insert(
                                    String::from_utf8_lossy(
                                        ast.strings.bytes(ast.exprs.string_lit(e)),
                                    )
                                    .into_owned(),
                                );
                            }
                            TokenClass::Core => {}
                        }
                    }
                }
            } else if let Some(t) = ast.builtin_literals.token(n.loc())
                && matches!(t.class(), TokenClass::Place(PlaceMacro::Line, _))
                && let Some(line) = spelling(fe, n.loc()).and_then(|s| s.parse::<u32>().ok())
            {
                self.lines.insert(line);
            }
        }
        texts
    }

    fn field(&mut self, fe: &FrontEnd<'_, '_>, d: DeclId, row: usize) {
        let ast = fe.ast;
        let n = ast.decls.get(d);
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            let attr = ast.attrs.get(a);
            if attr.kind != AttrKind::ANNOTATE {
                continue;
            }
            let Some(e) = ExprId::from_raw(attr.a) else { continue };
            if ast.exprs.get(e).kind() == ExprKind::StringLiteral
                && let Some(p) = fe.sm.presumed_line_col(n.loc())
                && let Some(name) = n.name().as_ident()
            {
                let bytes = ast.strings.bytes(ast.exprs.string_lit(e));
                let key = (p.line, String::from_utf8_lossy(bytes).into_owned());
                self.fields
                    .entry(key)
                    .or_default()
                    .insert((row, ast.symbols().as_str(name).to_string()));
            }
        }
    }
}
