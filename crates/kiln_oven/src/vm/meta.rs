//! The reflection intrinsics (`bi::META`; spec/reflection.md §3). A
//! `std::meta::info` value is the [`kiln_ast::ReflectionId`]'s bits (null
//! is 0); the work is sema's, reached through the single
//! [`SemaBridge::meta`] entry point, which holds no borrow of the Oven's
//! state across the call (the running Oven is lent back to sema for
//! anything that evaluates).
//!
//! Each op's purity class ([`MetaOp::purity`]) decides what the call does
//! to memoization: a `Stable` op leaves the evaluation pure, the others
//! mark it impure (no call that reached one is memoized), and a
//! `Mutating` op fails silently in a trial.

use super::Fault;
use crate::compile::TrapInfo;
use crate::kbc::ak;
use crate::meta::materialize::Recipe;
use crate::meta::value::recipe_elem;
use crate::meta::{MAX_META_ARGS, MetaCtx, MetaError, MetaErrorKind, MetaOut, OvenFault, Purity};
use crate::ty::OTy;
use crate::{MetaOp, Note, Oven, SemaBridge};

/// The longest string [`Oven::meta_c_bytes`] reads (a bound on a
/// runaway string).
const MAX_NAME: u64 = 4096;

impl Oven {
    /// The address of variable `d`'s object (a local or parameter, built
    /// in memory because it is reflected) while its lifetime, begun in a
    /// frame of the running evaluation, lasts: what `extract` of an
    /// automatic variable reads ([meta.reflection.extract]; WP-1482).
    /// None for a variable of another evaluation, of a frame that
    /// returned, or whose block ended: never a stale read.
    pub fn meta_local(&self, d: kiln_ast::DeclId) -> Option<u64> {
        let frames = self.stack.get(self.run.entry..).unwrap_or_default();
        self.mem.live.iter().rev().find_map(|&s| {
            let a = self.mem.slots.get(s as usize)?;
            let ours = a.live
                && matches!(a.origin, crate::mem::Origin::Var(v) if v == d)
                && frames.iter().any(|f| f.serial == a.frame);
            ours.then(|| {
                crate::mem::Ptr { slot: s, generation: a.generation, past: false, off: 0 }.encode()
            })
        })
    }

    /// Whether the lifetime of automatic variable `d` began within the
    /// running evaluation and has ended (its block ended or its frame
    /// returned): a dead frame object of `d` made by a frame of this
    /// evaluation. A reflected local lives in memory (`Compiler` scan),
    /// so its dead object keeps its origin until the slot is reused,
    /// which waits for the frame quarantine; once reused this says false,
    /// and `extract` then reads the variable's constant initializer
    /// (never memory), so no stale read can follow. Looked at only by
    /// `extract` and `constant_of` of a local not found live
    /// ([meta.reflection.extract], WP-1521): nothing on the hot path.
    pub fn meta_local_ended(&self, d: kiln_ast::DeclId) -> bool {
        let Some(first) = self.stack.get(self.run.entry).map(|f| f.serial) else {
            return false;
        };
        self.mem.slots.iter().any(|a| {
            !a.live && matches!(a.origin, crate::mem::Origin::Var(v) if v == d) && a.frame >= first
        })
    }

    /// The referent's address of reference parameter `d` of a live frame
    /// of the running evaluation, the innermost activation first: what
    /// `extract` of a reflected reference parameter reads (WP-1505). The
    /// caller bound the reference, and the parameter's register holds the
    /// address for the whole activation (`ParamInfo::is_ref`), so nothing
    /// is added to a frame. None once the frame returned.
    pub fn meta_ref_param(&self, d: kiln_ast::DeclId) -> Option<u64> {
        let frames = self.stack.get(self.run.entry..).unwrap_or_default();
        frames.iter().rev().find_map(|f| {
            let p = self.funcs[f.func as usize].params.iter().find(|p| p.is_ref && p.decl == d)?;
            self.regs.get(f.fb as usize + p.reg as usize).map(|&v| v as u64)
        })
    }

    /// The referent's address of block-scope reference `d` of a live
    /// frame of the running evaluation, while its block lasts: what
    /// `extract` of a reflected reference local reads (WP-1515). Only a
    /// reference whose reflection its function takes has the frame object
    /// holding the address (`Compiler::refl_refs`), made with its block
    /// and ended with it, so it is found as [`Self::meta_local`] finds a
    /// reflected object: None once the block ended or the frame returned.
    pub fn meta_ref_local(&self, d: kiln_ast::DeclId) -> Option<u64> {
        let p = self.meta_local(d)?;
        let s = self.mem.slots.get(crate::mem::Ptr::decode(p).slot as usize)?;
        self.load(p, s.ty, ak::READ).ok().map(|v| v as u64)
    }

    /// Runs reflection intrinsic `sub` (a [`MetaOp`] code) of the
    /// `Op::Builtin` at `pc`: its `n` arguments are in the consecutive
    /// registers from `base` of the frame at `fb`; `t1` is the element
    /// type of the last pointer argument, `t2` the result type.
    pub(super) fn exec_meta(
        &mut self,
        b: &mut dyn SemaBridge,
        pc: usize,
        fb: usize,
        sub: u32,
        (base, n): (usize, usize),
        (t1, t2): (u32, u32),
    ) -> Result<u128, Fault> {
        let Some(op) = MetaOp::from_code(sub) else { return Err(Fault::Invalid) };
        if n > MAX_META_ARGS {
            return Err(Fault::Invalid);
        }
        let mut args = [0u128; MAX_META_ARGS];
        args[..n].copy_from_slice(&self.regs[fb + base..fb + base + n]);
        // The call's site: recipes and exception path (spec/reflection.md
        // §3.5, §8.2).
        let (dst, sidx) = (self.code[pc + 1] as usize, self.code[pc + 4] as usize);
        let site = sidx.checked_sub(1).and_then(|i| self.meta.sites.get(i)).copied();
        if let Some(s) = site {
            for (i, a) in args[..n].iter_mut().enumerate() {
                if let Some(rc) = s.ranges[i] {
                    *a = self.range_arg(rc, *a as u64)?;
                    // Scalars packed for `V`s: as many `V`s as they fill.
                    if let (Some(v), Some(e)) = (s.packed, recipe_elem(&self.types, rc)) {
                        let (es, vs) = (self.types.size(e), self.types.size(v));
                        let bytes = (*a >> 64) as u64 * es;
                        if vs == 0 || !bytes.is_multiple_of(vs) {
                            return Err(Fault::Invalid);
                        }
                        *a = (*a & u128::from(u64::MAX)) | u128::from(bytes / vs) << 64;
                    }
                }
            }
        }
        // A trial for the bridge is a fold or a speculative checkpoint
        // (spec/reflection.md §4.3). The Transactional checkpoint
        // `substitute` opens around an instantiation is not one: a
        // variable template's initializer evaluated there is a real
        // manifestly constant-evaluated evaluation, so its traits and
        // queries may instantiate and evaluate (WP-538). A `Mutating` op
        // still fails under any checkpoint: a rollback cannot undo it.
        let trial = self.run.is_fold() || self.mem.in_speculative_trial();
        // Not under the innermost checkpoint when `substitute` opened it
        // for an instantiation's own evaluations
        // (`Oven::trial_begin_injecting`).
        let no_mutation = trial || self.trial_forbids_effects();
        // A value op, or `type_order` (its `strong_ordering` copied whole).
        let value_op = matches!(op, MetaOp::Value(_) | MetaOp::Trait(crate::TraitOp::TypeOrder));
        // A value op's range argument: its element type (WP-479); a
        // trait's `reflection_range` argument: `info` (WP-484).
        let elem = site
            .filter(|_| value_op || matches!(op, MetaOp::Trait(_)))
            .and_then(|s| {
                s.packed.or_else(|| {
                    s.ranges.iter().flatten().find_map(|&rc| recipe_elem(&self.types, rc))
                })
            })
            .unwrap_or(OTy(t1));
        let elems_inline = value_op
            && site.is_some_and(|s| {
                s.ranges
                    .iter()
                    .flatten()
                    .next()
                    .is_some_and(|rc| matches!(rc, Recipe::Inline { off: 0, .. }))
            });
        // The function whose body holds the call (thunks have none).
        let scope = self.stack.last().and_then(|f| self.funcs[f.func as usize].decl);
        // The function holding the innermost constexpr local initializer
        // that is running (a nested evaluation's point of evaluation).
        let nested_point = (self.run.nested_frame as usize)
            .checked_sub(1)
            .and_then(|i| self.stack.get(i))
            .and_then(|f| self.funcs[f.func as usize].decl);
        // The first register above the calling frame's: where anything
        // the bridge has the Oven evaluate or thaw runs.
        let cur = self.stack[self.stack.len() - 1].func;
        let top = fb + self.funcs[cur as usize].nregs as usize + 1;
        let top = u32::try_from(top).map_err(|_| Fault::Invalid)?;
        let ctx = MetaCtx {
            scope,
            loc: self.site(pc).loc,
            plainly: self.plain(),
            trial,
            elem,
            elems_inline,
            callee: site.map(|s| s.callee),
            nested_point,
            top,
        };
        match op.purity() {
            Purity::Stable => {}
            Purity::PointDependent => self.run.impure += 1,
            Purity::Mutating => {
                self.run.impure += 1;
                if no_mutation {
                    // Under a Transactional checkpoint alone the
                    // evaluation is reported: say why it stopped.
                    let notes = if trial {
                        Vec::new()
                    } else {
                        let msg = format!(
                            "'{}' cannot run while a substitution is being tried \
                             (std::meta::substitute)",
                            op.display()
                        );
                        vec![Note::new(ctx.loc, msg)]
                    };
                    return Err(self.meta_trap(notes));
                }
                if self.inject_depth != 0 {
                    self.injected = true;
                }
            }
        }
        let mut out = MetaOut::Unset;
        let mark = self.refl_mark(b);
        let t = self.hook_meta_begin();
        let r = b.meta(op, &args[..n], &mut out, &ctx, self);
        if let Some(t) = t {
            Oven::hook_meta_end(t, op);
        }
        self.charge_refl(b, mark, matches!(op, MetaOp::Value(_) | MetaOp::Query(_)))?;
        if let Err(e) = r {
            return Err(match e.kind {
                MetaErrorKind::Fault(OvenFault(f)) => f,
                MetaErrorKind::Failed => {
                    if let Some(s) = site
                        && let Some(x) = s.exc
                        && !trial
                        && self.meta_handler()
                        && let Some(first) = e.notes.first()
                        && let Some(t) = b.meta_throw(op, s.callee, &first.msg, ctx.loc)
                    {
                        // Thrown by the block after the call (`bi::META_EXC`).
                        self.meta.pending = Some(t);
                        self.regs[fb + x.flag as usize] = 1;
                        return Ok(0);
                    }
                    let mut notes = e.notes;
                    if notes.is_empty() && !trial {
                        // A silent failure is for a trial, whose notes are
                        // dropped; anywhere else the bridge owes a reason
                        // (WP-538: a trait silently refused under
                        // `substitute`'s checkpoint gave a bare "not a
                        // constant expression").
                        let msg =
                            format!("kiln: internal: '{}' failed without a reason", op.display());
                        notes.push(Note::new(ctx.loc, msg));
                    }
                    self.meta_trap(notes)
                }
                MetaErrorKind::NotImplemented { .. } => self.meta_trap(e.notes),
            });
        }
        if op.purity() == Purity::Mutating {
            // `define_aggregate` completed a class: its provisional slot
            // is rebuilt now, so the rest of this evaluation sees it
            // complete (spec/reflection.md §6.2; O(1) when nothing did).
            self.types.refresh(b);
            self.mp_refresh(b);
        }
        let unfit = |s: &mut Self| {
            let msg = format!("kiln: internal: '{}' produced no result of its type", op.display());
            Err(s.meta_trap(vec![Note::new(ctx.loc, msg)]))
        };
        match out {
            MetaOut::Scalar(v) => Ok(v),
            MetaOut::Info(r) => Ok(u128::from(r.bits())),
            MetaOut::Frozen(_) | MetaOut::Deref(_) | MetaOut::Live { .. } if value_op => {
                let whole = site
                    .and_then(|s| s.result)
                    .filter(|rc| matches!(rc, Recipe::Whole))
                    .map(|_| self.regs[fb + dst] as u64);
                match self.meta_value_out(b, out, OTy(t2), whole, top)? {
                    Some(v) => Ok(v),
                    None => unfit(self),
                }
            }
            MetaOut::Frozen(cv) => Ok(self.thaw_ptr(b, cv, OTy(t2), top)),
            MetaOut::Deref(_) | MetaOut::Live { .. } => unfit(self),
            MetaOut::Str(..)
            | MetaOut::SrcLoc(_)
            | MetaOut::Pair(..)
            | MetaOut::Infos(_)
            | MetaOut::InfoValues(_) => {
                let Some((rc, s)) = site.and_then(|s| Some((s.result?, s))) else {
                    return unfit(self);
                };
                let addr = self.regs[fb + dst];
                if self.materialize_out(b, out, rc, addr as u64, (s.e, top))? {
                    Ok(addr)
                } else {
                    unfit(self)
                }
            }
            MetaOut::Unset => {
                let msg = format!("kiln: internal: '{}' produced no result", op.display());
                Err(self.meta_trap(vec![Note::new(ctx.loc, msg)]))
            }
        }
    }

    /// `bi::META_EXC` at `pc`: fills the message and location arguments
    /// of the pending `std::meta::exception`'s constructor; `^^fn` is the
    /// result.
    pub(super) fn exec_meta_exc(
        &mut self,
        b: &mut dyn SemaBridge,
        pc: usize,
        fb: usize,
    ) -> Result<u128, Fault> {
        let arg = |i: usize| self.code[pc + 1 + i] as usize;
        let site = arg(3).checked_sub(1).and_then(|i| self.meta.sites.get(i)).copied();
        let (Some(s), Some(t)) = (site, self.meta.pending.take()) else {
            return Err(Fault::Invalid);
        };
        let Some(x) = s.exc else { return Err(Fault::Invalid) };
        let (what, at) = (self.regs[fb + arg(1)] as u64, self.regs[fb + arg(2)] as u64);
        let cur = self.stack[self.stack.len() - 1].func;
        let top = fb + self.funcs[cur as usize].nregs as usize + 1;
        let top = u32::try_from(top).map_err(|_| Fault::Invalid)?;
        let ok = self.materialize_out(b, MetaOut::Str(t.what, t.len), x.what, what, (s.e, top))?
            && self.materialize_out(b, MetaOut::SrcLoc(t.at), x.at, at, (s.e, top))?;
        if !ok {
            return Err(Fault::Invalid);
        }
        Ok(u128::from(t.from.bits()))
    }

    /// Whether a try-block of the running evaluation encloses the current
    /// point (an exception thrown here may be caught).
    fn meta_handler(&self) -> bool {
        let entry = self.run.entry;
        self.cleanups
            .iter()
            .rposition(|c| c.func == super::exc::TRY_MARK)
            .is_some_and(|i| self.cleanups[i].depth as usize > entry)
    }

    /// The narrow string at `p` (a pointer argument of the intrinsic
    /// running with `ctx`, whose elements are of the call's last pointer
    /// argument's element type), as written, up to 4096 characters: its
    /// bytes, which need not be UTF-8.
    ///
    /// # Errors
    /// The evaluator's fault reading it (out of bounds, uninitialized).
    pub fn meta_c_bytes(&self, p: u128, ctx: &MetaCtx) -> Result<Vec<u8>, MetaError> {
        let fault = |f| MetaError { notes: Vec::new(), kind: MetaErrorKind::Fault(OvenFault(f)) };
        let (p, ct) = (p as u64, ctx.elem);
        let n = self.bi_strlen(p, ct).map_err(fault)?.min(MAX_NAME);
        let mut bytes = Vec::with_capacity(n as usize);
        let mut q = p;
        for _ in 0..n {
            bytes.push(self.load(q, ct, ak::READ).map_err(fault)? as u8);
            q = self.ptr_add(q, 1, ct).map_err(fault)?;
        }
        Ok(bytes)
    }

    /// Element `i` of the `std::meta::info` array at `p` (the pointer
    /// argument of a `(const info*, size_t)` range intrinsic, so `ctx.elem`
    /// is `info`; spec/reflection-traits.md §1.3). Reads Oven memory in
    /// place: no copy of the range is made.
    ///
    /// # Errors
    /// [`MetaError::invalid`] if the pointer's element type is not `info`
    /// or the element holds no reflection; the evaluator's fault reading
    /// it (out of bounds, uninitialized).
    pub fn meta_info_at(
        &self,
        p: u128,
        i: u64,
        ctx: &MetaCtx,
    ) -> Result<kiln_ast::ReflectionId, MetaError> {
        let fault = |f| MetaError { notes: Vec::new(), kind: MetaErrorKind::Fault(OvenFault(f)) };
        let ct = ctx.elem;
        if self.types.kind(ct) != crate::ty::TyKind::Reflection {
            return Err(MetaError::invalid());
        }
        let q = self.ptr_add(p as u64, i128::from(i), ct).map_err(fault)?;
        let v = self.load(q, ct, ak::READ).map_err(fault)?;
        kiln_ast::ReflectionId::decode_value(v).map(|(id, _)| id).ok_or_else(MetaError::invalid)
    }

    /// The fault reporting a bridge failure: its first note is the
    /// reason, the rest supporting notes; none is a silent failure.
    fn meta_trap(&mut self, notes: Vec<Note>) -> Fault {
        let mut it = notes.into_iter();
        let info = match it.next() {
            Some(first) => TrapInfo { loc: first.loc, msg: first.msg, extra: it.collect() },
            None => {
                TrapInfo { loc: kiln_source::Loc::INVALID, msg: String::new(), extra: Vec::new() }
            }
        };
        let i = self.traps.len() as u32;
        self.traps.push(info);
        Fault::Trap(i)
    }
}
