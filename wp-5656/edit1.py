import re
R='crates/kiln_sema/src/'
def sub(f,a,b):
    s=open(R+f).read(); assert s.count(a)==1,(f,s.count(a),a[:60]); open(R+f,'w').write(s.replace(a,b))
f='rtti.rs'
sub(f,'''    /// kiln keeps the nodes: its names outside nested unevaluated
    /// operands and lambda bodies lose `non_odr_use_unevaluated`, and
    /// then the operand is marked as a template instantiation marks an
    /// expression it shares with its pattern
    /// ([`Sema::mark_shared_expr_referenced`],
    /// [`Sema::note_shared_temporaries`]): the functions it calls are
    /// defined or instantiated, and its variables decided at the end of
    /// the full-expression. Inside a template definition or another
    /// unevaluated operand only the flags change (WP-1322: a member
    /// `operator*` used in `typeid(*p)` was never instantiated).
    fn mark_typeid_operand_evaluated(&mut self, e: ExprId) {
        if self.in_unevaluated() {
            self.mark_shared_expr_referenced(e);
            self.note_shared_temporaries(e);
            return;
        }
        let mut names = Vec::new();
''','''    /// kiln keeps the nodes: its names outside nested unevaluated
    /// operands and lambda bodies lose `non_odr_use_unevaluated` and are
    /// named again, evaluated ([`Sema::name_in_evaluated_typeid`]), and
    /// then the operand is marked as a template instantiation marks an
    /// expression it shares with its pattern
    /// ([`Sema::mark_shared_expr_referenced`],
    /// [`Sema::note_shared_temporaries`]): the functions it calls are
    /// defined or instantiated, and its variables decided at the end of
    /// the full-expression (WP-1322: a member `operator*` used in
    /// `typeid(*p)` was never instantiated). A `typeid` that is itself in
    /// an unevaluated operand evaluates nothing: its names keep the flag,
    /// for the `typeid` around it that turns out to be evaluated.
    fn mark_typeid_operand_evaluated(&mut self, e: ExprId) {
        if !self.in_unevaluated() {
            self.name_typeid_operand_again(e);
        }
        self.mark_shared_expr_referenced(e);
        self.note_shared_temporaries(e);
    }

    /// Names again, in the order written, what the operand `e` of an
    /// evaluated `typeid` named while it was unevaluated.
    fn name_typeid_operand_again(&mut self, e: ExprId) {
        let mut names = Vec::new();
''')
sub(f,'''            let base = stack.len();
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            stack[base..].reverse();
''','''            // Pushed last to first, to visit the operand left to right.
            let base = stack.len();
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            stack[base..].reverse();
''')
s=open(R+f).read()
a=s.index('        self.put_walk_stack(stack);\n        for x in names'); b=s.index('    /// Whether `e` is a glvalue of (possibly cv-qualified) polymorphic')
s=s[:a]+'''        self.put_walk_stack(stack);
        for x in names {
            self.name_in_evaluated_typeid(x);
        }
    }

    /// What naming the variable, parameter, binding or `this` of `x` does
    /// at the name in an evaluated operand, and did not do in the
    /// unevaluated one it was built in: a variable's definition is
    /// instantiated or queued ([temp.inst]/4, /8; WP-5656) and a lambda
    /// captures it ([expr.prim.lambda.capture]/7-8; WP-5658). The
    /// decisions made at the end of the full-expression are
    /// [`Sema::mark_shared_expr_referenced`]'s.
    ///
    /// A variable that cannot be usable in constant expressions is only
    /// queued, so it waits for the instantiation of a template that names
    /// it ([`Sema::mark_shared_expr_referenced`]) and for a call that uses
    /// a default argument ([`Sema::queue_default_arg_uses`]), as in clang.
    fn name_in_evaluated_typeid(&mut self, x: ExprId) {
        let loc = self.eloc(x);
        let kind = self.ast.exprs.get(x).kind();
        if kind == ExprKind::CXXThisExpr {
            self.note_this_use(loc);
            return;
        }
        let d = self.ast.exprs.decl(x);
        let decl_kind = self.kind_of(d);
        if decl_kind == DeclKind::Var {
            let ty = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
            let ref_init_missing = self.odr_ref_initializer_missing(d, ty);
            if self.might_be_constant_var(d) || !self.in_template() && !self.in_default_arg_uses()
            {
                self.note_var_referenced(d, loc);
            }
            if ref_init_missing && self.var_has_init(d) {
                self.ref_odr_at_build.insert(x);
            }
        }
        if kind == ExprKind::DeclRefExpr
            && matches!(decl_kind, DeclKind::Var | DeclKind::ParmVar | DeclKind::Binding)
        {
            // Only the capture: `x` already has the type and the flag of
            // a name that refers to one.
            let _ = self.capture_at_decl_ref(d, loc);
            if self.in_template() {
                self.note_potential_capture(x, d);
            }
        }
    }

'''+s[b:]
open(R+f,'w').write(s)
f='templ/class.rs'
sub(f,'''    /// EXPERIMENT (WP-5656)
    pub(crate) fn in_default_arg_uses''','''    /// Whether a use made here belongs to the enclosing default argument
    /// ([`Self::defer_default_use`]).
    pub(crate) fn in_default_arg_uses''')
sub(f,'''    /// EXPERIMENT (WP-5656)
    pub(crate) fn var_def_pending''','''    /// Whether variable `v` has an initializer or a definition that its
    /// first odr-use instantiates and that is not instantiated yet.
    pub(crate) fn var_def_pending''')
sub(f,'''            if self.var_def_pending(f) {
''','''            // Only an evaluated `typeid` leaves its variables pending
            // (`Sema::name_in_evaluated_typeid`).
            if self.var_def_pending(f) {
''')
f='templ/subst/shared.rs'
sub(f,'''        let mut late_vars: Vec<(DeclId, Loc)> = Vec::new();
''','''        let mut pending_vars: Vec<(DeclId, Loc)> = Vec::new();
''')
sub(f,'''                        late_vars.push((d, loc));
''','''                        pending_vars.push((d, loc));
''')
sub(f,'''        // EXPERIMENT (WP-5656)
        if !self.in_default_arg_uses() {
            for (d, loc) in late_vars.into_iter().rev() {
''','''        // A variable the template definition left to its instantiations
        // (`Sema::name_in_evaluated_typeid`), in the order written: the
        // walk visits an expression right to left.
        if !self.in_default_arg_uses() {
            for (d, loc) in pending_vars.into_iter().rev() {
''')
sub('templ/class.rs','''    immediate: u32,
    default_arg_uses: Option<super::DefaultArgUses>,
''','''    immediate: u32,
    /// The enclosing default argument, whose uses wait for a call: what
    /// an instantiation uses is used by the instantiation (WP-5656).
    default_arg_uses: Option<super::DefaultArgUses>,
''')
