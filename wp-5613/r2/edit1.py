import re
p='crates/kiln_ast/src/dump/names.rs'; s=open(p).read()
a=s.index("        let parent = self.key_context(c);\n        self.write_key_scope(parent, depth + 1, out);\n")
s=s.replace("""        let parent = self.key_context(c);
        self.write_key_scope(parent, depth + 1, out);
        match kind {
""","""        let parent = self.key_context(c);
        self.write_key_scope(parent, depth + 1, out);
        if !self.subst_key_args || kind.is_function() || kind == DeclKind::FunctionTemplate {
            // [`Self::write_key_function`] has its own frame.
            return self.write_key_scope_component(c, parent, out);
        }
        let decl = self.ast.first(c);
        if SubstNameFrame::holds(self.subst_name_frame, decl) {
            return self.write_enclosing_key_scope(c, out);
        }
        let frame = SubstNameFrame { decl, parent: self.subst_name_frame };
        let names = AstNames { subst_name_frame: Some(&frame), ..*self };
        names.write_key_scope_component(c, parent, out);
    }

    /// A scope of a key inside its own component: what the component
    /// prints beside its name is left out, with a marker.
    fn write_enclosing_key_scope(&self, c: DeclId, out: &mut String) {
        let ast = self.ast;
        match ast.decls.get(c).kind() {
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::ParmVar => out.push_str("(enclosing parameter)::"),
            DeclKind::Enum if ast.is_transparent(c) => {}
            DeclKind::LinkageSpec | DeclKind::Export => {}
            _ => {
                self.write_key_component(c, out);
                if ast.spec_info(c).is_some() || ast.partial_spec_info(c).is_some() {
                    out.push_str("<(enclosing arguments)>");
                }
                out.push_str("::");
            }
        }
    }

    /// The component of [`Self::write_key_scope`] that scope `c` prints.
    fn write_key_scope_component(&self, c: DeclId, parent: Option<DeclId>, out: &mut String) {
        let n = self.ast.decls.get(c);
        let kind = n.kind();
        match kind {
""",1)
i=s.index("    /// The template arguments `args` of `c`, a scope of a key. A closure\n"); j=s.index("    /// A template parameter's declaration context is the scope where its\n")
s=s[:i]+s[j:]
s=s.replace("self.write_key_scope_args(c, args, out);","crate::types::write_arg_list_scoped_of(&self.ast.types, self, c, args, out);")
s=s.replace("self.write_key_scope_args(c, info.canonical, out);","crate::types::write_arg_list_scoped_of(\n                        &self.ast.types,\n                        self,\n                        c,\n                        info.canonical,\n                        out,\n                    );")
s=s.replace("""    /// `f<args>(params) quals`; linkage specifications, export blocks and
    /// unscoped enumerations are transparent.
""","""    /// `f<args>(params) quals`; linkage specifications, export blocks and
    /// unscoped enumerations are transparent.
    ///
    /// A closure's scope is the declaration it is written in
    /// ([expr.prim.lambda.closure]/2), so what a component prints (template
    /// arguments, a parameter's type, a signature) can hold a closure whose
    /// scope is that component again. In a substitution key every component
    /// is therefore printed under a [`SubstNameFrame`] of its declaration,
    /// and one already being printed prints a marker. A name leads to an
    /// enclosing declaration only through this function, so no key's name
    /// is endless.
""",1)
open(p,'w').write(s)
