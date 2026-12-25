//! new-expressions and delete-expressions ([expr.new], [expr.delete];
//! spec/parse.md §5.1): clang's `ParseCXXNewExpression`,
//! `ParseDirectNewDeclarator` and `ParseCXXDeleteExpression`.

use kiln_ast::{ExprId, QualType};
use kiln_diag::DiagId;
use kiln_lex::{Punct, Std, TokFlags, TokKind};
use kiln_sema::DeclSite;
use kiln_sema::DeclaratorContext;
use kiln_sema::declspec::{Chunk, Declarator};
use kiln_sema::new_delete::{NewInit, NewPlacement, NewTypeId};
use kiln_source::Loc;

use crate::keywords::Kw;
use crate::parser::{PExpr, Parser};

impl Parser<'_, '_> {
    /// True at `::new` / `::delete`.
    pub(crate) fn at_global_new_delete(&self) -> bool {
        self.at(Punct::ColonColon) && matches!(self.kw_of(self.peek(1)), Some(Kw::New | Kw::Delete))
    }

    /// A new- or delete-expression, at `::`, `new` or `delete`, followed
    /// by any (ill-formed) postfix suffix: a new-expression is a
    /// unary-expression, so `new int*[n]` cannot be followed by `[`
    /// (clang's `AllowSuffix = false`).
    pub(crate) fn parse_new_delete_expr(&mut self) -> PExpr {
        let start = self.loc();
        let global = self.eat(Punct::ColonColon).is_some();
        let e = if self.at_kw(Kw::New) {
            self.parse_new_expr(global, start)?
        } else {
            self.parse_delete_expr(global, start)?
        };
        let t = self.tok();
        let spelling = match Self::punct_of(t) {
            Some(Punct::LSquare) => "'['",
            Some(Punct::LParen) => "'('",
            Some(Punct::PlusPlus) => "'++'",
            Some(Punct::MinusMinus) => "'--'",
            Some(Punct::Period) => "'.'",
            Some(Punct::Arrow) => "'->'",
            _ => return Some(e),
        };
        let line_start = t.flags.contains(TokFlags::START_OF_LINE);
        if line_start && !matches!(Self::punct_of(t), Some(Punct::Period | Punct::Arrow)) {
            // "expected ';'" is the better diagnostic: the caller's.
            return Some(e);
        }
        let d =
            self.s.diag(DiagId::parse_postfix_after_unary_requires_parens, t.span.lo).arg(spelling);
        self.emit(d);
        self.parse_postfix_suffix(e)
    }

    /// `new` new-placement(opt) new-type-id new-initializer(opt), or
    /// `new` new-placement(opt) `( type-id )` new-initializer(opt).
    fn parse_new_expr(&mut self, global: bool, start: Loc) -> PExpr {
        let kw = self.bump().span;
        let mut placement = None;
        let mut ty_head = None;
        let tid = if self.at(Punct::LParen) {
            let open = self.loc();
            if self.paren_is_type_id(self.pos() + 1) {
                self.bump();
                let (tid, head) = self.parse_paren_new_type_id(open)?;
                ty_head = head;
                Some(tid)
            } else {
                self.bump();
                let mut args = Vec::new();
                if !self.at(Punct::RParen) {
                    args = self.parse_new_expr_list()?;
                }
                let rparen = self.expect_closing(Punct::RParen, Punct::LParen, open);
                self.note_non_gluing_rparen();
                placement = Some(NewPlacement { args, lparen: open, rparen });
                None
            }
        } else {
            None
        };
        let tid = match tid {
            Some(t) => t,
            None if placement.is_some() && self.at(Punct::LParen) => {
                let open = self.bump().span.lo;
                let (t, head) = self.parse_paren_new_type_id(open)?;
                ty_head = head;
                t
            }
            None => {
                let (t, head) = self.parse_new_type_id()?;
                ty_head = head;
                t
            }
        };
        let ty_place = self.s.performer_from_type_head(ty_head);
        // The type-id's last token as consumed: the second `>` of a split
        // `>>`, where the token buffer still has the whole one (WP-6087).
        let mut end = self.prev_lo();
        let init = if self.at(Punct::LParen) {
            let open = self.bump().span.lo;
            let mut args = Vec::new();
            if !self.at(Punct::RParen) {
                // The new-initializer's expression-list may hold
                // braced-init-lists (`new int[2][2]({1, 2}, {3})`), as
                // any parenthesized initializer.
                args = self.parse_expr_list(Punct::RParen)?;
            }
            let rparen = self.expect_closing(Punct::RParen, Punct::LParen, open);
            end = rparen;
            NewInit::Paren(args, open, rparen)
        } else if self.at(Punct::LBrace) {
            let Ok(list) = self.parse_init_list() else {
                return Some(self.s.act_on_error_expr(&[], start));
            };
            end = list.rbrace;
            NewInit::List(list)
        } else {
            NewInit::None
        };
        let e = self.s.act_on_cxx_new(global, start, placement, tid, init, end, ty_place);
        self.s.note_expr_type_place(e, ty_place);
        // spec/ast.md §18.13.6: the `new` keyword names the allocation
        // function, `::` its lead.
        if self.s.records_written_refs() {
            let kw = self.s.measure_written_name(kw);
            self.s.note_written_new_delete(e, kw, global.then_some(start));
        }
        Some(e)
    }

    /// Whether token index `i` begins a class-template, alias-template, or
    /// template-template-parameter name that can stand as a type-specifier
    /// in a parenthesised new-type-id (`new (H2)(t)`, `new (TT)(1.5)`,
    /// `new (N::H2)(t)`, WP-3917), returning the token index past the name.
    fn scan_new_ctad_name(&self, i: usize) -> Option<usize> {
        let t = self.tok_at(i);
        if self.ident_of(t).is_none() && t.kind != TokKind::Punct(Punct::ColonColon) {
            return None;
        }
        let (end, _, class, _, q) = self.scan_name_qual_at(i)?;
        if end <= i {
            return None;
        }
        match class {
            kiln_sema::NameClass::TypeTemplate(d)
                if self.names_ctad_template(q, d) || self.s.names_injected_class(d) =>
            {
                Some(end)
            }
            _ => None,
        }
    }

    /// Advances `j` past a `decltype(e)::name` qualifier inside `new (...)`
    /// when it names a type (`Some(Ok(end))`), returns `Some(Err(()))` when it
    /// names a value (placement expression), or `None` for plain `decltype(e)`.
    fn scan_new_decltype_spec(&mut self, j: usize) -> Option<Result<usize, ()>> {
        self.annotate_scope_loop_at(j);
        if self.has_annotated_scope_at(j) {
            return match self.scan_name(j) {
                Some((e, kiln_sema::NameClass::Type(..), _)) if e > j => Some(Ok(e)),
                Some((_, kiln_sema::NameClass::Value(_), _)) => Some(Err(())),
                _ => None,
            };
        }
        let cc = self.decltype_scope_end(j)?;
        match self.peek_decltype_scope_name(j, cc) {
            Some((e, kiln_sema::NameClass::Type(..))) if e > j => Some(Ok(e)),
            Some((_, kiln_sema::NameClass::Value(_))) => Some(Err(())),
            _ => None,
        }
    }

    /// clang `isTypeIdInParens` after `new (`, for the shapes that need
    /// no tentative parse (TODO(M3)): a simple type followed by `{` or by
    /// a `(` that cannot open an abstract declarator or parameter list
    /// (`new (short(n), 'x') int`) starts an expression. Pre-annotates
    /// unresolved non-dependent specialization and `decltype` scopes at
    /// lookahead positions (`new (O<1+1>::Regular::name)(6)`, WP-4196) so
    /// the real specialization's member classification decides.
    fn paren_is_type_id(&mut self, i: usize) -> bool {
        // A decl-specifier that is no type-specifier (`new (static int)`)
        // starts no expression: clang `isCXXDeclarationSpecifier` takes it
        // as a type-id, whose storage class is then rejected.
        if self.kw_of(self.tok_at(i)).is_some_and(|k| {
            crate::decl::is_decl_specifier_kw(k) && !crate::decl::is_type_specifier_kw(k)
        }) {
            return true;
        }
        self.annotate_scope_loop_at(i);
        if self.is_failed_annotated_scope_at(i) {
            // Already diagnosed: treat `(...)` as placement only when a
            // type-id immediately follows the closing `)` (e.g. `new (Inc<1>::x) int(1)`),
            // otherwise as a parenthesized type-id (`new (Inc<1>::x)(1)`).
            if let Some(after_rparen) = self.skip_balanced(i.saturating_sub(1)) {
                let starts_type = self.is_type_id_start(after_rparen)
                    || self.scan_new_ctad_name(after_rparen).is_some()
                    || self.at_constrained_placeholder_at(after_rparen)
                    || (self.tok_at(after_rparen).kind == TokKind::Punct(Punct::LParen)
                        && (self.is_type_id_start(after_rparen + 1)
                            || self.at_constrained_placeholder_at(after_rparen + 1)));
                return !starts_type;
            }
            return true;
        }
        if self.at_constrained_placeholder_at(i) {
            return true;
        }
        if !self.is_type_id_start(i) && self.scan_new_ctad_name(i).is_none() {
            return false;
        }
        let mut j = i;
        loop {
            let t = self.tok_at(j);
            match self.kw_of(t) {
                Some(Kw::Decltype) => match self.scan_new_decltype_spec(j) {
                    Some(Ok(e)) => j = e,
                    Some(Err(())) => return false,
                    None => return true,
                },
                Some(
                    Kw::Typeof
                    | Kw::TypeofUnqual
                    | Kw::Typename
                    | Kw::Struct
                    | Kw::Class
                    | Kw::Union
                    | Kw::Enum,
                ) => return true,
                Some(k) if crate::decl::is_type_specifier_kw(k) => j += 1,
                Some(_) => break,
                None => {
                    if self.ident_of(t).is_some() || t.kind == TokKind::Punct(Punct::ColonColon) {
                        self.annotate_scope_loop_at(j);
                    }
                    match self.scan_name(j) {
                        Some((e, kiln_sema::NameClass::Type(..), _)) if e > j => j = e,
                        _ => match self.scan_new_ctad_name(j) {
                            Some(e) => j = e,
                            None => break,
                        },
                    }
                }
            }
        }
        let next = self.tok_at(j);
        if next.kind == TokKind::Punct(Punct::LBrace) {
            return false;
        }
        if next.kind != TokKind::Punct(Punct::LParen) {
            return true;
        }
        let after = self.tok_at(j + 1);
        if after.kind == TokKind::Punct(Punct::RParen) {
            // `T()`: a function type only if what follows can continue a
            // parenthesized type-id; `new (A<T>().allocate(1)) T` is a
            // placement whose argument is a member call on a temporary
            // (clang `isTypeIdInParens` requires the closing `)`).
            let k = self.tok_at(j + 2);
            return matches!(
                k.kind,
                TokKind::Punct(
                    Punct::RParen | Punct::Amp | Punct::AmpAmp | Punct::LSquare | Punct::LParen
                )
            ) || self
                .kw_of(k)
                .is_some_and(|w| matches!(w, Kw::Const | Kw::Volatile | Kw::Noexcept | Kw::Throw))
                || (k.kind == TokKind::Punct(Punct::Arrow)
                    && self.kw_of(self.tok_at(i)) == Some(Kw::Auto));
        }
        // Let tentative type-id disambiguation resolve nested abstract
        // declarators / parameter lists vs placement expressions
        // (`new (void (T::*)())`, `new (S(T(1))) int`, `new (Arena(*pb)) int`,
        // `new (Arena((int)b)) int`, `new (S(O<1+1>::Regular::name))`;
        // WP-4196, WP-4241).
        self.is_cxx_type_id_annotating_at(i, crate::tentative::TypeIdContext::InParens).0
    }

    /// expression-list in a new-placement; `None`
    /// after a syntax error (the tokens up to the `)` are skipped).
    fn parse_new_expr_list(&mut self) -> Option<Vec<ExprId>> {
        let mut args = Vec::new();
        loop {
            // [expr.new]/1: new-placement is `( expression-list )`, whose
            // initializer-clauses may be braced-init-lists ([dcl.init]),
            // arguments of the allocation function's call.
            let a = if self.at(Punct::LBrace) {
                self.parse_init_list().ok().map(|l| self.s.act_on_braced_arg(l))
            } else {
                self.parse_assignment_expr()
            };
            let Some(a) = a else {
                self.skip_until(&[Punct::RParen], false, true);
                return None;
            };
            let a = match self.eat(Punct::Ellipsis) {
                Some(l) => self.s.act_pack_expansion(a, l),
                None => a,
            };
            args.push(a);
            if self.eat(Punct::Comma).is_none() {
                return Some(args);
            }
        }
    }

    /// `( type-id )` after the `(`: an ordinary abstract declarator (its
    /// first array bound, if any, is still the allocated array's bound).
    fn parse_paren_new_type_id(
        &mut self,
        open: Loc,
    ) -> Option<(NewTypeId, Option<kiln_sema::performer::TypeHead>)> {
        let loc = self.loc();
        // A class definition here is parsed, then rejected by the
        // declarator (clang's `CXXNew` context, [dcl.type.general]/3).
        self.next_tag_site = Some(kiln_sema::TagSite::TypeId);
        let ds = self.parse_decl_specifiers(DeclaratorContext::TypeName);
        if !ds.has_type_specifier() {
            self.error_here(DiagId::parse_expected_type);
            self.skip_until(&[Punct::RParen], false, true);
            return None;
        }
        let mut d = Declarator::new(DeclaratorContext::TypeName, self.loc());
        d.site = DeclSite::New;
        self.parse_declarator_in_group(&ds, &mut d);
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        let base = if ds.tag_rejected { QualType::ERROR } else { self.s.type_from_declspec(&ds) };
        let base = self.s.apply_type_id_vector_attrs(base, &ds, false);
        let type_loc = ds.type_loc.unwrap_or(loc);
        let (loc, auto_loc) = if ds.auto_constraint.is_some() && ds.constraint_loc.is_valid() {
            (ds.constraint_loc, type_loc)
        } else {
            (type_loc, Loc::INVALID)
        };
        Some((
            NewTypeId {
                base,
                declarator: d,
                loc,
                auto_loc,
                constraint_arg_locs: ds.constraint_arg_locs,
                parenthesized: true,
            },
            ds.type_head,
        ))
    }

    /// new-type-id: type-specifier-seq new-declarator(opt).
    fn parse_new_type_id(&mut self) -> Option<(NewTypeId, Option<kiln_sema::performer::TypeHead>)> {
        let loc = self.loc();
        // A type-specifier-seq here admits no class-specifier: `new
        // struct S {}` allocates `S` with an initializer.
        self.next_tag_site = Some(kiln_sema::TagSite::NoDefinition);
        let ds = self.parse_decl_specifiers(DeclaratorContext::TypeName);
        if !ds.has_type_specifier() {
            self.error_here(DiagId::parse_expected_type);
            return None;
        }
        let mut d = Declarator::new(DeclaratorContext::TypeName, self.loc());
        d.site = DeclSite::New;
        self.parse_new_declarator(&mut d);
        let base = self.s.type_from_declspec(&ds);
        let base = self.s.apply_type_id_vector_attrs(base, &ds, false);
        let type_loc = ds.type_loc.unwrap_or(loc);
        let (loc, auto_loc) = if ds.auto_constraint.is_some() && ds.constraint_loc.is_valid() {
            (ds.constraint_loc, type_loc)
        } else {
            (type_loc, Loc::INVALID)
        };
        Some((
            NewTypeId {
                base,
                declarator: d,
                loc,
                auto_loc,
                constraint_arg_locs: ds.constraint_arg_locs,
                parenthesized: false,
            },
            ds.type_head,
        ))
    }

    /// new-declarator: ptr-operator new-declarator(opt) |
    /// noptr-new-declarator. The ptr-operators are greedy: `new int*[n]`
    /// allocates `n` pointers.
    fn parse_new_declarator(&mut self, d: &mut Declarator) {
        let loc = self.loc();
        match Self::punct_of(self.tok()) {
            Some(Punct::Star) => {
                self.bump();
                let (quals, nulls) = self.parse_ptr_quals();
                let space = self.take_chunk_space();
                self.parse_new_declarator(d);
                d.push_chunk(Chunk::Pointer { quals, loc, space }, nulls);
            }
            Some(Punct::Amp) => {
                self.bump();
                let nulls = self.parse_ref_quals();
                self.parse_new_declarator(d);
                d.push_chunk(Chunk::LRef { loc }, nulls);
            }
            Some(Punct::AmpAmp) => {
                self.bump();
                let nulls = self.parse_ref_quals();
                self.parse_new_declarator(d);
                d.push_chunk(Chunk::RRef { loc }, nulls);
            }
            _ => match self.at_member_pointer() {
                Some(star) => self.parse_member_pointer(d, star, Self::parse_new_declarator),
                None => self.parse_direct_new_declarator(d),
            },
        }
    }

    /// noptr-new-declarator: `[` expression(opt) `]` followed by
    /// `[` constant-expression `]`s.
    ///
    /// `d.end` is left at the last token of the allocated element type
    /// (clang's `TypeRange` end after the first bound is dropped): the
    /// token before the first `[`, or the last `]` with later bounds.
    fn parse_direct_new_declarator(&mut self, d: &mut Declarator) {
        let mut first = true;
        while self.at(Punct::LSquare) && !self.at_cxx11_attr() {
            let elem_end = self.prev_lo();
            let open = self.bump().span.lo;
            let size = if first {
                if self.at(Punct::RSquare) {
                    None
                } else {
                    self.parse_expression().or_else(|| fail(d))
                }
            } else {
                self.parse_constant_expr().or_else(|| fail(d))
            };
            if d.invalid {
                self.skip_until(&[Punct::RSquare], true, false);
                return;
            }
            first = false;
            self.expect_closing(Punct::RSquare, Punct::LSquare, open);
            // [expr.new]/1: these appertain to the array type, outermost
            // included, and an annotation never appertains to a type
            // ([dcl.attr.annotation]/1; GCC 16.1 only warns that it ignores
            // one on the outermost array).
            let mut attrs = Vec::new();
            self.parse_attributes(&mut attrs);
            self.s.reject_annotations_in(&attrs, None);
            d.chunks.push(Chunk::Array { size, loc: open });
            d.end = if d.chunks.len() == 1 { elem_end } else { self.prev_lo() };
        }
    }

    /// `delete` cast-expression or `delete [ ]` cast-expression.
    fn parse_delete_expr(&mut self, global: bool, start: Loc) -> PExpr {
        let mut kw = self.bump().span;
        let mut array = false;
        if self.at(Punct::LSquare) && self.peek_is(1, Punct::RSquare) {
            // [expr.delete]/1: `delete []` is array delete, unless a lambda
            // follows (clang's lookahead: `{`, `<`, `()`, or `(` and two
            // identifiers, so `delete[] (char*)p` is array delete).
            let ident = |p: &Self, n: usize| {
                let t = p.peek(n);
                matches!(t.kind, TokKind::Identifier(_)) && p.kw_of(t).is_none()
            };
            let lambda = match Self::punct_of(self.peek(2)) {
                Some(Punct::LBrace | Punct::Less) => true,
                Some(Punct::LParen) => {
                    self.peek_is(3, Punct::RParen) || (ident(self, 3) && ident(self, 4))
                }
                _ => false,
            };
            if lambda {
                // [expr.delete]/1: `delete [` followed by `]` is always
                // array delete, so a lambda here is ill-formed. clang
                // (`err_lambda_after_delete`) reports it at `delete`,
                // parses the lambda with its postfix suffix and recovers
                // by deleting it as a single object.
                self.s.error(DiagId::parse_lambda_after_delete, start);
                let lambda = self.parse_lambda_expr()?;
                let operand = self.parse_postfix_suffix(lambda)?;
                let cxx26 = self.std >= Std::Cxx26;
                let e = self.s.act_on_cxx_delete(global, false, start, operand, cxx26);
                if self.s.records_written_refs() {
                    let kw = self.s.measure_written_name(kw);
                    self.s.note_written_new_delete(e, kw, global.then_some(start));
                }
                return Some(e);
            }
            let open = self.bump().span.lo;
            self.expect_closing(Punct::RSquare, Punct::LSquare, open);
            // `delete[]` is one entry over its three tokens (as the
            // operator-function-id `operator delete[]`).
            kw.hi = self.tok_at(self.pos().saturating_sub(1)).span.hi;
            array = true;
        }
        // Measured before the operand, which may be long (spec/ast.md
        // §18.2.1, WP-4973).
        let kw = self.s.records_written_refs().then(|| self.s.measure_written_name(kw));
        let operand = self.parse_cast_expr()?;
        let cxx26 = self.std >= Std::Cxx26;
        let e = self.s.act_on_cxx_delete(global, array, start, operand, cxx26);
        // spec/ast.md §18.13.6: the keyword names the deallocation
        // function, `::` its lead.
        if let Some(kw) = kw {
            self.s.note_written_new_delete(e, kw, global.then_some(start));
        }
        Some(e)
    }
}

/// Marks `d` invalid (a bound failed to parse).
fn fail(d: &mut Declarator) -> Option<ExprId> {
    d.invalid = true;
    None
}
