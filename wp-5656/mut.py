# mut.py: adds a temporary switch KILN_MUT=<n> that reverts one part; reverted by restoring the saved files
import re
R='$B/worktrees/wp-5656/crates/kiln_sema/src/'
M='std::env::var("KILN_MUT").is_ok_and(|m| m == "%s")'
def s(f,a,b):
    x=open(R+f).read(); assert x.count(a)==1,(f,a,x.count(a)); open(R+f,'w').write(x.replace(a,b))
# 1a instantiation at the name, 1b capture at the name, 1c this
s('rtti.rs','if self.might_be_constant_var(d) || !self.in_template() && !self.in_default_arg_uses()\n','if !'+M%'1a'+' && (self.might_be_constant_var(d) || !self.in_template() && !self.in_default_arg_uses())\n')
s('rtti.rs','        if kind == ExprKind::DeclRefExpr\n            && matches!(decl_kind','        if !'+M%'1b'+' && kind == ExprKind::DeclRefExpr\n            && matches!(decl_kind')
s('rtti.rs','            self.note_this_use(loc);\n            return;','            if !'+M%'1c'+' { self.note_this_use(loc); }\n            return;')
s('rtti.rs','            if self.in_template() {\n                self.note_potential_capture(x, d);','            if self.in_template() && !'+M%'1d'+' {\n                self.note_potential_capture(x, d);')
s('rtti.rs','if ref_init_missing && self.var_has_init(d) {','if !'+M%'1e'+' && ref_init_missing && self.var_has_init(d) {')
# 2 an unevaluated typeid names nothing
s('rtti.rs','        if !self.in_unevaluated() {\n            self.name_typeid','        if !self.in_unevaluated() || '+M%'2'+' {\n            self.name_typeid')
# 3 the warning before the naming
s('rtti.rs','            self.mark_typeid_operand_evaluated(e);\n            self.check_typeid_side_effects(e);','            if '+M%'3'+' { self.check_typeid_side_effects(e); }\n            self.mark_typeid_operand_evaluated(e);\n            if !'+M%'3'+' { self.check_typeid_side_effects(e); }')
# 4 shared operands
s('templ/subst/shared.rs','                    if self.var_def_pending(d) {','                    if !'+M%'4'+' && self.var_def_pending(d) {')
s('templ/subst/shared.rs','        if !self.in_default_arg_uses() {\n            for (d, loc) in pending_vars','        if !self.in_default_arg_uses() || '+M%'4b'+' {\n            for (d, loc) in pending_vars')
# 5 default arguments
s('templ/class.rs','            default_arg_uses: self.inst.default_arg_uses.take(),','            default_arg_uses: if '+M%'5a'+' { self.inst.default_arg_uses.clone() } else { self.inst.default_arg_uses.take() },')
s('templ/class.rs','        self.inst.default_arg_uses = saved.default_arg_uses;','        if !'+M%'5a'+' { self.inst.default_arg_uses = saved.default_arg_uses; }')
s('templ/class.rs','            if self.var_def_pending(f) {\n                self.note_var_rer','            if !'+M%'5b'+' && self.var_def_pending(f) {\n                self.note_var_rer')
# 6 a rebuilt lambda's shared operand
s('templ/subst/lambda.rs','ExprKind::CXXTypeidExpr if self.sema','ExprKind::CXXTypeidExpr if !'+M%'6'+' && self.sema')
# 7 reversed order
s('rtti.rs','            stack[base..].reverse();','            if !'+M%'7'+' { stack[base..].reverse(); }')
s('templ/subst/shared.rs','pending_vars.into_iter().rev()','{ let mut v = pending_vars; if !'+M%'8'+' { v.reverse(); } v }')
s('rtti.rs','if decl_kind == DeclKind::ParmVar && !self.in_template() {','if decl_kind == DeclKind::ParmVar && !self.in_template() && !'+M%'1f'+' {')
