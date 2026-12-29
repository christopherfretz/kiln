//! Stored constant values.

use kiln_ast::ConstValueId;
use kiln_ast::consts::{ConstValue, PtrBase, Scalar};

use super::UnknownReason;
use super::stream::{Walker, Written, fact, tag};

impl Walker<'_, '_> {
    /// The stored value `v`, with its type.
    pub(super) fn value(&mut self, v: ConstValueId) -> Written {
        let ast = self.ast;
        match ast.consts.get(v) {
            ConstValue::Scalar(s) => self.scalar(s),
            ConstValue::Aggregate(_) => Err(fact("aggregate value")),
        }
    }

    fn scalar(&mut self, s: Scalar<'_>) -> Written {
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
            Scalar::Float { ty: _, kind: _, bits: _ } => Err(fact("floating-point value")),
            Scalar::Null { ty: _, kind: _ } => Err(fact("null pointer value")),
            Scalar::Pointer { ty: _, base, offset: _, designated: _, past: _, unions: _ } => {
                ptr_base(self, base)
            }
            Scalar::MemberPtr { ty: _, member: _, kind: _, derived: _, path: _ } => {
                Err(fact("member pointer value"))
            }
            Scalar::Reflection { ty: _, id: _, alignment: _ } => Err(UnknownReason::Reflection),
        }
    }
}

/// Writes what a pointer value points into or at.
fn ptr_base(_: &mut Walker<'_, '_>, base: PtrBase) -> Written {
    match base {
        PtrBase::Decl(_) => Err(fact("pointer to a variable")),
        PtrBase::Function(_) => Err(fact("pointer to a function")),
        PtrBase::Temporary(_) => Err(fact("pointer to a temporary")),
        PtrBase::StringLit { lit: _, origin: _ } => Err(fact("pointer to a string literal")),
        PtrBase::Const(_) => Err(fact("pointer to a constant object")),
        PtrBase::TypeInfo(_) => Err(fact("pointer to type information")),
        PtrBase::Label { label: _, origin: _ } => Err(fact("pointer to a label")),
        PtrBase::Absolute => Err(fact("absolute pointer")),
        PtrBase::LabelDiff { plus: _, minus: _, size: _ } => Err(fact("label difference")),
    }
}
