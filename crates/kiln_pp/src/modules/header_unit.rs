//! Input evidence for sharing a header unit between import contexts.

use std::collections::HashSet;
use std::rc::Rc;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Symbol, TokKind};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager, Span};

use super::{
    Ctx, HeaderContext, HeaderFile, HeaderLookup, IncludeResolution, embed_key, include_key,
};
use crate::include::{EmbedRequest, IncludeKind, IncludeRequest};
use crate::macros::{MacroDef, SymMap};
use crate::{PpOptions, Preprocessor};

#[derive(Debug, Default)]
pub(super) struct MacroInputs {
    /// A read of the input state, before the header changed it. True
    /// means the definition was consulted, not just its presence.
    reads: SymMap<bool>,
    changed: FxHashSet<Symbol>,
    stack_reads: FxHashSet<Symbol>,
}

impl MacroInputs {
    pub(super) fn finish(&mut self) {
        self.changed = FxHashSet::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PathUse {
    FileName,
    FullPath,
}

/// Source spelling can affect output only where a source-location
/// builtin observes it. A Sema source-location expression can
/// observe another file when used as a default argument.
#[derive(Debug)]
pub(super) struct PathInputs {
    file: Symbol,
    file_name: Symbol,
    source_location: Symbol,
    reads: FxHashMap<FileId, PathUse>,
    sema_read: Option<PathUse>,
}

impl PathInputs {
    pub(super) fn new(interner: &Interner) -> Self {
        Self {
            file: interner.intern("__builtin_FILE"),
            file_name: interner.intern("__builtin_FILE_NAME"),
            source_location: interner.intern("__builtin_source_location"),
            reads: FxHashMap::default(),
            sema_read: None,
        }
    }

    fn observe(&mut self, file: FileId, path_use: PathUse) {
        let used = self.reads.entry(file).or_insert(path_use);
        *used = path_use.max(*used);
    }

    fn agrees(&self, sm: &SourceManager, file: FileId, old: &str, new: &str) -> bool {
        if old == new {
            return true;
        }
        match self.reads.get(&file).copied().max(self.sema_read) {
            None => true,
            Some(PathUse::FileName) => {
                let old = sm.remap_macro_path(old);
                let new = sm.remap_macro_path(new);
                old.rsplit('/').next() == new.rsplit('/').next()
            }
            Some(PathUse::FullPath) => sm.remap_macro_path(old) == sm.remap_macro_path(new),
        }
    }
}

impl Preprocessor<'_, '_> {
    /// Records positive and negative reads, including identifiers made
    /// during expansion. A name defined or undefined by the header
    /// itself no longer depends on the initial macro state.
    #[inline]
    pub(crate) fn note_header_macro_read(&mut self, name: Symbol, definition: bool) {
        if let Some(inputs) = self.active_header_macro_inputs()
            && !inputs.changed.contains(&name)
        {
            *inputs.reads.entry(name).or_default() |= definition;
        }
    }

    pub(crate) fn note_header_macro_write(&mut self, name: Symbol) {
        if let Some(inputs) = self.active_header_macro_inputs() {
            inputs.changed.insert(name);
        }
    }

    pub(crate) fn note_header_macro_stack_read(&mut self, name: Symbol) {
        if let Some(inputs) = self.active_header_macro_inputs() {
            inputs.stack_reads.insert(name);
        }
    }

    #[inline]
    fn active_header_macro_inputs(&mut self) -> Option<&mut MacroInputs> {
        if !self.in_header_unit() {
            return None;
        }
        let file = self.cur_file_ref().map(|f| f.file);
        let m = self.modules.as_mut()?;
        let inputs = m.header_inputs.get_mut(m.building.last()?)?;
        if inputs.builtin.is_some() && inputs.builtin == file {
            return None;
        }
        Rc::get_mut(&mut inputs.macros)
    }

    pub(crate) fn note_header_file_macro(&mut self, loc: Loc, basename: bool) {
        if self.in_header_unit() {
            let path_use = if basename { PathUse::FileName } else { PathUse::FullPath };
            self.note_header_path_read(loc, path_use);
        }
    }

    #[inline]
    pub(crate) fn note_header_source_loc_expr(&mut self, kind: TokKind) {
        if !self.in_header_unit() {
            return;
        }
        let TokKind::Identifier(name) = kind else { return };
        let Some(paths) = self.modules.as_mut().and_then(|m| {
            m.header_inputs.get_mut(m.building.last()?).map(|inputs| &mut inputs.paths)
        }) else {
            return;
        };
        let path_use = if name == paths.file || name == paths.source_location {
            PathUse::FullPath
        } else if name == paths.file_name {
            PathUse::FileName
        } else {
            return;
        };
        let paths = Rc::get_mut(paths).expect("active header inputs are unique");
        paths.sema_read = paths.sema_read.max(Some(path_use));
    }

    /// An imported declaration can provide a default argument that
    /// evaluates in the caller. Named modules may come from images
    /// without preprocessing evidence for their declarations.
    pub(super) fn note_header_imported_paths(&mut self, header: Option<&str>) {
        if !self.in_header_unit() {
            return;
        }
        let Some(m) = self.modules.as_mut() else { return };
        let read = header
            .and_then(|key| m.header_inputs.get(key))
            .map_or(Some(PathUse::FullPath), |inputs| inputs.paths.sema_read);
        if read.is_none() {
            return;
        }
        if let Some(paths) = m
            .building
            .last()
            .and_then(|key| m.header_inputs.get_mut(key))
            .map(|inputs| &mut inputs.paths)
        {
            let paths = Rc::get_mut(paths).expect("active header inputs are unique");
            paths.sema_read = paths.sema_read.max(read);
        }
    }

    fn note_header_path_read(&mut self, loc: Loc, path_use: PathUse) {
        let Some(presumed) = self.sm.presumed_line_col(loc) else { return };
        if presumed.file_name != self.sm.file_name(presumed.file) {
            // A #line filename wins over the spelling of the lookup.
            return;
        }
        if let Some(paths) = self.modules.as_mut().and_then(|m| {
            m.header_inputs.get_mut(m.building.last()?).map(|inputs| &mut inputs.paths)
        }) {
            Rc::get_mut(paths)
                .expect("active header inputs are unique")
                .observe(presumed.file, path_use);
        }
    }

    /// One unit per physical header. A second resolver context can reuse
    /// the first build when the observed preprocessing inputs agree.
    pub(super) fn check_header_inputs(
        &mut self,
        key: &str,
        source: &HeaderFile,
        ctx: &HeaderContext,
        span: Span,
        checked: &mut HashSet<(String, HeaderContext)>,
    ) -> Result<(), String> {
        let m = self.modules.as_ref().expect("header unit import");
        let inputs = m.header_inputs.get(key).ok_or("the earlier import has no input record")?;
        if source.id != inputs.source.id {
            return Err(format!(
                "primary header: earlier {}, now {}",
                self.header_text(inputs.source.id),
                self.header_text(source.id)
            ));
        }
        let old_status = (inputs.source.system, inputs.source.extern_c);
        let new_status = (source.system, source.extern_c);
        if old_status != new_status {
            return Err(format!(
                "primary header classification: earlier {}, now {}",
                header_status(old_status),
                header_status(new_status)
            ));
        }
        if !inputs.paths.agrees(self.sm, source.id, &inputs.source.spelling, &source.spelling) {
            return Err(format!(
                "primary header path: earlier {:?}, now {:?}",
                inputs.source.spelling, source.spelling
            ));
        }
        if &inputs.context == ctx || !checked.insert((key.to_owned(), ctx.clone())) {
            return Ok(());
        }

        let lookups = Rc::clone(&inputs.lookups);
        let macros = Rc::clone(&inputs.macros);
        let paths = Rc::clone(&inputs.paths);
        let old_builtin = inputs.builtin;
        let old_capsule = inputs.capsule.clone();
        let source_builtin = match ctx.resolver {
            Ctx::Replay(i) => m.replays.get(i).and_then(|r| r.builtin),
            _ => m.builtin_file,
        };
        let mut same_artifact = false;
        let mut capsule_path = None;
        let candidate = if let Some(old) = &old_capsule
            && self.header_unit_file(&source.identity, ctx).as_ref() == Some(&old.path)
        {
            // The first read validated this artifact and fixed its input
            // bytes for this TU. Reuse that proof for the same mapping.
            same_artifact = true;
            capsule_path = Some(old.path.clone());
            None
        } else {
            self.read_header_capsule(source, ctx, span)
                .map_err(|()| "cannot verify the new module file")?
        };
        if let Some((artifact, _)) = &candidate {
            same_artifact = old_capsule.as_ref().is_some_and(|old| old.same_bytes(artifact));
            capsule_path = Some(artifact.path.clone());
        }
        if !same_artifact {
            let new_capsule = candidate.as_ref().map(|(artifact, _)| artifact);
            if old_capsule.as_ref().is_some_and(|a| a.has_imports)
                || new_capsule.is_some_and(|a| a.has_imports)
            {
                let describe = |artifact: Option<&super::HeaderArtifact>| {
                    artifact.map_or_else(|| "source".to_owned(), |a| format!("{:?}", a.path))
                };
                return Err(format!(
                    "module file import records cannot be compared: earlier {}, now {}",
                    describe(old_capsule.as_ref()),
                    describe(new_capsule),
                ));
            }
            let previous = old_builtin.map_or("", |file| self.sm.text(file));
            let current = candidate.as_ref().map_or_else(
                || source_builtin.map_or("", |file| self.sm.text(file)),
                |(_, c)| c.predefines.as_str(),
            );
            self.check_header_macros(previous, current, &macros)?;
        }
        // The same header-unit capsule supplies the same predefines. Its
        // enclosing named capsule or live resolver still supplies the
        // nested inputs and can choose different files or query answers.
        let mut nested = ctx.clone();
        if same_artifact && let Some(replay) = old_capsule.as_ref().and_then(|a| a.replay) {
            nested.ancestors.push(replay);
        }
        self.check_header_lookups(&lookups, &paths, &nested, span, checked)?;
        if let Some(path) = capsule_path {
            self.record_header_capsule(ctx.resolver, &source.identity, &path);
        }
        Ok(())
    }

    fn check_header_lookups(
        &mut self,
        lookups: &[HeaderLookup],
        paths: &PathInputs,
        ctx: &HeaderContext,
        span: Span,
        checked: &mut HashSet<(String, HeaderContext)>,
    ) -> Result<(), String> {
        let mut ranks = FxHashMap::default();
        for lookup in lookups {
            match lookup {
                HeaderLookup::Include(req, old) => {
                    let mut request = req.clone();
                    if matches!(req.kind, IncludeKind::IncludeNext | IncludeKind::HasIncludeNext)
                        && let Some(file) = req.includer
                        && let Some(&rank) = ranks.get(&(file, req.lookup_from))
                    {
                        request.lookup_from = rank;
                    }
                    self.check_recorded_lookup(ctx.resolver, &request, old.as_ref())?;
                    let new = self.resolve_include_in(ctx.resolver, &request);
                    if !self.same_header_lookup(req, paths, old.as_ref(), new.as_ref()) {
                        return Err(format!(
                            "{} {:?}: earlier {}, now {}",
                            include_directive(req.kind),
                            req.name,
                            self.header_lookup_text(old.as_ref()),
                            self.header_lookup_text(new.as_ref()),
                        ));
                    }
                    if let (Some((old, _)), Some((new, _))) = (old, new)
                        && !matches!(
                            req.kind,
                            IncludeKind::HasInclude | IncludeKind::HasIncludeNext
                        )
                        && let Some(other) =
                            ranks.insert((old.file, old.lookup_index), new.lookup_index)
                        && other != new.lookup_index
                    {
                        return Err(format!(
                            "include search position for {:?} is ambiguous in the new import",
                            req.name
                        ));
                    }
                }
                HeaderLookup::Embed(req, old) => {
                    self.check_recorded_embed(ctx.resolver, req, old.as_deref())?;
                    let new = self.resolve_embed_in(ctx.resolver, req);
                    let bytes = new.as_ref().map(|data| data.bytes.as_slice());
                    if !same_embed(req, old.as_deref(), bytes) {
                        return Err(format!(
                            "{} {:?}: earlier {}, now {}",
                            if req.query_only { "__has_embed" } else { "#embed" },
                            req.name,
                            embed_state(req, old.as_deref()),
                            embed_state(req, bytes),
                        ));
                    }
                }
                HeaderLookup::HeaderImport(key, source) => {
                    self.check_header_inputs(key, source, ctx, span, checked)?;
                }
                HeaderLookup::ModuleImport(key, path) => {
                    let now =
                        self.module_buffer(key).is_none().then(|| self.find_module(key)).flatten();
                    if now.as_ref() != path.as_ref() {
                        return Err(format!("module {key}: earlier {path:?}, now {now:?}"));
                    }
                }
            }
        }
        Ok(())
    }

    fn check_recorded_lookup(
        &self,
        ctx: Ctx,
        req: &IncludeRequest,
        old: Option<&IncludeResolution>,
    ) -> Result<(), String> {
        if let Ctx::Replay(i) = ctx {
            let r = &self.modules.as_ref().expect("replay").replays[i];
            let key = include_key(r.includer(req.includer), req);
            if !r.includes.contains_key(&key) {
                return Err(format!(
                    "{} {:?}: earlier {}, no lookup recorded for the new import",
                    include_directive(req.kind),
                    req.name,
                    self.header_lookup_text(old)
                ));
            }
        }
        Ok(())
    }

    fn check_recorded_embed(
        &self,
        ctx: Ctx,
        req: &EmbedRequest,
        old: Option<&[u8]>,
    ) -> Result<(), String> {
        if let Ctx::Replay(i) = ctx {
            let r = &self.modules.as_ref().expect("replay").replays[i];
            if !r.embeds.contains_key(&embed_key(r.includer(req.includer), req)) {
                return Err(format!(
                    "{} {:?}: earlier {}, no lookup recorded for the new import",
                    if req.query_only { "__has_embed" } else { "#embed" },
                    req.name,
                    embed_state(req, old),
                ));
            }
        }
        Ok(())
    }

    fn same_header_lookup(
        &self,
        req: &IncludeRequest,
        paths: &PathInputs,
        old: Option<&IncludeResolution>,
        new: Option<&IncludeResolution>,
    ) -> bool {
        if matches!(req.kind, IncludeKind::HasInclude | IncludeKind::HasIncludeNext) {
            return old.is_some() == new.is_some();
        }
        match (old, new) {
            (Some((old, old_requested)), Some((new, new_requested))) => {
                let old_path = old.path.as_deref().unwrap_or_else(|| self.sm.file_name(old.file));
                let new_path = new.path.as_deref().unwrap_or_else(|| self.sm.file_name(new.file));
                (old.file, old.system, old.extern_c) == (new.file, new.system, new.extern_c)
                    && paths.agrees(self.sm, old.file, old_path, new_path)
                    && (self.sm.source_path_style() != kiln_source::SourcePathStyle::Gcc
                        || old_requested.as_ref().or(old.path.as_ref())
                            == new_requested.as_ref().or(new.path.as_ref()))
            }
            (None, None) => true,
            _ => false,
        }
    }

    fn header_text(&self, file: FileId) -> String {
        let digest = kiln_source::hash::content_hash(self.sm.text(file).as_bytes());
        format!("{:?} (content hash {digest:016x})", self.sm.file_name(file))
    }

    fn header_lookup_text(&self, resolution: Option<&IncludeResolution>) -> String {
        resolution.map_or_else(
            || "not found".to_owned(),
            |(r, requested)| {
                format!(
                    "{} through {:?} ({})",
                    self.header_text(r.file),
                    requested.as_ref().or(r.path.as_ref()),
                    header_status((r.system, r.extern_c)),
                )
            },
        )
    }

    fn check_header_macros(
        &self,
        old: &str,
        new: &str,
        inputs: &MacroInputs,
    ) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        let old = self.read_header_predefines(old, inputs);
        let new = self.read_header_predefines(new, inputs);
        let (Some(old), Some(new)) = (old, new) else {
            return Err("predefines differ and at least one has directives beyond definitions, undefs and line markers".to_owned());
        };
        let mut names: Vec<_> =
            inputs.reads.keys().chain(inputs.stack_reads.iter()).copied().collect();
        names.sort_unstable_by_key(|&name| self.interner.as_str(name));
        names.dedup();
        for name in names {
            let (old_def, old_stack) = old.get(&name).expect("consulted macro");
            let (new_def, new_stack) = new.get(&name).expect("consulted macro");
            let name = self.interner.as_str(name);
            if old_def != new_def {
                let old = old_def.as_deref().unwrap_or("undefined");
                let new = new_def.as_deref().unwrap_or("undefined");
                return Err(format!("macro {name}: earlier {old}, now {new}"));
            }
            if old_stack != new_stack {
                return Err(format!(
                    "saved definition stack for macro {name}: earlier {old_stack:?}, now {new_stack:?}"
                ));
            }
        }
        Ok(())
    }

    /// Re-lex the initial definitions using this TU's lexer. Do not
    /// execute forced includes or any directive that can consult external
    /// state. An unsupported predefines program supplies no proof.
    fn read_header_predefines(
        &self,
        text: &str,
        inputs: &MacroInputs,
    ) -> Option<SymMap<MacroState>> {
        if !plain_predefines(text) {
            return None;
        }
        let sm = SourceManager::new();
        let file = sm.add_virtual("<built-in>", text.to_owned()).ok()?;
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = PpOptions {
            std: self.opts.std,
            c: self.opts.c,
            gnu: self.opts.gnu,
            trigraphs: self.opts.trigraphs,
            dollar_in_identifiers: self.opts.dollar_in_identifiers,
            keep_macro_comments: self.opts.keep_macro_comments,
            ..PpOptions::default()
        };
        let mut pp = Preprocessor::new(&sm, &diags, self.interner, opts);
        pp.push_file(file, None, None, None, false, false);
        if pp.lex().tok.kind != TokKind::Eof || diags.error_count() != 0 {
            return None;
        }
        let mut states = SymMap::default();
        for &name in inputs.reads.keys().chain(inputs.stack_reads.iter()) {
            let def = inputs.reads.get(&name).and_then(|&definition| {
                let def = pp.macros.get(name)?;
                Some(if definition { describe_macro(&pp, def) } else { "defined".to_owned() })
            });
            let mut stack = Vec::new();
            if inputs.stack_reads.contains(&name)
                && let Some(defs) = pp.pushed.get(&name)
            {
                stack.extend(
                    defs.iter().map(|def| def.as_deref().map(|def| describe_macro(&pp, def))),
                );
            }
            states.insert(name, (def, stack));
        }
        Some(states)
    }
}

type MacroState = (Option<String>, Vec<Option<String>>);

fn plain_predefines(text: &str) -> bool {
    text.lines().all(|line| {
        let line = line.trim();
        if line.is_empty() {
            return true;
        }
        // The driver supplies ordinary definitions and line markers. No
        // escaped directive boundary or multiline comment is admissible.
        if line.ends_with('\\') || line.ends_with("??/") || line.contains("/*") {
            return false;
        }
        if matches!(
            line,
            "#pragma push_macro(\"__GCC_DESTRUCTIVE_SIZE\")"
                | "#pragma push_macro(\"__GCC_CONSTRUCTIVE_SIZE\")"
        ) {
            return true;
        }
        let Some(directive) = line.strip_prefix('#') else { return false };
        directive.split_whitespace().next().is_some_and(|word| {
            matches!(word, "define" | "undef" | "line") || word.bytes().all(|b| b.is_ascii_digit())
        })
    })
}

fn describe_macro(pp: &Preprocessor<'_, '_>, def: &MacroDef) -> String {
    if let Some(builtin) = def.builtin() {
        return format!("builtin {builtin:?}");
    }
    let mut definition = String::new();
    if def.is_function_like() {
        definition.push('(');
        for (i, &param) in def.params().iter().enumerate() {
            if i != 0 {
                definition.push(',');
            }
            if !def.is_variadic() || i + 1 != def.params().len() || def.named_variadic {
                definition.push_str(pp.interner.as_str(param));
            }
            if def.is_variadic() && i + 1 == def.params().len() {
                definition.push_str("...");
            }
        }
        definition.push(')');
    }
    // Token boundaries and whitespace matter for stringized expansion.
    for (i, tok) in def.body().enumerate() {
        use std::fmt::Write as _;
        let spelling = pp.spelling(&tok);
        let _ = write!(
            definition,
            "{}{spelling:?}",
            if (i != 0 || def.is_function_like()) && tok.has(kiln_lex::TokFlags::LEADING_SPACE) {
                " "
            } else {
                ""
            }
        );
    }
    if definition.is_empty() { "empty definition".into() } else { definition }
}

fn include_directive(kind: IncludeKind) -> &'static str {
    match kind {
        IncludeKind::Include => "#include",
        IncludeKind::IncludeNext => "#include_next",
        IncludeKind::Import => "#import",
        IncludeKind::HasInclude => "__has_include",
        IncludeKind::HasIncludeNext => "__has_include_next",
    }
}

fn header_status((system, extern_c): (bool, bool)) -> &'static str {
    if extern_c {
        "extern-C system"
    } else if system {
        "system"
    } else {
        "user"
    }
}

fn same_embed(req: &EmbedRequest, old: Option<&[u8]>, new: Option<&[u8]>) -> bool {
    if req.query_only { old.map(<[u8]>::is_empty) == new.map(<[u8]>::is_empty) } else { old == new }
}

fn embed_state(req: &EmbedRequest, bytes: Option<&[u8]>) -> String {
    match bytes {
        None => "not found".to_owned(),
        Some([]) => "empty".to_owned(),
        Some(_) if req.query_only => "found and nonempty".to_owned(),
        Some(bytes) => format!(
            "{} bytes (content hash {:016x})",
            bytes.len(),
            kiln_source::hash::content_hash(bytes)
        ),
    }
}
