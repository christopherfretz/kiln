//! The default arguments of a friend function instantiated with its class
//! ([dcl.fct.default]/4). The class's definition can only check a friend
//! as it is written there: whether a dependent one redeclares anything is
//! known once it is instantiated.

use kiln_ast::DeclId;
use kiln_ast::decl::DeclFlags;
use kiln_diag::DiagId;

use super::Substituter;

/// What [`Substituter::check_friend_defaults`] found.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FriendDefaults {
    /// Nothing to report: the friend takes its pattern's default arguments.
    Accepted,
    /// Reported: the friend takes none of them.
    Rejected,
    /// As `Rejected`, and the friend redefines a default argument, so
    /// it is invalid (clang `MergeCXXFunctionDecl`): the next
    /// specialization's friend does not redefine this one.
    Redefined,
}

impl Substituter<'_, '_, '_> {
    /// A friend declaration that specifies a default argument is a
    /// definition and the only declaration of its function or function
    /// template. Reports friend `f`, instantiated from `pat`, when it adds
    /// or repeats a default argument of an earlier declaration (a
    /// later redeclaration is `act_on_function`'s to report).
    ///
    /// A friend function that adds one without being a definition is not
    /// reported here: `check_friend_default_args` did so where it is
    /// written, but for a friend that names a template specialization or a
    /// constructor, which nothing reports (WP-5808). Redeclaration lookup
    /// finds earlier block-scope declarations too (WP-5751). GCC also
    /// rejects an added or repeated default in that case. Clang accepts
    /// both on a friend function instantiated with its class.
    ///
    /// clang checks only the template (`MergeCXXFunctionDecl`) and the
    /// repeated argument here; that the function form is accepted is an
    /// omission, diagnosed with the message of a friend outside a template
    /// (docs/status/deviations.md).
    pub(super) fn check_friend_defaults(&mut self, pat: DeclId, f: DeclId) -> FriendDefaults {
        if self.sema.ast.decls.get(f).has(DeclFlags::INVALID) {
            return FriendDefaults::Accepted;
        }
        let Some(prev) = self.declaration_before_friend(pat, f) else {
            return FriendDefaults::Accepted;
        };
        let written = self.defaults_written_by(pat);
        if written.is_empty() {
            return FriendDefaults::Accepted;
        }
        // Declared in another module: `module_check_links` rejects the
        // redeclaration itself.
        let ast = &self.sema.ast;
        let origin = ast.instantiated_from(prev).unwrap_or(prev);
        if ast.module_attachment(pat) != ast.module_attachment(origin) {
            return FriendDefaults::Accepted;
        }
        let template = ast.described_template(f).is_some();
        let params = self.params_of(f);
        let earlier = self.params_of(prev);
        let mut found = FriendDefaults::Accepted;
        let mut added = false;
        for (a, b) in self.paired_params(pat, f) {
            if !written.contains(&a) {
                continue;
            }
            let at = self.sema.ast.decls.get(a).loc();
            let old = params.iter().position(|&x| x == b).and_then(|i| earlier.get(i).copied());
            let (id, note) = if let Some(old) = old.filter(|&o| self.sema.param_has_default(o)) {
                let at = self.sema.ast.decls.get(old).loc();
                let note = self.sema.diag(DiagId::note_previous_definition, at);
                found = FriendDefaults::Redefined;
                (DiagId::sema_default_arg_redefinition, note)
            } else if template {
                let at = self.sema.ast.decls.get(prev).loc();
                let note = self.sema.diag(DiagId::note_template_prev_declaration, at).arg(0u8);
                if found == FriendDefaults::Accepted {
                    found = FriendDefaults::Rejected;
                }
                (DiagId::sema_default_arg_added_template, note)
            } else {
                added = true;
                continue;
            };
            let msg = self.sema.diag(id, at).with_note(note);
            self.sema.emit(msg);
        }
        if added && found == FriendDefaults::Accepted && self.is_defined_pattern(pat) {
            let at = self.sema.ast.decls.get(f).loc();
            let msg = self.sema.diag(DiagId::sema_friend_decl_with_def_arg_redeclared, at);
            let msg = self.sema.note_prev(msg, prev, false);
            self.sema.emit(msg);
            found = FriendDefaults::Rejected;
        }
        found
    }

    /// The declaration friend `f` redeclares: not the pattern itself (a
    /// qualified friend's is in the chain) nor the friend another
    /// specialization of the class made from it, which was compared with
    /// that same declaration.
    fn declaration_before_friend(&self, pat: DeclId, f: DeclId) -> Option<DeclId> {
        let ast = &self.sema.ast;
        let mut prev = ast.prev(f)?;
        while prev == pat || ast.instantiated_from(prev) == Some(pat) {
            prev = ast.prev(prev)?;
        }
        Some(prev)
    }

    /// Whether friend `f`'s function was defined by the friend another
    /// specialization of the class made from `pat`.
    pub(super) fn friend_defined_before(&self, pat: DeclId, f: DeclId) -> bool {
        self.friend_prior_definition(f)
            .is_some_and(|p| self.sema.ast.instantiated_from(p) == Some(pat))
    }

    /// The parameters of `pat` whose default argument it specifies itself:
    /// a qualified friend has those of the declaration it names as well.
    fn defaults_written_by(&self, pat: DeclId) -> Vec<DeclId> {
        let inherited = self.sema.ast.prev(pat).map(|p| self.params_of(p)).unwrap_or_default();
        self.params_of(pat)
            .into_iter()
            .enumerate()
            .filter(|&(i, a)| {
                self.default_source(pat, a).is_some()
                    && !inherited.get(i).is_some_and(|&p| self.sema.param_has_default(p))
            })
            .map(|(_, a)| a)
            .collect()
    }

    fn is_defined_pattern(&self, pat: DeclId) -> bool {
        self.sema.ast.decls.function(pat).is_some_and(|f| f.body.is_some())
            || self.sema.delayed_bodies.contains(&pat)
    }
}
