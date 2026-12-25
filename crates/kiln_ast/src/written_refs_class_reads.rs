//! The class definitions a key or an entity read (spec/ast.md §18.14.11,
//! WP-5834).
//!
//! A trait, an exception specification, a conversion or an initialization
//! can read a class that no row of its holder names: `noexcept(T())` with
//! `Y<int>` for `T` depends on the constructor that `Y`'s specialization
//! declares, and the key names only its own arguments. The list says which
//! definitions were read, so that a consumer goes on to the rows those hold
//! (`in=` the class). Sema fills it at the end of the unit from its graph of
//! waits, which snapshots and images carry; the list itself is not carried.

use std::fmt::Write as _;

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::decl::DeclKind;
use crate::expr::{BinaryOp, ExprKind};
use crate::ids::DeclId;
use crate::templates::{PartialSpecInfo, SpecKind};
use crate::types::{TypeNames as _, write_arg_list};

use super::{SubstKeyId, WrittenRefs};

/// Who read a class definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClassReader {
    /// A committed key.
    Key(SubstKeyId),
    /// The declaration of an entity (or the definition of a class).
    Declaration(DeclId),
    /// The exception specification of a function.
    ExceptionSpec(DeclId),
    /// The body of a function.
    Body(DeclId),
}

/// The definitions read, by reader (transient: filled when the unit ends).
#[derive(Clone, Debug, Default)]
pub(super) struct ClassReads {
    lists: FxHashMap<ClassReader, Vec<DeclId>>,
    /// The keys charged for a definition with a miss of its own.
    missed: FxHashSet<SubstKeyId>,
    causes: FxHashMap<(ClassReader, DeclId), u8>,
}

/// Measurement: 0 = the guard of WP-5834, 1 = the new guard, 2 = with causes.
pub fn trial_mode() -> u32 {
    static MODE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        std::env::var("KILN_TRIAL").ok().and_then(|s| s.parse().ok()).unwrap_or(1)
    })
}

impl WrittenRefs {
    /// The classes whose definitions `reader` read and that a template has a
    /// say in, each once: specializations, members of them, and classes
    /// written outside templates that are made from one. Complete when the
    /// unit has ended.
    pub fn class_reads(&self, reader: ClassReader) -> &[DeclId] {
        self.subst.class_reads.lists.get(&reader).map_or(&[], Vec::as_slice)
    }

    /// Whether key `id` was charged because a class definition it read has a
    /// miss of its own.
    pub fn missed_in_class(&self, id: SubstKeyId) -> bool {
        self.subst.class_reads.missed.contains(&id)
    }

    /// Whether a template has a say in the definition of class `d`, so that a
    /// read of it needs a record.
    pub fn class_needs_record(&self, ast: &crate::Ast, d: DeclId) -> bool {
        !super::subst::class_closed(ast, d)
    }

    /// Replaces every list of definitions read (the end of the unit).
    pub fn set_class_reads(&mut self, lists: Vec<(ClassReader, Vec<DeclId>)>) {
        self.subst.class_reads.lists = lists.into_iter().collect();
    }

    /// Measurement.
    pub fn set_class_causes(&mut self, causes: Vec<(ClassReader, DeclId, u8)>) {
        for (r, d, w) in causes {
            *self.subst.class_reads.causes.entry((r, d)).or_default() |= w;
        }
    }

    /// Notes that the charge of key `id` comes from a class definition.
    pub fn note_missed_in_class(&mut self, id: SubstKeyId) {
        self.subst.class_reads.missed.insert(id);
    }

    /// The lines of key `id`: `reads-class=<class>` with the definition that
    /// the class has, sorted, and for a charge that comes from one of them
    /// `miss-at=<pos> reason=miss-in-class`, the position that of the key's
    /// template.
    pub(super) fn dump_key_class_reads(
        &self,
        id: SubstKeyId,
        key: &str,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        body: &mut String,
    ) {
        for class in self.class_read_names(ClassReader::Key(id), ast, canon, pos) {
            let _ = writeln!(body, "keys  {key} reads-class={class}");
        }
        if self.missed_in_class(id) {
            let at = pos(ast.decls.get(self.subst_key(id).template).loc());
            let _ = writeln!(body, "keys  {key} miss-at={at} reason=miss-in-class");
        }
    }

    /// The block after the keys: `reads-class  in=<entity> part=<part>
    /// class=<class>` for every entity with a list, sorted.
    pub(super) fn dump_entity_class_reads(
        &self,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let mut lines = Vec::new();
        for &reader in self.subst.class_reads.lists.keys() {
            let (d, part) = match reader {
                ClassReader::Key(_) => continue,
                ClassReader::Declaration(d) => (d, "declaration"),
                ClassReader::ExceptionSpec(d) => (d, "noexcept"),
                ClassReader::Body(d) => (d, "body"),
            };
            let mut head = String::from("reads-class  in=");
            Self::write_spec_decl(d, ast, canon, pos, &mut head);
            for class in self.class_read_names(reader, ast, canon, pos) {
                lines.push(format!("{head} part={part} class={class}\n"));
            }
        }
        lines.sort();
        lines.dedup();
        out.extend(lines);
    }

    fn class_read_names(
        &self,
        reader: ClassReader,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
    ) -> Vec<String> {
        let mut names: Vec<String> = self
            .class_reads(reader)
            .iter()
            .map(|&d| {
                let mut s = String::new();
                Self::write_spec_decl(d, ast, canon, pos, &mut s);
                write_chosen_definition(d, ast, &mut s);
                let why = self.subst.class_reads.causes.get(&(reader, d)).copied().unwrap_or(0);
                let plain = match reader {
                    ClassReader::Key(_) => "key",
                    ClassReader::Declaration(e) | ClassReader::ExceptionSpec(e) | ClassReader::Body(e)
                        if ast.spec_info(e).is_some() || ast.instantiated_from(e).is_some() || ast.member_spec_info(e).is_some() => "inst",
                    _ => "plain",
                };
                if trial_mode() == 2 && !self.class_needs_record(ast, d) {
                    let undef = ast.definition_unaudited(d).is_none();
                    let _ = write!(s, " CLOSED cause={why} reader={plain} undef={undef}");
                }
                s
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

/// ` from=<definition>`: which definition of its template class `d` has. A
/// member class has that of the specialization around it. Nothing for a class
/// that is no specialization and is in none.
fn write_chosen_definition(d: DeclId, ast: &crate::Ast, out: &mut String) {
    let explicit = |kind| kind == SpecKind::ExplicitSpecialization;
    let is_class = |c: DeclId| {
        let kind = ast.decls.get(c).kind();
        matches!(kind, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
    };
    let mut at = d;
    let chosen = loop {
        if let Some((_, info)) = ast.spec_info(at) {
            break (!explicit(info.kind)).then_some(info);
        }
        if ast.member_spec_info(at).is_some_and(|(_, info)| explicit(info.kind)) {
            break None;
        }
        match ast.decls.get(at).ctx() {
            Some(around) if is_class(around) => at = around,
            _ => return,
        }
    };
    out.push_str(" from=");
    match chosen {
        _ if ast.definition_unaudited(d).is_none() => out.push_str("undefined"),
        None => out.push_str("explicit"),
        Some(info) if info.from_args.is_none() => out.push_str("primary"),
        Some(info) => {
            out.push_str("partial:");
            if let Some((_, partial)) = ast.partial_spec_info(info.from) {
                write_partial_head(partial, ast, out);
            }
        }
    }
}

/// `<T *, void> constraint=C<T> && sizeof(T) == 4`: the arguments of a partial
/// specialization and the constraints of its head, as written and on one line.
/// Two that have the same arguments differ in their constraints.
fn write_partial_head(partial: &PartialSpecInfo, ast: &crate::Ast, out: &mut String) {
    let names = crate::dump::AstNames::new(ast);
    let args = ast.templates.args_as_written(partial.partial);
    write_arg_list(&ast.types, &names, args.unwrap_or(partial.args), out);
    let head = ast.templates.param_list(partial.params);
    let of_params = ast.lists.iter::<DeclId>(head.params);
    let of_params = of_params.filter_map(|p| ast.template_parm(p)?.constraint);
    for (i, constraint) in of_params.chain(head.requires).enumerate() {
        out.push_str(if i == 0 { " constraint=" } else { " && " });
        let mut text = String::new();
        names.write_expr(constraint, &mut text);
        let text = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        let node = ast.exprs.get(constraint);
        let either = node.kind() == ExprKind::BinaryOperator
            && ast.exprs.binary_op(constraint) == BinaryOp::LOr;
        let _ = if either { write!(out, "({text})") } else { write!(out, "{text}") };
    }
}
