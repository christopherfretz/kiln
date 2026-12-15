//! Check the live definition and every directive that brought it into the TU.

use kiln_lex::{Interner, Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{
    CondIx, CondKind, CondOutcome, DefSource, IncContext, IncKind, IncOutcome, PpRecord,
};
use kiln_source::fx::FxHashSet;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::super::consume_to_eod;
use super::{NeutralityIndex, condition_stack, integer, macro_state_changes, range_tokens};

struct Check<'a, 'src> {
    index: &'a NeutralityIndex<'src>,
    pp: &'a PpRecord,
    syms: Interner,
    guards: FxHashSet<String>,
    name: &'a str,
}

pub(super) fn certain(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    at: Loc,
    name: &str,
    entered: &FxHashSet<FileId>,
) -> Option<()> {
    let mut check = Check { index, pp, syms: Interner::new(), guards: FxHashSet::default(), name };
    check.path(at, true)?;
    check.unused_guards(entered)
}

impl Check<'_, '_> {
    /// Check each file instance, never just the first entry of a physical file.
    /// A system alias must independently have a certain path, with no further
    /// alias expansion permitted during that walk.
    fn path(&mut self, mut at: Loc, allow_alias: bool) -> Option<()> {
        let sm = self.index.sm;
        let pp = self.pp;
        let mut include_site = false;
        loop {
            let (base, _) = sm.entry_bounds(at)?;
            let here = pp.inclusion_of(sm, at);
            for arm in condition_stack(sm, pp, base, at) {
                let row = pp.cond(arm);
                if row.outcome() != CondOutcome::Taken {
                    return None;
                }
                if row.is_guard() {
                    self.guard(arm, base)?;
                } else if !include_site {
                    return None;
                } else if !self.audited_dispatch(here, at)? && !self.identical_dispatch(arm, at)? {
                    self.fixed_chain(arm, allow_alias)?;
                }
            }
            let inc = match here {
                IncContext::Main => return Some(()),
                IncContext::Inclusion(i) => pp.inc(i),
                _ => return None,
            };
            if inc.source != DefSource::File
                || inc.name_exp().is_some()
                || !matches!(inc.kind, IncKind::Include | IncKind::IncludeNext)
                || inc.outcome != (IncOutcome::Entered { base })
                || inc.hash >= base
            {
                return None;
            }
            at = inc.hash;
            include_site = true;
        }
    }

    fn audited_dispatch(&self, here: IncContext, at: Loc) -> Option<bool> {
        let IncContext::Inclusion(i) = here else { return Some(false) };
        let inc = self.pp.inc(i);
        if !inc.resolved_system || self.name != "UINT64_MAX" {
            return Some(false);
        }
        let sm = self.index.sm;
        let text = sm.text(inc.file?);
        let (_, offset) = sm.offset_of(at)?;
        let tail = text.get(offset as usize..)?;
        Some(
            (text == include_str!("../../../../../../resource/include/stdint.h")
                && tail.starts_with("# include_next <stdint.h>\n"))
                || (text == include_str!("../../../../../../resource/include/inttypes.h")
                    && tail.starts_with("#include_next <inttypes.h>\n")),
        )
    }

    /// Both branches must consist solely of the same literal include-next.
    fn identical_dispatch(&self, arm: CondIx, at: Loc) -> Option<bool> {
        let pp = self.pp;
        let sm = self.index.sm;
        let first = pp.cond(pp.cond(arm).opener()?);
        let second = pp.cond(first.next()?);
        if first.kind() != CondKind::If
            || second.kind() != CondKind::Else
            || !sm.span_text(first.condition())?.trim().starts_with("defined(__MVS__)")
        {
            return Some(false);
        }
        let end = pp.cond(second.next()?);
        if end.kind() != CondKind::Endif || end.outcome() != CondOutcome::Closes {
            return Some(false);
        }
        let contents = |lo, hi| sm.span_text(kiln_source::Span::new(lo, hi)).map(str::trim);
        let before = contents(first.end, second.hash)?;
        let after = contents(second.end, end.hash)?;
        let Some(header) = before.strip_prefix("#include_next <").and_then(|s| s.strip_suffix('>'))
        else {
            return Some(false);
        };
        let test = sm.span_text(first.condition())?.trim();
        Some(
            (test == "defined(__MVS__)"
                || test == format!("defined(__MVS__) && __has_include_next(<{header}>)"))
                && before == after
                && !header.is_empty()
                && header.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-./+".contains(&b))
                && (first.end < at && at < second.hash || second.end < at && at < end.hash),
        )
    }

    fn guard(&mut self, arm: CondIx, base: Loc) -> Option<()> {
        let row = self.pp.cond(arm);
        let sm = self.index.sm;
        let tokens = range_tokens(sm, &self.syms, self.index.opts, row.cond, row.end, true)?;
        let mut names = tokens.iter().filter_map(|t| match t.kind {
            TokKind::Identifier(id) if self.syms.as_str(id) != "defined" => {
                Some(self.syms.as_str(id))
            }
            _ => None,
        });
        let guard = names.next()?;
        let [def] = self.index.defs_by_name.get(guard)?.as_slice() else { return None };
        if names.next().is_some()
            || guard == self.name
            || def.source != DefSource::File
            || def.def.is_function_like()
            || sm.entry_bounds(def.hash)?.0 != base
            || macro_state_changes(self.pp, self.index.syms, guard)
            || self.index.skipped_define_names.contains(guard)
        {
            return None;
        }
        self.guards.insert(guard.to_owned());
        Some(())
    }

    /// MiOpt permits a nonempty guard replacement. Separately exclude guards
    /// used as tokens by macros or in running text, including inactive text.
    fn unused_guards(&self, entered: &FxHashSet<FileId>) -> Option<()> {
        if self.guards.is_empty() {
            return Some(());
        }
        let used = |syms: &Interner, kind| {
            matches!(kind, TokKind::Identifier(id)
            if self.guards.contains(syms.as_str(id)))
        };
        if self.pp.defs().iter().any(|d| d.def.body().any(|t| used(self.index.syms, t.kind))) {
            return None;
        }
        let sm = self.index.sm;
        for &file in entered {
            let text = sm.text(file);
            if !text.contains('\\')
                && !(self.index.opts.trigraphs && text.contains("??"))
                && !self.guards.iter().any(|g| text.contains(g))
            {
                continue;
            }
            let mut lexer = Lexer::new_in_range(
                sm,
                &self.syms,
                file,
                0..sm.file_len(file)?,
                sm.loc(file, 0),
                self.index.opts,
            );
            lexer.set_start_of_line(true);
            lexer.set_keep_comments(false);
            lexer.set_record_comments(false);
            loop {
                let tok = lexer.next();
                if tok.is_eof() {
                    break;
                }
                if tok.kind == TokKind::Punct(Punct::Hash)
                    && tok.flags.contains(TokFlags::START_OF_LINE)
                {
                    lexer.set_in_directive(true);
                    let kw = lexer.next();
                    if kw.kind == TokKind::Identifier(self.syms.intern("define")) {
                        if !matches!(lexer.next().kind, TokKind::Identifier(_)) {
                            return None;
                        }
                        loop {
                            let t = lexer.next();
                            if t.is_eof() || t.kind == TokKind::Eod {
                                break;
                            }
                            if used(&self.syms, t.kind) {
                                return None;
                            }
                        }
                    } else {
                        consume_to_eod(&mut lexer, kw.kind);
                    }
                    lexer.set_in_directive(false);
                } else if used(&self.syms, tok.kind) {
                    return None;
                }
            }
        }
        Some(())
    }

    /// The selection of an elif/else arm also depends on *all* earlier tests.
    fn fixed_chain(&mut self, arm: CondIx, allow_alias: bool) -> Option<()> {
        let mut current = self.pp.cond(arm).opener()?;
        loop {
            let row = self.pp.cond(current);
            if current != arm && row.outcome() != CondOutcome::NotTaken {
                return None;
            }
            if row.kind() != CondKind::Else {
                let tokens = range_tokens(
                    self.index.sm,
                    &self.syms,
                    self.index.opts,
                    row.cond,
                    row.end,
                    true,
                )?;
                self.fixed_tokens(&tokens, row.hash, allow_alias)?;
            }
            if current == arm {
                return Some(());
            }
            current = row.next()?;
        }
    }

    fn predefined(&self, name: &str) -> bool {
        matches!(name, "__cplusplus" | "__STDC_HOSTED__")
            && self
                .index
                .defs_by_name
                .get(name)
                .is_some_and(|defs| defs.iter().all(|d| d.source == DefSource::Predefined))
            && !self.index.skipped_define_names.contains(name)
            && !macro_state_changes(self.pp, self.index.syms, name)
    }

    fn system_alias(&mut self, id: Symbol, at: Loc) -> Option<()> {
        let name = self.syms.as_str(id);
        let [def] = self.index.defs_by_name.get(name)?.as_slice() else { return None };
        let sm = self.index.sm;
        let IncContext::Inclusion(i) = self.pp.inclusion_of(sm, def.hash) else { return None };
        if !self.pp.inc(i).resolved_system
            || def.source != DefSource::File
            || def.def.is_function_like()
            || self.index.skipped_define_names.contains(name)
            || macro_state_changes(self.pp, self.index.syms, name)
            || kiln_ast::decl_order::tu_cmp(sm, def.hash, at) != std::cmp::Ordering::Less
        {
            return None;
        }
        let mut body = def.def.body();
        let TokKind::Identifier(id) = body.next()?.kind else { return None };
        if body.next().is_some() || !self.predefined(self.index.syms.as_str(id)) {
            return None;
        }
        self.path(def.hash, false)
    }

    fn fixed_tokens(&mut self, mut tokens: &[Token], at: Loc, allow_alias: bool) -> Option<()> {
        while let Some((token, rest)) = tokens.split_first() {
            tokens = rest;
            match token.kind {
                TokKind::PpNumber => {
                    integer(self.index.sm, self.index.opts, *token, "")?;
                }
                TokKind::Punct(
                    Punct::LParen
                    | Punct::RParen
                    | Punct::Exclaim
                    | Punct::Less
                    | Punct::Greater
                    | Punct::LessEqual
                    | Punct::GreaterEqual
                    | Punct::EqualEqual
                    | Punct::ExclaimEqual
                    | Punct::AmpAmp
                    | Punct::PipePipe,
                ) => {}
                TokKind::Identifier(id) => {
                    let name = self.syms.as_str(id);
                    if name == "defined" || self.predefined(name) {
                        continue;
                    }
                    if matches!(name, "__has_include" | "__has_builtin") {
                        tokens = self.predicate(name, tokens)?;
                    } else if allow_alias {
                        self.system_alias(id, at)?;
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        Some(())
    }

    /// LLVM headers provide a zero fallback when a compiler lacks the
    /// predicate. The builtin is present and never undefined, so that exact
    /// fallback cannot become active. Other skipped redefinitions refuse.
    fn skipped_predicates(&self, name: &str) -> Option<()> {
        let sm = self.index.sm;
        let id = TokKind::Identifier(self.syms.intern(name));
        for row in self.pp.skipped_macros().iter().filter(|row| row.name() == Some(name)) {
            let arm = self.pp.cond(row.cond()?);
            let condition = range_tokens(sm, &self.syms, self.index.opts, arm.cond, arm.end, true)?;
            let def = range_tokens(sm, &self.syms, self.index.opts, row.hash, row.end, true)?;
            let [hash, kw, target, left, param, right, value] = def.as_slice() else { return None };
            if arm.kind() != CondKind::Ifndef
                || condition.len() != 1
                || condition[0].kind != id
                || !row.is_define()
                || !row.function_like
                || hash.kind != TokKind::Punct(Punct::Hash)
                || kw.kind != TokKind::Identifier(self.syms.intern("define"))
                || target.kind != id
                || target.span != row.name_span
                || left.kind != TokKind::Punct(Punct::LParen)
                || !matches!(param.kind, TokKind::Identifier(_))
                || right.kind != TokKind::Punct(Punct::RParen)
                || value.kind != TokKind::PpNumber
                || sm.span_text(value.span)? != "0"
            {
                return None;
            }
        }
        Some(())
    }

    fn predicate<'t>(&self, name: &str, tokens: &'t [Token]) -> Option<&'t [Token]> {
        if macro_state_changes(self.pp, self.index.syms, name)
            || !self.index.defs_by_name.get(name)?.iter().all(|d| d.def.is_builtin())
            || tokens.first()?.kind != TokKind::Punct(Punct::LParen)
        {
            return None;
        }
        self.skipped_predicates(name)?;
        let close = tokens.iter().position(|t| t.kind == TokKind::Punct(Punct::RParen))?;
        let arg = tokens.get(1..close)?;
        match (name, arg) {
            ("__has_builtin", [t]) => {
                let TokKind::Identifier(id) = t.kind else { return None };
                let symbol = self.syms.as_str(id);
                if !symbol.starts_with("__builtin_")
                    || self.index.all_macro_names.contains(symbol)
                    || macro_state_changes(self.pp, self.index.syms, symbol)
                {
                    return None;
                }
            }
            ("__has_include", [first, middle @ .., last])
                if first.kind == TokKind::Punct(Punct::Less)
                    && last.kind == TokKind::Punct(Punct::Greater)
                    && !middle.is_empty()
                    && middle.iter().all(|t| {
                        matches!(
                            t.kind,
                            TokKind::Identifier(_)
                                | TokKind::Punct(
                                    Punct::Minus | Punct::Period | Punct::Slash | Punct::Plus
                                )
                        )
                    }) => {}
            ("__has_include", [t]) if matches!(t.kind, TokKind::StringLit(_)) => {}
            _ => return None,
        }
        Some(&tokens[close + 1..])
    }
}
