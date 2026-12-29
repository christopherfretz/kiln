//! The AST dump (spec/ast-dump.md): clang 19's `-ast-dump` text format,
//! deterministic and address-free, the engine behind `kiln -fdump-ast`.
//!
//! ```text
//! TranslationUnitDecl
//! |-VarDecl used x 'int' cinit
//! | `-IntegerLiteral 'int' 1
//! `-FunctionDecl f 'int ()'
//! ```
//!
//! [`dump`] writes to any [`io::Write`]; [`dump_to_string`] is the
//! in-memory form the driver calls. The traversal is iterative (no
//! recursion on the tree), so adversarially deep ASTs cannot exhaust the
//! stack, and every line is built in one reused buffer.
//!
//! The [`TypeNames`](crate::types::TypeNames) and
//! [`PrintEnv`](crate::consts::PrintEnv) implementations of [`Ast`] (and
//! of [`AstNames`], which adds a source manager) live here too: they are
//! how the dump, diagnostics and the constant printer name declarations,
//! expressions and values.

pub(crate) mod attrs;
mod names;
mod pretty;
mod reached;

use std::fmt::Write as _;
use std::io;

use kiln_source::{FileId, Loc, SourceManager};

pub use names::AstNames;
pub(crate) use names::{write_param_position, write_replaced_param_position};
pub use pretty::pretty_function;
pub use reached::{Late, constant_reaches_late, reaches_late};

use crate::Ast;
use crate::attr::AttrKind;
use crate::consts::PrintOptions as ValueOptions;
use crate::decl::{
    Access, ConstexprKind, CtorInitKind, DeclFlags, DeclKind, Defaulted, DefinitionBits, EnumData,
    FieldData, FnStorage, FriendKind, FriendTarget, InitStyle, LinkageLang, NamespaceData,
    ParamData, TagKind, TlsKind, VarEvalState, VarStorage,
};
use crate::expr::{
    ExprDeps, ExprFlags, ExprKind, GenericControl, NonOdrUse, ObjectKind, StringKind, ValueCategory,
};
use crate::ids::{AttrId, DeclId, ExprId, ListId, QualType, RawId, StmtId, StringLitId, TypeId};
use crate::lexical_lists::LexicalList;
use crate::stmt::{IfKind, StmtKind};
use crate::templates::{Requirement, SpecKind};
use crate::types::{
    ArgView, ExcSpec, PrintOptions, TemplateArg, TypeKind, write_declarator, write_nns, write_type,
};

/// Selects the declarations [`dump`] prints as separate trees (clang's
/// `-ast-dump-filter`, spec/ast-dump.md §1). A declaration matches when
/// every given criterion holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// A substring of the qualified name
    /// ([`AstNames::write_qualified_name`]).
    pub name: Option<String>,
    /// The declaration kind.
    pub kind: Option<DeclKind>,
}

/// What [`dump`] prints (spec/ast-dump.md §1). The default is the
/// `-fdump-ast` default: the main file's explicit top-level declarations,
/// without ids or locations.
#[derive(Clone, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches, as clang's flags")]
pub struct DumpOptions<'a> {
    /// Print node ids (`#d12`, `#e5`, `#s3`, `#a2`) after class names and
    /// referenced declarations, and `prev=#dN` on redeclarations.
    pub ids: bool,
    /// Print locations (`@L:C` in the main file, `@file:L:C` elsewhere,
    /// `@<expansion>[<spelling>]` for macro locations); needs `sources`.
    pub locs: bool,
    /// Always print the type pair, its second half being the canonical
    /// type (instead of the top-level desugared type when it differs).
    pub canonical_types: bool,
    /// Include implicit declarations.
    pub implicit: bool,
    /// Include top-level declarations of files other than `main_file`.
    pub all_files: bool,
    /// After the dump, print the lexical lists that differ from the lists the
    /// tree is printed from (spec/ast.md §6.1).
    pub lexical: bool,
    /// Print only the matching declarations, each as its own tree.
    pub filter: Option<Filter>,
    /// The source manager the AST's locations refer to. Without it no
    /// location prints and no declaration is filtered by file.
    pub sources: Option<&'a SourceManager>,
    /// The main file: without `all_files`, top-level declarations located
    /// in other files are skipped.
    pub main_file: Option<FileId>,
    /// clang 22's type printing (`-fclang-compat=22`, spec/ast-dump.md
    /// §2): a tag type as written is not sugar, so `'S'` prints without
    /// the scoped `:'q::S'` that clang 19's `ElaboratedType` gave.
    pub written_tags: bool,
}

impl std::fmt::Debug for DumpOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DumpOptions")
            .field("ids", &self.ids)
            .field("locs", &self.locs)
            .field("canonical_types", &self.canonical_types)
            .field("implicit", &self.implicit)
            .field("all_files", &self.all_files)
            .field("lexical", &self.lexical)
            .field("filter", &self.filter)
            .field("sources", &self.sources.is_some())
            .field("main_file", &self.main_file)
            .field("written_tags", &self.written_tags)
            .finish()
    }
}

/// Writes the dump of `ast` to `out`.
///
/// # Errors
/// Only the writer's errors.
pub fn dump<W: io::Write>(ast: &Ast, opts: &DumpOptions<'_>, out: W) -> io::Result<()> {
    let mut d = Dumper::new(ast, opts, out);
    match &opts.filter {
        Some(f) => d.dump_filtered(f)?,
        None => d.dump_tree(Node::Decl(ast.tu))?,
    }
    if opts.lexical { d.dump_lexical_lists() } else { Ok(()) }
}

/// The dump of `ast` as a string (what `kiln -fdump-ast` prints).
pub fn dump_to_string(ast: &Ast, opts: &DumpOptions<'_>) -> String {
    let mut out = Vec::new();
    // Writing to a Vec cannot fail.
    let _ = dump(ast, opts, &mut out);
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Visit the expression nodes under a semantic declaration, including
/// instantiated bodies and substituted expressions. Unlike
/// [`for_each_written_expr`], this starts at a specific declaration and
/// does not discard implicit declarations. Shared nodes are visited once.
pub fn for_each_decl_expr(ast: &Ast, root: DeclId, mut visit: impl FnMut(ExprId)) {
    use kiln_source::fx::FxHashSet;
    let opts = DumpOptions { all_files: true, implicit: true, ..DumpOptions::default() };
    let tree = Dumper::new(ast, &opts, io::sink());
    let mut todo = vec![Node::Decl(root)];
    let mut decls = FxHashSet::default();
    let mut exprs = FxHashSet::default();
    let mut stmts = FxHashSet::default();
    let mut kids = Vec::new();
    while let Some(node) = todo.pop() {
        match node {
            Node::Decl(d) if !decls.insert(d) => continue,
            Node::Stmt(s) if !stmts.insert(s) => continue,
            Node::Expr(e) if !exprs.insert(e) => continue,
            Node::Expr(e) => visit(e),
            _ => {}
        }
        kids.clear();
        tree.children(node, &mut kids);
        todo.extend(kids.iter().rev().map(|&(child, _)| child));
    }
}

/// Calls `f(e, parent)` on every expression `e` of the tree [`dump`]
/// prints for `opts` (its filter ignored), in dump order, with the
/// expression it is a child of (`None` under a declaration or a
/// statement). The trees of template instantiations are left out: an
/// implicit instantiation, an explicit instantiation (whose members are
/// instantiations) and an instantiated member of a class template
/// specialization (an out-of-line member definition's) are not entered,
/// nor is a defaulted function (its body is synthesized), nor are an
/// expanded expansion statement's elements (its pattern is), nor are the
/// field initializer
/// and the default argument a `CXXDefaultInitExpr` or a
/// `CXXDefaultArgExpr` stands for (they are walked at their declaration,
/// or are an instantiation's), nor are defaults inherited by explicit
/// specializations of function templates or members of instantiated classes.
/// What is left is the code as written,
/// with the implicit expressions sema built for it (spec/ast.md
/// §18.11.1's join test, WP-2326), except the kept braces of a pattern
/// ([`crate::ExprArena::is_braced_element`]), which are not an expression.
pub fn for_each_written_expr(
    ast: &Ast,
    opts: &DumpOptions<'_>,
    mut f: impl FnMut(ExprId, Option<ExprId>),
) {
    let d = Dumper::new(ast, opts, io::sink()).written_only();
    let mut todo = vec![(Node::Decl(ast.tu), None)];
    let mut seen = std::collections::HashSet::new();
    let mut kids = Vec::new();
    while let Some((n, parent)) = todo.pop() {
        match n {
            Node::Decl(x) => {
                let inst = match (ast.spec_info(x), ast.member_spec_info(x)) {
                    (Some((_, i)), _) => i.kind != SpecKind::ExplicitSpecialization,
                    (None, Some((_, i))) => i.kind != SpecKind::ExplicitSpecialization,
                    (None, None) => ast.templates.instantiated_from_map(x).is_some(),
                };
                // A defaulted function's body is synthesized.
                let inst = inst
                    || ast.decls.function(x).is_some_and(|f| f.spec.defaulted() != Defaulted::No);
                if !seen.insert(x) || inst {
                    continue;
                }
            }
            Node::Expr(e) if ast.exprs.is_braced_element(e) => {
                todo.push((Node::Expr(ast.exprs.operand(e)), parent));
                continue;
            }
            Node::Expr(e) => {
                f(e, parent);
                if matches!(
                    ast.exprs.get(e).kind(),
                    ExprKind::CXXDefaultInitExpr | ExprKind::CXXDefaultArgExpr
                ) {
                    continue;
                }
            }
            // An expanded expansion statement's elements are its
            // instantiations: its pattern is the code as written.
            Node::Stmt(s)
                if ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt
                    && ast.stmts.expansion_expanded(s) =>
            {
                let x = *ast.stmts.expansion_data(s);
                let mut parts: Vec<Node> = x.init.map(Node::Stmt).into_iter().collect();
                parts.push(Node::Decl(x.decl));
                parts.extend(ast.lists.iter::<ExprId>(x.exprs).map(Node::Expr));
                parts.extend(x.range_init.map(Node::Expr));
                parts.push(Node::Stmt(x.body));
                todo.extend(parts.into_iter().rev().map(|k| (k, None)));
                continue;
            }
            _ => {}
        }
        kids.clear();
        d.children(n, &mut kids);
        let up = match n {
            Node::Expr(e) => Some(e),
            _ => None,
        };
        todo.extend(kids.iter().rev().map(|&(k, _)| (k, up)));
    }
}

/// Every expression node of the written bodies and initializers of
/// `ast`, each once, in the dump's order (spec/ast.md §21.4): what
/// `-fdump-ast=all-files` prints, minus implicit declarations and the
/// specializations a template's instantiation or an explicit
/// instantiation made (a template's pattern and an explicit
/// specialization are written). An explicit function-template
/// specialization's inherited defaults are visited only in the pattern.
/// The kept braces of a pattern ([`crate::ExprArena::is_braced_element`])
/// are not an expression of it. The walk uses the dump's child order under
/// each declaration.
pub fn written_exprs(ast: &Ast) -> Vec<ExprId> {
    let opts = DumpOptions { all_files: true, ..DumpOptions::default() };
    let d = Dumper::new(ast, &opts, io::sink()).written_only();
    let mut out = Vec::new();
    let mut seen_exprs = kiln_source::fx::FxHashSet::default();
    let mut seen_decls = kiln_source::fx::FxHashSet::default();
    let mut stack = vec![Node::Decl(ast.tu)];
    let mut kids = Vec::new();
    while let Some(node) = stack.pop() {
        match node {
            Node::Decl(x) => {
                let made = ast
                    .spec_info(x)
                    .is_some_and(|(_, i)| !matches!(i.kind, SpecKind::ExplicitSpecialization));
                let implicit = x != ast.tu && ast.decls.get(x).has(DeclFlags::IMPLICIT);
                if made || implicit || !seen_decls.insert(x) {
                    continue;
                }
            }
            Node::SpecRef(_) => continue,
            Node::Expr(e) => {
                if !seen_exprs.insert(e) {
                    continue;
                }
                if !ast.exprs.is_braced_element(e) {
                    out.push(e);
                }
            }
            // An expanded expansion statement's elements are its
            // instantiations: walk its written pattern (mirroring
            // `for_each_written_expr` and `written_stmts`).
            Node::Stmt(s)
                if ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt
                    && ast.stmts.expansion_expanded(s) =>
            {
                let x = *ast.stmts.expansion_data(s);
                let mut parts: Vec<Node> = x.init.map(Node::Stmt).into_iter().collect();
                parts.push(Node::Decl(x.decl));
                parts.extend(ast.lists.iter::<ExprId>(x.exprs).map(Node::Expr));
                parts.extend(x.range_init.map(Node::Expr));
                parts.push(Node::Stmt(x.body));
                stack.extend(parts.into_iter().rev());
                continue;
            }
            _ => {}
        }
        kids.clear();
        d.children(node, &mut kids);
        stack.extend(kids.iter().rev().map(|&(k, _)| k));
    }
    out
}

/// Every statement node of the written bodies of `ast`, each once, in the
/// dump's order (spec/ast.md §26, WP-3702): mirrors [`written_exprs`], walking
/// written declarations (skipping implicit declarations, non-explicit
/// specializations and inherited specialization defaults) and walking
/// only the pattern parts of expanded `CXXExpansionStmt`s (not their
/// desugared `prelude` / `expansions`).
pub fn written_stmts(ast: &Ast) -> Vec<StmtId> {
    let opts = DumpOptions { all_files: true, ..DumpOptions::default() };
    let mut d = Dumper::new(ast, &opts, io::sink()).written_only();
    d.keep_expr_stmts = true;
    let mut out = Vec::new();
    let mut seen_stmts = kiln_source::fx::FxHashSet::default();
    let mut seen_decls = kiln_source::fx::FxHashSet::default();
    let mut stack = vec![Node::Decl(ast.tu)];
    let mut kids = Vec::new();
    while let Some(node) = stack.pop() {
        match node {
            Node::Decl(x) => {
                let made = ast
                    .spec_info(x)
                    .is_some_and(|(_, i)| !matches!(i.kind, SpecKind::ExplicitSpecialization));
                let implicit = x != ast.tu && ast.decls.get(x).has(DeclFlags::IMPLICIT);
                if made || implicit || !seen_decls.insert(x) {
                    continue;
                }
            }
            Node::SpecRef(_) => continue,
            Node::Stmt(s) => {
                if !seen_stmts.insert(s) {
                    continue;
                }
                out.push(s);
                if ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt
                    && ast.stmts.expansion_expanded(s)
                {
                    let x = *ast.stmts.expansion_data(s);
                    let mut parts: Vec<Node> = x.init.map(Node::Stmt).into_iter().collect();
                    parts.push(Node::Decl(x.decl));
                    parts.extend(ast.lists.iter::<ExprId>(x.exprs).map(Node::Expr));
                    parts.extend(x.range_init.map(Node::Expr));
                    parts.push(Node::Stmt(x.body));
                    stack.extend(parts.into_iter().rev());
                    continue;
                }
            }
            _ => {}
        }
        kids.clear();
        d.children(node, &mut kids);
        stack.extend(kids.iter().rev().map(|&(k, _)| k));
    }
    out
}

/// A printed node.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Node {
    Decl(DeclId),
    Expr(ExprId),
    Stmt(StmtId),
    Attr(AttrId),
    /// An annotation (P3394 `[[=e]]`; spec/annotations.md §6):
    /// `CXX26AnnotationAttr <loc> 'T' value=...`, or `dependent` with the
    /// operand as a child.
    Annot(crate::annot::AnnId),
    /// The condition variable of an `if`/`switch`/`while`/`for`: a
    /// `DeclStmt` line with the declaration as its child (as clang).
    CondVar(DeclId),
    /// A base-specifier of a class definition (`public 'B'`).
    Base(DeclId, u32),
    /// The `i`th ctor-initializer of a constructor
    /// (`CXXCtorInitializer Field 'm' 'int'`).
    CtorInit(DeclId, u32),
    /// The methods a virtual function overrides
    /// (`Overrides: [ B::f 'int ()' ]`).
    Overrides(DeclId),
    /// A fixed line: the attributes kiln keeps as bits (`OverrideAttr`,
    /// `FinalAttr final`).
    Fixed(&'static str),
    /// A template argument (`TemplateArgument type 'int'`): a default
    /// argument or an argument of a concept-id / template-id.
    Arg(TemplateArg),
    /// The default template argument template parameter `p` inherits
    /// from an earlier declaration ([temp.param]/12): the owner's
    /// argument, with an `inherited from` child (clang's
    /// `dumpTemplateArgumentLoc` with `getInheritedFrom`).
    InheritedArg(DeclId),
    /// `inherited from <decl-ref>`: the parameter that owns an inherited
    /// default argument.
    InheritedFrom(DeclId),
    /// Requirement `i` of `RequiresExpr` `e` (`SimpleRequirement`, ...).
    Req(ExprId, u32),
    /// Association `i` of `GenericSelectionExpr` `e` (`case 'int'
    /// selected`, `default`; clang's `GenericSelectionExpr::Association`
    /// lines), with its expression as the child.
    GenericAssoc(ExprId, u32),
    /// An explicit specialization or instantiation listed under its
    /// template (`ClassTemplateSpecialization 'X'`); its tree prints at
    /// its lexical position.
    SpecRef(DeclId),
}

/// A pending line.
#[derive(Clone, Copy)]
struct Item {
    node: Node,
    label: Option<&'static str>,
    last: bool,
    depth: u32,
}

/// A pending node of the filter search.
#[derive(Clone, Copy)]
enum Search {
    Decl(DeclId),
    /// A template parameter of the template whose pattern (or partial
    /// specialization) is the second id: clang's parameter context.
    Parm(DeclId, DeclId),
    Stmt(StmtId),
}

struct Dumper<'a, W> {
    ast: &'a Ast,
    names: AstNames<'a>,
    opts: &'a DumpOptions<'a>,
    out: W,
    /// The line being built.
    line: String,
    /// The ancestors' continuation glyphs (`| ` / `  `).
    prefix: String,
    stack: Vec<Item>,
    kids: Vec<(Node, Option<&'static str>)>,
    /// The declaration of each line on the path from the root to the
    /// current line (`None` for other nodes), indexed by depth: a
    /// declaration that is its own ancestor is printed as a leaf (a
    /// malformed AST must not make the dump unbounded).
    path: Vec<Option<DeclId>>,
    /// The default argument and default member initializer uses
    /// (`CXXDefaultArgExpr` / `CXXDefaultInitExpr`) on the path to the
    /// current line, with their depths, outermost first: an immediate
    /// invocation under one shows its value at the outermost
    /// ([`Ast::default_use_immediate_value`], CWG 2631).
    uses: Vec<(usize, ExprId)>,
    /// Keep `StmtKind::ExprStmt` as `Node::Stmt` instead of eliding it to its
    /// expression (used only by [`written_stmts`]).
    keep_expr_stmts: bool,
    /// The source-only walks omit defaults inherited by specializations.
    written_only: bool,
}

/// The deepest line printed; deeper children are cut (a backstop against
/// an unbounded tree; real ASTs stay far below it).
const MAX_DUMP_DEPTH: usize = 4096;

impl<'a, W: io::Write> Dumper<'a, W> {
    fn new(ast: &'a Ast, opts: &'a DumpOptions<'a>, out: W) -> Self {
        Dumper {
            ast,
            names: AstNames {
                ast,
                sources: opts.sources,
                expr_types: PrintOptions::SUGARED,
                closure_as_lambda: false,
                scoped_nns: false,
                scoped_spec_args: false,
                debug_info: false,
                path_prefix_map: &[],
                local_scopes: false,
                key: false,
                subst_key_args: false,
                subst_names: None,
                subst_name_frame: None,
                positional_template_parms: false,
                param_positions: false,
                spans: None,
                plain_ast: false,
                exact_floats: false,
                basename_locations: false,
                pos_observer: None,
                unnamed_locs: None,
                dedup_nns_template_kw: opts.written_tags,
                shared_part: None,
                length_limit: usize::MAX,
            },
            opts,
            out,
            line: String::with_capacity(128),
            prefix: String::with_capacity(64),
            stack: Vec::new(),
            kids: Vec::new(),
            path: Vec::new(),
            uses: Vec::new(),
            keep_expr_stmts: false,
            written_only: false,
        }
    }

    fn written_only(mut self) -> Self {
        self.written_only = true;
        self
    }

    // -------------------------------------------------------------------
    // selection
    // -------------------------------------------------------------------

    /// True if member `d` of `ctx` is printed / searched.
    fn shown(&self, ctx: DeclId, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        if !self.opts.implicit && n.has(DeclFlags::IMPLICIT) {
            return false;
        }
        if ctx == self.ast.tu
            && !self.opts.all_files
            && let (Some(sm), Some(main)) = (self.opts.sources, self.opts.main_file)
            && n.loc().is_valid()
        {
            #[expect(clippy::disallowed_methods, reason = "position: ast dump output")]
            return sm.line_col(n.loc()).is_none_or(|lc| lc.file == main);
        }
        true
    }

    /// The `lexical` section: one line per list of [`Ast::lexical_members`],
    /// [`Ast::stmt_lexical_decls`] and [`Ast::stmt_declared_classes`] that holds
    /// a placed class or lost one to another list, complete. Then how many
    /// declarations of the unit are in no list, by reason.
    fn dump_lexical_lists(&mut self) -> io::Result<()> {
        writeln!(self.out, "LexicalLists:")?;
        let ast = self.ast;
        for list in ast.changed_lexical_lists() {
            let (scope, head) = match list {
                LexicalList::Members(c) => (Some(c), "members of".to_owned()),
                LexicalList::DeclStmt(s) | LexicalList::Stmt(s) => {
                    let id = if self.opts.ids { format!("#s{}", s.index()) } else { String::new() };
                    let tags = ast.lexical_list(list).into_iter();
                    let f = tags
                        .filter(|&d| ast.is_lexically_placed_tag(d))
                        .find_map(|d| ast.decls.lexical_ctx(d));
                    (f, format!("{:?}{id} in", ast.stmts.get(s).kind()))
                }
            };
            let Some(scope) = scope else { continue };
            if !self.in_main_file(scope) {
                continue;
            }
            let entries: Vec<String> = ast
                .lexical_list(list)
                .into_iter()
                .filter(|&d| self.shown(scope, d) && !ast.decls.get(d).misc().expl_inst_directive())
                .map(|d| self.lexical_entry(d))
                .collect();
            let scope = self.lexical_entry(scope);
            writeln!(self.out, "  {head} {scope}: {}", entries.join(", "))?;
        }
        for (why, n) in ast.check_lexical_lists().1 {
            let gap = if why.is_gap() { " (gap)" } else { "" };
            writeln!(self.out, "  in no list, {why:?}{gap}: {n}")?;
        }
        if let Some(check) = ast.lexical_text_check() {
            writeln!(self.out, "  compared with the text: {}", check.compared)?;
            for (why, n) in &check.skips {
                writeln!(self.out, "  not compared with the text, {why:?}: {n}")?;
            }
        }
        Ok(())
    }

    /// The name of `d` in the `lexical` section, and its id with `ids`.
    fn lexical_entry(&self, d: DeclId) -> String {
        let mut name = String::new();
        if d == self.ast.tu {
            name.push_str("the translation unit");
        } else if self.names.is_unnamed(d) {
            let _ = write!(name, "({:?})", self.ast.decls.get(d).kind());
        } else {
            self.names.write_filter_name(d, None, &mut name);
        }
        if self.opts.ids {
            let _ = write!(name, "#d{}", d.index());
        }
        name
    }

    /// Whether `d` is written in the main file, or no file is left out.
    fn in_main_file(&self, d: DeclId) -> bool {
        let loc = self.ast.decls.get(d).loc();
        let (Some(sm), Some(main)) = (self.opts.sources, self.opts.main_file) else { return true };
        if self.opts.all_files || !loc.is_valid() {
            return true;
        }
        #[expect(clippy::disallowed_methods, reason = "position: ast dump output")]
        sm.line_col(loc).is_none_or(|lc| lc.file == main)
    }

    fn dump_filtered(&mut self, f: &Filter) -> io::Result<()> {
        let mut todo = vec![Search::Decl(self.ast.tu)];
        let mut qual = String::new();
        while let Some(s) = todo.pop() {
            let mark = todo.len();
            let (s, owner) = match s {
                Search::Parm(d, o) => (Search::Decl(d), Some(o)),
                s => (s, None),
            };
            match s {
                Search::Decl(d) => {
                    let n = self.ast.decls.get(d);
                    if n.misc().expl_inst_directive() {
                        continue;
                    }
                    let kind = n.kind();
                    let explicit_inst = self.ast.spec_info(d).is_some_and(|(_, i)| {
                        matches!(
                            i.kind,
                            SpecKind::ExplicitInstantiationDefinition
                                | SpecKind::ExplicitInstantiationDeclaration
                        )
                    });
                    // clang does not add an explicitly instantiated
                    // function to its context: it is not searched.
                    if explicit_inst && kind.is_function() {
                        continue;
                    }
                    if d != self.ast.tu {
                        let kind_ok = f.kind.is_none_or(|k| k == kind);
                        let mut name_ok = true;
                        if let Some(sub) = &f.name {
                            qual.clear();
                            if !self.names.is_unnamed(d) {
                                self.names.write_filter_name(d, owner, &mut qual);
                            }
                            name_ok = !qual.is_empty() && qual.contains(sub.as_str());
                        }
                        if kind_ok && name_ok {
                            if f.name.is_none() {
                                qual.clear();
                                self.names.write_filter_name(d, owner, &mut qual);
                            }
                            writeln!(self.out, "Dumping {qual}:")?;
                            self.dump_tree(Node::Decl(d))?;
                            writeln!(self.out)?;
                            continue;
                        }
                    }
                    if kind.is_function() {
                        if let Some(fd) = self.ast.decls.function(d) {
                            for p in self.ast.lists.iter::<DeclId>(fd.params) {
                                todo.push(Search::Decl(p));
                            }
                            if let Some(b) = fd.body {
                                todo.push(Search::Stmt(b));
                            }
                        }
                    } else if crate::templates::is_template_kind(kind) {
                        // clang's filter is a `RecursiveASTVisitor` that
                        // does not visit template instantiations: a
                        // template's parameters and pattern are searched,
                        // its specializations are not (an explicit one is
                        // searched where it is declared).
                        if let Some(info) = self.ast.template_info(d) {
                            let list = self.ast.templates.param_list(info.params);
                            let owner = info.pattern.unwrap_or(d);
                            for p in self.ast.lists.iter::<DeclId>(list.params) {
                                if self.shown(d, p) {
                                    todo.push(Search::Parm(p, owner));
                                }
                            }
                            if let Some(p) = info.pattern {
                                todo.push(Search::Decl(p));
                            }
                        }
                    } else if explicit_inst {
                        // The members of an explicit instantiation are
                        // instantiations: not searched.
                    } else if self.ast.decls.member_list(d).is_some() {
                        if let Some((_, pi)) = self.ast.partial_spec_info(d) {
                            let list = self.ast.templates.param_list(pi.params);
                            for p in self.ast.lists.iter::<DeclId>(list.params) {
                                if self.shown(d, p) {
                                    todo.push(Search::Parm(p, d));
                                }
                            }
                        }
                        for m in self.ast.members(d) {
                            if self.shown(d, m) {
                                todo.push(Search::Decl(m));
                            }
                        }
                    }
                }
                Search::Stmt(s) => self.search_stmt(s, &mut todo),
                Search::Parm(..) => {}
            }
            todo[mark..].reverse();
        }
        Ok(())
    }

    /// Pushes the declarations and statements nested in statement `s`.
    fn search_stmt(&self, s: StmtId, todo: &mut Vec<Search>) {
        let stmts = &self.ast.stmts;
        let lists = &self.ast.lists;
        let push = |s: Option<StmtId>, todo: &mut Vec<Search>| {
            if let Some(s) = s {
                todo.push(Search::Stmt(s));
            }
        };
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                    push(Some(c), todo);
                }
            }
            StmtKind::DeclStmt => {
                for d in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    if self.opts.implicit || !names::is_implicit(self.ast, d) {
                        todo.push(Search::Decl(d));
                    }
                }
            }
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                push(i.init, todo);
                if let Some(v) = i.cond_var {
                    todo.push(Search::Decl(v));
                }
                push(i.then, todo);
                push(i.els, todo);
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                push(w.init, todo);
                if let Some(v) = w.cond_var {
                    todo.push(Search::Decl(v));
                }
                push(Some(w.body), todo);
            }
            StmtKind::CaseStmt => push(Some(stmts.case_data(s).sub), todo),
            StmtKind::DefaultStmt => push(Some(stmts.default_sub(s)), todo),
            StmtKind::LabelStmt | StmtKind::AttributedStmt => push(Some(stmts.sub_stmt(s)), todo),
            StmtKind::WhileStmt | StmtKind::ForStmt => {
                let l = *stmts.loop_data(s);
                push(l.init, todo);
                if let Some(v) = l.cond_var {
                    todo.push(Search::Decl(v));
                }
                push(l.body, todo);
            }
            StmtKind::DoStmt => push(stmts.loop_data(s).body, todo),
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                push(r.init, todo);
                for v in [Some(r.range), r.begin, r.end, Some(r.loop_var)].into_iter().flatten() {
                    todo.push(Search::Decl(v));
                }
                push(Some(r.body), todo);
            }
            StmtKind::CXXExpansionStmt => {
                let x = *stmts.expansion_data(s);
                push(x.init, todo);
                if stmts.expansion_expanded(s) {
                    for c in
                        lists.iter::<StmtId>(x.prelude).chain(lists.iter::<StmtId>(x.expansions))
                    {
                        push(Some(c), todo);
                    }
                } else {
                    todo.push(Search::Decl(x.decl));
                    push(Some(x.body), todo);
                }
            }
            StmtKind::CXXTryStmt => {
                push(Some(stmts.try_block(s)), todo);
                for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                    push(Some(h), todo);
                }
            }
            StmtKind::CXXCatchStmt => {
                if let Some(v) = stmts.catch_var(s) {
                    todo.push(Search::Decl(v));
                }
                push(Some(stmts.catch_block(s)), todo);
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------------
    // the tree
    // -------------------------------------------------------------------

    fn dump_tree(&mut self, root: Node) -> io::Result<()> {
        self.prefix.clear();
        self.stack.clear();
        self.path.clear();
        self.uses.clear();
        self.stack.push(Item { node: root, label: None, last: true, depth: 0 });
        while let Some(it) = self.stack.pop() {
            let depth = it.depth as usize;
            self.path.truncate(depth);
            while self.uses.last().is_some_and(|&(d, _)| d >= depth) {
                self.uses.pop();
            }
            let decl = match it.node {
                Node::Decl(d) => Some(d),
                _ => None,
            };
            let cycle = decl.is_some() && self.path.contains(&decl);
            self.path.push(decl);
            self.line.clear();
            if depth > 0 {
                self.prefix.truncate(2 * (depth - 1));
                self.line.push_str(&self.prefix);
                self.line.push_str(if it.last { "`-" } else { "|-" });
            }
            if let Some(l) = it.label {
                self.line.push_str(l);
                self.line.push_str(": ");
            }
            match it.node {
                Node::Decl(d) => self.decl_line(d),
                Node::Expr(e) => self.expr_line(e),
                Node::Stmt(s) => self.stmt_line(s),
                Node::Attr(a) => self.attr_line(a),
                Node::Annot(a) => self.annot_line(a),
                Node::CondVar(_) => self.line.push_str("DeclStmt"),
                Node::Base(r, i) => self.base_line(r, i),
                Node::CtorInit(c, i) => self.ctor_init_line(c, i),
                Node::Overrides(d) => self.overrides_line(d),
                Node::Fixed(text) => self.line.push_str(text),
                Node::Arg(a) => self.arg_line(a),
                Node::InheritedArg(p) => {
                    if let Some(&a) = self.inherited_default(p) {
                        self.arg_line(a);
                    }
                }
                Node::InheritedFrom(o) => {
                    self.line.push_str("inherited from ");
                    self.decl_ref(o);
                }
                Node::Req(e, i) => self.req_line(e, i),
                Node::GenericAssoc(e, i) => self.generic_assoc_line(e, i),
                Node::SpecRef(d) => {
                    self.line.push_str(self.class_name(d));
                    self.id('d', d.raw());
                    self.line.push_str(" '");
                    self.names.write_name(d, &mut self.line);
                    self.line.push('\'');
                    if self.ast.decls.var(d).is_some()
                        && let Some(t) = self.ast.decls.get(d).ty()
                    {
                        self.ty(t);
                    }
                }
            }
            if cycle {
                self.line.push_str(" <cycle>");
            }
            debug_assert!(!self.line.ends_with(' '), "trailing whitespace: {:?}", self.line);
            self.line.push('\n');
            self.out.write_all(self.line.as_bytes())?;
            if cycle || depth >= MAX_DUMP_DEPTH {
                continue;
            }
            if depth > 0 {
                self.prefix.push_str(if it.last { "  " } else { "| " });
            }
            if let Node::Expr(e) = it.node
                && matches!(
                    self.ast.exprs.get(e).kind(),
                    ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr
                )
            {
                self.uses.push((depth, e));
            }
            let mut kids = std::mem::take(&mut self.kids);
            kids.clear();
            self.children(it.node, &mut kids);
            let n = kids.len();
            for (i, &(node, label)) in kids.iter().enumerate().rev() {
                self.stack.push(Item { node, label, last: i + 1 == n, depth: it.depth + 1 });
            }
            self.kids = kids;
        }
        Ok(())
    }

    /// The value of immediate invocation `c` at the outermost default
    /// argument or initializer use on the path ([`Dumper::uses`]).
    fn use_value(&self, c: ExprId) -> Option<crate::ids::ConstValueId> {
        let &(_, u) = self.uses.first()?;
        self.ast.default_use_immediate_value(u, c)
    }

    /// The node printed for statement `s` (`ExprStmt` is elided unless
    /// `keep_expr_stmts`).
    fn stmt_node(&self, s: StmtId) -> Node {
        if !self.keep_expr_stmts && self.ast.stmts.get(s).kind() == StmtKind::ExprStmt {
            Node::Expr(self.ast.stmts.expr_stmt_expr(s))
        } else {
            Node::Stmt(s)
        }
    }

    fn children(&self, node: Node, kids: &mut Vec<(Node, Option<&'static str>)>) {
        match node {
            Node::Decl(d) => self.decl_children(d, kids),
            Node::Expr(e) => self.expr_children(e, kids),
            Node::Stmt(s) => self.stmt_children(s, kids),
            Node::CondVar(d) => {
                if self.opts.implicit || !names::is_implicit(self.ast, d) {
                    kids.push((Node::Decl(d), None));
                }
            }
            Node::CtorInit(c, i) => {
                if let Some(ci) = self.ast.ctor_inits(c).nth(i as usize) {
                    kids.push((Node::Expr(ci.init), None));
                }
            }
            Node::Arg(a) => self.arg_children(a, kids),
            Node::InheritedArg(p) => {
                if let Some(o) = self.ast.templates.inherited_defaults.get(p).copied() {
                    kids.push((Node::InheritedFrom(o), None));
                }
                if let Some(&a) = self.inherited_default(p) {
                    self.arg_children(a, kids);
                }
            }
            Node::Req(e, i) => self.req_children(e, i, kids),
            Node::GenericAssoc(e, i) => {
                let assocs = self.ast.exprs.generic_assocs(e, &self.ast.lists);
                if let Some(a) = assocs.get(i as usize) {
                    kids.push((Node::Expr(a.expr), None));
                }
            }
            Node::Attr(a) => {
                // `CXXAssumeAttr`: the assumption; `LoopHintAttr`: the
                // value as written.
                let n = self.ast.attrs.get(a);
                if matches!(n.kind, AttrKind::ASSUME | AttrKind::LOOP_HINT)
                    && let Some(e) = ExprId::from_raw(n.a)
                {
                    kids.push((Node::Expr(e), None));
                }
            }
            Node::Annot(a) => {
                let n = self.ast.annots.get(a);
                if n.value.is_none() {
                    kids.push((Node::Expr(n.expr), None));
                }
            }
            Node::Base(..)
            | Node::Overrides(_)
            | Node::Fixed(_)
            | Node::SpecRef(_)
            | Node::InheritedFrom(_) => {}
        }
        // A nested immediate invocation has no wrapper in clang; one of a
        // default argument or initializer has at a use that valued it
        // (clang's rebuilt argument).
        for (k, _) in kids.iter_mut() {
            while let Node::Expr(x) = *k
                && self.ast.exprs.get(x).kind() == ExprKind::ConstantExpr
                && self.ast.exprs.constant_elided(x)
                && self.use_value(x).is_none()
            {
                *k = Node::Expr(self.ast.exprs.operand(x));
            }
        }
    }

    /// A function's children: the delete message, the overridden methods,
    /// the parameters, the trailing requires-clause, the contract
    /// specifiers, the constructor initializers and the body.
    fn function_children(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let ast = self.ast;
        let decls = &ast.decls;
        // clang: the delete message and the overridden methods are
        // children of the line itself, before the parameters.
        if let Some(&m) = decls.cold.delete_message.get(d) {
            kids.push((Node::Expr(m), Some("delete message")));
        }
        if decls.cold.overrides.get(d).is_some() {
            kids.push((Node::Overrides(d), None));
        }
        if let Some(f) = decls.function(d) {
            for p in ast.lists.iter::<DeclId>(f.params) {
                kids.push((Node::Decl(p), None));
            }
            if let Some(&r) = ast.templates.trailing_requires.get(d) {
                kids.push((Node::Expr(r), None));
            }
            // P2900: the function contract specifiers, in order
            // (spec/contracts.md §7).
            if let Some(&c) = decls.cold.contracts.get(d) {
                for s in ast.lists.iter::<StmtId>(c) {
                    kids.push((self.stmt_node(s), None));
                }
            }
            for i in 0..ast.ctor_inits(d).len() {
                kids.push((Node::CtorInit(d, i as u32), None));
            }
            if let Some(b) = f.body {
                kids.push((self.stmt_node(b), None));
            }
        }
    }

    /// [temp.expl.spec]: an explicit function-template specialization's
    /// default arguments come from its primary template. A substituted
    /// default still belongs to the primary's source spelling.
    fn inherited_function_spec_default(&self, param: DeclId) -> bool {
        let ast = self.ast;
        ast.decls.get(param).ctx().is_some_and(|owner| {
            ast.spec_info(ast.first(owner))
                .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
        })
    }

    /// [temp.expl.spec]: a written specialization of a member of an
    /// instantiated class inherits its default from the in-class member.
    /// The first declaration's parameter still advertises the default
    /// even if only the written redeclaration has materialized it.
    fn inherited_member_spec_default(&self, param: DeclId) -> bool {
        let ast = self.ast;
        let Some(owner) = ast.decls.get(param).ctx() else { return false };
        let member = ast.first(owner);
        if member == owner
            || !ast
                .member_spec_info(member)
                .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
        {
            return false;
        }
        let Some(f) = ast.decls.function(member) else { return false };
        let Some(p) = ast.decls.param(param) else { return false };
        ast.lists
            .at::<DeclId>(f.params, usize::from(p.index))
            .and_then(|p| ast.decls.param(p))
            .is_some_and(|p| {
                p.default_arg.is_some() || p.flags & ParamData::DEFAULT_ARG_PENDING != 0
            })
    }

    fn walk_default_argument(&self, param: DeclId) -> bool {
        !self.written_only
            || !(self.inherited_function_spec_default(param)
                || self.inherited_member_spec_default(param))
    }

    fn decl_children(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let ast = self.ast;
        let decls = &ast.decls;
        let kind = decls.get(d).kind();
        let mut expr = |e: Option<ExprId>| {
            if let Some(e) = e {
                kids.push((Node::Expr(e), None));
            }
        };
        if kind.is_function() {
            self.function_children(d, kids);
        } else if crate::templates::is_template_kind(kind) {
            self.template_children(d, kids);
        } else if crate::templates::is_template_parm_kind(kind) {
            self.template_parm_children(d, kids);
        } else if kind == DeclKind::Friend {
            match decls.friend_target(d) {
                FriendTarget::Decl(t) | FriendTarget::Type { owned_tag: Some(t), .. } => {
                    kids.push((Node::Decl(t), None));
                }
                FriendTarget::Type { owned_tag: None, .. } => {}
            }
        } else if let Some(v) = decls.var(d) {
            let init = v.init;
            self.spec_children(d, kids);
            if let Some(e) = init {
                kids.push((Node::Expr(e), None));
            }
            // clang's `DecompositionDecl`: the bindings follow the init.
            if let Some(list) = decls.decomp_bindings(d) {
                for b in ast.lists.iter::<DeclId>(list) {
                    kids.push((Node::Decl(b), None));
                }
            }
        } else if kind == DeclKind::Binding {
            // clang's `BindingDecl`: the holding variable (tuple-like),
            // then the binding expression.
            if let Some(h) = decls.binding_var(d) {
                kids.push((Node::Decl(h), None));
            }
            if let Some(e) = decls.binding_expr(d) {
                kids.push((Node::Expr(e), None));
            }
        } else if let Some(p) = decls.param(d) {
            if let Some(e) = p.default_arg
                && self.walk_default_argument(d)
            {
                expr(Some(e));
            }
        } else if let Some(f) = decls.field(d) {
            expr(f.bit_width);
            expr(f.init);
        } else if let Some(e) = decls.enumerator(d) {
            expr(e.init);
        } else if let Some(s) = decls.static_assert(d) {
            expr(Some(s.cond));
            expr(s.message);
        } else if let Some(s) = ast.file_scope_asm_string(d) {
            expr(Some(s));
        } else if decls.record(d).is_some() {
            self.spec_children(d, kids);
            for i in 0..decls.bases(d, &ast.lists).count() {
                kids.push((Node::Base(d, i as u32), None));
            }
        }
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            if self.opts.implicit || ast.attrs.get(a).flags & 1 == 0 {
                kids.push((Node::Attr(a), None));
            }
        }
        let annots = ast.annots.of_decl(d);
        for a in ast.lists.iter::<crate::annot::AnnId>(annots) {
            kids.push((Node::Annot(a), None));
        }
        // clang adds a class's `FinalAttr` when the definition starts,
        // after the attributes of its head.
        if decls.record(d).is_some_and(|r| r.defn.contains(DefinitionBits::FINAL)) {
            kids.push((Node::Fixed("FinalAttr final"), None));
        }
        if let Some(f) = decls.function(d) {
            if f.spec.is_override() {
                kids.push((Node::Fixed("OverrideAttr"), None));
            }
            if f.spec.is_final() {
                kids.push((Node::Fixed("FinalAttr final"), None));
            }
        }
        if !kind.is_function() && decls.member_list(d).is_some() {
            self.member_children(d, kids);
        }
    }

    /// The members of context `d` that print under it: a befriended
    /// declaration prints under its `FriendDecl`, and a shadow hidden by a
    /// later member is gone, as clang's `HideUsingShadowDecl` removes it.
    fn member_children(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let decls = &self.ast.decls;
        for m in self.ast.members(d) {
            let n = decls.get(m);
            let misc = n.misc();
            if self.shown(d, m)
                && !misc.expl_inst_directive()
                && misc.friend() == FriendKind::None
                && decls.hidden_shadow(m).is_none()
            {
                kids.push((Node::Decl(m), None));
            }
        }
    }

    /// The closure type, the capture initializers, the body (clang's
    /// `ASTNodeTraverser::VisitLambdaExpr`).
    fn lambda_children(&self, e: ExprId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let exprs = &self.ast.exprs;
        let l = exprs.lambda(e);
        if self.shown(l.closure, l.closure) {
            kids.push((Node::Decl(l.closure), None));
        }
        for c in exprs.children(e, &self.ast.lists) {
            kids.push((Node::Expr(c), None));
        }
        // P2900: the call operator's function contract specifiers, before
        // the body (spec/contracts.md §7); a generic lambda's are on its
        // pattern.
        let c = l.call_op.and_then(|op| {
            self.ast.decls.cold.contracts.get(op).or_else(|| {
                let p = self.ast.template_info(op)?.pattern?;
                self.ast.decls.cold.contracts.get(p)
            })
        });
        if let Some(&c) = c {
            for s in self.ast.lists.iter::<StmtId>(c) {
                kids.push((self.stmt_node(s), None));
            }
        }
        if let Some(b) = l.body {
            kids.push((self.stmt_node(b), None));
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
    fn expr_children(&self, e: ExprId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let exprs = &self.ast.exprs;
        let lists = &self.ast.lists;
        let n = exprs.get(e);
        let mut push = |w: u32| {
            if let Some(c) = ExprId::from_raw(w) {
                kids.push((Node::Expr(c), None));
            }
        };
        match n.kind() {
            ExprKind::MemberExpr
            | ExprKind::UnaryOperator
            | ExprKind::ParenExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXNoexceptExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::IntegerPackExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::ImaginaryLiteral
            | ExprKind::CompoundLiteralExpr => push(n.a()),
            ExprKind::SubstNonTypeTemplateParmExpr => {
                // The parameter prints first (clang), then the replacement; `push`
                // (which borrows `kids`) is not used past here.
                kids.push((Node::Decl(exprs.subst_parameter(e)), None));
                if let Some(c) = ExprId::from_raw(n.b()) {
                    kids.push((Node::Expr(c), None));
                }
            }
            k if k.is_cast() || k == ExprKind::VAArgExpr => push(n.a()),
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                for c in lists.iter::<ExprId>(exprs.construct_args(e)) {
                    push(c.raw());
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr | ExprKind::CXXTypeidExpr => {
                if !n.has(ExprFlags::ARG_IS_TYPE) {
                    push(n.a());
                }
            }
            ExprKind::BinaryOperator | ExprKind::ArraySubscriptExpr => {
                push(n.a());
                push(n.b());
            }
            // kiln: a dependent qualified name reflected (`^^T::x`).
            ExprKind::CXXReflectExpr => {
                if let Some(name) = exprs.reflect_dependent_name(e) {
                    push(name.raw());
                }
            }
            // kiln: the object of a member splice, then the operand.
            ExprKind::CXXSpliceExpr => {
                push(n.b());
                push(n.a());
            }
            ExprKind::CompoundAssignOperator => {
                push(n.a());
                push(exprs.compound_assign(e).rhs.raw());
            }
            ExprKind::ConditionalOperator => {
                push(n.a());
                for c in exprs.cond_arms(e) {
                    push(c.raw());
                }
            }
            ExprKind::CXXRewrittenBinaryOperator | ExprKind::PredefinedExpr => push(n.a()),
            ExprKind::DesignatedInitExpr => {
                push(n.a());
                for c in exprs.designated_indices(e) {
                    push(c.raw());
                }
            }
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                push(n.a());
                for c in lists.iter::<ExprId>(exprs.call_args(e)) {
                    push(c.raw());
                }
            }
            ExprKind::InitListExpr => {
                if let Some(f) = exprs.init_list(e).array_filler {
                    kids.push((Node::Expr(f), Some("array_filler")));
                }
                for c in lists.iter::<ExprId>(exprs.init_list_inits(e)) {
                    kids.push((Node::Expr(c), None));
                }
            }
            ExprKind::RecoveryExpr => {
                if let Some(l) = ListId::from_raw(n.a()) {
                    for c in lists.iter::<ExprId>(l) {
                        kids.push((Node::Expr(c), None));
                    }
                }
            }
            // clang `PseudoObjectExpr::children`: the syntactic form,
            // then the semantic expressions.
            ExprKind::PseudoObjectExpr => {
                for c in lists.iter::<ExprId>(ListId::new(n.a())) {
                    kids.push((Node::Expr(c), None));
                }
            }
            ExprKind::BinaryConditionalOperator
            | ExprKind::CoawaitExpr
            | ExprKind::CoyieldExpr
            | ExprKind::DependentCoawaitExpr
            | ExprKind::ChooseExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::CXXNewExpr
            | ExprKind::CXXDeleteExpr => {
                for c in exprs.children(e, lists) {
                    kids.push((Node::Expr(c), None));
                }
            }
            // clang `ASTNodeTraverser::VisitGenericSelectionExpr`: the
            // controlling expression (a type operand is the line's
            // `type_operand=`), then one line per association.
            ExprKind::GenericSelectionExpr => {
                if let GenericControl::Expr(c) = exprs.generic_control(e, lists) {
                    kids.push((Node::Expr(c), None));
                }
                for i in 0..exprs.generic_assocs(e, lists).len() {
                    kids.push((Node::GenericAssoc(e, i as u32), None));
                }
            }
            ExprKind::StmtExpr => kids.push((self.stmt_node(exprs.stmt_expr_body(e)), None)),
            ExprKind::LambdaExpr => self.lambda_children(e, kids),
            k if is_template_expr(k) => self.template_expr_children(e, kids),
            _ => self.class_expr_children(e, kids),
        }
    }

    /// The children of the class-feature expressions (sema-class.md §5.1).
    fn class_expr_children(&self, e: ExprId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let exprs = &self.ast.exprs;
        let lists = &self.ast.lists;
        match exprs.get(e).kind() {
            ExprKind::CXXParenListInitExpr => {
                if let Some(f) = exprs.paren_list_filler(e) {
                    kids.push((Node::Expr(f), Some("array_filler")));
                }
                for c in lists.iter::<ExprId>(exprs.paren_list_inits(e)) {
                    kids.push((Node::Expr(c), None));
                }
            }
            ExprKind::DesignatedInitUpdateExpr => {
                for c in exprs.designated_init_update(e) {
                    kids.push((Node::Expr(c), None));
                }
            }
            ExprKind::ArrayInitLoopExpr => {
                for c in exprs.array_init_loop(e) {
                    kids.push((Node::Expr(c), None));
                }
            }
            // Shared subexpressions print under every user (as clang).
            ExprKind::OpaqueValueExpr => {
                if let Some(c) = exprs.opaque_source(e) {
                    kids.push((Node::Expr(c), None));
                }
            }
            // The field's initializer, or the copy rebuilt for this use.
            ExprKind::CXXDefaultInitExpr => {
                if let Some(c) = self.ast.default_init_expr(e) {
                    kids.push((Node::Expr(c), None));
                }
            }
            ExprKind::CXXDefaultArgExpr
                if self.walk_default_argument(exprs.default_arg_param(e)) =>
            {
                if let Some(c) = self.ast.default_arg_expr(e) {
                    kids.push((Node::Expr(c), None));
                }
            }
            ExprKind::AtomicExpr | ExprKind::ShuffleVectorExpr => {
                for c in exprs.children(e, lists) {
                    kids.push((Node::Expr(c), None));
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per statement kind")]
    fn stmt_children(&self, s: StmtId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let stmts = &self.ast.stmts;
        let lists = &self.ast.lists;
        let stmt = |s: Option<StmtId>, kids: &mut Vec<(Node, Option<&'static str>)>| {
            if let Some(s) = s {
                kids.push((self.stmt_node(s), None));
            }
        };
        let expr = |e: Option<ExprId>, kids: &mut Vec<(Node, Option<&'static str>)>| {
            if let Some(e) = e {
                kids.push((Node::Expr(e), None));
            }
        };
        let var = |d: Option<DeclId>, kids: &mut Vec<(Node, Option<&'static str>)>| {
            if let Some(d) = d {
                kids.push((Node::CondVar(d), None));
            }
        };
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                    stmt(Some(c), kids);
                }
            }
            StmtKind::DeclStmt => {
                for d in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    if self.opts.implicit || !names::is_implicit(self.ast, d) {
                        kids.push((Node::Decl(d), None));
                    }
                }
            }
            StmtKind::ExprStmt => expr(Some(stmts.expr_stmt_expr(s)), kids),
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                stmt(i.init, kids);
                var(i.cond_var, kids);
                expr(i.cond, kids);
                stmt(i.then, kids);
                stmt(i.els, kids);
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                stmt(w.init, kids);
                var(w.cond_var, kids);
                expr(Some(w.cond), kids);
                stmt(Some(w.body), kids);
            }
            StmtKind::CaseStmt => {
                let c = *stmts.case_data(s);
                expr(Some(c.lhs), kids);
                expr(c.rhs, kids);
                stmt(Some(c.sub), kids);
            }
            StmtKind::DefaultStmt => stmt(Some(stmts.default_sub(s)), kids),
            StmtKind::LabelStmt => stmt(Some(stmts.sub_stmt(s)), kids),
            StmtKind::AttributedStmt => {
                for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                    kids.push((Node::Attr(a), None));
                }
                stmt(Some(stmts.sub_stmt(s)), kids);
            }
            StmtKind::WhileStmt | StmtKind::ForStmt => {
                let l = *stmts.loop_data(s);
                stmt(l.init, kids);
                var(l.cond_var, kids);
                expr(l.cond, kids);
                expr(l.inc, kids);
                stmt(l.body, kids);
            }
            StmtKind::DoStmt => {
                let l = *stmts.loop_data(s);
                stmt(l.body, kids);
                expr(l.cond, kids);
            }
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                stmt(r.init, kids);
                var(Some(r.range), kids);
                var(r.begin, kids);
                var(r.end, kids);
                expr(r.cond, kids);
                expr(r.inc, kids);
                var(Some(r.loop_var), kids);
                stmt(Some(r.body), kids);
            }
            StmtKind::CXXExpansionStmt => {
                // An expanded statement shows its code ([stmt.expand]/5):
                // the init-statement, the prelude declarations, then one
                // compound statement per element; a pattern shows the parts
                // as written.
                let x = *stmts.expansion_data(s);
                stmt(x.init, kids);
                if stmts.expansion_expanded(s) {
                    for c in
                        lists.iter::<StmtId>(x.prelude).chain(lists.iter::<StmtId>(x.expansions))
                    {
                        stmt(Some(c), kids);
                    }
                } else {
                    var(Some(x.decl), kids);
                    for e in lists.iter::<ExprId>(x.exprs) {
                        expr(Some(e), kids);
                    }
                    expr(x.range_init, kids);
                    stmt(Some(x.body), kids);
                }
            }
            StmtKind::ReturnStmt => expr(stmts.return_value(s), kids),
            StmtKind::IndirectGotoStmt => expr(Some(stmts.indirect_goto_target(s)), kids),
            StmtKind::ContractAssertStmt => {
                if let Some(r) = stmts.contract_result_name(s) {
                    kids.push((Node::Decl(r), None));
                }
                expr(Some(stmts.contract_cond(s)), kids);
            }
            StmtKind::CoreturnStmt => {
                expr(stmts.coreturn_operand(s), kids);
                expr(stmts.coreturn_promise_call(s), kids);
            }
            StmtKind::CoroutineBodyStmt => {
                // clang's `CoroutineBodyStmt::children` order.
                let c = *stmts.coroutine_body(s);
                stmt(Some(c.body), kids);
                stmt(Some(c.promise_stmt), kids);
                expr(Some(c.init_suspend), kids);
                expr(Some(c.final_suspend), kids);
                stmt(c.on_exception, kids);
                stmt(c.on_fallthrough, kids);
                expr(Some(c.allocate), kids);
                expr(Some(c.deallocate), kids);
                if let Some(d) = c.result_decl {
                    kids.push((Node::Decl(d), None));
                }
                expr(Some(c.return_value), kids);
                stmt(c.return_stmt, kids);
                stmt(c.return_on_alloc_failure, kids);
                for m in lists.iter::<StmtId>(c.param_moves) {
                    stmt(Some(m), kids);
                }
            }
            StmtKind::GCCAsmStmt => {
                for op in stmts.asm_operands(s) {
                    expr(Some(op.expr), kids);
                }
            }
            StmtKind::CXXTryStmt => {
                stmt(Some(stmts.try_block(s)), kids);
                for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                    stmt(Some(h), kids);
                }
            }
            StmtKind::CXXCatchStmt => {
                if let Some(v) = stmts.catch_var(s) {
                    kids.push((Node::Decl(v), None));
                }
                stmt(Some(stmts.catch_block(s)), kids);
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------------
    // line pieces
    // -------------------------------------------------------------------

    fn id(&mut self, sigil: char, raw: u32) {
        if self.opts.ids {
            let _ = write!(self.line, " #{sigil}{raw}");
        }
    }

    fn loc(&mut self, loc: Loc) {
        if !self.opts.locs || !loc.is_valid() {
            return;
        }
        let Some(sm) = self.opts.sources else { return };
        if sm.is_macro_loc(loc) {
            self.line.push_str(" @");
            self.plain_loc(sm, sm.expansion_loc(loc));
            self.line.push('[');
            self.plain_loc(sm, sm.spelling_loc(loc));
            self.line.push(']');
        } else {
            self.line.push_str(" @");
            self.plain_loc(sm, loc);
        }
    }

    /// `L:C` in the main file, `file:L:C` elsewhere, `<invalid>` if the
    /// location cannot be resolved.
    #[expect(clippy::disallowed_methods, reason = "position: ast dump output")]
    fn plain_loc(&mut self, sm: &SourceManager, loc: Loc) {
        let Some(p) = sm.presumed_line_col(loc) else {
            self.line.push_str("<invalid>");
            return;
        };
        let main =
            self.opts.main_file.is_some_and(|m| p.file == m && p.file_name == sm.file_name(m));
        if !main {
            self.line.push_str(p.file_name);
            self.line.push(':');
        }
        let _ = write!(self.line, "{}:{}", p.line, p.col);
    }

    /// ` 'type'[:'desugared']` (spec/ast-dump.md §2).
    fn ty(&mut self, q: QualType) {
        self.line.push(' ');
        self.bare_ty(q);
    }

    fn bare_ty(&mut self, q: QualType) {
        let types = &self.ast.types;
        self.line.push('\'');
        let s1 = self.line.len();
        // A bare enumeration type is what an enumerator has (kiln wraps
        // written names in no sugar, spec/types.md §15 R4): clang prints
        // it with its scope, `'S::K'`.
        let written_tags = self.opts.written_tags;
        let opts = if types.kind(q.ty()) == TypeKind::Enum {
            PrintOptions { full_scope: true, written_tags, ..PrintOptions::SUGARED }
        } else {
            PrintOptions { written_tags, ..PrintOptions::SUGARED }
        };
        write_type(types, &self.names, q, opts, &mut self.line);
        let e1 = self.line.len();
        self.line.push_str("':'");
        let s2 = self.line.len();
        if self.opts.canonical_types {
            write_type(types, &self.names, q, PrintOptions::CANONICAL, &mut self.line);
        } else {
            let opts = PrintOptions {
                written_tags: self.opts.written_tags,
                full_scope: opts.full_scope && self.opts.written_tags,
                ..PrintOptions::DESUGARED
            };
            write_type(types, &self.names, q, opts, &mut self.line);
            if self.line[s2..] == self.line[s1..e1] {
                self.line.truncate(e1 + 1);
                return;
            }
        }
        self.line.push('\'');
    }

    fn value(&mut self, v: crate::ids::ConstValueId) {
        self.line.push_str(" value=");
        self.ast.consts.print(
            v,
            &self.ast.strings,
            &self.names,
            &ValueOptions::DEFAULT,
            &mut self.line,
        );
    }

    /// clang's `dumpBareDeclRef`: `Kind [#dN] 'name' ['type']`.
    fn decl_ref(&mut self, d: DeclId) {
        let n = self.ast.decls.get(d);
        self.line.push_str(self.class_name(d));
        self.id('d', d.raw());
        self.line.push_str(" '");
        self.names.write_name(d, &mut self.line);
        self.line.push('\'');
        if is_value_decl(n.kind())
            && let Some(t) = n.ty()
        {
            self.ty(t);
        }
    }

    // -------------------------------------------------------------------
    // declarations
    // -------------------------------------------------------------------

    #[allow(
        clippy::too_many_lines,
        reason = "one line per decl kind; the cycle cut and friend words sit beside it"
    )]
    fn decl_line(&mut self, d: DeclId) {
        let ast = self.ast;
        let decls = &ast.decls;
        let n = *decls.get(d);
        let kind = n.kind();
        self.line.push_str(self.class_name(d));
        self.line.push_str("Decl");
        self.id('d', d.raw());
        self.loc(n.loc());
        // clang's `parent`: the semantic context differs from the lexical
        // one (a friend, an out-of-line member).
        if let Some(ctx) = n.ctx()
            && decls.lexical_ctx(d) != Some(ctx)
        {
            if self.opts.ids {
                let _ = write!(self.line, " parent=#d{}", ctx.raw());
            } else {
                self.line.push_str(" parent");
            }
        }
        if self.opts.ids
            && let Some(p) = ast.prev(d)
        {
            let _ = write!(self.line, " prev=#d{}", p.raw());
        }
        if n.has(DeclFlags::IMPLICIT) {
            self.line.push_str(" implicit");
        }
        // clang: `isUsed` reads the first declaration,
        // `isThisDeclarationReferenced` only this one.
        if n.has(DeclFlags::USED) || decls.get(ast.first(d)).has(DeclFlags::USED) {
            self.line.push_str(" used");
        } else if n.has(DeclFlags::REFERENCED) {
            self.line.push_str(" referenced");
        }
        if n.has(DeclFlags::INVALID) {
            self.line.push_str(" invalid");
            // A silent failure says what failed to form (spec/ast-dump.md
            // §3, WP-3281); clang forms no declaration for these.
            if let Some(k) = decls.subst_failed(d) {
                self.line.push_str(" subst-failed=");
                self.line.push_str(k.name());
            }
        }
        if kind.is_function() {
            self.function_fields(d);
            return;
        }
        // Besides functions, clang shows a friend kind only on a class a
        // friend declaration introduces (not on a befriended template or
        // its pattern).
        if kind == DeclKind::CXXRecord
            && n.misc().friend() == FriendKind::Undeclared
            && ast.described_template(d).is_none()
            && ast.spec_info(d).is_none()
        {
            self.friend_word(FriendKind::Undeclared);
        }
        if let Some(v) = decls.var(d) {
            let v = *v;
            self.name(d);
            self.opt_ty(n.ty());
            if let Some(w) = self.var_spec_word(d) {
                self.line.push(' ');
                self.line.push_str(w);
            }
            let spec = v.spec;
            self.line.push_str(match spec.storage() {
                VarStorage::None => "",
                VarStorage::Static => " static",
                VarStorage::Extern => " extern",
                VarStorage::Register => " register",
            });
            self.line.push_str(match spec.tls() {
                TlsKind::None => "",
                TlsKind::Static => " tls",
                TlsKind::Dynamic => " tls_dynamic",
            });
            for (on, word) in [
                (spec.is_nrvo(), " nrvo"),
                (spec.is_inline(), " inline"),
                (spec.is_constexpr(), " constexpr"),
            ] {
                if on {
                    self.line.push_str(word);
                }
            }
            if v.init.is_some() {
                self.line.push_str(match spec.init_style() {
                    InitStyle::C => " cinit",
                    InitStyle::Call => " callinit",
                    InitStyle::List => " listinit",
                    InitStyle::ParenList => " parenlistinit",
                });
                if spec.is_constexpr()
                    && let VarEvalState::Value(c) = v.eval.state()
                {
                    self.value(c);
                }
            }
            if n.ty().is_some_and(|t| ast.needs_destruction(t)) {
                self.line.push_str(" destroyed");
            }
            // The static-initialization fact, where it is recorded, while
            // the unit records them (§25.4).
            if ast.static_init_facts
                && let Some(f) = ast.static_init_records.get(d).map(|r| r.fact)
            {
                self.line.push_str(" static-init=");
                self.line.push_str(f.init.name());
                if let crate::static_init::StaticInit::NotEvaluated(why) = f.init {
                    self.line.push('(');
                    self.line.push_str(why.name());
                    self.line.push(')');
                }
                if let Some(x) = f.destruction {
                    self.line.push_str(" static-destroy=");
                    self.line.push_str(x.name());
                }
                if f.late {
                    self.line.push_str(" static-init-late");
                }
                self.line.push_str(" static-plain=");
                self.line.push_str(f.plain.name());
            }
        } else if let Some(p) = decls.param(d) {
            let p = *p;
            self.name(d);
            self.opt_ty(n.ty());
            if p.default_arg.is_some() {
                self.line.push_str(" cinit");
            }
            if n.ty().is_some_and(|t| ast.needs_destruction(t)) {
                self.line.push_str(" destroyed");
            }
            if p.flags & ParamData::PACK != 0 {
                self.line.push_str(" pack");
            }
        } else {
            self.other_fields(d, &n);
        }
    }

    /// ` name` if `d` is named.
    fn name(&mut self, d: DeclId) {
        let mark = self.line.len();
        self.line.push(' ');
        self.names.write_name(d, &mut self.line);
        if self.line.len() == mark + 1 {
            self.line.truncate(mark);
        }
    }

    fn opt_ty(&mut self, q: Option<QualType>) {
        if let Some(q) = q {
            self.ty(q);
        }
    }

    fn function_fields(&mut self, d: DeclId) {
        let ast = self.ast;
        let n = *ast.decls.get(d);
        let Some(f) = ast.decls.function(d) else {
            self.name(d);
            self.opt_ty(n.ty());
            return;
        };
        let spec = f.spec;
        match spec.constexpr_kind() {
            ConstexprKind::Constexpr if spec.escalated() => {
                self.line.push_str(" constexpr immediate");
            }
            ConstexprKind::Constexpr => self.line.push_str(" constexpr"),
            ConstexprKind::Consteval => self.line.push_str(" consteval"),
            ConstexprKind::None if spec.escalated() => self.line.push_str(" immediate"),
            ConstexprKind::None => {}
        }
        self.friend_word(n.misc().friend());
        self.name(d);
        self.opt_ty(n.ty());
        self.line.push_str(match spec.storage() {
            _ if spec.storage_inherited() => "",
            FnStorage::None => "",
            FnStorage::Static => " static",
            FnStorage::Extern => " extern",
        });
        let defaulted = spec.defaulted() != Defaulted::No;
        for (on, word) in [
            (spec.is_inline(), " inline"),
            (spec.virtual_written(), " virtual"),
            (spec.is_pure(), " pure"),
            (defaulted, " default"),
            (defaulted && spec.is_deleted(), "_delete"),
            (!defaulted && spec.is_deleted(), " delete"),
            (spec.is_trivial(), " trivial"),
        ] {
            if on {
                self.line.push_str(word);
            }
        }
        if let Some(t) = n.ty()
            && let Some(p) = ast.types.proto(t)
            && let ExcSpec::Deferred(src) = ast.types.exc_spec(p)
        {
            self.line.push_str(" noexcept-unevaluated");
            self.id('d', src.raw());
        }
        if !spec.is_inline() && self.implicitly_inline(d) {
            self.line.push_str(" implicit-inline");
        }
    }

    fn friend_word(&mut self, k: FriendKind) {
        self.line.push_str(match k {
            FriendKind::None => "",
            FriendKind::Declared => " friend",
            FriendKind::Undeclared => " friend_undeclared",
        });
    }

    /// clang's `isInlined()` without the specifier: constexpr, consteval,
    /// deleted, defined in its class (`implicit_inline`), or a
    /// redeclaration of an inline function.
    fn implicitly_inline(&self, d: DeclId) -> bool {
        let decls = &self.ast.decls;
        let mut cur = Some(d);
        for _ in 0..1024 {
            let Some(c) = cur else { return false };
            if let Some(f) = decls.function(c) {
                let s = f.spec;
                if s.implicit_inline()
                    || s.constexpr_kind() != ConstexprKind::None
                    || s.is_deleted()
                    || (c != d && s.is_inline())
                {
                    return true;
                }
            }
            cur = self.ast.prev(c);
        }
        false
    }

    #[allow(clippy::too_many_lines, reason = "one flat match over the decl kinds' trailing fields")]
    fn other_fields(&mut self, d: DeclId, n: &crate::decl::DeclNode) {
        let ast = self.ast;
        let decls = &ast.decls;
        match n.kind() {
            DeclKind::TranslationUnit
            | DeclKind::StaticAssert
            | DeclKind::ConstevalBlock
            | DeclKind::Empty
            | DeclKind::FileScopeAsm => {}
            DeclKind::Typedef | DeclKind::TypeAlias => {
                self.name(d);
                let under = decls.typedef(d).map(|t| t.underlying).or(n.ty());
                self.opt_ty(under);
            }
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => {
                if let Some(r) = decls.record(d) {
                    let (tag, defn) = (r.tag, r.defn);
                    self.line.push(' ');
                    self.line.push_str(tag.keyword());
                    self.name(d);
                    if defn.contains(DefinitionBits::COMPLETE)
                        || defn.contains(DefinitionBits::BEING_DEFINED)
                    {
                        self.line.push_str(" definition");
                        if ast
                            .spec_info(d)
                            .is_some_and(|(_, i)| i.kind == SpecKind::ImplicitInstantiation)
                        {
                            self.line.push_str(" implicit_instantiation");
                        }
                    }
                    // clang's specialization kind word (an implicit
                    // instantiation's is printed once defined, above).
                    let explicit = match n.misc().expl_inst_dump_kind() {
                        Some(true) => Some("explicit_instantiation_declaration"),
                        Some(false) => Some("explicit_instantiation_definition"),
                        None => match ast.spec_info(d).map(|(_, i)| i.kind) {
                            Some(SpecKind::ExplicitSpecialization) => {
                                Some("explicit_specialization")
                            }
                            Some(SpecKind::ExplicitInstantiationDefinition) => {
                                Some("explicit_instantiation_definition")
                            }
                            Some(SpecKind::ExplicitInstantiationDeclaration) => {
                                Some("explicit_instantiation_declaration")
                            }
                            _ if ast.partial_spec_info(d).is_some() => {
                                Some("explicit_specialization")
                            }
                            _ => None,
                        },
                    };
                    if let Some(w) = explicit {
                        self.line.push(' ');
                        self.line.push_str(w);
                    }
                } else {
                    self.name(d);
                }
            }
            DeclKind::Field => {
                self.name(d);
                self.opt_ty(n.ty());
                if decls.field(d).is_some_and(|f| f.flags & FieldData::MUTABLE != 0) {
                    self.line.push_str(" mutable");
                }
            }
            DeclKind::Enum => {
                let e = decls.enumeration(d).copied();
                let flags = e.map_or(0, |e| e.flags);
                if flags & EnumData::SCOPED != 0 {
                    self.line.push_str(if flags & EnumData::SCOPED_STRUCT != 0 {
                        " struct"
                    } else {
                        " class"
                    });
                }
                self.name(d);
                if flags & (EnumData::SCOPED | EnumData::FIXED) != 0 {
                    self.opt_ty(e.and_then(|e| e.int_type));
                }
            }
            DeclKind::EnumConstant => {
                self.name(d);
                self.opt_ty(n.ty());
                if let Some(v) = decls.enumerator(d).and_then(|e| e.value) {
                    self.value(v);
                }
            }
            DeclKind::Namespace => {
                self.name(d);
                if decls.namespace(d).is_some_and(|ns| ns.flags & NamespaceData::INLINE != 0) {
                    self.line.push_str(" inline");
                }
                let first = ast.first(d);
                if first != d {
                    self.line.push_str(" original ");
                    self.decl_ref(first);
                }
            }
            DeclKind::Using
            | DeclKind::NamespaceAlias
            | DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UsingEnum
            | DeclKind::UsingDirective => self.using_fields(d, n.kind()),
            DeclKind::LinkageSpec => {
                let lang = decls.scope(d).and_then(crate::decl::ScopeData::linkage_lang);
                self.line.push_str(if lang == Some(LinkageLang::C) { " C" } else { " C++" });
            }
            DeclKind::Friend => {
                if let FriendTarget::Type { ty, .. } = decls.friend_target(d) {
                    // `friend Ts...;` (P2893): clang prints the pattern,
                    // then `...`.
                    if let crate::types::TypeView::PackExpansion { pattern, .. } =
                        self.ast.types.view(ty.ty())
                    {
                        self.ty(pattern);
                        self.line.push_str("...");
                    } else {
                        self.ty(ty);
                    }
                }
            }
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => self.template_parm_fields(d, n),
            DeclKind::AccessSpec => {
                self.line.push_str(match n.misc().access() {
                    Access::Public => " public",
                    Access::Protected => " protected",
                    Access::Private => " private",
                    Access::None => "",
                });
            }
            _ => {
                self.name(d);
                if is_value_decl(n.kind()) {
                    self.opt_ty(n.ty());
                }
            }
        }
    }

    // ----- templates (spec/ast-dump.md §5) ---------------------------------

    /// A specialization's converted arguments; a partial specialization's
    /// canonical arguments and template parameters (a class's arguments
    /// first, a variable's parameters first, as clang).
    fn spec_children(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let ast = self.ast;
        if let Some((_, i)) = ast.spec_info(d) {
            for &a in ast.types.args(i.args) {
                kids.push((Node::Arg(a), None));
            }
        } else if let Some((_, p)) = ast.partial_spec_info(d) {
            let list = ast.templates.param_list(p.params);
            let mut params = Vec::new();
            for q in ast.lists.iter::<DeclId>(list.params) {
                params.push((Node::Decl(q), None));
            }
            if let Some(r) = list.requires {
                params.push((Node::Expr(r), None));
            }
            let var = ast.decls.var(d).is_some();
            if var {
                kids.append(&mut params);
            }
            // clang prints the converted (canonical) argument, an
            // expression as written.
            let written = ast.types.args(p.args);
            for (i, &a) in ast.types.args(p.canonical).iter().enumerate() {
                let a = match (a.view(), written.get(i)) {
                    (ArgView::Profile(_), Some(&w)) => w,
                    _ => a,
                };
                kids.push((Node::Arg(a), None));
            }
            kids.append(&mut params);
        }
    }

    /// clang's class of declaration `d` without `Decl`: a specialization's
    /// (`ClassTemplateSpecialization`, `VarTemplatePartialSpecialization`,
    /// ...) or its kind's name.
    fn class_name(&self, d: DeclId) -> &'static str {
        let kind = self.ast.decls.get(d).kind();
        match (kind, self.ast.spec_info(d).is_some(), self.ast.partial_spec_info(d).is_some()) {
            (DeclKind::CXXRecord, true, _) => "ClassTemplateSpecialization",
            (DeclKind::CXXRecord, _, true) => "ClassTemplatePartialSpecialization",
            (DeclKind::Var, true, _) => "VarTemplateSpecialization",
            (DeclKind::Var, _, true) => "VarTemplatePartialSpecialization",
            // A structured binding's hidden variable `e` (spec/ast.md).
            (DeclKind::Var, ..) if self.ast.decls.is_decomposition(d) => "Decomposition",
            _ => kind.name(),
        }
    }

    /// A variable template specialization's kind word (clang prints it
    /// after the type).
    fn var_spec_word(&self, d: DeclId) -> Option<&'static str> {
        if self.ast.partial_spec_info(d).is_some() {
            return Some("explicit_specialization");
        }
        Some(match self.ast.spec_info(d)?.1.kind {
            SpecKind::Undeclared | SpecKind::ImplicitInstantiation => "implicit_instantiation",
            SpecKind::ExplicitSpecialization => "explicit_specialization",
            SpecKind::ExplicitInstantiationDefinition => "explicit_instantiation_definition",
            SpecKind::ExplicitInstantiationDeclaration => "explicit_instantiation_declaration",
        })
    }

    /// A template decl's children: its parameters, the head's
    /// requires-clause, then the pattern (a concept: its constraint).
    fn template_children(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let ast = self.ast;
        let Some(info) = ast.template_info(d) else { return };
        let list = ast.templates.param_list(info.params);
        for p in ast.lists.iter::<DeclId>(list.params) {
            kids.push((Node::Decl(p), None));
        }
        if let Some(r) = list.requires {
            kids.push((Node::Expr(r), None));
        }
        if let Some(p) = info.pattern {
            kids.push((Node::Decl(p), None));
        }
        if let Some(c) = info.constraint {
            kids.push((Node::Expr(c), None));
        }
        // The specializations, in creation order (§5): an implicit
        // instantiation is printed in full once, under its template; an
        // explicit specialization or instantiation is a reference line
        // (its tree prints at its lexical position). A template first
        // declared by a friend declaration lists them under its first
        // declaration outside a class (as clang's JSON dump does). Every
        // other redeclaration not introduced by a friend declaration
        // lists each of them as a reference line.
        let owner = self.spec_owner(d) == d;
        if !owner && ast.decls.get(d).misc().friend() != FriendKind::None {
            return;
        }
        for &s in ast.templates.specs_of(ast.first(d)) {
            match ast.spec_info(s).map(|(_, i)| i.kind) {
                Some(_) if !owner => kids.push((Node::SpecRef(s), None)),
                Some(SpecKind::Undeclared | SpecKind::ImplicitInstantiation) => {
                    kids.push((Node::Decl(s), None));
                }
                Some(_) => kids.push((Node::SpecRef(s), None)),
                None => {}
            }
        }
    }

    /// The declaration of template `d` its specializations are listed
    /// under: the first one not introduced by a friend declaration, else
    /// the first.
    fn spec_owner(&self, d: DeclId) -> DeclId {
        let ast = self.ast;
        let first = ast.first(d);
        let Some(p) = ast.template_info(first).and_then(|i| i.pattern) else { return d };
        let mut redecls: Vec<DeclId> = ast.redecls_of(p).collect();
        redecls.reverse();
        let owner = redecls
            .iter()
            .filter_map(|&r| ast.described_template(r))
            .find(|&t| ast.decls.get(t).misc().friend() == FriendKind::None);
        owner.unwrap_or(first)
    }

    /// A template parameter's children: a template template parameter's
    /// own parameters, a type parameter's type-constraint, the default.
    fn template_parm_children(&self, d: DeclId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let ast = self.ast;
        let Some(p) = ast.template_parm(d) else { return };
        if let Some(l) = p.params {
            let list = ast.templates.param_list(l);
            for q in ast.lists.iter::<DeclId>(list.params) {
                kids.push((Node::Decl(q), None));
            }
            if let Some(r) = list.requires {
                kids.push((Node::Expr(r), None));
            }
        }
        if let Some(c) = p.constraint {
            kids.push((Node::Expr(c), None));
        }
        if let Some(&a) = ast.templates.defaults.get(d) {
            kids.push((Node::Arg(a), None));
        } else if self.inherited_default(d).is_some() {
            kids.push((Node::InheritedArg(d), None));
        }
    }

    /// The default argument template parameter `p` inherits: its owner's
    /// ([`crate::templates::TemplateTables::inherited_defaults`]).
    fn inherited_default(&self, p: DeclId) -> Option<&'a TemplateArg> {
        let o = *self.ast.templates.inherited_defaults.get(p)?;
        self.ast.templates.defaults.get(o)
    }

    /// ` [class|typename] ['ty'] depth D index I [...] [name]`.
    fn template_parm_fields(&mut self, d: DeclId, n: &crate::decl::DeclNode) {
        let Some(p) = self.ast.template_parm(d).copied() else {
            self.name(d);
            return;
        };
        match n.kind() {
            DeclKind::TemplateTypeParm => {
                self.line.push_str(if p.typename_kw { " typename" } else { " class" });
            }
            DeclKind::NonTypeTemplateParm => self.opt_ty(n.ty()),
            _ => {}
        }
        let _ = write!(self.line, " depth {} index {}", p.depth, p.index);
        if p.pack {
            self.line.push_str(" ...");
        }
        self.name(d);
    }

    /// `TemplateArgument type 'int'` / `expr` / `template` / `pack`.
    fn arg_line(&mut self, a: TemplateArg) {
        self.line.push_str("TemplateArgument");
        match a.view() {
            ArgView::Null => self.line.push_str(" null"),
            ArgView::Type(t) => {
                self.line.push_str(" type");
                self.ty(t);
            }
            ArgView::Expr { .. } => self.line.push_str(" expr"),
            ArgView::Template(_) => self.line.push_str(" template"),
            ArgView::TemplateExpansion { .. } => self.line.push_str(" template expansion"),
            ArgView::Pack(_) => self.line.push_str(" pack"),
            ArgView::Value { ty, value } => {
                // `value '<type>' <integer>` (§5); other values print
                // as clang's `printPretty` would need (WP-071).
                self.line.push_str(" value");
                self.ty(ty);
                match self.ast.consts.scalar(value) {
                    Some(crate::consts::Scalar::Int { bits, signed: true, .. }) => {
                        if let Some(v) = bits.to_i128() {
                            let _ = write!(self.line, " {v}");
                        }
                    }
                    Some(crate::consts::Scalar::Int { bits, .. }) => {
                        if let Some(v) = bits.to_u128() {
                            let _ = write!(self.line, " {v}");
                        }
                    }
                    Some(crate::consts::Scalar::Bool { value, .. }) => {
                        let _ = write!(self.line, " {}", u8::from(value));
                    }
                    _ => {}
                }
            }
            ArgView::Profile(_) => self.line.push_str(" value"),
        }
    }

    fn arg_children(&self, a: TemplateArg, kids: &mut Vec<(Node, Option<&'static str>)>) {
        match a.view() {
            ArgView::Expr { expr, .. } => kids.push((Node::Expr(expr), None)),
            ArgView::Pack(l) => {
                for &x in self.ast.types.args(l) {
                    kids.push((Node::Arg(x), None));
                }
            }
            _ => {}
        }
    }

    fn template_expr_children(&self, e: ExprId, kids: &mut Vec<(Node, Option<&'static str>)>) {
        let ast = self.ast;
        let n = ast.exprs.get(e);
        let targs = |kids: &mut Vec<(Node, Option<&'static str>)>| {
            if let Some(&l) = ast.templates.expr_targs.get(e) {
                for &a in ast.types.args(l) {
                    kids.push((Node::Arg(a), None));
                }
            }
        };
        let opt = |kids: &mut Vec<(Node, Option<&'static str>)>, w: u32| match ExprId::from_raw(w) {
            Some(c) => kids.push((Node::Expr(c), None)),
            None => kids.push((Node::Fixed("<<<NULL>>>"), None)),
        };
        match n.kind() {
            // clang's dumps print no explicit template arguments of a
            // `DependentScopeDeclRefExpr` (the wildcard arm) or
            // `CXXDependentScopeMemberExpr`.
            ExprKind::UnresolvedLookupExpr => targs(kids),
            ExprKind::CXXDependentScopeMemberExpr => {
                if let Some(b) = ExprId::from_raw(n.a()) {
                    kids.push((Node::Expr(b), None));
                }
            }
            ExprKind::CXXUnresolvedConstructExpr | ExprKind::ParenListExpr => {
                let l = n.a();
                if let Some(l) = ListId::from_raw(l) {
                    for c in ast.lists.iter::<ExprId>(l) {
                        kids.push((Node::Expr(c), None));
                    }
                }
            }
            ExprKind::PackExpansionExpr => opt(kids, n.a()),
            ExprKind::PackIndexingExpr => {
                opt(kids, n.a());
                opt(kids, n.b());
            }
            ExprKind::CXXFoldExpr => {
                kids.push((Node::Fixed("<<<NULL>>>"), None));
                opt(kids, n.a());
                opt(kids, n.b());
            }
            ExprKind::RequiresExpr => {
                if let Some(r) = ast.requires_of(e) {
                    for p in ast.lists.iter::<DeclId>(r.params) {
                        kids.push((Node::Decl(p), None));
                    }
                    for i in 0..ast.templates.requirements(r).len() {
                        kids.push((Node::Req(e, i as u32), None));
                    }
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(l) = crate::ids::ArgListId::from_raw(n.b()) {
                    for &a in ast.types.args(l) {
                        kids.push((Node::Arg(a), None));
                    }
                }
            }
            _ => {}
        }
    }

    fn requirement(&self, e: ExprId, i: u32) -> Option<Requirement> {
        let r = self.ast.requires_of(e)?;
        self.ast.templates.requirements(r).get(i as usize).copied()
    }

    /// `SimpleRequirement` / `TypeRequirement 'T'` / `CompoundRequirement
    /// [noexcept]` / `NestedRequirement`, each ` dependent` when so.
    fn req_line(&mut self, e: ExprId, i: u32) {
        let Some(r) = self.requirement(e, i) else { return };
        let dependent = match r {
            Requirement::Simple(x)
            | Requirement::Nested(x)
            | Requirement::Compound { expr: x, .. } => !self.ast.exprs.get(x).deps().is_none(),
            Requirement::Type(t, _) => self.ast.types.is_dependent(t),
        };
        match r {
            Requirement::Simple(_) => self.line.push_str("SimpleRequirement"),
            Requirement::Type(t, _) => {
                self.line.push_str("TypeRequirement");
                self.ty(t);
            }
            Requirement::Compound { noexcept, .. } => {
                self.line.push_str("CompoundRequirement");
                if noexcept.is_some() {
                    self.line.push_str(" noexcept");
                }
            }
            Requirement::Nested(_) => self.line.push_str("NestedRequirement"),
        }
        if dependent {
            self.line.push_str(" dependent");
        }
    }

    fn req_children(&self, e: ExprId, i: u32, kids: &mut Vec<(Node, Option<&'static str>)>) {
        match self.requirement(e, i) {
            Some(Requirement::Simple(x) | Requirement::Nested(x)) => {
                kids.push((Node::Expr(x), None));
            }
            Some(Requirement::Compound { expr, constraint, .. }) => {
                kids.push((Node::Expr(expr), None));
                if let Some(c) = constraint {
                    kids.push((Node::Expr(c), None));
                }
            }
            Some(Requirement::Type(..)) | None => {}
        }
    }

    /// The fields of a using-family declaration (spec/ast-dump.md §3).
    fn using_fields(&mut self, d: DeclId, kind: DeclKind) {
        let ast = self.ast;
        match kind {
            DeclKind::Using => {
                self.line.push(' ');
                if let Some(q) = ast.using_qualifier(d) {
                    write_nns(&ast.types, &self.names, q, &mut self.line);
                }
                self.names.write_name(d, &mut self.line);
                return;
            }
            DeclKind::NamespaceAlias => self.name(d),
            DeclKind::UnresolvedUsingTypename => {
                self.line.push(' ');
                self.names.write_name(d, &mut self.line);
                return;
            }
            // clang's JSON `name` is the unqualified member name (a
            // constructor's is its canonical class type).
            DeclKind::UnresolvedUsingValue => {
                self.line.push(' ');
                if let crate::names::DeclNameView::Constructor(t) =
                    ast.names.view(ast.decls.get(d).name())
                {
                    let opts = PrintOptions { full_scope: false, ..PrintOptions::CANONICAL };
                    write_type(&ast.types, &self.names, QualType::unqual(t), opts, &mut self.line);
                } else {
                    self.names.write_name(d, &mut self.line);
                }
                return;
            }
            _ => {}
        }
        if let Some(t) = ast.using_target(d) {
            self.line.push(' ');
            self.decl_ref(t);
        }
    }

    fn base_line(&mut self, r: DeclId, i: u32) {
        let Some(b) = self.ast.decls.bases(r, &self.ast.lists).nth(i as usize).copied() else {
            return;
        };
        if b.is_virtual {
            self.line.push_str("virtual ");
        }
        // clang prints the semantic access: a defaulted one is `private`
        // in a `class`, `public` otherwise ([class.access.base]/2).
        let class = self.ast.decls.record(r).is_some_and(|r| r.tag == TagKind::Class);
        self.line.push_str(match b.access {
            Access::Protected => "protected ",
            Access::Private => "private ",
            Access::None if class => "private ",
            Access::Public | Access::None => "public ",
        });
        self.bare_ty(b.ty);
        if b.pack_expansion {
            self.line.push_str("...");
        }
    }

    /// An association of a `GenericSelectionExpr`: `case 'T' [selected]`
    /// or `default [selected]` (clang `TextNodeDumper::Visit(
    /// GenericSelectionExpr::ConstAssociation)`; no id or location, as
    /// clang prints none).
    fn generic_assoc_line(&mut self, e: ExprId, i: u32) {
        let exprs = &self.ast.exprs;
        let Some(a) = exprs.generic_assocs(e, &self.ast.lists).get(i as usize).copied() else {
            return;
        };
        match a.ty {
            Some(t) => {
                self.line.push_str("case");
                self.ty(t);
            }
            None => self.line.push_str("default"),
        }
        if exprs.selected_operand(e) == Some(a.expr) {
            self.line.push_str(" selected");
        }
    }

    /// clang's `CXXCtorInitializer` line: the member (`Field 'm' 'int'`),
    /// the base class (`'B'`) or the delegated-to class (`'D'`).
    fn ctor_init_line(&mut self, c: DeclId, i: u32) {
        self.line.push_str("CXXCtorInitializer");
        let Some(ci) = self.ast.ctor_inits(c).nth(i as usize).copied() else { return };
        match ci.kind {
            CtorInitKind::Field => {
                self.line.push(' ');
                self.decl_ref(DeclId::new(ci.target));
            }
            // clang's `getAnyMember`: the last field of the chain.
            CtorInitKind::IndirectField => {
                let d = DeclId::new(ci.target);
                let leaf = self.ast.lists.iter::<DeclId>(self.ast.indirect_field_chain(d)).last();
                self.line.push(' ');
                self.decl_ref(leaf.unwrap_or(d));
            }
            CtorInitKind::Base | CtorInitKind::VirtualBase => {
                self.ty(QualType::unqual(TypeId::new(ci.target)));
            }
            CtorInitKind::Delegating => self.ty(self.ast.exprs.get(ci.init).ty()),
        }
    }

    /// `Overrides: [ B::f 'int ()', C::f 'int ()' ]` (clang names each
    /// method by its class's simple name; the type is sugared only).
    fn overrides_line(&mut self, d: DeclId) {
        let ast = self.ast;
        self.line.push_str("Overrides: [ ");
        for (k, m) in ast.overridden_methods(d).enumerate() {
            if k > 0 {
                self.line.push_str(", ");
            }
            if let Some(p) = ast.decls.get(m).ctx() {
                self.names.write_name(p, &mut self.line);
            }
            self.line.push_str("::");
            self.names.write_name(m, &mut self.line);
            self.id('d', m.raw());
            if let Some(t) = ast.decls.get(m).ty() {
                self.line.push_str(" '");
                write_type(&ast.types, &self.names, t, PrintOptions::SUGARED, &mut self.line);
                self.line.push('\'');
            }
        }
        self.line.push_str(" ]");
    }

    /// One annotation: the frozen underlying constant and its type, or
    /// `dependent` (the operand follows as a child).
    fn annot_line(&mut self, a: crate::annot::AnnId) {
        let n = *self.ast.annots.get(a);
        self.line.push_str("CXX26AnnotationAttr");
        self.id('n', a.index());
        self.loc(n.loc);
        self.ty(n.written_type);
        match n.value {
            Some(v) => self.value(v),
            None => self.line.push_str(" dependent"),
        }
    }

    /// clang's `AvailabilityAttr` arguments: the platform, the three
    /// versions (`0` for none), `Unavailable`, the message, `Strict`, the
    /// replacement and the priority (WP-4306).
    fn availability_args(&mut self, node: &crate::attr::AttrNode) {
        use crate::availability::Availability;
        let Some(av) = Availability::of_list(&self.ast.lists, node.b) else { return };
        let syms = self.ast.symbols();
        let text = |s: Option<kiln_source::symbol::Symbol>| s.map_or("", |s| syms.as_str(s));
        let platform = syms.as_str(kiln_source::symbol::Symbol::from_index(node.a));
        let _ = write!(
            self.line,
            " {platform} {} {} {}{} \"{}\"{} \"{}\" {}",
            av.introduced,
            av.deprecated,
            av.obsoleted,
            if av.unavailable { " Unavailable" } else { "" },
            text(av.message),
            if av.strict { " Strict" } else { "" },
            text(av.replacement),
            u8::from(node.flags & crate::attr::AttrNode::AVAIL_PRAGMA != 0),
        );
    }

    fn attr_line(&mut self, a: AttrId) {
        let node = *self.ast.attrs.get(a);
        if let Some(name) = attrs::class_name(&node) {
            self.line.push_str(name);
            self.line.push_str("Attr");
            self.id('a', a.raw());
        } else {
            self.line.push_str("UnknownAttr");
            self.id('a', a.raw());
            let _ = write!(self.line, " kind={}", node.kind.0);
        }
        self.loc(node.loc);
        if node.flags & 2 != 0 {
            self.line.push_str(" Inherited");
        }
        if node.flags & 1 != 0 {
            self.line.push_str(" Implicit");
        }
        if node.kind == AttrKind::AVAILABILITY {
            self.availability_args(&node);
        }
        if node.kind == AttrKind::ASM_LABEL
            && let Some(l) = StringLitId::from_raw(node.a)
        {
            // clang prints the label's bytes unescaped.
            self.line.push_str(" \"");
            self.line.push_str(&String::from_utf8_lossy(self.ast.strings.bytes(l)));
            self.line.push_str("\" IsLiteralLabel");
        }
        if matches!(
            node.kind,
            AttrKind::TARGET
                | AttrKind::TARGET_VERSION
                | AttrKind::ALIAS
                | AttrKind::IFUNC
                | AttrKind::SECTION
        ) && let Some(l) = StringLitId::from_raw(node.a)
        {
            // `SectionAttr` has two spellings (GNU `section`, `__declspec(
            // allocate)`), so clang names the one written.
            if node.kind == AttrKind::SECTION {
                self.line.push_str(" section");
            }
            self.line.push_str(" \"");
            self.line.push_str(&String::from_utf8_lossy(self.ast.strings.bytes(l)));
            self.line.push('"');
        }
        if node.kind == AttrKind::ERROR
            && let Some(l) = StringLitId::from_raw(node.a)
        {
            // clang names the spelling, then the message.
            let warning = node.flags & crate::attr::AttrNode::ERROR_IS_WARNING != 0;
            self.line.push_str(if warning { " warning \"" } else { " error \"" });
            self.line.push_str(&String::from_utf8_lossy(self.ast.strings.bytes(l)));
            self.line.push('"');
        }
        if node.kind == AttrKind::WEAKREF {
            // clang keeps the target in the `AliasAttr`.
            self.line.push_str(" \"\"");
        }
        if node.kind == AttrKind::BUILTIN || node.kind == AttrKind::MIN_VECTOR_WIDTH {
            let _ = write!(self.line, " {}", node.a);
        }
        if node.kind == AttrKind::FORMAT {
            // kiln_sema's archetype numbering; only `printf`, `strftime`
            // and `scanf` are told apart.
            let arch = match node.a {
                2 => "strftime",
                3 => "scanf",
                _ => "printf",
            };
            let _ = write!(self.line, " {arch} {} {}", node.b & 0xffff, node.b >> 16);
        }
        if matches!(node.kind, AttrKind::VISIBILITY | AttrKind::TYPE_VISIBILITY) {
            self.line.push_str(match node.visibility() {
                0 => " Default",
                1 => " Hidden",
                _ => " Protected",
            });
        }
    }

    // -------------------------------------------------------------------
    // statements
    // -------------------------------------------------------------------

    fn stmt_line(&mut self, s: StmtId) {
        let stmts = &self.ast.stmts;
        let n = *stmts.get(s);
        let _ = write!(self.line, "{:?}", n.kind());
        self.id('s', s.raw());
        self.loc(n.loc());
        match n.kind() {
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                self.flags(&[
                    (i.init.is_some(), " has_init"),
                    (i.cond_var.is_some(), " has_var"),
                    (i.els.is_some(), " has_else"),
                ]);
                self.line.push_str(match stmts.if_kind(s) {
                    IfKind::Ordinary => "",
                    IfKind::Constexpr => " constexpr",
                    IfKind::Consteval => " consteval",
                    IfKind::NotConsteval => " !consteval",
                });
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                self.flags(&[(w.init.is_some(), " has_init"), (w.cond_var.is_some(), " has_var")]);
            }
            StmtKind::CaseStmt => {
                if stmts.case_data(s).rhs.is_some() {
                    self.line.push_str(" gnu_range");
                }
            }
            StmtKind::WhileStmt => {
                let l = *stmts.loop_data(s);
                self.flags(&[(l.cond_var.is_some(), " has_var")]);
            }
            StmtKind::ForStmt => {
                let l = *stmts.loop_data(s);
                self.flags(&[
                    (l.init.is_some(), " has_init"),
                    (l.cond_var.is_some(), " has_var"),
                    (l.cond.is_some(), " has_cond"),
                    (l.inc.is_some(), " has_inc"),
                ]);
            }
            StmtKind::CXXForRangeStmt => {
                self.flags(&[(stmts.range_for_data(s).init.is_some(), " has_init")]);
            }
            StmtKind::CXXExpansionStmt => {
                self.line.push(' ');
                self.line.push_str(stmts.expansion_form(s).name());
                self.flags(&[
                    (stmts.expansion_data(s).init.is_some(), " has_init"),
                    (stmts.expansion_expanded(s), " expanded"),
                ]);
            }
            StmtKind::LabelStmt | StmtKind::GotoStmt => {
                // clang prints the label's name (and, for a `GotoStmt`, the
                // label's address).
                let d = stmts.label_decl(s);
                self.line.push_str(" '");
                self.names.write_name(d, &mut self.line);
                self.line.push('\'');
            }
            StmtKind::ContractAssertStmt => {
                self.line.push(' ');
                self.line.push_str(stmts.contract_kind(s).name());
            }
            StmtKind::ReturnStmt => {
                if let Some(v) = stmts.return_nrvo(s) {
                    self.line.push_str(" nrvo_candidate(");
                    self.decl_ref(v);
                    self.line.push(')');
                }
            }
            _ => {}
        }
    }

    fn flags(&mut self, flags: &[(bool, &str)]) {
        for &(on, word) in flags {
            if on {
                self.line.push_str(word);
            }
        }
    }

    // -------------------------------------------------------------------
    // expressions
    // -------------------------------------------------------------------

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per expression kind, as clang's TextNodeDumper"
    )]
    fn expr_line(&mut self, e: ExprId) {
        let ast = self.ast;
        let exprs = &ast.exprs;
        let n = *exprs.get(e);
        let kind = n.kind();
        let _ = write!(self.line, "{kind:?}");
        self.id('e', e.raw());
        self.loc(n.loc());
        if kind == ExprKind::StringLiteral && exprs.string_kind(e) == StringKind::Unevaluated {
            self.line.push_str(" unevaluated ");
            ast.strings.write_literal(exprs.string_lit(e), &mut self.line);
            return;
        }
        // A type-dependent pseudo-destructor call (and a parenthesized
        // one) is `void` in clang's AST ([expr.call]/5); kiln types it
        // dependent so its uses wait for instantiation (spec/ast-dump.md
        // §3).
        let ty = if n.ty() == QualType::DEPENDENT && {
            let strip = |mut c: ExprId| {
                while exprs.get(c).kind() == ExprKind::ParenExpr {
                    c = exprs.operand(c);
                }
                c
            };
            let c = strip(e);
            exprs.get(c).kind() == ExprKind::CallExpr
                && exprs.get(strip(exprs.callee(c))).kind() == ExprKind::CXXPseudoDestructorExpr
        } {
            QualType::VOID
        } else {
            n.ty()
        };
        self.ty(ty);
        if n.deps().contains(ExprDeps::ERROR) {
            self.line.push_str(" contains-errors");
        }
        match n.value_category() {
            ValueCategory::PRValue => {}
            ValueCategory::LValue => self.line.push_str(" lvalue"),
            ValueCategory::XValue => self.line.push_str(" xvalue"),
        }
        match n.object_kind() {
            ObjectKind::Ordinary => {}
            ObjectKind::BitField => self.line.push_str(" bitfield"),
            ObjectKind::VectorComponent => self.line.push_str(" vectorcomponent"),
        }
        match kind {
            ExprKind::IntegerLiteral => match exprs.int_value(e) {
                Some(v) => {
                    let _ = write!(self.line, " {v}");
                }
                None => {
                    if let Some(c) = exprs.literal_const(e) {
                        self.line.push(' ');
                        self.names.write_dump_value(c, &mut self.line);
                    }
                }
            },
            ExprKind::CharacterLiteral => {
                let _ = write!(self.line, " {}", exprs.char_value(e));
            }
            ExprKind::FloatingLiteral => {
                if let Some(c) = exprs.literal_const(e) {
                    self.line.push(' ');
                    self.names.write_dump_value(c, &mut self.line);
                }
            }
            ExprKind::StringLiteral => {
                self.line.push(' ');
                ast.strings.write_literal(exprs.string_lit(e), &mut self.line);
            }
            _ => {}
        }
        // The builtin-macro literal table (spec/ast.md §22.5): empty
        // unless recorded, so no other dump changes.
        if let Some(b) = ast.literal_builtin(e) {
            self.line.push_str(" from ");
            self.line.push_str(b.name());
        }
        match kind {
            ExprKind::PredefinedExpr => {
                self.line.push(' ');
                self.line.push_str(exprs.predefined_kind(e).spelling());
            }
            ExprKind::CXXBoolLiteralExpr => {
                self.line.push_str(if exprs.bool_value(e) { " true" } else { " false" });
            }
            ExprKind::DeclRefExpr => {
                self.line.push(' ');
                self.decl_ref(exprs.decl(e));
                if let Some(found) = exprs.decl_ref_extra(e).and_then(|x| x.found_decl) {
                    self.line.push_str(" (");
                    self.decl_ref(found);
                    self.line.push(')');
                }
                // `refers_to_enclosing_variable_or_capture` is not printed:
                // clang's JSON dump, the oracle's source, omits it.
                self.non_odr_use(exprs.non_odr_use(e));
                if n.has(ExprFlags::IMMEDIATE_ESCALATING) {
                    self.line.push_str(" immediate-escalating");
                }
            }
            // clang `VisitAddrLabelExpr`: the label's name and address.
            ExprKind::AddrLabelExpr => {
                let d = exprs.addr_label(e);
                self.line.push(' ');
                self.names.write_name(d, &mut self.line);
                self.id('d', d.raw());
            }
            // clang `VisitExtVectorElementExpr`: the accessor.
            ExprKind::ExtVectorElementExpr => {
                self.line.push(' ');
                self.line.push_str(self.ast.symbols().as_str(exprs.ext_vector_accessor(e)));
            }
            ExprKind::MemberExpr => {
                self.line.push_str(if n.has(ExprFlags::ARROW) { " ->" } else { " ." });
                let m = exprs.decl(e);
                self.names.write_name(m, &mut self.line);
                self.id('d', m.raw());
                self.non_odr_use(exprs.non_odr_use(e));
            }
            ExprKind::CallExpr => {
                if n.has(ExprFlags::ADL) {
                    self.line.push_str(" adl");
                }
            }
            ExprKind::CXXOperatorCallExpr => {
                let _ = write!(self.line, " '{}'", exprs.operator_call_op(e).spelling());
                if n.has(ExprFlags::ADL) {
                    self.line.push_str(" adl");
                }
            }
            ExprKind::UnaryOperator => {
                let op = exprs.unary_op(e);
                self.line.push_str(if op.is_postfix() { " postfix '" } else { " prefix '" });
                self.line.push_str(op.spelling());
                self.line.push('\'');
                if n.has(ExprFlags::CANNOT_OVERFLOW) {
                    self.line.push_str(" cannot overflow");
                }
            }
            ExprKind::BinaryOperator => {
                let _ = write!(self.line, " '{}'", exprs.binary_op(e).spelling());
            }
            ExprKind::CompoundAssignOperator => {
                let _ = write!(self.line, " '{}' ComputeLHSTy=", exprs.binary_op(e).spelling());
                let x = *exprs.compound_assign(e);
                self.bare_ty(x.lhs_ty);
                self.line.push_str(" ComputeResultTy=");
                self.bare_ty(x.result_ty);
            }
            k if k.is_cast() => {
                let named = match k {
                    ExprKind::CXXStaticCastExpr => Some(" static_cast<"),
                    ExprKind::CXXDynamicCastExpr => Some(" dynamic_cast<"),
                    ExprKind::CXXConstCastExpr => Some(" const_cast<"),
                    ExprKind::CXXReinterpretCastExpr => Some(" reinterpret_cast<"),
                    ExprKind::CXXFunctionalCastExpr => Some(" functional cast to "),
                    _ => None,
                };
                if let Some(head) = named {
                    self.line.push_str(head);
                    match exprs.cast_written_type(e) {
                        Some(w) => write_type(
                            &self.ast.types,
                            &self.names,
                            w,
                            PrintOptions::SUGARED,
                            &mut self.line,
                        ),
                        None => self.written_cast_type(n.ty(), n.value_category()),
                    }
                    if k != ExprKind::CXXFunctionalCastExpr {
                        self.line.push('>');
                    }
                }
                let _ = write!(self.line, " <{}", exprs.cast_kind(e).spelling());
                if let Some(path) = exprs.cast_path(e) {
                    self.base_path(path);
                }
                self.line.push('>');
                if k == ExprKind::ImplicitCastExpr && n.has(ExprFlags::PART_OF_EXPLICIT_CAST) {
                    self.line.push_str(" part_of_explicit_cast");
                }
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                if let Some(t) = ast.decls.get(exprs.constructor(e)).ty() {
                    self.ty(t);
                }
                let info = exprs.construct_info(e);
                self.flags(&[
                    (info.list, " list"),
                    (info.std_init_list, " std::initializer_list"),
                    (info.zeroing, " zeroing"),
                    (info.immediate_escalating, " immediate-escalating"),
                ]);
            }
            ExprKind::MaterializeTemporaryExpr => {
                if let Some(t) = exprs.lifetime_extended_temporary(e)
                    && let Some(l) = ast.decls.lifetime_extended(t)
                {
                    self.line.push_str(" extended by ");
                    self.decl_ref(l.extending);
                }
            }
            ExprKind::CXXBindTemporaryExpr => self.line.push_str(" (CXXTemporary)"),
            // clang 19 always rebuilds a default member initializer.
            ExprKind::CXXDefaultInitExpr => self.line.push_str(" has rewritten init"),
            ExprKind::CXXDefaultArgExpr if exprs.default_arg_rewritten(e).is_some() => {
                self.line.push_str(" has rewritten init");
            }
            ExprKind::CXXThisExpr => {
                if exprs.this_is_implicit(e) {
                    self.line.push_str(" implicit");
                }
                self.line.push_str(" this");
            }
            // clang `TextNodeDumper::VisitGenericSelectionExpr`; the type
            // operand of `_Generic(type-name, ...)` is a type-tree child in
            // clang, a field here (as `CXXTypeidExpr`'s).
            ExprKind::GenericSelectionExpr => {
                if exprs.selected_operand(e).is_none() {
                    self.line.push_str(" result_dependent");
                }
                if let GenericControl::Type(t, _) = exprs.generic_control(e, &ast.lists) {
                    self.line.push_str(" type_operand=");
                    self.bare_ty(t);
                }
            }
            ExprKind::CXXTypeidExpr => {
                if let crate::expr::TypeidOperand::Type(t) = exprs.typeid_operand(e) {
                    self.line.push_str(" type_operand=");
                    self.bare_ty(t);
                }
            }
            // kiln: the reflectee's kind and its stable form
            // (spec/reflection-repr.md §5); `dependent` before
            // instantiation.
            ExprKind::CXXReflectExpr if exprs.reflect_dependent_name(e).is_some() => {
                self.line.push_str(" name dependent");
            }
            ExprKind::CXXReflectExpr => {
                let r = ast.reflect_operand(e);
                self.line.push(' ');
                self.line.push_str(r.kind_name());
                if let Some(id) = exprs.reflect_value(e) {
                    self.line.push(' ');
                    crate::consts::PrintEnv::reflection(ast, id, &mut self.line);
                } else {
                    self.line.push_str(" dependent");
                    if let crate::reflect::Reflectee::Type(t) = r {
                        self.ty(t);
                    }
                }
            }
            // kiln: a dependent splice (spec/ast-dump.md §3); `.`/`->`
            // for a member splice.
            ExprKind::CXXSpliceExpr => {
                if let Some((_, arrow)) = exprs.splice_base(e) {
                    self.line.push_str(if arrow { " ->" } else { " ." });
                }
            }
            // clang prints only the trait; kiln adds the type operands.
            ExprKind::TypeTraitExpr => {
                self.line.push(' ');
                self.line.push_str(exprs.type_trait(e).spelling());
                for t in ast.lists.iter::<QualType>(exprs.type_trait_args(e)) {
                    self.ty(t);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                self.line.push(' ');
                self.line.push_str(exprs.type_trait(e).spelling());
                self.ty(exprs.array_trait_type(e));
            }
            ExprKind::ExpressionTraitExpr => {
                self.line.push(' ');
                self.line.push_str(exprs.type_trait(e).spelling());
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                self.line.push(' ');
                self.line.push_str(exprs.trait_kind(e).spelling());
                if let Some(t) = exprs.trait_type_arg(e) {
                    self.ty(t);
                }
            }
            ExprKind::InitListExpr => {
                if let Some(f) = exprs.init_list(e).union_field {
                    self.line.push_str(" field=");
                    self.names.write_name(f, &mut self.line);
                    self.id('d', f.raw());
                }
            }
            ExprKind::ConstantExpr => {
                // A `void` invocation's stand-in value is not shown (clang
                // stores none), nor a glvalue's address (clang prints no
                // `LValue` result). One of a default argument or
                // initializer shows its value at the use (CWG 2631).
                if let Some(v) = exprs.constant_value(e).or_else(|| self.use_value(e))
                    && !exprs.constant_value_hidden(e)
                    && !ast.types.is_void(n.ty())
                    && !n.value_category().is_glvalue()
                {
                    self.value(v);
                }
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                self.line.push_str(if n.aux() & 1 != 0 { " ->" } else { " ." });
                let mut t = String::new();
                AstNames::new(ast).write_decl_name_value(ast.dependent_member_name(e), &mut t);
                self.line.push_str(&t);
            }
            ExprKind::UnresolvedLookupExpr => {
                self.line.push_str(if n.aux() != 0 { " (ADL) = '" } else { " (no ADL) = '" });
                let mut t = String::new();
                AstNames::new(ast).write_decl_name_value(ast.unresolved_name(e), &mut t);
                self.line.push_str(&t);
                self.line.push('\'');
                if ast.unresolved_decls(e).is_empty() {
                    self.line.push_str(" empty");
                }
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                if n.aux() != 0 {
                    self.line.push_str(" list");
                }
            }
            ExprKind::SizeOfPackExpr => {
                if let Some(d) = DeclId::from_raw(n.a()) {
                    self.name(d);
                }
            }
            // clang's `VisitRequiresExpr`: the value of a non-dependent one.
            ExprKind::RequiresExpr => match exprs.satisfied(e) {
                Some(true) => self.line.push_str(" satisfied"),
                Some(false) => self.line.push_str(" unsatisfied"),
                None => {}
            },
            ExprKind::CXXNewExpr | ExprKind::CXXDeleteExpr => {
                if n.has(ExprFlags::GLOBAL) {
                    self.line.push_str(" global");
                }
                if n.has(ExprFlags::ARRAY_FORM) {
                    self.line.push_str(" array");
                }
                let f = if kind == ExprKind::CXXNewExpr {
                    exprs.new_extra(e).operator_new
                } else {
                    exprs.operator_delete(e)
                };
                if let Some(f) = f {
                    self.line.push(' ');
                    self.decl_ref(f);
                }
            }
            _ => {}
        }
    }

    /// The type a named or functional cast wrote: the expression type,
    /// as a reference for a glvalue (clang's `getTypeAsWritten`, sugared,
    /// unquoted).
    fn written_cast_type(&mut self, t: QualType, vk: ValueCategory) {
        let r = match vk {
            ValueCategory::PRValue => "",
            ValueCategory::LValue => "&",
            ValueCategory::XValue => "&&",
        };
        // A reference to an array is spelled around its declarator:
        // `int (&&)[3]` (the printer parenthesizes a function's own
        // declarator, `void (&)()`, and a pointer's, `int (*&)[3]`).
        let paren = !r.is_empty()
            && matches!(
                self.ast.types.kind(t.ty()),
                TypeKind::ConstantArray
                    | TypeKind::IncompleteArray
                    | TypeKind::VariableArray
                    | TypeKind::DependentSizedArray
            );
        let placeholder = if paren { format!("({r})") } else { r.to_owned() };
        write_declarator(
            &self.ast.types,
            &self.names,
            t,
            PrintOptions::SUGARED,
            &placeholder,
            &mut self.line,
        );
    }

    /// clang's `dumpBasePath`: ` (B -> virtual V)`, each step the base's
    /// simple name.
    fn base_path(&mut self, path: ListId) {
        let ast = self.ast;
        let steps = ast.lists.get(path);
        if steps.is_empty() {
            return;
        }
        self.line.push_str(" (");
        for (k, &i) in steps.iter().enumerate() {
            if k > 0 {
                self.line.push_str(" -> ");
            }
            let b = ast.decls.base_spec(i);
            if b.is_virtual {
                self.line.push_str("virtual ");
            }
            if let Some(r) = ast.types.as_record(b.ty) {
                self.names.write_name(r, &mut self.line);
            }
        }
        self.line.push(')');
    }

    fn non_odr_use(&mut self, u: NonOdrUse) {
        if u != NonOdrUse::None {
            self.line.push(' ');
            self.line.push_str(u.spelling());
        }
    }
}

/// clang's `ValueDecl`s: the declarations whose type a reference prints.
/// The template expression kinds of spec/sema-templates.md §2.4.
fn is_template_expr(k: ExprKind) -> bool {
    matches!(
        k,
        ExprKind::DependentScopeDeclRefExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::CXXDependentScopeMemberExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::ParenListExpr
            | ExprKind::PackExpansionExpr
            | ExprKind::CXXFoldExpr
            | ExprKind::RequiresExpr
            | ExprKind::ConceptSpecializationExpr
    )
}

fn is_value_decl(k: DeclKind) -> bool {
    use crate::decl::PayloadClass as P;
    matches!(k.payload(), P::Function | P::Var | P::Field | P::Enumerator | P::Param)
        || matches!(
            k,
            DeclKind::Binding
                | DeclKind::NonTypeTemplateParm
                | DeclKind::IndirectField
                | DeclKind::TemplateParamObject
        )
}
