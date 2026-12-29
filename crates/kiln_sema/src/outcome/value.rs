//! Stored constant values.

use kiln_ast::consts::{ByteImage, ByteRange, ConstValue, PtrBase, Reloc, Scalar, UnionMember};
use kiln_ast::decl::LetData;
use kiln_ast::{ConstValueId, DeclId};
use kiln_source::fx::FxHashMap;

use super::UnknownReason;
use super::masks::Site;
use super::stream::{Walker, Written, tag};

/// An object without a name that a stored value points into: written at its
/// first appearance in a stream, by its index afterwards. An object can
/// point into itself.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Object {
    /// A constant the evaluator made.
    Const(ConstValueId),
    /// A temporary with an extended lifetime, or the object of a template
    /// parameter of class type.
    Decl(DeclId),
}

/// The indices of the objects of one stream.
#[derive(Debug, Default)]
pub(super) struct Objects(FxHashMap<Object, u32>);

impl Walker<'_, '_> {
    /// The stored value `v`, with its type, then the constant objects it
    /// points into.
    pub(super) fn value(&mut self, v: ConstValueId) -> Written {
        self.values(vec![v])
    }

    /// A temporary with an extended lifetime or a template parameter
    /// object.
    pub(super) fn unnamed_object(&mut self, d: DeclId) -> Written {
        let mut pointees = Vec::new();
        self.object_decl(d, &mut pointees)?;
        self.values(pointees)
    }

    /// Writes the values of `todo`, the last first, and what they lead to.
    fn values(&mut self, mut todo: Vec<ConstValueId>) -> Written {
        let ast = self.ast;
        while let Some(v) = todo.pop() {
            match ast.consts.get(v) {
                ConstValue::Scalar(s) => self.scalar(s, &mut todo)?,
                ConstValue::Aggregate(image) => self.aggregate(image, None, &mut todo)?,
            }
        }
        Ok(())
    }

    fn scalar(&mut self, s: Scalar<'_>, todo: &mut Vec<ConstValueId>) -> Written {
        match s {
            Scalar::Int { ty, signed, bits } => {
                self.out.bytes(&[tag::INT, u8::from(signed)]);
                self.ty(ty)?;
                self.out.u32(bits.width());
                self.count(bits.words().len());
                for &w in bits.words() {
                    self.out.u64(w);
                }
                Ok(())
            }
            Scalar::Bool { ty, value } => {
                self.out.bytes(&[tag::BOOL, u8::from(value)]);
                self.ty(ty)
            }
            Scalar::Float { ty, kind, bits } => {
                self.out.bytes(&[tag::FLOAT, kind as u8]);
                self.ty(ty)?;
                self.out.u128(bits);
                Ok(())
            }
            Scalar::Null { ty, kind } => {
                self.out.bytes(&[tag::NULL, kind as u8]);
                self.ty(ty)
            }
            Scalar::Pointer { ty, base, offset, designated, past, unions } => {
                self.out.bytes(&[tag::POINTER, u8::from(past)]);
                self.ty(ty)?;
                self.out.u64(offset);
                self.opt_ty(designated)?;
                let ast = self.ast;
                let path = ast.consts.union_path(unions);
                self.count(path.len());
                for &f in path {
                    self.decl_ref(f)?;
                }
                self.ptr_base(base, todo)
            }
            Scalar::MemberPtr { ty, member, kind, derived, path } => {
                self.out.bytes(&[tag::MEMBER_POINTER, kind as u8, u8::from(derived)]);
                self.ty(ty)?;
                self.decl_ref(member)?;
                self.count(path.len());
                for &class in path {
                    let k = self.key(class)?;
                    self.out.u128(k);
                }
                Ok(())
            }
            Scalar::Reflection { ty: _, id: _, alignment: _ } => Err(UnknownReason::Reflection),
        }
    }

    /// The bytes of a class, array, union, complex or vector value, which
    /// of them hold no value, the members of its unions that are active,
    /// and its pointers. `site` masks the bytes.
    fn aggregate(
        &mut self,
        image: ByteImage<'_>,
        site: Option<Site>,
        todo: &mut Vec<ConstValueId>,
    ) -> Written {
        let ByteImage { ty, bytes, relocs, padding, unions } = image;
        self.out.byte(tag::AGGREGATE);
        self.ty(ty)?;
        match site {
            Some(site) => self.masked(site, |w| {
                w.out.text(bytes);
                Ok(())
            })?,
            None => self.out.text(bytes),
        }
        self.count(padding.len());
        for &ByteRange { start, len } in padding {
            self.out.u32(start);
            self.out.u32(len);
        }
        self.count(unions.len());
        for &UnionMember { at, field } in unions {
            self.out.u32(at);
            self.decl_ref(field)?;
        }
        self.count(relocs.len());
        for &Reloc { at, value: _ } in relocs {
            self.out.u32(at);
        }
        todo.extend(relocs.iter().rev().map(|r| r.value));
        Ok(())
    }

    /// What a pointer value points into or at.
    fn ptr_base(&mut self, base: PtrBase, todo: &mut Vec<ConstValueId>) -> Written {
        let ast = self.ast;
        let kind = match base {
            PtrBase::Decl(_) => 0,
            PtrBase::Function(_) => 1,
            PtrBase::Temporary(_) => 2,
            PtrBase::StringLit { lit: _, origin: _ } => 3,
            PtrBase::Const(_) => 4,
            PtrBase::TypeInfo(_) => 5,
            PtrBase::Label { label: _, origin: _ } => 6,
            PtrBase::Absolute => 7,
            PtrBase::LabelDiff { plus: _, minus: _, size: _ } => 8,
        };
        self.out.byte(kind);
        match base {
            PtrBase::Decl(d) => {
                if ast.templates.param_object_value(d).is_some() {
                    self.object_decl(d, todo)
                } else {
                    self.decl_ref(d)
                }
            }
            PtrBase::Function(d) => self.decl_ref(d),
            PtrBase::Temporary(d) => self.object_decl(d, todo),
            PtrBase::StringLit { lit, origin } => {
                // Code generation gives equal literals one object: the
                // expression that made it is not written.
                self.pointee_string(lit, origin)
            }
            // Its line and column are masked, and whether two locations are
            // one object follows from them: written at each appearance. It
            // points to strings only.
            PtrBase::Const(v)
                if self.names.sites.is_location(v)
                    && let ConstValue::Aggregate(image) = ast.consts.get(v) =>
            {
                self.aggregate(image, Some(Site::Location), todo)
            }
            PtrBase::Const(v) => {
                if self.object(Object::Const(v)) {
                    todo.push(v);
                }
                Ok(())
            }
            PtrBase::TypeInfo(t) => self.ty(t),
            // The origin is the `&&label` of the value: the label says it.
            PtrBase::Label { label, origin: _ } => self.decl_ref(label),
            PtrBase::Absolute => Ok(()),
            PtrBase::LabelDiff { plus, minus, size } => {
                self.out.byte(size);
                self.decl_ref(ast.exprs.addr_label(plus))?;
                self.decl_ref(ast.exprs.addr_label(minus))
            }
        }
    }

    /// The index of `o`, and whether this is its first appearance.
    fn object(&mut self, o: Object) -> bool {
        let Objects(index) = &mut self.locals.objects;
        let next = index.len() as u32;
        let i = *index.entry(o).or_insert(next);
        self.out.byte(if i == next { tag::OBJECT } else { tag::OBJECT_AGAIN });
        self.out.u32(i);
        i == next
    }

    /// Object `d`: its type and what it is. Its stored value goes to
    /// `todo`.
    fn object_decl(&mut self, d: DeclId, todo: &mut Vec<ConstValueId>) -> Written {
        let ast = self.ast;
        if !self.object(Object::Decl(d)) {
            return Ok(());
        }
        self.opt_ty(ast.decls.get(d).ty())?;
        let value = if let Some(t) = ast.decls.lifetime_extended(d) {
            // The value is read below, where it can also be a recorded fact.
            let LetData { extending, mangling_index, value: _ } = *t;
            self.out.u32(mangling_index);
            self.decl_ref(extending)?;
            ast.temporary_value(d)
        } else {
            self.none();
            ast.templates.param_object_value(d)
        };
        self.out.byte(u8::from(value.is_some()));
        todo.extend(value);
        Ok(())
    }
}
