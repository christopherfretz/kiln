//! Class and enumeration rows: what the layout, the vtables, the calling
//! convention and code generation read of a class, and the address of a
//! member of an anonymous struct or union.

use kiln_abi::emission::{EmissionOpts, EmissionQuery, Emit};
use kiln_ast::attr::AttrNode;
use kiln_ast::decl::{
    BaseSpec, DeclFlags, DeclKind as K, DefinitionBits, EnumData, EnumeratorData, FieldData,
    FnSpec, FunctionData, RecordData, TagKind,
};
use kiln_ast::types::{FuncInfo, TypeView};
use kiln_ast::visibility::VisibilityQuery;
use kiln_ast::{Ast, DeclId, QualType};

use super::UnknownReason;
use super::rows::meaning;
use super::stream::{Walker, Work, Written, fact, tag};

/// How deep anonymous classes nest before the walk gives up.
const MAX_NESTING: usize = 256;

impl Walker<'_, '_> {
    /// The row of the class whose first declaration is `d`. Its references
    /// are its bases, the classes and enumerations of its fields, its
    /// virtual member functions, the selected destructor and that
    /// destructor's deallocation function, and what an alignment or a
    /// bit-field width names: a type or a member function that it writes
    /// otherwise is written by key alone.
    pub(super) fn class_row(&mut self, d: DeclId, visibility: &VisibilityQuery<'_>) -> Written {
        let ast = self.ast;
        let def = ast.definition(d).ok_or(UnknownReason::ErrorNode)?;
        self.out.bytes(&[
            tag::CLASS,
            ast.decls.get(def).kind() as u8,
            visibility.class_lv(d).vis as u8,
        ]);
        let emission = ast.vtable_emission(d, EmissionOpts::default());
        self.out.text(format!("{emission:?}").as_bytes());
        let chain = self.declarations(def);
        self.attrs_of(&chain, AttrNode::INHERITED)?;
        self.run()?;
        self.out.byte(u8::from(ast.is_cxxabi_fundamental_type_info(d)));
        // An anonymous struct or union has no row: its attributes and
        // fields follow those of the class it is in, in the order the
        // fields are met.
        let mut parts = vec![def];
        self.record(def, &mut parts)?;
        let mut next = 1;
        while let Some(&part) = parts.get(next) {
            next += 1;
            let chain = self.declarations(part);
            self.attrs_of(&chain, AttrNode::INHERITED)?;
            self.run()?;
            self.record(part, &mut parts)?;
        }
        let bits = ast.decls.record(def).ok_or(UnknownReason::ErrorNode)?.defn;
        let key = bits
            .is_dynamic()
            .then(|| Emit::new(ast, EmissionOpts::default()).key_function(def))
            .flatten();
        match key {
            // A virtual member, reached as one.
            Some((f, body)) => {
                self.name_entity(f)?;
                self.out.byte(u8::from(body.is_some()));
            }
            None => self.none(),
        }
        match self.selected_destructor(def) {
            Some(f) => {
                self.name_entity(f)?;
                self.reach(f);
                let deletes = &ast.decls.cold.dtor_delete;
                let own = ast.definition(f).and_then(|x| deletes.get(x));
                if let Some(&o) = own.or_else(|| deletes.get(ast.first(f))) {
                    self.reach(o);
                }
            }
            None => self.none(),
        }
        Ok(())
    }

    /// The destructor that the destruction of an object of class `def`
    /// calls. An implicit trivial one is declared when something first
    /// names it and is never called: with it and without it the class is
    /// the same.
    fn selected_destructor(&self, def: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let f = ast.destructor(def)?;
        let spec = ast.decls.function(f)?.spec;
        let unused = ast.decls.get(f).has(DeclFlags::IMPLICIT)
            && spec.is_trivial()
            && !spec.is_virtual()
            && !spec.is_deleted();
        (!unused).then_some(f)
    }

    /// One class definition: `parts` gets the anonymous classes in it.
    fn record(&mut self, def: DeclId, parts: &mut Vec<DeclId>) -> Written {
        let ast = self.ast;
        let data = ast.decls.record(def).ok_or(UnknownReason::ErrorNode)?;
        // Identity: the redeclaration and template links. The members and
        // bases are read by their iterators. A closure's captures are its
        // fields.
        let RecordData { redecl: _, members: _, bases: _, defn, templ: _, lambda: _, tag } = *data;
        self.out.byte(tag as u8);
        // A use after the definition sets the bit, for debug information.
        self.out.u64(defn.without(DefinitionBits::COMPLETE_DEFINITION_REQUIRED).bits());
        self.out.u32(ast.decls.cold.record_pack.get(def).copied().map_or(0, u32::from));
        let bases: Vec<BaseSpec> = ast.decls.bases(def, &ast.lists).copied().collect();
        self.count(bases.len());
        for (i, b) in bases.into_iter().enumerate() {
            // Location: the specifier's.
            let BaseSpec { ty, loc: _, is_virtual, access, pack_expansion } = b;
            if pack_expansion {
                return Err(UnknownReason::ErrorNode);
            }
            if !ast.lists.is_empty(ast.annots.of_base(ast.first(def), i as u32)) {
                return Err(fact("annotation"));
            }
            // An omitted access is the class key's.
            let access = match access {
                kiln_ast::decl::Access::None => match tag {
                    TagKind::Struct | TagKind::Union => kiln_ast::decl::Access::Public,
                    TagKind::Class => kiln_ast::decl::Access::Private,
                },
                kiln_ast::decl::Access::Public
                | kiln_ast::decl::Access::Protected
                | kiln_ast::decl::Access::Private => access,
            };
            self.name_type(ty)?;
            self.reach_value(ty);
            self.out.bytes(&[u8::from(is_virtual), access as u8]);
        }
        let own: Vec<DeclId> = ast.own_members(def).collect();
        let mut constructor_template = false;
        for m in own {
            let kind = ast.decls.get(m).kind();
            match kind {
                K::Field => self.member_field(m, parts)?,
                K::CXXMethod | K::CXXConstructor | K::CXXDestructor | K::CXXConversion => {
                    self.member_function(m)?;
                }
                K::FunctionTemplate => {
                    let pattern = ast.template_info(m).and_then(|t| t.pattern);
                    constructor_template |= pattern
                        .is_some_and(|p| ast.decls.get(p).kind() == K::CXXConstructor);
                }
                // Entities with rows of their own: static data members,
                // nested types.
                K::Var
                | K::VarTemplateSpecialization
                | K::CXXRecord
                | K::ClassTemplateSpecialization
                | K::Enum
                // Names, patterns and checks: nothing reads them of the
                // class once it is complete.
                | K::IndirectField
                | K::EnumConstant
                | K::Typedef
                | K::TypeAlias
                | K::Using
                | K::UsingEnum
                | K::UsingShadow
                | K::ConstructorUsingShadow
                | K::UsingPack
                | K::UsingDirective
                | K::AccessSpec
                | K::Friend
                | K::FriendTemplate
                | K::StaticAssert
                | K::Empty
                | K::ClassTemplate
                | K::ClassTemplatePartialSpecialization
                | K::VarTemplate
                | K::VarTemplatePartialSpecialization
                | K::TypeAliasTemplate
                | K::CXXDeductionGuide
                | K::ConstevalBlock => {}
                K::TranslationUnit
                | K::Namespace
                | K::NamespaceAlias
                | K::LinkageSpec
                | K::Export
                | K::FileScopeAsm
                | K::UnresolvedUsingValue
                | K::UnresolvedUsingTypename
                | K::UnresolvedUsingIfExists
                | K::Function
                | K::ParmVar
                | K::ImplicitParam
                | K::Binding
                | K::Concept
                | K::BuiltinTemplate
                | K::TemplateTypeParm
                | K::NonTypeTemplateParm
                | K::TemplateTemplateParm
                | K::ImplicitConceptSpecialization
                | K::RequiresExprBody
                | K::LifetimeExtendedTemporary
                | K::TemplateParamObject
                | K::Label
                | K::ContractResultName => {
                    return Err(super::stream::not_covered(super::Uncovered::Decl(kind)));
                }
            }
        }
        // The end of the members, and whether a constructor template was
        // one of them (its instantiations are).
        self.out.bytes(&[tag::NONE, u8::from(constructor_template)]);
        Ok(())
    }

    fn member_field(&mut self, d: DeclId, parts: &mut Vec<DeclId>) -> Written {
        let ast = self.ast;
        let data = ast.decls.field(d).ok_or(UnknownReason::ErrorNode)?;
        // The initializer has a row of its own, when it is instantiated;
        // that there is one is a flag.
        let FieldData { bit_width, init: _, flags } = *data;
        let node = ast.decls.get(d);
        self.out.byte(tag::MEMBER_FIELD);
        match node.name().as_ident() {
            Some(name) => self.symbol(name),
            None => self.none(),
        }
        let ty = node.ty().ok_or(UnknownReason::ErrorNode)?;
        if let Some(inner) = self.anonymous_class(ty) {
            let inner = ast.definition(inner).ok_or(UnknownReason::ErrorNode)?;
            if parts.len() >= MAX_NESTING {
                return Err(fact("anonymous classes nested too deeply"));
            }
            parts.push(inner);
            self.out.bytes(&[tag::ANONYMOUS, ast.types.canonical(ty).quals_bits()]);
        } else {
            self.name_type(ty)?;
            self.reach_value(ty);
        }
        self.out.byte(node.misc().access() as u8);
        self.out.u32(flags);
        self.attrs_of(&[d], 0)?;
        self.defer(&[Work::OptExpr(bit_width)]);
        self.run()
    }

    /// A member function: its key and what is read of it through the
    /// class. An implicit member that is not virtual is declared when
    /// something first names it; what the class says of it is in the
    /// definition bits.
    ///
    /// Its exception specification is not among the facts: whatever calls
    /// the function leads to its own row, which holds it.
    fn member_function(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let data = ast.decls.function(d).ok_or(UnknownReason::ErrorNode)?;
        // Identity: the links. The parameters are in the type, the body in
        // the function's own row.
        let FunctionData { redecl: _, params: _, body: _, spec, templ: _ } = *data;
        let node = ast.decls.get(d);
        if node.has(DeclFlags::IMPLICIT) && !spec.is_virtual() {
            return Ok(());
        }
        self.out.bytes(&[tag::MEMBER_FUNCTION, node.kind() as u8]);
        self.name_entity(d)?;
        if !spec.is_virtual() {
            self.out.bytes(&member_facts(spec));
            return Ok(());
        }
        self.reach(d);
        self.out.u32(meaning(spec).bits());
        self.member_signature(node.ty())?;
        let overridden: Vec<DeclId> = ast.overridden_methods(d).collect();
        self.count(overridden.len());
        for o in overridden {
            self.name_entity(o)?;
        }
        Ok(())
    }

    /// The type of a virtual function without its exception specification,
    /// which the function's own row holds: sema can compute it in one parse
    /// and not in the other.
    fn member_signature(&mut self, ty: Option<QualType>) -> Written {
        let ast = self.ast;
        let proto = *ty.and_then(|t| ast.types.proto(t)).ok_or(UnknownReason::ErrorNode)?;
        let info = proto.info();
        if info.param_abis() != 0 {
            return Err(fact("parameter with an ABI attribute"));
        }
        // Spelling: where the return type was written.
        self.out.u32(info.bits() & !FuncInfo::TRAILING);
        let params = ast.types.params(&proto).to_vec();
        self.count(params.len());
        for t in std::iter::once(proto.ret()).chain(params) {
            self.name_type(t)?;
        }
        Ok(())
    }

    /// The row of the enumeration whose first declaration is `d`.
    pub(super) fn enumeration_row(
        &mut self,
        d: DeclId,
        visibility: &VisibilityQuery<'_>,
    ) -> Written {
        let ast = self.ast;
        // A fixed underlying type makes an opaque enumeration complete.
        let definition = ast.definition(d);
        self.out.byte(u8::from(definition.is_some()));
        let def = definition.unwrap_or(d);
        self.enumeration_facts(def, visibility)?;
        let enumerators: Vec<DeclId> = ast.members(def).collect();
        self.count(enumerators.len());
        for e in enumerators {
            let data = ast.decls.enumerator(e).ok_or(UnknownReason::ErrorNode)?;
            // Spelling: the initializer, whose value is stored.
            let EnumeratorData { value, init: _ } = *data;
            let name = ast.decls.get(e).name().as_ident().ok_or(UnknownReason::ErrorNode)?;
            self.symbol(name);
            self.value(value.ok_or(UnknownReason::ErrorNode)?)?;
            self.attrs(e)?;
        }
        self.run()
    }

    /// What a declaration of an enumeration says.
    pub(super) fn enumeration_facts(
        &mut self,
        d: DeclId,
        visibility: &VisibilityQuery<'_>,
    ) -> Written {
        let ast = self.ast;
        let data = ast.decls.enumeration(d).ok_or(UnknownReason::ErrorNode)?;
        // Identity: the links. The enumerators are read by their iterator.
        let EnumData { redecl: _, members: _, int_type, promotion_type, flags, templ: _ } = *data;
        self.out.bytes(&[tag::ENUMERATION, visibility.class_lv(d).vis as u8]);
        for t in [int_type, promotion_type] {
            match t {
                Some(t) => self.name_type(t)?,
                None => self.none(),
            }
        }
        // The other flags are spelling and the state of the definition.
        self.out.u32(flags & (EnumData::SCOPED | EnumData::FIXED));
        let chain = self.declarations(d);
        self.attrs_of(&chain, AttrNode::INHERITED)?;
        self.run()
    }

    /// The declarations of `d`'s entity, the first one first.
    pub(super) fn declarations(&self, d: DeclId) -> Vec<DeclId> {
        let mut chain: Vec<DeclId> = self.ast.redecls_of(d).collect();
        chain.reverse();
        chain
    }

    /// The class or enumeration an object of type `q` holds, by value.
    fn reach_value(&mut self, q: QualType) {
        let types = &self.ast.types;
        let mut q = types.canonical(q);
        loop {
            let view = types.canonical_view(q);
            if let TypeView::Record(d) | TypeView::Enum(d) = view {
                self.reach(d);
                return;
            }
            let inner = if let TypeView::Atomic(t) = view { Some(t) } else { types.element(q) };
            let Some(inner) = inner else { return };
            q = types.canonical(inner);
        }
    }

    /// The anonymous struct or union that `q` is.
    pub(super) fn anonymous_class(&self, q: QualType) -> Option<DeclId> {
        self.ast.types.as_record(q).filter(|&r| self.ast.is_anonymous_record(r))
    }

    /// Where field `d` is when neither its name nor its class's name says
    /// so: the ordinals of the fields that lead to it from the nearest
    /// class that is not anonymous, or from the anonymous union of a
    /// function's body that it is in. `None` for any other field.
    pub(super) fn field_path(
        &self,
        d: DeclId,
    ) -> Result<Option<(DeclId, Vec<u32>)>, UnknownReason> {
        let ast = self.ast;
        let class = class_of(ast, d).ok_or(UnknownReason::ErrorNode)?;
        if ast.decls.get(d).name().as_ident().is_some() && !ast.is_anonymous_record(class) {
            return Ok(None);
        }
        let (path, class) = self.path_from(d, class)?;
        Ok(Some((class, path)))
    }

    /// The same for the anonymous class `inner`: the path of its field. The
    /// union of a function's body has a variable instead of a field, and
    /// its path is empty.
    pub(super) fn anonymous_path(
        &self,
        inner: DeclId,
    ) -> Result<(DeclId, Vec<u32>), UnknownReason> {
        if is_block_union(self.ast, inner) {
            return Ok((self.ast.first(inner), Vec::new()));
        }
        let (field, class) = self.field_of_anonymous(inner)?;
        let (path, class) = self.path_from(field, class)?;
        Ok((class, path))
    }

    fn path_from(
        &self,
        mut field: DeclId,
        mut class: DeclId,
    ) -> Result<(Vec<u32>, DeclId), UnknownReason> {
        let mut path = Vec::new();
        for _ in 0..MAX_NESTING {
            let i =
                fields(self.ast, class).position(|f| f == field).ok_or(UnknownReason::ErrorNode)?;
            path.push(i as u32);
            if !self.ast.is_anonymous_record(class) || is_block_union(self.ast, class) {
                path.reverse();
                return Ok((path, self.ast.first(class)));
            }
            (field, class) = self.field_of_anonymous(class)?;
        }
        Err(fact("anonymous classes nested too deeply"))
    }

    /// The unnamed field whose type is the anonymous class `inner`, and
    /// the class it is in.
    fn field_of_anonymous(&self, inner: DeclId) -> Result<(DeclId, DeclId), UnknownReason> {
        let ast = self.ast;
        let Some(outer) = class_of(ast, inner) else {
            return Err(fact("anonymous union outside a class"));
        };
        let holds = |f: &DeclId| {
            ast.decls
                .get(*f)
                .ty()
                .and_then(|t| ast.types.as_record(t))
                .is_some_and(|r| ast.first(r) == ast.first(inner))
        };
        let field = fields(ast, outer).find(holds).ok_or(UnknownReason::ErrorNode)?;
        Ok((field, outer))
    }

    /// Writes a path of [`Self::field_path`] and names its class.
    pub(super) fn path(&mut self, class: DeclId, path: &[u32]) -> Written {
        self.out.byte(tag::PATH);
        self.name_entity(class)?;
        self.reach(class);
        self.count(path.len());
        for &i in path {
            self.out.u32(i);
        }
        Ok(())
    }
}

/// The fields of `class` in order.
pub(super) fn fields(ast: &Ast, class: DeclId) -> impl Iterator<Item = DeclId> + '_ {
    let def = ast.definition(class).unwrap_or(class);
    ast.members(def).filter(|&m| ast.decls.get(m).kind() == K::Field)
}

/// The class whose member `d` is.
fn class_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    ast.decls.get(d).ctx().filter(|&c| ast.decls.record(c).is_some())
}

/// Whether `d` is an anonymous union declared in a function's body. Its key
/// is its position among the types of the function, and the function's row
/// holds its definition ([`super::local`]).
pub(super) fn is_block_union(ast: &Ast, d: DeclId) -> bool {
    ast.is_anonymous_record(d)
        && ast.semantic_parent(d).is_some_and(|p| ast.decls.get(p).kind().is_function())
}

/// The nearest class around `d` that is not anonymous, `d` itself if it is
/// not: the one whose row describes `d`.
pub(super) fn named_class(ast: &Ast, d: DeclId) -> DeclId {
    let mut d = d;
    for _ in 0..MAX_NESTING {
        if !ast.is_anonymous_record(d) {
            break;
        }
        let Some(outer) = class_of(ast, d) else { break };
        d = outer;
    }
    ast.first(d)
}

/// What the layout, the calling convention and code generation read of a
/// member function that is not virtual, from the class.
fn member_facts(spec: FnSpec) -> [u8; 9] {
    [
        spec.storage() as u8,
        spec.defaulted() as u8,
        u8::from(spec.is_pure()),
        u8::from(spec.is_deleted()),
        u8::from(spec.is_trivial()),
        u8::from(spec.not_selected()),
        u8::from(spec.is_final()),
        u8::from(spec.has_explicit_object()),
        u8::from(spec.is_immediate()),
    ]
}
