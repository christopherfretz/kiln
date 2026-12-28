//! What a reflection value designates, as identities a tooling client can
//! compare with the rows of the written-reference table and write
//! ([expr.reflect], [meta.reflection]; spec/ast.md §18.12.11, WP-5663).
//!
//! A pure query over the finished tables: nothing is recorded for it, so
//! no PCH or module image format knows it.

use crate::ast::Ast;
use crate::ids::{AnnId, ConstValueId, DeclId, DmsId, ListId, QualType, ReflectionId};
use crate::reflect::Reflectee;
use crate::types::TypeView;

/// What a reflection designates ([`Ast::reflected_entity`]). Every
/// declaration in it is an entity key ([`Ast::entity_key`]). Compare two
/// answers as they are; compare a written-reference row with an answer
/// through [`Ast::reflected_key`], never by the row's raw id.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReflectedEntity {
    /// A declaration, namespace, namespace alias, template or concept.
    Entity {
        /// The entity: for `^^ft<int>` the specialization, for a
        /// namespace alias the alias, for `^^::` the translation unit.
        entity: DeclId,
        /// The primary template when `entity` is a specialization of a
        /// function or variable template.
        template: Option<DeclId>,
    },
    /// Any type, as the reflection holds it ([`Ast::reflection_type`]): a
    /// top-level alias is kept, one under a qualifier of its own is not.
    /// [`Ast::type_entity`] gives the declaration it names.
    Type(QualType),
    /// Something `owner` has that is no declaration of its own.
    Part {
        /// The class of a base-specifier, the function of a parameter, the
        /// annotated entity (the class or function when the annotation is
        /// on a base-specifier or parameter; the first declarator's entity
        /// when one attribute is before several declarators). In an
        /// instance of a template each declarator has an annotation of its
        /// own, whose `owner` is that declarator's entity.
        owner: DeclId,
        /// Which part.
        part: ReflectedPart,
    },
    /// A value: the constant ([`crate::consts::ConstStore::get`]).
    Value(ConstValueId),
    /// An object of static storage duration: the pointer constant that
    /// designates it. Neither the reflection of that pointer's value
    /// ([`ReflectedEntity::Value`]) nor that of the variable
    /// ([`ReflectedEntity::Entity`]).
    Object(ConstValueId),
    /// A data member description
    /// ([`crate::reflect::ReflectionTable::dms`], which every finished
    /// parse answers). Where it answers `None` the content is unknown:
    /// refuse, the id is a counter of one parse.
    MemberSpec(DmsId),
    /// The null reflection, or an id the table did not hand out.
    Null,
}

/// The part of [`ReflectedEntity::Part`]'s owner.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReflectedPart {
    /// The direct base-specifier at this position of the class.
    Base(u32),
    /// The parameter at this position of the function (pack elements
    /// counted one by one in an instance). Each declaration of the
    /// function has its own `ParmVar` for it, so there is no declaration
    /// to give.
    Param(u32),
    /// An annotation.
    Annotation {
        /// Where on the owner it is.
        on: AnnotatedPlace,
        /// Its position among the annotations of that place over all
        /// declarations of the owner, first to latest (the order of
        /// `std::meta::annotations_of`). `None`: it is in no list (an
        /// explicit specialization dropped it, or replaced it with a new
        /// annotation of its own parameter, which `annotations_of` then
        /// lists) and has no identity: refuse. It does not say that the
        /// place has no annotation.
        ordinal: Option<u32>,
    },
}

/// Where on its owner an annotation is ([`ReflectedPart::Annotation`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AnnotatedPlace {
    /// On the owner's own declarations.
    Entity,
    /// On the direct base-specifier at this position.
    Base(u32),
    /// On the parameter at this position.
    Param(u32),
}

/// The declaration a type names ([`Ast::type_entity`]); entity keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TypeEntity {
    /// The class, class template specialization, enumeration or alias; for
    /// an alias template specialization, which has no declaration, the
    /// alias template; for the type of a class template's own class
    /// inside the template (`TO *self;`) the pattern's or the partial
    /// specialization's class.
    pub entity: DeclId,
    /// The template when the type is a specialization of a class or alias
    /// template, or the own type of a template's pattern or partial
    /// specialization.
    pub template: Option<DeclId>,
}

impl TypeEntity {
    /// Whether a written-reference row names this type or its template;
    /// `key` is [`Ast::reflected_key`] of the row's `entity`.
    ///
    /// Both are asked because the spelling decides which one the row has,
    /// not its role: `TO<int>::s` has the template and `D::TO::s`, with the
    /// injected-class-name, the specialization. A match on the template
    /// says that the row names the type's template: which specialization
    /// is written there is compared through the type's arguments.
    pub fn is_named_by(self, key: DeclId) -> bool {
        key == self.entity || Some(key) == self.template
    }
}

impl Ast {
    /// What reflection `id` designates. Allocates nothing; constant time,
    /// except that an annotation is searched for among its owner's
    /// annotations, base-specifiers or parameters.
    pub fn reflected_entity(&self, id: ReflectionId) -> ReflectedEntity {
        let entity = |d, template| ReflectedEntity::Entity { entity: self.entity_key(d), template };
        let part = |d, part| ReflectedEntity::Part { owner: self.entity_key(d), part };
        match self.reflections.get(id) {
            Reflectee::Null => ReflectedEntity::Null,
            Reflectee::Type(t) => ReflectedEntity::Type(t),
            Reflectee::Decl(d) => entity(d, self.template_key_of(d)),
            Reflectee::Namespace(d) | Reflectee::NamespaceAlias(d) => entity(d, None),
            Reflectee::Template(n) => {
                let Some(d) = self.types.template_decl(n) else {
                    // A template template parameter: `^^TT` is
                    // value-dependent and never interned.
                    debug_assert!(false, "a reflection of a dependent template name");
                    return ReflectedEntity::Null;
                };
                entity(d, None)
            }
            Reflectee::Value(c) => ReflectedEntity::Value(c),
            Reflectee::Object(c) => ReflectedEntity::Object(c),
            Reflectee::BaseSpec(d, i) => part(d, ReflectedPart::Base(i)),
            Reflectee::FnParam(d, i) => part(d, ReflectedPart::Param(i)),
            Reflectee::DataMemberSpec(s) => ReflectedEntity::MemberSpec(s),
            Reflectee::Annotation(a) => self.reflected_annotation(a),
        }
    }

    /// The identity of declaration `d` of a written-reference row (its
    /// `entity` or `found`), only for comparing the row with an answer of
    /// [`Ast::reflected_entity`] or [`Ast::type_entity`]: a using-shadow and
    /// the `IndirectField` of an anonymous-union member are looked through,
    /// the pattern of a template and a partial specialization answer the
    /// template (the row of a redeclaration or friend declaration of a
    /// template, and that of the injected-class-name inside either, has
    /// them), and the entity is keyed ([`Ast::entity_key`]). A row's raw id
    /// may be any of these, or a later redeclaration, and must not be
    /// compared itself. O(1), but for the walk to an anonymous union's
    /// member.
    ///
    /// For that comparison pass the `entity` or `owner` of the answer
    /// through it as well: an answer can have the template's pattern, or a
    /// class template partial specialization, there. For example one
    /// computed in a template's own body from what is current there
    /// (`std::meta::access_context::current()`,
    /// `std::meta::current_function()`, `std::meta::current_class()`), or
    /// from `parent_of` a non-dependent alias declared there
    /// (`using X = int;`, not `using X = T;`). An answer that holds neither
    /// is not changed.
    ///
    /// Two answers are compared with each other, and an answer is written,
    /// by the unmapped `entity` and `owner`. This call gives a class
    /// template and all its partial specializations one identity: through
    /// it the first bases of `W`, `W<T *>` and `W<T &>` would be one part.
    pub fn reflected_key(&self, d: DeclId) -> DeclId {
        let d = self.strip_shadow(d);
        let d = self.indirect_field_leaf(d).unwrap_or(d);
        self.entity_key(self.template_of_pattern(d).unwrap_or(d))
    }

    /// The declaration type `q` names, qualifiers ignored: an alias answers
    /// the alias, never its target. `None` when the type is no class,
    /// enumeration or alias: `int`, `S *`, `S &`, an array, a function
    /// type, and a dependent type that names no declaration of the
    /// template itself: `T`, `typename T::x`, `TO<T>`,
    /// `typename V<T *>::N`, and in `V`'s own body `V<T>` and, with a
    /// member class `N`, `typename N::NN` (`N` can be explicitly
    /// specialized); an alias, the injected-class-name and a member or
    /// local class or enumeration (no template specialization) have an
    /// answer.
    pub fn type_entity(&self, q: QualType) -> Option<TypeEntity> {
        let mut q = q;
        loop {
            q = match self.types.view(q.ty()) {
                TypeView::Typedef { decl, .. } => {
                    // Its `first` is equivalent: an alias cannot be a friend.
                    return Some(TypeEntity { entity: self.entity_key(decl), template: None });
                }
                TypeView::TemplateSpecialization { name, alias: true, .. } => {
                    // The key changes nothing today: the name is built from
                    // the template's `first` (`Sema::template_name_for` in
                    // templ/actions.rs), and of all templates only a class
                    // template can have a pattern friend as its key
                    // (`Ast::link_after_pattern_friend`).
                    let t = self.entity_key(self.types.template_decl(name)?);
                    return Some(TypeEntity { entity: t, template: Some(t) });
                }
                TypeView::Elaborated { named, .. } => named,
                // No compiler code forms this type today
                // (`TypeContext::using_type` has one caller, a unit test).
                TypeView::Using { underlying, .. } => underlying,
                TypeView::Paren(inner) => inner,
                TypeView::ExtQual { base, .. } => base,
                TypeView::SubstTemplateTypeParm { replacement, .. } => replacement,
                _ => break,
            };
        }
        // The keys below change the answer for one kind of type only, that
        // of a class template's own class inside the template (`TO *self;`).
        // It refers to the declaration that defines the pattern or partial
        // specialization, which may be a redeclaration, and the template
        // may be keyed by a friend (`Ast::link_after_pattern_friend`). Every
        // other record or enumeration type refers to the first declaration,
        // and that call gives no specialization, non-template class or
        // enumeration another key.
        let d = self.types.as_record(q).or_else(|| self.types.as_enum(q))?;
        // Inside a template, the type of its pattern or partial
        // specialization (`TO *self;`) has the template as well.
        let template = self
            .template_key_of(d)
            .or_else(|| self.template_of_pattern(d).map(|t| self.entity_key(t)));
        Some(TypeEntity { entity: self.entity_key(d), template })
    }

    /// The template whose pattern, or whose partial specialization, `d` is.
    /// Both sides of the comparison use it, [`Ast::reflected_key`] for a
    /// row and [`Ast::type_entity`] for a type.
    fn template_of_pattern(&self, d: DeclId) -> Option<DeclId> {
        self.described_template(d)
            .or_else(|| self.partial_spec_info(d).map(|(_, partial)| partial.template))
    }

    /// The key of the primary template `d` is a specialization of.
    fn template_key_of(&self, d: DeclId) -> Option<DeclId> {
        self.spec_info(d).map(|(_, s)| self.entity_key(s.template))
    }

    /// The owner, place and ordinal of annotation `a`.
    fn reflected_annotation(&self, a: AnnId) -> ReflectedEntity {
        let d = self.annots.get(a).decl;
        let answer = |d, on, ordinal| ReflectedEntity::Part {
            owner: self.entity_key(d),
            part: ReflectedPart::Annotation { on, ordinal },
        };
        if let Some(i) = self.decls.param(d).map(|p| p.index)
            && let Some(f) = self.decls.get(d).ctx()
        {
            let ordinal = self.ordinal_over_redecls(a, f, |x| {
                let params = self.decls.function(x).map_or(ListId::EMPTY, |f| f.params);
                self.lists.iter::<DeclId>(params).nth(usize::from(i))
            });
            return answer(f, AnnotatedPlace::Param(u32::from(i)), ordinal);
        }
        let ordinal = self.ordinal_over_redecls(a, d, Some);
        if ordinal.is_none() && self.decls.record(d).is_some() {
            // A base-specifier's annotation has the class as its `decl`.
            let class = self.first(d);
            let bases = self.decls.bases(d, &self.lists).count() as u32;
            for i in 0..bases {
                if let Some(k) = self.position_in(a, self.annots.of_base(class, i)) {
                    return answer(d, AnnotatedPlace::Base(i), Some(k));
                }
            }
        }
        answer(d, AnnotatedPlace::Entity, ordinal)
    }

    /// The position of `a` among the annotations of `on(x)` over the
    /// declarations `x` of `d`'s entity, first to latest.
    fn ordinal_over_redecls(
        &self,
        a: AnnId,
        d: DeclId,
        on: impl Fn(DeclId) -> Option<DeclId>,
    ) -> Option<u32> {
        // Latest first: what precedes the list that holds `a` is added
        // once `a` is found.
        let mut ordinal = None;
        for x in self.redecls_of(d) {
            let list = on(x).map_or(ListId::EMPTY, |x| self.annots.of_decl(x));
            ordinal = match ordinal {
                Some(k) => Some(k + self.lists.get(list).len() as u32),
                None => self.position_in(a, list),
            };
        }
        ordinal
    }

    /// The position of `a` in `list`.
    fn position_in(&self, a: AnnId, list: ListId) -> Option<u32> {
        self.lists.iter::<AnnId>(list).position(|x| x == a).map(|k| k as u32)
    }
}
