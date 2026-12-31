//! Declarations ([dcl], [namespace], [class.mem]; spec/parse.md §4).

use kiln_ast::attr::{AttrKind, AttrSyntax};
use kiln_ast::decl::{EnumData, InitStyle};
use kiln_ast::decl_extents::NamespaceHead;
use kiln_ast::expr::ExprKind;
use kiln_ast::names::DeclName;
use kiln_ast::strings::StringEncoding;
use kiln_ast::types::{
    AutoKeyword, ExcSpec, Quals, RefQual, TagKeyword, TypeAttrKind, UnaryTransformKind,
};
use kiln_ast::written_refs::{QualLink, RefQualifier, RefRole, WrittenRefId};
use kiln_ast::{AttrId, DeclId, ExprId, QualType};
use kiln_diag::{DiagId, FixIt};
use kiln_lex::{Punct, Std, TokFlags, TokKind};
use kiln_sema::declspec::SpecError;
use kiln_sema::{
    BindingId, Chunk, DeclSpec, Declarator, DeclaratorContext, Decomposition, DefaultArg,
    Designator, InitItem, InitList, InitValue, Initializer, NameClass, NullSpec, ParamInfo, Sign,
    SpecialName, StorageSpec, TagDefinedIn, TagSite, TagUse, TypeSpecKind, Width,
};
use kiln_sema::{ContractDeclKind, DeclSite};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span, activity};

use crate::class::LateToks;
use crate::fp_pragma::FpAt;
use crate::keywords::Kw;
use crate::parser::{ParamTypename, Parser};
use crate::templ::TemplateDeclKind;

/// A name of a namespace definition: the name, its location, and the
/// `inline` written on it, if any (`A::inline B`).
type NamespaceName = (Symbol, Loc, Option<Loc>);

/// A parsed `type-id` together with any tag declared directly by its
/// decl-specifier-seq (for alias-declarations, `[dcl.typedef]/9`).
struct ParsedTypeId {
    ty: QualType,
    declared_tag: Option<DeclId>,
    anon_tag: Option<(DeclId, TagKeyword)>,
    type_head: Option<kiln_sema::performer::TypeHead>,
}

/// True for a keyword that can begin a type-specifier-seq ([dcl.type]).
pub(crate) fn is_type_specifier_kw(k: Kw) -> bool {
    matches!(
        k,
        Kw::Void
            | Kw::Bool
            | Kw::Char
            | Kw::WChar
            | Kw::Char8
            | Kw::Char16
            | Kw::Char32
            | Kw::Short
            | Kw::Int
            | Kw::Long
            | Kw::Signed
            | Kw::Unsigned
            | Kw::Float
            | Kw::Double
            | Kw::Int128
            | Kw::BitInt
            | Kw::ExtInt
            | Kw::Float128
            | Kw::Float16
            | Kw::Float32
            | Kw::Float64
            | Kw::StdFloat128
            | Kw::Float32x
            | Kw::Float64x
            | Kw::Bf16
            | Kw::Fp16
            | Kw::Decimal32
            | Kw::Decimal64
            | Kw::Decimal128
            | Kw::Complex
            | Kw::Imaginary
            | Kw::Auto
            | Kw::GnuAutoType
            | Kw::Const
            | Kw::Volatile
            | Kw::Restrict
            | Kw::Struct
            | Kw::Class
            | Kw::Union
            | Kw::Enum
            | Kw::Typename
            | Kw::Decltype
            | Kw::Typeof
            | Kw::TypeofUnqual
            | Kw::Atomic
            | Kw::Nonnull
            | Kw::Nullable
            | Kw::NullUnspecified
            | Kw::NullableResult
    )
}

/// The clang nullability qualifier keyword `k` names (spec/parse.md).
pub(crate) fn nullability_kw(k: Kw) -> Option<TypeAttrKind> {
    Some(match k {
        Kw::Nonnull => TypeAttrKind::Nonnull,
        Kw::Nullable => TypeAttrKind::Nullable,
        Kw::NullUnspecified => TypeAttrKind::NullUnspecified,
        Kw::NullableResult => TypeAttrKind::NullableResult,
        _ => return None,
    })
}

/// True for a keyword that can begin a decl-specifier-seq ([dcl.spec]).
pub(crate) fn is_decl_specifier_kw(k: Kw) -> bool {
    is_type_specifier_kw(k)
        || matches!(
            k,
            Kw::Typedef
                | Kw::Static
                | Kw::Extern
                | Kw::Register
                | Kw::Mutable
                | Kw::ThreadLocal
                | Kw::Constexpr
                | Kw::Constinit
                | Kw::Consteval
                | Kw::Inline
                | Kw::Virtual
                | Kw::Explicit
                | Kw::Friend
                | Kw::Noreturn
                | Kw::Alignas
                | Kw::Attribute
                | Kw::Declspec
                | Kw::Extension
        )
}

/// Which leading attribute-specifier-seqs before `using` dispatch to
/// [`Parser::parse_attributed_using`] in a namespace-scope declaration.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AttrUsingMode {
    /// Leading GNU and C++11/`alignas` attributes both dispatch to `using`
    /// (translation-unit scope, braceless linkage-specifications, and
    /// clang >= 22 braced linkage-specifications).
    All,
    /// Only pure C++11/`alignas` attributes dispatch to `using`; any sequence
    /// containing GNU `__attribute__((...))` is rejected (`namespace { ... }`,
    /// `export`, and clang < 22 braced linkage-specifications).
    Cxx11Only,
    /// Already inside decl-specifiers (after `__extension__`): no leading
    /// attribute sequence dispatches to `using`.
    None,
}

/// Context of a namespace-scope declaration parsed by
/// [`Parser::parse_external_declaration_at`].
#[derive(Clone, Copy)]
struct ExternalDeclCtx {
    /// Directly at translation-unit scope (accepts `#pragma unused`).
    top_level: bool,
    /// Leading attribute-before-`using` dispatch mode.
    attr_using: AttrUsingMode,
}

impl Parser<'_, '_> {
    // -- translation unit -----------------------------------------------------------

    /// translation-unit ([basic.link]): declarations to end of file.
    pub fn parse_translation_unit(&mut self) {
        kiln_snap::timing::timed_part("main file", || self.parse_top_level_declarations());
        // The snapshot load timer (`KILN_SNAP_TIMING`) names the end of
        // the unit apart from the main file's declarations.
        kiln_snap::timing::timed_part("end of unit", || self.end_translation_unit());
    }

    /// The declarations of a translation unit to the end of the main
    /// file, without the end-of-TU work ([`Self::end_translation_unit`]):
    /// a precompiled prefix stops here (spec/parse.md "Snapshots").
    pub(crate) fn parse_top_level_declarations(&mut self) {
        let ctx = ExternalDeclCtx { top_level: true, attr_using: AttrUsingMode::All };
        while !self.at_eof() {
            self.parse_external_declaration_at(ctx);
            let tu = self.s.ast.tu;
            self.s.ast.decls.end_top_level_decl(tu);
            self.s.end_top_level_closures();
            debug_assert!(
                self.s.nttp_resolve_at_rest(),
                "Sema.nttp_resolve leaked after top-level declaration"
            );
        }
        let effects = self.take_pragma_effects();
        self.s.note_pragma_effects(effects);
    }

    /// The end of the translation unit: pragmas left at its end, the
    /// module events, the pending instantiations ([temp.point]/7) and
    /// clang's `ActOnEndOfTranslationUnit` checks.
    pub(crate) fn end_translation_unit(&mut self) {
        // A fatal error before this point stopped the parse (WP-5444).
        let stopped_in_parse = self.s.diags.has_fatal();
        self.take_fp_pragmas(FpAt::File);
        self.flush_fp_pragmas();
        self.take_unused_pragmas();
        self.flush_unused_pragmas();
        self.module_flush();
        // [temp.point]/7: the end of the translation unit is a point of
        // instantiation of every pending definition.
        let phase = activity::enter(activity::Phase::Sema, Loc::INVALID);
        let pending = kiln_source::trace::Scope::new("PerformPendingInstantiations");
        self.s.end_of_tu_instantiations();
        // Instantiation stopped before the drain or in it: what it records
        // may miss rows anywhere in the unit (WP-5444). Read before the
        // checks below, whose own fatal error stops nothing left.
        let instantiation_cut = self.s.instantiation_has_stopped();
        debug_assert!(
            self.s.nttp_resolve_at_rest(),
            "Sema.nttp_resolve leaked after end-of-TU instantiations"
        );
        drop(pending);
        // Then clang's `ActOnEndOfTranslationUnit` checks (delegating
        // constructor cycles), after the pending instantiations as there.
        self.s.act_on_end_of_translation_unit();
        // Opt-in: every static variable's initialization and destruction
        // kinds, once nothing more is instantiated (spec/ast.md §25).
        self.s.record_static_init_facts();
        // No key can get a place any more: one without says so in its account
        // (spec/ast.md §18.14.12, WP-5838), before the late charges read it.
        self.s.mark_keys_without_a_place();
        // The written-ref keys that wait on a late charge are settled
        // once nothing more is parsed or instantiated (spec/ast.md
        // §18.14.11, WP-5121).
        self.s.settle_late_charges();
        drop(phase);
        // No row comes after the parse: the declaration-extent table
        // gives back its spare capacity (spec/ast.md §19.8, WP-2092).
        self.s.ast.decl_extents.shrink_to_fit();
        // Instantiation never stops without a fatal error on the engine
        // (spec/driver.md "Front-end library entry", WP-5444).
        self.s.report_unreported_instantiation_stop();
        if self.s.diags.has_fatal() {
            self.unit_stop =
                Some(crate::UnitStop { in_parse: stopped_in_parse, instantiation_cut });
        }
    }

    /// C17 6.9p1: a C translation unit holds at least one external
    /// declaration (clang `ParseFirstTopLevelDecl`,
    /// `ext_empty_translation_unit`, at the end of file; not with a
    /// precompiled header, clang's external AST source). WP-1312.
    pub fn warn_if_empty_c_translation_unit(&mut self) {
        if self.s.is_c() && self.at_eof() {
            // clang's end-of-file token sits on a final newline.
            let mut at = self.loc();
            if at.is_file() && at.to_raw() > 0 {
                let prev = Loc::from_raw(at.to_raw() - 1);
                if self.sm.span_text(Span::new(prev, at)).is_some_and(|t| t == "\n" || t == "\r") {
                    at = prev;
                }
            }
            let d = self.s.diag(DiagId::parse_empty_translation_unit, at);
            self.emit(d);
        }
    }

    /// A declaration at namespace scope ([dcl.pre] declaration).
    pub fn parse_external_declaration(&mut self) {
        self.parse_external_declaration_at(ExternalDeclCtx {
            top_level: false,
            attr_using: AttrUsingMode::Cxx11Only,
        });
    }

    fn parse_external_declaration_at(&mut self, ctx: ExternalDeclCtx) {
        let ambient_mark = self.ambient_lead_stack.len();
        let read_mark = self.s.decl_read_scope_mark();
        if self.mods.is_some() {
            // Modules: directive events first, then the cross-unit
            // deduplication (spec/modules.md §4, §6).
            let crate::modules::BeforeDecl::Parse(start) = self.module_before_decl() else {
                return;
            };
            self.ext_lead();
            self.parse_external_declaration_inner(ctx);
            self.ext_drop_lead();
            self.ambient_lead_stack.truncate(ambient_mark);
            self.s.truncate_decl_read_scopes(read_mark);
            self.s.act_on_end_abbreviated();
            self.s.end_ref_mark_notes();
            self.module_after_decl(start);
            return;
        }
        // WP-1353: a precompiled header's producer notes the keys a
        // module unit's parse would record (spec/modules.md §6).
        let note = self.pch_key_start();
        // The declaration's first token (spec/ast.md §19): taken by the
        // construct that declares, dropped if none does.
        self.ext_lead();
        self.parse_external_declaration_inner(ctx);
        self.ext_drop_lead();
        self.ambient_lead_stack.truncate(ambient_mark);
        self.s.truncate_decl_read_scopes(read_mark);
        // An abbreviated function template's invented head ends with its
        // declaration ([dcl.fct]/22).
        self.s.act_on_end_abbreviated();
        // Its entries are recorded: the lookups' notes left are not any
        // entry's (spec/ast.md §18.17.1).
        self.s.end_ref_mark_notes();
        self.pch_key_end(note);
    }

    /// Consumes a run of GNU `__extension__` keywords before a
    /// declaration or a statement and silences extension diagnostics
    /// until [`Self::leave_extension`] (clang's `ExtensionRAIIObject` in
    /// `ParseExternalDeclaration`, `ParseCXXClassMemberDeclaration` and
    /// `ParseCompoundStatementBody`; spec/parse.md "`__extension__`").
    /// Returns whether it did; at any other token, nothing happens.
    pub(crate) fn enter_extension(&mut self) -> bool {
        if !self.at_kw(Kw::Extension) {
            return false;
        }
        while self.at_kw(Kw::Extension) {
            self.bump();
        }
        let n = &self.s.extensions_silenced;
        n.set(n.get() + 1);
        true
    }

    /// Ends what [`Self::enter_extension`] began, when `entered`.
    pub(crate) fn leave_extension(&mut self, entered: bool) {
        if entered {
            let n = &self.s.extensions_silenced;
            n.set(n.get().saturating_sub(1));
        }
    }

    #[allow(clippy::too_many_lines, reason = "top-level declaration dispatch")]
    fn parse_external_declaration_inner(&mut self, ctx: ExternalDeclCtx) {
        if !self.stack_ok() {
            return;
        }
        if ctx.top_level {
            self.take_unused_pragmas();
        } else if self.reject_unused_pragmas_unqualified_id() {
            return;
        }
        // `__extension__ declaration` (libstdc++ `__extension__ asm(...)`,
        // `__extension__ template<> struct ...`): the declaration that
        // follows, with extension diagnostics silenced.
        if self.enter_extension() {
            self.parse_external_declaration_inner(ExternalDeclCtx {
                top_level: false,
                attr_using: AttrUsingMode::None,
            });
            self.leave_extension(true);
            return;
        }
        if self.take_fp_pragmas(FpAt::File) {
            if self.at(Punct::RBrace) || self.at_eof() {
                return;
            }
            self.refresh_ext_lead_ambient();
        }
        if self.at_attrs_before_asm() {
            self.parse_asm_decl_attrs(false);
            self.parse_file_scope_asm();
            return;
        }
        self.discard_attrs_before_unattributed_decl();
        let loc = self.loc();
        activity::at(loc);
        // A loop-hint pragma at namespace scope (clang's annotation token
        // fails `ParseExternalDeclaration` and the declaration after it is
        // skipped through its `;`).
        if let Some(h) = self.take_loop_hints() {
            self.emit(self.s.diag(DiagId::parse_expected_unqualified_id, h[0].start));
            self.skip_until(&[Punct::Semi], false, true);
            return;
        }
        if self.at_gnu_attrs_before_linkage_spec(0) {
            let _trace = self.trace_decl();
            // `__attribute__((section("s"))) extern "C" int f(int);`: clang
            // parses the GNU attributes as decl-specifiers, then the
            // linkage specification with that `DeclSpec` (`ParseLinkage`).
            // A C++11 attribute-specifier-seq among them is reported and
            // dropped (`ProhibitAttributes`).
            let mut attrs = Vec::new();
            let before_attrs = self.attr_serial;
            let before_other_attrs = self.other_attr_serial;
            while !self.at_kw(Kw::Extern) {
                let before = self.pos();
                self.parse_gnu_attr_seq(&mut attrs);
                self.diagnose_and_skip_cxx11_attrs();
                if self.pos() == before {
                    break;
                }
            }
            let had_attrs = self.attr_serial != before_attrs;
            let had_other = self.other_attr_serial != before_other_attrs;
            if !self.at_kw(Kw::Extern) {
                self.s.act_on_start_namespace_decl();
                self.parse_simple_declaration(DeclaratorContext::File, true);
                self.s.act_on_finish_namespace_decl();
                return;
            }
            self.parse_linkage_spec_with(attrs, had_attrs, had_other);
            return;
        }
        // A declaration that declares entities is accounted through its
        // own extent, from its head (spec/ast.md §18.14.11, WP-5062); a
        // namespace, linkage-specification or export block is not one
        // (each declaration in it is).
        let own_extent = self.declares_at_namespace_scope();
        if own_extent {
            self.s.act_on_start_namespace_decl();
        }
        self.parse_external_declaration_dispatch(ctx, loc);
        if own_extent {
            self.s.act_on_finish_namespace_decl();
        }
    }

    /// Whether the namespace-scope declaration at the current token
    /// declares entities of its own: not a namespace definition, a
    /// linkage specification, an export declaration, a `static_assert`,
    /// a consteval block, an asm declaration or an empty declaration.
    fn declares_at_namespace_scope(&self) -> bool {
        match (Self::punct_of(self.tok()), self.kw()) {
            (Some(Punct::Semi | Punct::RBrace), _)
            | (_, Some(Kw::Namespace | Kw::StaticAssert | Kw::Export | Kw::Asm)) => false,
            (_, Some(Kw::Inline)) => self.kw_of(self.peek(1)) != Some(Kw::Namespace),
            (_, Some(Kw::Extern)) => {
                !matches!(self.peek(1).kind, TokKind::StringLit(_) | TokKind::RawStringLit(_))
            }
            _ => !self.at_consteval_block(),
        }
    }

    /// The dispatch of [`Self::parse_external_declaration_inner`] on the
    /// declaration's first token.
    fn parse_external_declaration_dispatch(&mut self, ctx: ExternalDeclCtx, loc: Loc) {
        match (Self::punct_of(self.tok()), self.kw()) {
            (Some(Punct::Semi), _) => self.extra_semi_outside_function(loc),
            (Some(Punct::RBrace), _) => {
                self.error_here(DiagId::parse_extraneous_closing_brace);
                self.bump();
            }
            (_, Some(Kw::Namespace)) => self.parse_namespace(),
            (_, Some(Kw::Inline)) if self.kw_of(self.peek(1)) == Some(Kw::Namespace) => {
                self.parse_namespace();
            }
            (_, Some(Kw::Using)) => {
                self.parse_using();
            }
            (_, Some(Kw::StaticAssert)) => {
                self.parse_static_assert();
            }
            _ if self.at_consteval_block() => {
                self.parse_consteval_block();
            }
            // C has no linkage specification: `extern "C"` is the storage
            // class followed by a string literal, a malformed declarator
            // ("expected identifier or '('" at the string; the declaration
            // is skipped through its `;`, or a braced body, as clang).
            (_, Some(Kw::Extern))
                if !self.s.is_c()
                    && matches!(
                        self.peek(1).kind,
                        TokKind::StringLit(_) | TokKind::RawStringLit(_)
                    ) =>
            {
                let _trace = self.trace_decl();
                self.parse_linkage_spec_with(Vec::new(), false, false);
            }
            // `template [: r :] < args > :: name x;` declares `x` (a
            // splice-scope-specifier, P2996; as GCC 16.1).
            (_, Some(Kw::Template)) if !self.peek_is(1, Punct::SpliceOpen) => {
                self.parse_template_declaration(DeclaratorContext::File);
            }
            (_, Some(Kw::Extern)) if self.kw_of(self.peek(1)) == Some(Kw::Template) => {
                self.parse_template_declaration(DeclaratorContext::File);
            }
            (_, Some(k @ (Kw::Static | Kw::Inline)))
                if !self.s.is_c() && self.kw_of(self.peek(1)) == Some(Kw::Template) =>
            {
                self.parse_gnu_static_inline_template(k);
            }
            (_, Some(Kw::Export)) if self.std >= Std::Cxx20 => {
                self.parse_export_declaration();
            }
            (_, Some(Kw::Export)) => self.parse_export_template(DeclaratorContext::File),
            (_, Some(Kw::Asm)) => self.parse_file_scope_asm(),
            _ if ctx.attr_using == AttrUsingMode::All && self.at_attributed_using_with_gnu() => {
                self.parse_attributed_using();
            }
            _ if ctx.attr_using == AttrUsingMode::Cxx11Only && self.at_attributed_using() => {
                self.parse_attributed_using();
            }
            _ if ctx.attr_using != AttrUsingMode::All && self.at_attributed_using_with_gnu() => {
                self.parse_rejected_attr_using(ctx.attr_using == AttrUsingMode::None);
            }
            _ => {
                let _trace = self.trace_decl();
                self.parse_simple_declaration(DeclaratorContext::File, true);
            }
        }
    }

    /// `-ftime-trace` (spec/driver.md "Time trace"): clang's
    /// `ParseDeclarationOrFunctionDefinition` span, for the namespace-scope
    /// declarations clang parses there (not a `template`, `namespace`,
    /// `using`, `static_assert` or `export` declaration).
    fn trace_decl(&self) -> kiln_source::trace::Scope {
        kiln_source::trace::Scope::with_detail("ParseDeclarationOrFunctionDefinition", || {
            kiln_source::trace::loc_detail(self.sm, self.loc())
        })
    }

    /// Skips a declaration kiln does not parse: to a `;`, or past a
    /// top-level `{ ... }` (and a `;` right after it).
    pub(crate) fn skip_unsupported_declaration(&mut self) {
        loop {
            match Self::punct_of(self.tok()) {
                _ if self.at_eof() => return,
                Some(Punct::Semi) => {
                    self.bump();
                    return;
                }
                Some(Punct::LBrace) => {
                    self.bump();
                    self.skip_until(&[Punct::RBrace], false, true);
                    self.eat(Punct::Semi);
                    return;
                }
                Some(Punct::RBrace) => return,
                Some(Punct::LParen) => {
                    self.bump();
                    self.skip_until(&[Punct::RParen], false, true);
                }
                Some(Punct::LSquare) => {
                    self.bump();
                    self.skip_until(&[Punct::RSquare], false, true);
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    // -- namespaces, linkage, using, static_assert ----------------------------------------

    /// `[inline] namespace [A::B::]N { ... }` ([namespace.def]).
    fn parse_namespace(&mut self) {
        let begin = self.ext_begin();
        // The header's attribute presence and spelling, scanned to its `{`.
        let head_flags = self.ext_namespace_scan();
        let inline_loc = self.eat_kw(Kw::Inline);
        let ns_loc = self.bump().span.lo;
        let ns_amark = self.s.ast.clause_extents.attr_mark();
        let mut attrs = Vec::new();
        let attrs_start = self.loc();
        if let Some((name, prefix_attr)) = self.parse_namespace_prefix_attrs(&mut attrs) {
            let d = self.parse_namespace_alias_definition(name, prefix_attr);
            self.ext_finish_one(d, begin);
            return;
        }
        let attrs_before_name = !attrs.is_empty();
        // An attribute-specifier, even an empty `[[]]` or one whose
        // attributes are all dropped, makes a nested namespace definition
        // ill-formed ([namespace.def.general]/1).
        let pre_name_spec = self.loc() != attrs_start;
        let Some((names, name_spans)) = self.parse_namespace_names(inline_loc) else {
            return;
        };
        let after_name = self.loc();
        if self.s.clang_compat >= 22 && names.len() > 1 {
            // Keep clang 22's recovery for attributes on a nested definition.
            self.diagnose_and_skip_cxx11_attrs();
            self.parse_gnu_attr_seq(&mut attrs);
            self.diagnose_and_skip_cxx11_attrs();
        }
        let post_attrs_start = self.loc();
        if names.len() == 1 {
            self.parse_namespace_tail_attrs(&mut attrs);
        } else {
            self.parse_attributes(&mut attrs);
        }
        let had_spec = pre_name_spec || self.loc() != post_attrs_start;
        let first_attr_loc = if attrs_before_name || had_spec && self.loc() == post_attrs_start {
            attrs_start
        } else {
            post_attrs_start
        };
        let nested_attrs = names.len() > 1
            && self.diagnose_nested_namespace_head(&attrs, had_spec, first_attr_loc, inline_loc);
        if !self.at(Punct::LBrace) {
            let _ = self.expect(Punct::LBrace);
            self.skip_unsupported_declaration();
            return;
        }
        // The namespaces (and a visibility attribute's pragma-stack
        // marker) begin before `{` is consumed: consuming it lexes the
        // next token, firing a `#pragma GCC visibility` right after it.
        let open = self.loc();
        let mut opened = Vec::new();
        if names.is_empty() {
            let ns = self.s.act_on_start_namespace(None, inline_loc.is_some(), ns_loc, open);
            if self.mods.is_some() {
                self.s.module_note_anon_namespace(ns, open);
            }
            opened.push(ns);
        }
        for &(n, l, inl) in &names {
            opened.push(self.s.act_on_start_namespace(Some((n, l)), inl.is_some(), ns_loc, open));
        }
        self.apply_namespace_attrs(&opened, &attrs, nested_attrs, ns_amark);
        if self.ext_on() {
            let mut head_flags = head_flags;
            if pre_name_spec {
                head_flags |= NamespaceHead::HAS_ATTRS | NamespaceHead::ATTRS_BEFORE_NAME;
            }
            if !names.is_empty() && open != after_name {
                head_flags |= NamespaceHead::HAS_ATTRS | NamespaceHead::ATTRS_AFTER_NAME;
            }
            let kws = std::iter::once(inline_loc).filter(|_| names.is_empty());
            let kws = kws.chain(names.iter().map(|x| x.2));
            self.ext_namespace_heads(&opened, kws, ns_loc, head_flags);
        }
        self.bump();
        while !self.at(Punct::RBrace) && !self.at_eof() {
            self.parse_external_declaration();
        }
        self.take_fp_pragmas(FpAt::File);
        self.reject_unused_pragmas_unqualified_id();
        // The namespace's visibility scope ends at its `}`, before a
        // `#pragma GCC visibility` right after it is lexed.
        let end = self.loc();
        for &ns in opened.iter().rev() {
            self.s.pop_namespace_visibility(ns, end);
        }
        let rbrace = if self.at(Punct::RBrace) { end } else { Loc::INVALID };
        self.expect_closing(Punct::RBrace, Punct::LBrace, open);
        self.ext_namespace_rows(&opened, &name_spans, open, rbrace, begin);
        for ns in opened.into_iter().rev() {
            self.s.act_on_finish_namespace(ns);
        }
    }

    /// Parse attributes after `namespace`, returning the name and the start of
    /// the rejected specifiers if an alias follows. The spelling is evidence
    /// even when an empty or unknown list produced no attribute nodes.
    pub(crate) fn parse_namespace_prefix_attrs(
        &mut self,
        attrs: &mut Vec<AttrId>,
    ) -> Option<(Symbol, Option<Loc>)> {
        let start = self.loc();
        let held = self.s.hold_unknown_attrs();
        let mark = self.s.held_attr_diag_mark();
        self.parse_attributes(attrs);
        let Some(name) = self.ident().filter(|_| self.namespace_alias_follows(self.pos())) else {
            self.s.release_unknown_attrs(held);
            return None;
        };
        let dropped = self.s.discard_held_attr_diags_from(mark);
        self.s.release_unknown_attrs(held);
        self.s.reject_annotations_in(attrs, Some("a namespace alias"));
        let ordinary = attrs.is_empty()
            || dropped
            || attrs.iter().any(|&a| self.s.ast.attrs.get(a).kind != AttrKind::ANNOTATION);
        let prefix_attr = (self.loc() != start && ordinary).then_some(start);
        Some((name, prefix_attr))
    }

    /// Parse a namespace alias after recognizing its name and the following
    /// `=`. Attributes between them are consumed for diagnostic recovery.
    pub(crate) fn parse_namespace_alias_definition(
        &mut self,
        name: Symbol,
        prefix_attr: Option<Loc>,
    ) -> Option<DeclId> {
        let nl = self.bump().span.lo;
        let name_span = Span::new(nl, self.prev_end());
        self.parse_namespace_alias_attrs(prefix_attr);
        if self.expect(Punct::Equal).is_none() {
            self.skip_unsupported_declaration();
            return None;
        }
        let d = self.parse_namespace_alias(name, nl)?;
        self.ext_name_span(d, Loc::INVALID, name_span);
        Some(d)
    }

    /// The names of a namespace definition after `namespace` and its
    /// attributes: `N`, `A::B::N` or `A::inline B` (each with its location,
    /// whether it is inline, and its span, spec/ast.md §19.4); empty for an
    /// unnamed namespace. `None` after reporting a missing name.
    fn parse_namespace_names(
        &mut self,
        inline: Option<Loc>,
    ) -> Option<(Vec<NamespaceName>, Vec<Span>)> {
        let mut names = Vec::new();
        let mut name_spans = Vec::new();
        if let Some(n) = self.ident() {
            let l = self.bump().span.lo;
            names.push((n, l, inline));
            name_spans.push(Span::new(l, self.prev_end()));
            while self.at(Punct::ColonColon) {
                self.bump();
                let inl = self.eat_kw(Kw::Inline);
                let Some(n) = self.ident() else {
                    self.error_here(DiagId::parse_expected_namespace_name);
                    self.skip_unsupported_declaration();
                    return None;
                };
                let l = self.bump().span.lo;
                names.push((n, l, inl));
                name_spans.push(Span::new(l, self.prev_end()));
            }
        }
        Some((names, name_spans))
    }

    /// [namespace.def.general]/1: a nested-namespace-definition has no
    /// attribute-specifier-seq (an empty `[[]]` or one whose attributes
    /// were all dropped included; annotations alone are kept) and no
    /// leading `inline` (`namespace a::inline b` is the form): clang's
    /// `err_unexpected_nested_namespace_attribute` and
    /// `err_inline_nested_namespace_definition`, in that order, before the
    /// namespaces are opened; the outermost namespace stays inline
    /// (WP-3856). Returns whether the attributes were rejected.
    fn diagnose_nested_namespace_head(
        &mut self,
        attrs: &[AttrId],
        had_spec: bool,
        first_attr_loc: Loc,
        inline_loc: Option<Loc>,
    ) -> bool {
        let rejected = had_spec && attrs.is_empty()
            || attrs.iter().any(|&a| self.s.ast.attrs.get(a).kind != AttrKind::ANNOTATION);
        if rejected {
            self.s.error(DiagId::parse_nested_namespaces_with_attributes, first_attr_loc);
        }
        if let Some(il) = inline_loc {
            self.s.error(DiagId::parse_nested_namespace_inline, il);
        }
        rejected
    }

    fn apply_namespace_attrs(
        &mut self,
        opened: &[DeclId],
        attrs: &[AttrId],
        nested_attrs: bool,
        ns_amark: u32,
    ) {
        if nested_attrs {
            for _ in 0..opened.len() - 1 {
                self.s.reject_alignas_nested_ns(attrs);
            }
        }
        if let Some(&ns) = opened.last() {
            self.s
                .ast
                .clause_extents
                .bind_attrs_from(ns_amark, kiln_ast::clause_extents::AttrTarget::Decl(ns));
            self.s.act_on_namespace_attrs(ns, attrs);
        }
    }

    /// Whether the tokens from offset `n` are GNU `__attribute__((...))`
    /// specifiers (possibly mixed with C++11 attribute-specifiers after
    /// the first) followed by `extern "lang"` ([dcl.link]).
    pub(crate) fn at_gnu_attrs_before_linkage_spec(&self, n: usize) -> bool {
        // C has no linkage specification (`parse_external_declaration`).
        if self.s.is_c() || self.kw_of(self.peek(n)) != Some(Kw::Attribute) {
            return false;
        }
        let mut j = n;
        loop {
            let k = self.past_gnu_attrs(j);
            let Some(i) = self.after_cxx11_attrs_at(self.pos() + k) else { return false };
            if i - self.pos() == j {
                break;
            }
            j = i - self.pos();
        }
        self.kw_of(self.peek(j)) == Some(Kw::Extern)
            && matches!(self.peek(j + 1).kind, TokKind::StringLit(_) | TokKind::RawStringLit(_))
    }

    /// `extern "lang" declaration` / `extern "lang" { ... }` ([dcl.link]).
    /// `gnu` are the GNU attributes written before `extern`: clang's
    /// `ParseLinkage` continues the `DeclSpec` that holds them into the
    /// declaration without braces, so they appertain to it; before a
    /// braced body they are dropped without a diagnostic.
    fn parse_linkage_spec_with(&mut self, gnu: Vec<AttrId>, had_attrs: bool, had_other: bool) {
        // A braceless specification leaves the lead to the declaration
        // it contains, which starts where it does (§19.3).
        let begin = self.ext_lead.unwrap_or_else(|| self.loc());
        let loc = self.bump().span.lo;
        // The unevaluated-string is the concatenation of the adjacent
        // string literals ([lex.string]/7, [lex.string.uneval]): `extern
        // "C" "" void f();` has C language linkage.
        let lang_loc = self.loc();
        let mut lang = Some(String::new());
        while self.at_string() {
            let t = self.bump();
            let piece = self.unevaluated_text(&t);
            lang = lang.zip(piece).map(|(a, b)| a + &b);
        }
        // An invalid language string ([lex.string.uneval]) or an unknown
        // language makes no linkage specification; the declarations are
        // parsed in the enclosing context (clang's `ParseLinkage`).
        let ls = lang.and_then(|lang| self.s.act_on_start_linkage_spec(&lang, loc, lang_loc));
        if let Some(open) = self.eat(Punct::LBrace) {
            self.ext_drop_lead();
            let body_ctx = ExternalDeclCtx {
                top_level: false,
                attr_using: if self.s.clang_compat >= 22 {
                    AttrUsingMode::All
                } else {
                    AttrUsingMode::Cxx11Only
                },
            };
            while !self.at(Punct::RBrace) && !self.at_eof() {
                self.parse_external_declaration_at(body_ctx);
            }
            self.take_fp_pragmas(FpAt::File);
            self.reject_unused_pragmas_unqualified_id();
            self.expect_closing(Punct::RBrace, Punct::LBrace, open);
            self.ext_body(ls, open);
        } else {
            if let Some(ls) = ls {
                self.s.act_on_linkage_spec_braceless(ls);
            }
            let outer = std::mem::replace(&mut self.lead_decl_attrs, gnu);
            let outer_had = std::mem::replace(&mut self.lead_decl_had_attrs, had_attrs);
            let outer_other = std::mem::replace(&mut self.lead_decl_other_attrs, had_other);
            self.parse_external_declaration_at(ExternalDeclCtx {
                top_level: false,
                attr_using: AttrUsingMode::All,
            });
            // A declaration without decl-specifiers (a namespace, a
            // template) does not take them.
            self.lead_decl_attrs = outer;
            self.lead_decl_had_attrs = outer_had;
            self.lead_decl_other_attrs = outer_other;
            if let Some(ls) = ls {
                self.s.note_lexical_body(ls, loc, self.prev_lo());
            }
        }
        self.ext_locus(ls, loc);
        self.ext_finish_one(ls, begin);
        if let Some(ls) = ls {
            self.s.act_on_finish_linkage_spec(ls);
        }
    }

    /// The rest of `namespace name = [qual] target;` after the `=`
    /// ([namespace.alias]).
    pub(crate) fn parse_namespace_alias(&mut self, name: Symbol, name_loc: Loc) -> Option<DeclId> {
        // `namespace A = [: r :];` ([namespace.alias]/1-2: a namespace
        // other than the global one, as for a using-directive).
        if self.at_splice() && self.decltype_scope_end(self.pos()).is_none() {
            let wmark = self.s.written_ref_mark();
            let ns = self
                .parse_splice_operand()
                .and_then(|e| self.s.act_on_splice_namespace(e, "namespace alias"));
            let Some(ns) = ns else {
                self.skip_to_semi();
                return None;
            };
            let d = self.s.act_on_namespace_alias_to(name, name_loc, ns);
            self.s.claim_written_names(wmark, d);
            self.expect_semi_after("namespace name");
            return d;
        }
        let wmark = self.s.written_ref_mark();
        let Ok(qual) = self.parse_nested_name_nns() else {
            self.skip_to_semi();
            return None;
        };
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let Some(target) = self.ident() else {
            self.error_here(DiagId::parse_expected_namespace_name);
            self.skip_to_semi();
            return None;
        };
        let tl = self.bump().span.lo;
        if self.s.records_written_refs() {
            // The target as written (an alias names the alias; spec/ast.md
            // §18.4); the alias's own name is a declaration.
            let ns = self
                .s
                .lookup_written_namespace_candidates(qual.map(|q| q.ctx), target, tl)
                .decls
                .first()
                .copied();
            let range = Span::new(tl, self.prev_end());
            self.s.note_written_decl_name(range, ns, RefRole::NamespaceAlias, link, false);
        }
        let d = self.s.act_on_namespace_alias(name, name_loc, qual, target, tl);
        self.s.claim_written_refs(wmark, d);
        self.expect_semi_after("namespace name");
        d
    }

    /// `using namespace N;`, `using X = T;`, `using enum E;` and
    /// using-declarations ([namespace.udir], [dcl.typedef],
    /// [enum.udecl], [namespace.udecl]). Returns the declarations.
    pub(crate) fn parse_using(&mut self) -> Vec<DeclId> {
        self.parse_using_attrs(&[])
    }

    /// [`Parser::parse_using`] with the attribute-specifier-seq written
    /// before `using` (`leading`).
    pub(crate) fn parse_using_attrs(&mut self, leading: &[AttrId]) -> Vec<DeclId> {
        let begin = self.ext_begin();
        let ds = self.parse_using_attrs_inner(leading);
        self.ext_finish(&ds, begin);
        ds
    }

    #[allow(clippy::too_many_lines, reason = "one path per using form, each recording its names")]
    fn parse_using_attrs_inner(&mut self, leading: &[AttrId]) -> Vec<DeclId> {
        let loc = self.bump().span.lo;
        if self.eat_kw(Kw::Namespace).is_some() {
            // `using namespace [: r :];` ([namespace.udir]/1 with a
            // splice-specifier).
            if self.at_splice() && self.decltype_scope_end(self.pos()).is_none() {
                let wmark = self.s.written_ref_mark();
                let ns = self
                    .parse_splice_operand()
                    .and_then(|e| self.s.act_on_splice_namespace(e, "using-directive"));
                let Some(ns) = ns else {
                    self.skip_to_semi();
                    return Vec::new();
                };
                let d = self.s.act_on_using_directive(ns, loc);
                self.s.claim_written_names(wmark, Some(d));
                self.s.act_on_decl_attrs(d, leading);
                self.expect_semi_after("namespace name");
                return vec![d];
            }
            let (q_lo, q_pos) = (self.loc(), self.pos());
            // The directive holds its own names (spec/ast.md §18.3).
            let wmark = self.s.written_ref_mark();
            let Ok(qual) = self.parse_nested_name() else {
                self.skip_to_semi();
                return Vec::new();
            };
            let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
            let q_lo = if self.pos() > q_pos { q_lo } else { Loc::INVALID };
            let Some(n) = self.ident() else {
                self.error_here(DiagId::parse_expected_namespace_name);
                self.skip_to_semi();
                return Vec::new();
            };
            let nl = self.bump().span.lo;
            let n_hi = self.prev_end();
            let found = self.s.lookup_written_namespace_candidates(qual, n, nl);
            let named = found.decls.first().copied();
            if self.s.records_written_refs() {
                // The nominated namespace as written: a namespace alias
                // names the alias (spec/ast.md §18.4).
                self.s.note_written_decl_name(
                    Span::new(nl, n_hi),
                    named,
                    RefRole::UsingDirective,
                    link,
                    false,
                );
            }
            // Two namespaces found (an inline namespace's and its
            // parent's): ambiguous, the directive dropped (WP-3856).
            if self.s.diagnose_ambiguous_namespace_name(qual, n, nl, &found) {
                self.skip_to_semi();
                return Vec::new();
            }
            let Some(ns) = named.map(|d| self.s.ast.resolve_alias(d)) else {
                self.s.error(DiagId::parse_expected_namespace_name, nl);
                self.skip_to_semi();
                return Vec::new();
            };
            self.s.act_on_namespace_name_use(ns, nl);
            let d = self.s.act_on_using_directive(ns, loc);
            self.s.claim_written_names(wmark, Some(d));
            // The nominated namespace's name (§19.2).
            self.ext_name_span(d, q_lo, Span::new(nl, n_hi));
            self.s.act_on_decl_attrs(d, leading);
            self.expect_semi_after("namespace name");
            return vec![d];
        }
        if let Some(name) = self.ident()
            && (self.peek_is(1, Punct::Equal)
                || self.peek_is(1, Punct::LSquare)
                || matches!(self.kw_of(self.peek(1)), Some(Kw::Attribute | Kw::Alignas)))
        {
            let nl = self.bump().span.lo;
            let n_hi = self.prev_end();
            let alias_amark = self.s.ast.clause_extents.attr_mark();
            let mut attrs = Vec::new();
            self.parse_attributes(&mut attrs);
            let alias_amark_end = self.s.ast.clause_extents.attr_mark();
            if self.expect(Punct::Equal).is_none() {
                self.skip_to_semi();
                return Vec::new();
            }
            let tl = self.loc();
            let wmark = self.s.written_ref_mark();
            self.typename_pack_index = None;
            self.type_id_spec_loc = Loc::INVALID;
            let own = attrs.len();
            let template = self.s.has_open_template_head();
            self.next_tag_site =
                Some(if template { TagSite::AliasTemplate } else { TagSite::Alias });
            let outer = std::mem::replace(&mut self.parsing_alias_template_rhs, template);
            let parsed = self.parse_type_id_full(Some(&mut attrs), DeclSite::Alias);
            self.parsing_alias_template_rhs = outer;
            if template {
                // Clang leaves an alias template's `ParsingDeclRAIIObject`
                // uncompleted, discarding delayed availability diagnostics
                // from both its template-head and its type-id. Keep delayed
                // `[class.access]` checks intact so inaccessible names are
                // still diagnosed.
                self.s.discard_top_delayed_deprecations();
            }
            let Some(parsed) = parsed else {
                self.skip_to_semi();
                return Vec::new();
            };
            let ty = parsed.ty;
            // A type-id's substituted type reports at its first
            // type-specifier, past its attributes (clang's `TypeLoc`).
            let tl = match std::mem::replace(&mut self.type_id_spec_loc, Loc::INVALID) {
                l if l.is_valid() => l,
                _ => tl,
            };
            // [dcl.typedef]/2: an alias-declaration whose type-id is
            // invalid (its error reported) declares nothing, so a later use
            // of the name is an unknown type name (clang's
            // `ActOnAliasDeclaration` returns no declaration; WP-2173).
            let d = if self.s.alias_declares_nothing(ty) {
                None
            } else {
                Some(self.s.act_on_alias_decl(name, nl, ty, &attrs, own, tl, loc, parsed.anon_tag))
            };
            if let Some(d) = d {
                self.s.ast.clause_extents.bind_attrs_range(
                    alias_amark,
                    alias_amark_end,
                    kiln_ast::clause_extents::AttrTarget::Decl(d),
                );
                // The alias claims the names and closures of its type-id
                // (spec/ast.md §5.9, §18.3).
                if let Some(m) = wmark {
                    self.s.note_alias_region(d, m.entries);
                }
                if self.s.records_written_refs() {
                    let mut declarator = Declarator::new(DeclaratorContext::File, nl);
                    declarator.name = Some((name, nl));
                    self.note_declarator_ref(Some(d), &declarator);
                }
                self.s.claim_written_refs(wmark, Some(d));
                self.s.note_alias_decl_loc(d, loc);
                self.ext_name_span(d, Loc::INVALID, Span::new(nl, n_hi));
            }
            // clang reports a `typename T...[i]` type-id as unterminated
            // (spec/parse.md, typename-specifiers).
            if let Some((_, end)) = self.typename_pack_index.take()
                && end == self.expected_loc()
            {
                let e = self.s.diag(DiagId::parse_expected_after, end);
                self.emit(e.arg("alias declaration").arg("';'"));
            }
            self.expect_semi_after("alias declaration");
            let mut decls = Vec::with_capacity(2);
            if let Some(t) = parsed.declared_tag {
                decls.push(t);
            }
            if let Some(d) = d {
                decls.push(d);
            }
            return decls;
        }
        if self.eat_kw(Kw::Enum).is_some() {
            return self.parse_using_enum();
        }
        let if_exists = self.has_using_if_exists(leading);
        let ds = self.parse_using_declaration(loc, if_exists);
        if !leading.is_empty() {
            for &d in &ds {
                self.s.act_on_decl_attrs(d, leading);
            }
        }
        ds
    }

    fn has_using_if_exists(&self, attrs: &[AttrId]) -> bool {
        attrs.iter().any(|&a| self.s.ast.attrs.get(a).kind == AttrKind::USING_IF_EXISTS)
    }

    /// `using enum [qual] name;` after `enum` ([enum.udecl]).
    fn parse_using_enum(&mut self) -> Vec<DeclId> {
        let wmark = self.s.written_ref_mark();
        // A splice-type-specifier ([enum.udecl]/1, P2996).
        if let Some(end) = self.splice_spec_end(self.pos())
            && Self::punct_of(self.tok_at(end)) != Some(Punct::ColonColon)
        {
            let loc = self.loc();
            let Some(ty) = self.parse_splice_type() else {
                self.skip_to_semi();
                return Vec::new();
            };
            let d = self.s.act_on_using_enum_type(ty, loc);
            if self.s.records_written_refs() {
                self.s.claim_written_refs(wmark, d);
            }
            self.expect_semi_after("using-enum declaration");
            return d.into_iter().collect();
        }
        let (q_lo, q_pos) = (self.loc(), self.pos());
        let Ok(qual) = self.parse_nested_name_nns() else {
            self.skip_to_semi();
            return Vec::new();
        };
        let q_lo = if self.pos() > q_pos { q_lo } else { Loc::INVALID };
        let Some(name) = self.ident() else {
            self.error_here(DiagId::parse_using_enum_requires_name);
            self.skip_to_semi();
            return Vec::new();
        };
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let name_span = self.bump().span;
        let nl = name_span.lo;
        let n_hi = self.prev_end();
        let class = self.s.classify_name(name, qual.map(|q| q.ctx));
        if self.s.records_written_refs() {
            // The operand names the enumeration introduced by this
            // using-enum-declaration (role `using-decl`, held by the
            // `UsingEnum` decl; spec/ast.md §18.4, WP-4236).
            let ty = match class {
                NameClass::Type(t, _) => Some(t),
                NameClass::Dependent => Some(QualType::DEPENDENT),
                _ => None,
            };
            let lookup = Some((name, qual.map(|q| q.ctx)));
            self.s.note_written_type_found(name_span, ty, None, RefRole::UsingDecl, link, lookup);
        }
        let d = self.s.act_on_using_enum(qual, class, name, nl);
        if self.s.records_written_refs() {
            self.s.claim_written_refs(wmark, d);
        }
        if let Some(d) = d {
            self.ext_name_span(d, q_lo, Span::new(nl, n_hi));
        }
        self.expect_semi_after("using-enum declaration");
        d.into_iter().collect()
    }

    /// `using-declarator-list ;` ([namespace.udecl]): each declarator is
    /// `[typename] nested-name-specifier unqualified-id [...]`, here
    /// optionally followed by an attribute-specifier-seq (a clang
    /// extension for `using_if_exists`).
    pub(crate) fn parse_using_declaration(
        &mut self,
        using_loc: Loc,
        leading_if_exists: bool,
    ) -> Vec<DeclId> {
        let mut out = Vec::new();
        loop {
            let dl = self.loc();
            let wmark = self.s.written_ref_mark();
            let typename = self.eat_kw(Kw::Typename).is_some();
            let (q_lo, q_pos) = (self.loc(), self.pos());
            let Ok(qual) = self.parse_nested_name_nns() else {
                self.skip_to_semi();
                return out;
            };
            let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
            let q_lo = if self.pos() > q_pos { q_lo } else { Loc::INVALID };
            // [namespace.udecl]/1: any unqualified-id but a template-id;
            // an operator- or conversion-function-id names the base's
            // operators (`using B::operator=;`).
            let nl = self.loc();
            let name = if self.at_kw(Kw::Operator) {
                let Some(n) = self.parse_operator_function_name() else {
                    self.skip_to_semi();
                    return out;
                };
                n
            } else if let Some(name) = self.ident() {
                self.bump();
                DeclName::ident(name)
            } else {
                if self.at(Punct::Tilde) {
                    // [namespace.udecl]/1 (clang `err_using_decl_destructor`):
                    // no using-declarator names a destructor.
                    self.s.error(DiagId::parse_using_decl_destructor, nl);
                } else {
                    self.error_here(DiagId::parse_expected_unqualified_id);
                }
                self.skip_to_semi();
                return out;
            };
            let n_hi = self.prev_end();
            // Measured before the attributes after it, which may be long
            // (spec/ast.md §18.2.1, WP-4973).
            let name_at = self
                .s
                .records_written_refs()
                .then(|| self.s.measure_written_name(Span::new(nl, n_hi)));
            let ellipsis = self.eat(Punct::Ellipsis);
            let mut attrs = Vec::new();
            if self.at_cxx11_attr() || self.at_kw(Kw::Alignas) {
                let at = if self.at_kw(Kw::Alignas) { self.loc() } else { self.peek(2).span.lo };
                self.s.error(DiagId::parse_cxx11_attr_placement, at);
            }
            self.parse_attributes(&mut attrs);
            self.s.reject_alignas_attrs(&mut attrs);
            let if_exists = leading_if_exists || self.has_using_if_exists(&attrs);
            self.s.check_using_declarator_access(qual, name, nl);
            let d = if typename {
                self.s.act_on_using_typename_declarator(
                    using_loc, qual, name, nl, if_exists, ellipsis,
                )
            } else {
                self.s.act_on_using_declarator(using_loc, qual, name, nl, if_exists, ellipsis)
            };
            if let Some(at) = name_at {
                self.s.note_written_using_declarator(at, d, qual.map(|q| q.ctx), name, link);
                self.s.claim_written_refs(wmark, d);
            }
            if let Some(d) = d {
                // Each using-declarator's own range (§19.5).
                self.ext_name_span(d, q_lo, Span::new(nl, n_hi));
                self.ext_locus(Some(d), self.prev_end());
                let own = Span::new(dl, self.prev_end());
                if let Some(e) = self.ext_row(d) {
                    e.own = own;
                }
                out.push(d);
            }
            if self.eat(Punct::Comma).is_none() {
                break;
            }
        }
        self.expect_semi_after("using declaration");
        out
    }

    /// Expects `;` after `what` (`expected ';' after {what}`).
    pub(crate) fn expect_semi_after(&mut self, what: &str) {
        if self.eat(Punct::Semi).is_none() {
            let d =
                self.s.diag(DiagId::parse_expected_after, self.expected_loc()).arg(what).arg("';'");
            self.emit(d);
            self.skip_to_semi();
        }
    }

    /// clang `ext_c99_feature` / `ext_c11_feature` on the current token
    /// when it is the reserved spelling of a keyword C99 (`_Bool`,
    /// `_Imaginary`) or C11 (`_Static_assert`, `_Alignas`, `_Alignof`,
    /// `_Atomic`, `_Thread_local`) added, and the language is older C or
    /// C++ (spec/parse.md §1.4).
    pub(crate) fn c_keyword_extension(&mut self) {
        let t = self.tok();
        let sp = self.spelling_of(&t);
        let id = match sp.as_str() {
            "_Bool" | "_Imaginary" if !self.s.c_at_least(kiln_lex::CStd::C99) => {
                DiagId::parse_c99_feature
            }
            "_Static_assert" | "_Alignas" | "_Alignof" | "_Atomic" | "_Thread_local"
                if !self.s.c_at_least(kiln_lex::CStd::C11) =>
            {
                DiagId::parse_c11_feature
            }
            _ => return,
        };
        let d = self.s.diag(id, t.span.lo).arg(sp);
        self.emit(d);
    }

    /// `static_assert ( constant-expression [, static_assert-message] ) ;`
    /// ([dcl.pre]/10). The message is an unevaluated string literal when
    /// every token up to the `)` is a string literal without a
    /// ud-suffix, else a constant-expression (P2741; clang 22's
    /// lookahead, a C++26 extension before C++26).
    pub(crate) fn parse_static_assert(&mut self) -> Option<DeclId> {
        let begin = self.ext_begin();
        let d = self.parse_static_assert_inner();
        self.ext_finish_one(d, begin);
        d
    }

    fn parse_static_assert_inner(&mut self) -> Option<DeclId> {
        self.c_keyword_extension();
        let loc = self.bump().span.lo;
        let Some(open) = self.expect(Punct::LParen) else {
            self.skip_to_semi();
            return None;
        };
        // The assertion claims the names of its condition and message
        // (spec/ast.md §18.3).
        let wmark = self.s.written_ref_mark();
        let Some(cond) = self.parse_constant_expr() else {
            self.skip_until(&[Punct::RParen], false, true);
            self.skip_to_semi();
            return None;
        };
        let mut msg = None;
        if self.eat(Punct::Comma).is_some() {
            let mut as_expr = false;
            for i in 0.. {
                let t = self.peek(i);
                if t.kind == TokKind::Punct(Punct::RParen) {
                    break;
                }
                if !matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_))
                    || t.flags.contains(TokFlags::UD_SUFFIX)
                {
                    as_expr = true;
                    break;
                }
            }
            if as_expr {
                if self.std < Std::Cxx26 {
                    let d = self.s.diag(DiagId::parse_ext_static_assert_user_message, self.loc());
                    self.emit(d);
                }
                msg = self.parse_constant_expr();
                // An invalid message expression drops the declaration too
                // (clang's `AssertMessage.isInvalid()`): no "static
                // assertion failed" after the message's own error.
                if msg.is_none_or(|m| self.s.contains_errors(m)) {
                    self.skip_until(&[Punct::RParen], false, true);
                    self.skip_to_semi();
                    return None;
                }
            } else if self.at_string() {
                // clang drops the declaration after an invalid
                // unevaluated string ([lex.string.uneval]), so the
                // assertion is not also reported as failed.
                msg = self.parse_string_literal(true);
                if msg.is_none() {
                    self.skip_until(&[Punct::RParen], false, true);
                    self.skip_to_semi();
                    return None;
                }
            } else {
                self.error_here(DiagId::parse_expected_string_literal);
                self.skip_until(&[Punct::RParen], false, true);
                self.skip_to_semi();
                return None;
            }
        }
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        let d = self.s.act_on_static_assert(cond, msg, loc);
        self.s.claim_written_names(wmark, Some(d));
        self.expect_semi_after("static_assert");
        Some(d)
    }

    // -- decl-specifiers ------------------------------------------------------------

    /// decl-specifier-seq ([dcl.spec]).
    pub(crate) fn parse_decl_specifiers(&mut self, ctx: DeclaratorContext) -> DeclSpec {
        self.parse_decl_specifiers_from(ctx, None)
    }

    /// [`Self::parse_decl_specifiers`] for a later friend-type-specifier
    /// of a friend-type-specifier-list ([class.friend]/3, P2893): the
    /// `friend` at `friend_loc` applies to it too (clang's `SetFriendSpec`
    /// before `ParseDeclarationSpecifiers`).
    pub(crate) fn parse_decl_specifiers_from(
        &mut self,
        ctx: DeclaratorContext,
        friend_loc: Option<Loc>,
    ) -> DeclSpec {
        // A type a mangled type may hold (spec/ast.md §18.12.8); a class
        // or enumeration body in it starts its own region.
        self.in_mangled_type(|p| p.parse_decl_specifiers_in(ctx, friend_loc))
    }

    #[allow(clippy::too_many_lines, reason = "one arm per decl-specifier")]
    fn parse_decl_specifiers_in(
        &mut self,
        ctx: DeclaratorContext,
        friend_loc: Option<Loc>,
    ) -> DeclSpec {
        let mut ds = DeclSpec::new(self.name_begin());
        ds.from_parser = true;
        let ds_amark = self.s.ast.clause_extents.attr_mark();
        let before_attrs = self.attr_serial;
        let before_other_attrs = self.other_attr_serial;
        let lead_had_attrs = std::mem::take(&mut self.lead_decl_had_attrs);
        let lead_other_attrs = std::mem::take(&mut self.lead_decl_other_attrs);
        ds.tag_site = self.next_tag_site.take().unwrap_or_default();
        ds.friend = friend_loc;
        ds.attrs = std::mem::take(&mut self.lead_decl_attrs);
        ds.lead_cxx11 = self.stmt_attrs_loc.take();
        // The spelling of the thread storage class (`_Thread_local`).
        let mut thread_spelling: Option<String> = None;
        // The end of the leading attribute-specifier-seq: attributes there
        // appertain to the declaration ([dcl.pre]/5).
        let mut lead_end = self.pos();
        // A C++11 attribute-specifier-seq (`[[...]]`, `alignas`) after a
        // decl-specifier: (its position, the token index after it, its
        // attributes).
        let mut trailing: Option<(Loc, usize, Vec<AttrId>)> = None;
        let record_type_refs = matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
            && self.s.records_written_refs();
        let mut before_specifier = (None, self.s.ast.written_refs.len());
        loop {
            if record_type_refs {
                // The preceding iteration consumed a specifier. Keep the
                // names of the base type apart from surrounding attributes
                // that can spell the same interned dependent type.
                let end = self.s.ast.written_refs.len();
                if ds.base_loc != before_specifier.0 {
                    ds.type_specifier_refs = before_specifier.1..end;
                }
                before_specifier = (ds.base_loc, end);
            }
            let loc = self.loc();
            // clang `ParseDeclarationSpecifiers`: libstdc++'s `static const
            // bool __is_signed;` reverts that trait keyword.
            if let TokKind::Identifier(s) = self.tok().kind
                && ds.base == TypeSpecKind::Bool
                && ds.cv == Quals::CONST
                && matches!(ds.storage, Some((StorageSpec::Static, _)))
                && self.kw.is_revertible_trait(s)
                && self.spelling_of(&self.tok()) == "__is_signed"
            {
                self.revert_trait_keyword(s);
            }
            if let Some((at, end, _)) = &trailing
                && *end != self.pos()
            {
                // More decl-specifiers follow (clang `ProhibitAttributes`
                // in `ParseDeclarationSpecifiers`).
                self.s.error(DiagId::parse_attributes_not_allowed, *at);
                trailing = None;
            }
            if self.at_attr() || self.at_kw(Kw::Declspec) {
                let lead = self.pos() == lead_end;
                // clang `ParseDeclarationSpecifiers`: `_Alignas`, and C23
                // `alignas`, is a declaration specifier (C17 6.7.5), so it
                // may follow a type specifier (`unsigned short _Alignas(16)
                // x;`); C++'s `alignas` is an attribute-specifier.
                let spec_alignas = self.at_kw(Kw::Alignas)
                    && (self.spelling_of(&self.tok()) == "_Alignas"
                        || self.s.c_at_least(kiln_lex::CStd::C23));
                let cxx11 = !spec_alignas && (self.at_cxx11_attr() || self.at_kw(Kw::Alignas));
                let mut attrs = Vec::new();
                // A GNU attribute clang does not know is reported only if
                // the decl-specifier-seq is not a declaration of a class
                // alone (WP-1882): the warning waits.
                let held = !cxx11 && self.s.hold_unknown_attrs();
                self.parse_attributes(&mut attrs);
                ds.held_attr_diags.extend(self.s.take_held_attr_diags(held));
                if lead {
                    if cxx11 && ds.lead_cxx11.is_none() {
                        ds.lead_cxx11 = Some(loc);
                    }
                    if cxx11 && ds.loc == loc {
                        // The decl-specifier-seq starts after its leading
                        // attributes (clang's `DeclSpec` range).
                        ds.loc = self.loc();
                    }
                    lead_end = self.pos();
                    ds.attrs.extend(attrs);
                } else if cxx11 {
                    trailing = Some((loc, self.pos(), attrs));
                } else {
                    ds.attrs.extend(attrs);
                }
                continue;
            }
            if !ds.has_type_specifier()
                && let Some(k) = self.transform_at(self.pos())
            {
                self.parse_unary_transform_into(&mut ds, k, loc);
                continue;
            }
            if !ds.has_type_specifier()
                && ds.auto_constraint.is_none()
                && (self.at(Punct::ColonColon) || self.ident().is_some())
                && self.at_constrained_placeholder()
            {
                ds.constraint_loc = self.loc();
                // A function parameter's placeholder becomes a constrained
                // template parameter: its list is checked now; a
                // variable's or return type's when it is deduced. After
                // an error the placeholder is unconstrained (WP-1610).
                let refs_lo = self.s.written_ref_len();
                match self.parse_type_constraint(ctx == DeclaratorContext::Prototype) {
                    Some((c, a, true)) => {
                        if self.s.ast.written_refs.subst_keys_on() {
                            ds.constraint_refs = Some((refs_lo, self.s.written_ref_len()));
                        }
                        ds.constraint_arg_locs = self.s.template_arg_locs_of(a.len());
                        ds.auto_constraint = Some((c, a));
                    }
                    Some((_, _, false)) => {}
                    None => ds.invalid = true,
                }
                continue;
            }
            if !ds.has_type_specifier() && !self.at_special_declarator(ctx, ds.friend.is_some()) {
                let _ = self.promote_annotated_scope_here();
                if self.template_scope_end(self.pos()).is_some() {
                    // `X<A>::name` / `td::name` whose scope the lookahead
                    // cannot look into: parse the scope first. Not
                    // `X<T*>::X(`, a constructor of a partial specialization:
                    // the declarator parses its scope, entering it.
                    self.annotate_template_scope_loop();
                }
            }
            if self.decltype_scope_end(self.pos()).is_some() || self.at_decltype_scope() {
                // `decltype(e)::name` (WP-119); after a type specifier it
                // starts a member-pointer declarator.
                if ds.has_type_specifier() {
                    break;
                }
                if !self.annotate_decltype_scope() || !self.decltype_scope_ok() {
                    self.skip_failed_decltype_scope();
                    ds.invalid = true;
                    let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), loc);
                    continue;
                }
            }
            if self.at(Punct::ColonColon) || self.ident().is_some() {
                let previous_type_name = self.last_tname;
                if ds.has_type_specifier()
                    || self.at_special_declarator(ctx, ds.friend.is_some())
                    || !self.parse_type_name_spec(&mut ds, ctx)
                {
                    break;
                }
                self.note_friend_type_specifier(&mut ds, previous_type_name);
                continue;
            }
            // A splice-type-specifier without `typename` in a type-only
            // context ([dcl.type.splice]/1, [temp.res.general]/4); a
            // splice followed by `::` was annotated as a scope above.
            if self.at_splice() {
                if ds.has_type_specifier() || self.typename_required(ctx) {
                    break;
                }
                let ty = self.parse_splice_type();
                ds.invalid |= ty.is_none();
                let _ = ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), loc);
                continue;
            }
            let Some(k) = self.kw() else { break };
            let r: Result<(), SpecError> = match k {
                Kw::Typedef => ds.set_storage(StorageSpec::Typedef, loc),
                Kw::Static => ds.set_storage(StorageSpec::Static, loc),
                Kw::Extern => ds.set_storage(StorageSpec::Extern, loc),
                Kw::Register => ds.set_storage(StorageSpec::Register, loc),
                Kw::Mutable => ds.set_storage(StorageSpec::Mutable, loc),
                Kw::ThreadLocal => {
                    self.c_keyword_extension();
                    let sp = self.spelling_of(&self.tok());
                    let r = set_flag(&mut ds.thread_local, loc, "thread_local");
                    if r.is_ok() {
                        ds.thread_kind = if sp == "thread_local" {
                            kiln_ast::decl::TlsKind::Dynamic
                        } else {
                            kiln_ast::decl::TlsKind::Static
                        };
                    }
                    thread_spelling = Some(sp);
                    r
                }
                Kw::Constexpr | Kw::Consteval | Kw::Constinit => {
                    set_constexpr_kind(&mut ds, k, loc)
                }
                Kw::Inline => set_flag(&mut ds.inline, loc, "inline"),
                Kw::Virtual => set_flag(&mut ds.virtual_, loc, "virtual"),
                // [class.friend]/1: only in a class; elsewhere diagnosed
                // and dropped (clang's `err_friend_invalid_in_context`).
                Kw::Friend
                    if !matches!(ctx, DeclaratorContext::Member | DeclaratorContext::TypeName) =>
                {
                    let d = self.s.diag(DiagId::sema_friend_invalid_in_context, loc);
                    self.emit(d);
                    Ok(())
                }
                Kw::Friend => {
                    ds.friend_not_first |= ds.friend.is_none() && !ds.is_empty();
                    set_flag(&mut ds.friend, loc, "friend")
                }
                Kw::Noreturn => {
                    // clang `ext_c11_feature`: not in C11 and later.
                    if !self.s.c_at_least(kiln_lex::CStd::C11) {
                        let d = self.s.diag(DiagId::parse_c11_noreturn, loc);
                        self.emit(d);
                    }
                    set_flag(&mut ds.noreturn, loc, "_Noreturn")
                }
                Kw::Explicit => {
                    let r = set_flag(&mut ds.explicit, loc, "explicit");
                    if self.peek_is(1, Punct::LParen) {
                        self.parse_explicit_specifier(&mut ds, loc, r);
                        continue;
                    }
                    r
                }
                Kw::Const => ds.add_cv(Quals::CONST, "const", loc),
                Kw::Volatile => ds.add_cv(Quals::VOLATILE, "volatile", loc),
                Kw::Restrict => ds.add_cv(Quals::RESTRICT, "restrict", loc),
                Kw::Nonnull | Kw::Nullable | Kw::NullUnspecified | Kw::NullableResult => {
                    if let Some(kind) = nullability_kw(k) {
                        ds.nullability.push(NullSpec { kind, loc });
                    }
                    Ok(())
                }
                Kw::Short => ds.set_width(Width::Short, loc),
                Kw::Long => ds.set_width(Width::Long, loc),
                Kw::Signed => ds.set_sign(Sign::Signed, loc),
                Kw::Unsigned => ds.set_sign(Sign::Unsigned, loc),
                Kw::Void => ds.set_base(TypeSpecKind::Void, None, loc),
                Kw::Bool => {
                    self.c_keyword_extension();
                    ds.set_base(TypeSpecKind::Bool, None, loc)
                }
                Kw::Char => ds.set_base(TypeSpecKind::Char, None, loc),
                Kw::WChar => ds.set_base(TypeSpecKind::WChar, None, loc),
                Kw::Char8 => ds.set_base(TypeSpecKind::Char8, None, loc),
                Kw::Char16 => ds.set_base(TypeSpecKind::Char16, None, loc),
                Kw::Char32 => ds.set_base(TypeSpecKind::Char32, None, loc),
                Kw::Int => ds.set_base(TypeSpecKind::Int, None, loc),
                Kw::Int128 => ds.set_base(TypeSpecKind::Int128, None, loc),
                Kw::BitInt | Kw::ExtInt => {
                    self.parse_bit_int_into(&mut ds, k, loc);
                    continue;
                }
                Kw::Float => ds.set_base(TypeSpecKind::Float, None, loc),
                Kw::Double => ds.set_base(TypeSpecKind::Double, None, loc),
                Kw::Float128 => ds.set_base(TypeSpecKind::Float128, None, loc),
                Kw::Float16 => ds.set_base(TypeSpecKind::Float16, None, loc),
                // glibc's <bits/floatn*.h> declare `typedef float _Float32;`
                // (and `_Float64`, `_Float128`, `_Float32x`, `_Float64x`)
                // for C++ compilers that are not GCC >= 13; kiln reports
                // itself as clang. In a system header such a typedef of a
                // P1467 keyword or GCC `_FloatNx` keyword declares nothing
                // (spec/types.md §5.1). x86-64's `typedef __float128
                // _Float128;` is remembered: clang makes the two one type
                // there, so their function types interconvert (WP-1058).
                Kw::Float32 | Kw::Float64 | Kw::StdFloat128 | Kw::Float32x | Kw::Float64x
                    if matches!(ds.storage, Some((StorageSpec::Typedef, _)))
                        && ds.has_type_specifier()
                        && self.peek_is(1, Punct::Semi)
                        && self.s.diags.sm().is_in_system_header(loc) =>
                {
                    if k == Kw::StdFloat128 && ds.base == TypeSpecKind::Float128 {
                        self.s.set_glibc_float128_alias(true);
                        self.record_decl_ambient_mutation(
                            loc,
                            kiln_sema::AmbientField::GlibcFloat128Alias,
                        );
                    }
                    self.bump();
                    break;
                }
                Kw::Float32 => ds.set_base(TypeSpecKind::Float32, None, loc),
                Kw::Float64 => ds.set_base(TypeSpecKind::Float64, None, loc),
                Kw::StdFloat128 => ds.set_base(TypeSpecKind::StdFloat128, None, loc),
                Kw::Float32x => ds.set_base(TypeSpecKind::Float32x, None, loc),
                Kw::Float64x => ds.set_base(TypeSpecKind::Float64x, None, loc),
                Kw::Bf16 => ds.set_base(TypeSpecKind::BFloat16, None, loc),
                Kw::Fp16 => ds.set_base(TypeSpecKind::Fp16, None, loc),
                Kw::Complex => {
                    // clang `ext_c99_feature` on the keyword, before C99.
                    if !self.s.c_at_least(kiln_lex::CStd::C99) {
                        self.s.error(DiagId::parse_c99_complex, loc);
                    }
                    ds.set_complex(loc)
                }
                // C99 6.7.2: `_Imaginary` is a keyword in every language
                // (clang `KEYALL`), which clang does not implement
                // (spec/parse.md §1.4).
                Kw::Imaginary => {
                    self.c_keyword_extension();
                    ds.set_imaginary(loc)
                }
                // ISO/IEC TS 18661-2 / C23 6.7.2 decimal floating types:
                // keywords everywhere, rejected by sema as clang does.
                Kw::Decimal32 => ds.set_base(TypeSpecKind::Decimal32, None, loc),
                Kw::Decimal64 => ds.set_base(TypeSpecKind::Decimal64, None, loc),
                Kw::Decimal128 => ds.set_base(TypeSpecKind::Decimal128, None, loc),
                // C `auto` is a storage class (C89 3.5.1); C23 also deduces
                // with it when no type-specifier follows (C23 6.7.10).
                Kw::Auto if self.s.is_c() && !self.c23_auto_deduces() => {
                    ds.set_storage(StorageSpec::Auto, loc)
                }
                // C++98 `auto` is a storage class ([dcl.stc] in C++03): a
                // type-specifier keyword after it is the type (`auto int
                // x;`, `auto union { ... };`); without one, clang deduces
                // as in C++11 (`-Wc++11-extensions`).
                Kw::Auto if self.cxx98_auto_storage() => ds.set_storage(StorageSpec::Auto, loc),
                Kw::Auto => ds.set_base(TypeSpecKind::Auto, None, loc),
                Kw::GnuAutoType => {
                    // clang `ext_auto_type` (`-Wgnu-auto-type`).
                    self.s.error(DiagId::parse_gnu_auto_type, loc);
                    ds.set_base(TypeSpecKind::GnuAutoType, None, loc)
                }
                Kw::Struct | Kw::Class | Kw::Union | Kw::Enum => {
                    ds.tag_extent = None;
                    self.parse_tag_specifier(&mut ds, k, ctx);
                    self.ext_tag_specifier_end(&ds, loc);
                    continue;
                }
                Kw::Decltype => {
                    self.parse_decltype_into(&mut ds, loc);
                    continue;
                }
                Kw::Atomic => {
                    self.c_keyword_extension();
                    self.parse_atomic_specifier_into(&mut ds, loc);
                    continue;
                }
                Kw::Typename => {
                    self.typename_pack_index = None;
                    let previous_type_name = self.last_tname;
                    let (ty, type_head) = self.parse_typename_specifier_in(Some(ctx));
                    ds.type_head = type_head;
                    if std::mem::take(&mut self.typename_failed) {
                        if ctx == DeclaratorContext::Block
                            && let Some(n) = self.ident()
                        {
                            // At block scope the name is then taken for a
                            // type-specifier whatever it names ("unknown
                            // type name") when a declarator follows, else
                            // for the declarator-id of a declaration with
                            // no type-specifier (clang's `ParseImplicitInt`).
                            let at = self.loc();
                            if self.unknown_type_follows(self.pos() + 1, ctx) {
                                let text = self.s.ast.symbols().as_str(n).to_owned();
                                let d = self.s.diag(DiagId::sema_unknown_typename, at).arg(text);
                                self.emit(d);
                                self.bump();
                                ds.type_error = true;
                                let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::INT), at);
                            } else {
                                self.s.error(DiagId::parse_missing_type_specifier, at);
                                let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), at);
                            }
                            ds.invalid = true;
                            break;
                        }
                        ds.invalid = true;
                        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), loc);
                        break;
                    }
                    if ty.is_none() {
                        ds.invalid = true;
                    }
                    self.note_friend_type_specifier(&mut ds, previous_type_name);
                    if let Err(e) =
                        ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), loc)
                    {
                        ds.invalid = true;
                        self.spec_error(&e, loc);
                    }
                    if self.param_abort {
                        break;
                    }
                    // clang ends a namespace-scope or member declaration
                    // at `typename T...[i]` (spec/parse.md).
                    let id = match ctx {
                        DeclaratorContext::File => Some(DiagId::parse_expected_unqualified_id),
                        DeclaratorContext::Member => Some(DiagId::parse_expected_member_name),
                        _ => None,
                    };
                    if let Some(id) = id
                        && let Some((at, _)) = self.typename_pack_index.take()
                    {
                        self.s.error(id, at);
                        self.skip_until(&[Punct::Semi], false, false);
                    }
                    continue;
                }
                Kw::Typeof | Kw::TypeofUnqual => {
                    // GNU `typeof` (spec/sema.md §5.8). An erroneous one
                    // is an error type specifier that combines with
                    // nothing (clang `SetTypeSpecError`).
                    let Some(ty) = self.parse_typeof_specifier(k == Kw::TypeofUnqual) else {
                        ds.invalid = true;
                        if ds.base == TypeSpecKind::None {
                            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), loc);
                        }
                        continue;
                    };
                    if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), loc) {
                        ds.invalid = true;
                        self.spec_error(&e, loc);
                    }
                    continue;
                }
                Kw::Extension => Ok(()),
                _ => break,
            };
            self.bump();
            if let Err(e) = r {
                // Storage-class and constexpr-kind combination errors keep the
                // preceding valid specifier and leave the declaration valid
                // (clang `DeclSpec::SetStorageClassSpec` / `SetConstexprSpec`).
                let keep_valid = e.id == DiagId::parse_duplicate_decl_spec
                    || matches!(
                        k,
                        Kw::Typedef
                            | Kw::Static
                            | Kw::Extern
                            | Kw::Register
                            | Kw::Mutable
                            | Kw::Constexpr
                            | Kw::Consteval
                            | Kw::Constinit
                    )
                    || self.recover_block_extern_auto(ctx, &ds, k, &e)
                    || (k == Kw::Auto
                        && ((self.s.is_c() && !self.c23_auto_deduces())
                            || self.cxx98_auto_storage()));
                if !keep_valid {
                    ds.invalid = true;
                }
                self.spec_error(&e, loc);
            } else if ds.thread_local.is_some()
                && matches!(ds.storage, Some((StorageSpec::Register, _)))
            {
                // [dcl.stc]: only static and extern can accompany
                // thread_local. Clang keeps register for later checks.
                let prev = if k == Kw::Register {
                    match thread_spelling.as_deref() {
                        Some("thread_local") if self.s.is_c() => "_Thread_local",
                        spelling => spelling.unwrap_or("thread_local"),
                    }
                } else {
                    "register"
                };
                let msg = self.s.diag(DiagId::parse_invalid_decl_spec_combination, loc).arg(prev);
                self.emit(msg);
                ds.thread_local = None;
                ds.thread_kind = kiln_ast::decl::TlsKind::None;
                thread_spelling = None;
            }
        }
        if let Some((at, end, attrs)) = trailing {
            if end == self.pos() {
                // At the end of the decl-specifier-seq the attributes
                // appertain to the type ([dcl.spec.general]/1): an
                // alignment-specifier is no type attribute.
                let mut attrs = attrs;
                let all = attrs.clone();
                self.s.act_on_type_position_attrs(&mut attrs, false);
                if self.at(Punct::Semi)
                    && let Some(t) = ds.tag
                {
                    // A declaration of the tag alone: no declarator's
                    // type takes them (spec/sema.md §4.5).
                    self.s.warn_free_standing_tag_attrs(&ds, t, &all, &[]);
                }
                ds.attrs.extend(attrs);
            } else {
                self.s.error(DiagId::parse_attributes_not_allowed, at);
            }
        }
        // `Sema::act_on_decl_spec_only` reports the unknown attributes
        // of a declaration of a class or enumeration alone; the others
        // are reported now, before the declarators (clang processes them
        // with the first one's).
        if !(self.at(Punct::Semi)
            && ds.tag.is_some()
            && ds.friend.is_none()
            && matches!(
                ctx,
                DeclaratorContext::File | DeclaratorContext::Member | DeclaratorContext::Block
            ))
        {
            let held = std::mem::take(&mut ds.held_attr_diags);
            self.s.release_held_attr_diags(held);
        }
        if record_type_refs && ds.base_loc != before_specifier.0 {
            ds.type_specifier_refs = before_specifier.1..self.s.ast.written_refs.len();
        }
        self.reject_friend_storage(&mut ds, thread_spelling.as_deref().unwrap_or("thread_local"));
        if ctx == DeclaratorContext::TypeName {
            self.reject_type_name_specifiers(&mut ds, false);
        }
        ds.attr_mark = (ds_amark, self.s.ast.clause_extents.attr_mark());
        // `lead_had_attrs` is layered behind `!ds.attrs.is_empty()` (kept
        // attributes from `lead_decl_attrs`) and `lead_other_attrs` (dropped
        // or ignored items); it independently covers empty leading syntax such
        // as `__attribute__(()) extern "C"`.
        ds.had_attr_syntax =
            self.attr_serial != before_attrs || lead_had_attrs || ds.lead_cxx11.is_some();
        ds.had_other_attr_syntax = self.other_attr_serial != before_other_attrs || lead_other_attrs;
        ds.after = self.loc();
        ds
    }

    /// Clang drops the conflicting specifier and still checks a local
    /// extern's initializer. The leading placeholder remains undeduced
    /// when no initializer was written.
    fn recover_block_extern_auto(
        &self,
        ctx: DeclaratorContext,
        ds: &DeclSpec,
        keyword: Kw,
        error: &SpecError,
    ) -> bool {
        matches!(ctx, DeclaratorContext::Block | DeclaratorContext::ForInit)
            && matches!(ds.storage, Some((StorageSpec::Extern, _)))
            && error.id == DiagId::parse_invalid_decl_spec_combination
            && (ds.base == TypeSpecKind::Auto
                && is_type_specifier_kw(keyword)
                && error.args.first().is_some_and(|s| s == "auto")
                || self.s.c_at_least(kiln_lex::CStd::C23)
                    && keyword == Kw::Auto
                    && error.args.first().is_some_and(|s| s == "extern"))
    }

    /// A type-specifier-seq ([dcl.type.general]/1: a type-id, new-type-id,
    /// conversion-type-id, exception-declaration, C member; spec/parse.md
    /// "Specifiers a type name rejects") takes no storage class, no
    /// function specifier and no constexpr kind; a condition
    /// ([stmt.pre]/5, `constexpr` allowed) the same. clang
    /// `ParseSpecifierQualifierList`: `err_typename_invalid_storageclass`
    /// at the storage class (else `thread_local`), then
    /// `err_typename_invalid_functionspec` at `inline`, `virtual`,
    /// `explicit`, `_Noreturn` in that order, then
    /// `err_typename_invalid_constexpr`; each specifier is dropped.
    pub(crate) fn reject_type_name_specifiers(&mut self, ds: &mut DeclSpec, condition: bool) {
        if let Some(l) = ds.storage.map(|(_, l)| l).or(ds.thread_local) {
            self.s.error(DiagId::parse_typename_storage_class, l);
            ds.storage = None;
            ds.thread_local = None;
        }
        if ds.inline.is_some()
            || ds.virtual_.is_some()
            || ds.explicit.is_some()
            || ds.noreturn.is_some()
        {
            for l in [ds.inline.take(), ds.virtual_.take(), ds.explicit.take(), ds.noreturn.take()]
                .into_iter()
                .flatten()
            {
                self.s.error(DiagId::parse_typename_function_spec, l);
            }
            ds.explicit_expr = None;
        }
        if condition {
            return;
        }
        for (at, kw) in [
            (&mut ds.constexpr, "constexpr"),
            (&mut ds.consteval, "consteval"),
            (&mut ds.constinit, "constinit"),
        ] {
            if let Some(l) = at.take() {
                let d = self.s.diag(DiagId::parse_typename_constexpr, l).arg(kw);
                self.emit(d);
            }
        }
    }

    /// [class.friend]/6: no storage class (and [dcl.fct.spec]/3: no
    /// `explicit`) in a friend declaration (clang
    /// `DeclSpec::Finish`, `err_friend_decl_spec`): reported at the
    /// storage class, or `thread_local` after it (`'static thread_local'
    /// is invalid in friend declarations`), and dropped, the declaration
    /// otherwise proceeding as written.
    fn reject_friend_storage(&mut self, ds: &mut DeclSpec, thread: &str) {
        if ds.friend.is_none() {
            return;
        }
        // [dcl.fct.spec]/3: `explicit` only in a constructor or conversion
        // function declaration inside its class, never a friend's (clang
        // `DeclSpec::Finish`, `err_friend_decl_spec`): reported at the
        // specifier and dropped, as clang does.
        // `virtual` likewise ([dcl.fct.spec]/2; clang reports only it when
        // both are written and drops both).
        if let Some(l) = ds.virtual_.take() {
            ds.explicit = None;
            ds.explicit_expr = None;
            let d = self.s.diag(DiagId::parse_friend_decl_spec, l).arg("virtual");
            self.emit(d);
        }
        if let Some(l) = ds.explicit.take() {
            ds.explicit_expr = None;
            let d = self.s.diag(DiagId::parse_friend_decl_spec, l).arg("explicit");
            self.emit(d);
        }
        if ds.storage.is_none() && ds.thread_local.is_none() {
            return;
        }
        let mut name = ds.storage.map(|(s, _)| s.spelling().to_owned()).unwrap_or_default();
        let mut at = ds.storage.map_or(Loc::INVALID, |(_, l)| l);
        if let Some(l) = ds.thread_local {
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(thread);
            at = l;
        }
        let d = self.s.diag(DiagId::parse_friend_decl_spec, at).arg(name);
        self.emit(d);
        ds.storage = None;
        ds.thread_local = None;
    }

    /// The C11 atomic-type-specifier `_Atomic ( type-id )` (a clang
    /// extension in C++) added to `ds` as a named type; without the
    /// parenthesis, the `_Atomic` type qualifier (applied by
    /// `type_from_declspec`).
    fn parse_atomic_specifier_into(&mut self, ds: &mut DeclSpec, loc: Loc) {
        self.bump();
        let ty = if let Some(open) = self.eat(Punct::LParen) {
            let ty = self.parse_type_id();
            if ty.is_none() {
                self.skip_until(&[Punct::RParen], false, true);
            } else {
                self.expect_closing(Punct::RParen, Punct::LParen, open);
            }
            ty.and_then(|t| self.s.act_on_atomic_type(t, loc))
        } else {
            ds.atomic_qual = Some(loc);
            return;
        };
        if ty.is_none() {
            ds.invalid = true;
        }
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), loc) {
            ds.invalid = true;
            self.spec_error(&e, loc);
        }
    }

    /// `_BitInt ( constant-expression )` (or the deprecated `_ExtInt`), a
    /// C23 bit-precise integer type clang accepts in C++ as an extension
    /// (clang `DiagnoseBitIntUse`, `ParseExtIntegerArgument`; spec/types.md
    /// §5.3). The width is checked when the type is formed
    /// ([`kiln_sema::Sema::build_bit_int_type`]), where the sign is known.
    fn parse_bit_int_into(&mut self, ds: &mut DeclSpec, k: Kw, loc: Loc) {
        let id = if k == Kw::ExtInt {
            DiagId::parse_ext_int_deprecated
        } else {
            DiagId::parse_bit_int_extension
        };
        self.s.error(id, loc);
        self.bump();
        let Some(open) = self.eat(Punct::LParen) else {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg("'_BitInt'")
                .arg("'('");
            self.emit(d);
            return;
        };
        let Some(e) = self.with_greater_op(true, Self::parse_constant_expr) else {
            self.skip_until(&[Punct::RParen], false, true);
            return;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        match ds.set_base(TypeSpecKind::BitInt, None, loc) {
            Ok(()) => ds.bit_int_width = Some((e, loc)),
            Err(e) => {
                ds.invalid = true;
                self.spec_error(&e, loc);
            }
        }
    }

    /// A unary type transform `__transform ( type-id )` (spec/sema-templates.md
    /// §9.2) added to `ds` as a named type.
    fn parse_unary_transform_into(&mut self, ds: &mut DeclSpec, k: UnaryTransformKind, loc: Loc) {
        let ty = self.parse_unary_transform(k);
        if ty.is_none() {
            ds.invalid = true;
        }
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), loc) {
            ds.invalid = true;
            self.spec_error(&e, loc);
        }
    }

    /// `__transform ( type-id )`, at the name: the `UnaryTransform` type,
    /// `None` after an error.
    pub(crate) fn parse_unary_transform(&mut self, k: UnaryTransformKind) -> Option<QualType> {
        let loc = self.bump().span.lo;
        let open = self.bump().span.lo;
        let Some(ty) = self.parse_type_id() else {
            self.skip_until(&[Punct::RParen], true, true);
            return None;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        self.s.build_unary_transform(k, ty, loc)
    }

    /// A `decltype` type-specifier added to `ds`.
    fn parse_decltype_into(&mut self, ds: &mut DeclSpec, loc: Loc) {
        let (base, ty) = self.parse_decltype_specifier();
        if base == TypeSpecKind::Named && ty.is_none() {
            ds.invalid = true;
        }
        let ty =
            if base == TypeSpecKind::Named { Some(ty.unwrap_or(QualType::ERROR)) } else { None };
        if let Err(e) = ds.set_base(base, ty, loc) {
            ds.invalid = true;
            self.spec_error(&e, loc);
        }
    }

    /// `explicit ( constant-expression )` ([dcl.fct.spec]/3), at
    /// `explicit`; `r` is the result of recording the keyword.
    fn parse_explicit_specifier(&mut self, ds: &mut DeclSpec, loc: Loc, r: Result<(), SpecError>) {
        self.bump();
        if let Err(e) = r {
            self.spec_error(&e, loc);
        }
        let open = self.bump().span.lo;
        let lo = self.s.written_ref_len();
        if let Some(e) = self.with_greater_op(true, Self::parse_constant_expr) {
            ds.explicit_expr = self.s.act_on_explicit_operand(e);
            if self.s.ast.written_refs.subst_keys_on() {
                ds.explicit_refs = Some((lo, self.s.written_ref_len()));
            }
            self.expect_closing(Punct::RParen, Punct::LParen, open);
        } else {
            ds.invalid = true;
            self.skip_until(&[Punct::RParen], false, false);
            self.eat(Punct::RParen);
        }
    }

    /// decltype-specifier ([dcl.type.decltype]): `decltype ( expression )`
    /// or `decltype ( auto )` ([dcl.type.auto.deduct]). At `decltype`.
    /// Returns the base specifier and, for `decltype(e)`, its type (`None`
    /// after an error).
    pub(crate) fn parse_decltype_specifier(&mut self) -> (TypeSpecKind, Option<QualType>) {
        // Its operand is a type's (spec/ast.md §18.12.8).
        self.in_mangled_type(Self::parse_decltype_specifier_in)
    }

    fn parse_decltype_specifier_in(&mut self) -> (TypeSpecKind, Option<QualType>) {
        let loc = self.bump().span.lo;
        let Some(open) = self.eat(Punct::LParen) else {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg("'decltype'")
                .arg("'('");
            self.emit(d);
            return (TypeSpecKind::Named, None);
        };
        if self.at_kw(Kw::Auto) && self.peek_is(1, Punct::RParen) {
            let auto_loc = self.bump().span.lo;
            self.bump();
            if self.std < Std::Cxx14 {
                // clang `ext_decltype_auto_type_specifier`: at the `auto`.
                self.s.error(DiagId::parse_decltype_auto_ext, auto_loc);
            }
            return (TypeSpecKind::DecltypeAuto, None);
        }
        let mark = self.s.enter_decltype();
        // clang 19's `ParseDecltypeSpecifier` corrects the operand's
        // delayed typos as soon as it is parsed, even inside an enclosing
        // full-expression (WP-399, WP-408).
        let typos = self.begin_typo_correction();
        // [temp.names]/4: inside the parentheses `>` is an operator again,
        // and any nested type or expression is not a base-specifier or
        // mem-initializer class-name.
        let e = self.without_base_type_name(|p| p.with_greater_op(true, Self::parse_expression));
        self.correct_typos(typos, e.is_some());
        let invalid = self.s.exit_decltype(e, mark);
        let Some(e) = e else {
            self.skip_until(&[Punct::RParen], false, true);
            return (TypeSpecKind::Named, None);
        };
        let rparen = self.expect_closing(Punct::RParen, Punct::LParen, open);
        let ty = if invalid { None } else { self.s.act_on_decltype(e, loc, rparen) };
        (TypeSpecKind::Named, ty)
    }

    /// GNU `typeof` specifier (spec/sema.md §5.8): `__typeof ( type-id )`
    /// or `__typeof` and an unevaluated unary-expression, as clang;
    /// `unqual` for `__typeof_unqual`. At the keyword; `None` after an
    /// error.
    pub(crate) fn parse_typeof_specifier(&mut self, unqual: bool) -> Option<QualType> {
        // Its operand is a type's (spec/ast.md §18.12.8).
        self.in_mangled_type(|p| p.parse_typeof_specifier_in(unqual))
    }

    fn parse_typeof_specifier_in(&mut self, unqual: bool) -> Option<QualType> {
        let loc = self.bump().span.lo;
        match self.parse_trait_operand(false)? {
            crate::expr::TraitOperand::Type(ty, _, _) => {
                Some(self.s.act_on_typeof_type(ty, unqual))
            }
            crate::expr::TraitOperand::Expr(e) => self.s.act_on_typeof_expr(e?, loc, unqual),
        }
    }

    fn spec_error(&self, e: &SpecError, loc: Loc) {
        let mut d = self.s.diag(e.id, loc);
        for a in &e.args {
            d = d.arg(a);
        }
        self.emit(d);
    }

    /// Class template `d`, written up to token `end` (`qualified`: after a
    /// nested-name-specifier), as the placeholder for a deduced class type
    /// ([dcl.type.class.deduct]) of `ds`.
    fn parse_ctad_placeholder(
        &mut self,
        ds: &mut DeclSpec,
        d: DeclId,
        qualified: bool,
        end: usize,
        loc: Loc,
    ) {
        let mut nns = None;
        let mut d = d;
        let name_span = self.tok_at(end - 1).span;
        let name_loc = name_span.lo;
        let mut link = RefQualifier::NONE;
        let name = self.ident_of(self.tok_at(end - 1));
        let mut scope = None;
        if qualified {
            if let Ok(Some(q)) = self.parse_nested_name_nns() {
                nns = Some(q.nns);
                link = self.nns_link;
                scope = Some(q.ctx);
                // `X<A>::M`: the lookahead found `M` in `X`'s primary
                // pattern; the placeholder names the member template of
                // the specialization the qualifier names (as `td::M`
                // with `typedef X<A> td` does), so its guides are those
                // of the instantiated member ([temp.mem]).
                if let Some(name) = name
                    && let NameClass::TypeTemplate(m) = self.s.classify_name(name, Some(q.ctx))
                    && self.s.is_ctad_template(m)
                {
                    d = m;
                }
            } else {
                ds.invalid = true;
            }
        } else if let Some(name) = name {
            self.s.diagnose_ambiguous_template_name(name, name_loc);
        }
        while self.pos() < end {
            self.bump();
        }
        let ty = self.s.ctad_placeholder(d, nns, (loc, name_loc));
        if self.s.records_written_refs()
            && let Some(id) = self.s.note_written_type_found(
                name_span,
                Some(ty),
                Some(d),
                RefRole::Template,
                link,
                name.map(|n| (n, scope)),
            )
        {
            self.last_tname = Some(id);
            ds.type_head = Some(kiln_sema::performer::TypeHead::written(id, name_span.lo));
        }
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), loc) {
            ds.invalid = true;
            self.spec_error(&e, loc);
        }
    }

    /// A type-name in a decl-specifier-seq (`T`, `N::T`), or an unknown
    /// identifier that can only be one. Returns false (consuming nothing)
    /// if the tokens are not a type name.
    /// [`Parser::at_template_type_name`], diagnosing `X<int>` with `X`
    /// naming class templates of two namespaces (an inline namespace's and
    /// its parent's): ambiguous ([basic.lookup.general]/1), recovering
    /// with the first.
    fn at_template_type_name_checked(&mut self, ctx: DeclaratorContext, loc: Loc) -> bool {
        if !self.at_template_type_name(ctx) {
            return false;
        }
        if let Some(name) = self.ident()
            && self.peek_is(1, Punct::Less)
        {
            self.s.diagnose_ambiguous_template_name(name, loc);
        }
        true
    }

    /// A type-name spec that starts with a template-id (`X<A>` or
    /// `X<A>::type`).
    fn parse_template_type_name_spec(
        &mut self,
        ds: &mut DeclSpec,
        ctx: DeclaratorContext,
        start: usize,
        loc: Loc,
    ) {
        let scanned = self.scan_name_at(start).and_then(|(end, split, ..)| (!split).then_some(end));
        let via = ds.friend.is_some().then_some(&mut ds.friend_type_via);
        let (ty, head) = self.parse_template_type_name(ctx, via);
        ds.type_head = head;
        if ty.is_none() {
            // An invalid qualifier (`X<A>::type` where the instantiation
            // of `X<A>` fails here) still spans the scanned name: the
            // declaration goes on with an invalid type (clang's invalid
            // `CXXScopeSpec`), not a syntax error.
            if let Some(end) = scanned {
                while self.pos() < end {
                    self.bump();
                }
            }
            ds.invalid = true;
        }
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), loc) {
            ds.invalid = true;
            self.spec_error(&e, loc);
        }
    }

    /// A type-name decl-specifier at the current token: the name class
    /// picks the arm, and each arm is a named helper. False if the name
    /// is no type-name here (the caller tries the other specifiers).
    /// The injected-class-name of a base class template specialization,
    /// `B` or (`qualified`) `D::B` ([temp.local]/1-2), as a type-name.
    fn base_injected_name_spec(
        &mut self,
        ds: &mut DeclSpec,
        ctx: DeclaratorContext,
        qualified: bool,
        name: Symbol,
        loc: Loc,
    ) {
        if qualified {
            self.qualified_type_name_spec(ds, ctx, loc);
        } else if let Some(d) = self.s.inherited_injected_class(name, None) {
            let name_span = self.bump().span;
            self.s.mark_type_referenced(d);
            let ty = self.s.elaborated_tag_type(d, TagKeyword::None);
            ds.type_head = self.note_unqualified_type_name(name_span, ty);
            self.set_named_base(ds, Some(ty), loc);
        }
    }

    fn parse_type_name_spec(&mut self, ds: &mut DeclSpec, ctx: DeclaratorContext) -> bool {
        let start = self.pos();
        let loc = self.name_begin();
        // `friend T::X;` ([class.friend]/3): a dependent qualified name
        // that is the whole friend type declaration is a type, as in
        // clang's class-member implicit-typename context (WP-1084).
        let friend_dep_type = ds.friend.is_some()
            && matches!(self.scan_name(start), Some((end, NameClass::Dependent, _))
                if end > start + 1 && Self::punct_of(self.tok_at(end)) == Some(Punct::Semi));
        if friend_dep_type || self.at_template_type_name_checked(ctx, loc) {
            self.parse_template_type_name_spec(ds, ctx, start, loc);
            return true;
        }
        match self.scan_name(start) {
            Some((end, NameClass::Type(..), _)) if end > start + 1 => {
                self.qualified_type_name_spec(ds, ctx, loc);
                true
            }
            Some((end, NameClass::Type(ty, d), name)) => {
                self.simple_type_name_spec(ds, end, (ty, d, name), loc);
                true
            }
            Some((end, NameClass::TypeTemplate(d), _))
                if end == start + 1 && self.s.names_injected_class(d) =>
            {
                self.injected_class_name_spec(ds, d, loc);
                true
            }
            // The injected-class-name of a base class template
            // specialization, `B` or `D::B` ([temp.local]/1-2).
            Some((end, NameClass::TypeTemplate(_), name))
                if !self.next_is_less(end) && self.base_injected_at(start, end) =>
            {
                self.base_injected_name_spec(ds, ctx, end > start + 1, name, loc);
                true
            }
            // The injected-class-names of two specializations of one
            // template found through different bases, not as a
            // template-name: ambiguous ([temp.local]/4), recovering with
            // the first.
            Some((end, NameClass::TypeTemplate(_), name))
                if end == start + 1
                    && !self.next_is_less(end)
                    && self.s.ambiguous_injected_class(name).is_some() =>
            {
                if let Some(d) = self.s.ambiguous_injected_class(name) {
                    let name_span = self.bump().span;
                    self.s.diagnose_ambiguous_name(name, None, loc);
                    let ty = self.s.elaborated_tag_type(d, TagKeyword::None);
                    ds.type_head = self.note_unqualified_type_name(name_span, ty);
                    self.set_named_base(ds, Some(ty), loc);
                }
                true
            }
            // A placeholder for a deduced class type ([dcl.type.class.deduct]).
            Some((end, NameClass::TypeTemplate(d), _))
                if self.names_ctad_template(self.scan_name_qual_at(start).and_then(|x| x.4), d) =>
            {
                self.parse_ctad_placeholder(ds, d, end > start + 1, end, loc);
                true
            }
            // `X<A>::name` with an annotated scope ([`Parser::annotate_template_scope`])
            // in which `name` is not a type, or `S::name d` with `S` a
            // non-dependent class or namespace that has no `name`, where
            // only a type can be: the parse proper reports it ("no type
            // named 'name' in 'S'"; clang's `DiagnoseUnknownTypeName`).
            // At block scope the statement disambiguation chose a
            // declaration already (`S::name(e);`, `S::name *g;`). At
            // namespace scope a variable or function `N::f` is reported
            // the same way (`N::f(v);`, `N::f x;`).
            Some((end, NameClass::Undeclared, _))
                if (end == start + 2
                    && self.at_decltype_scope()
                    && self.decltype_scope_ok()
                    && self.unknown_type_follows(end, ctx))
                    || (end > start + 1
                        && self.unresolved_scope_name(start)
                        && self.qualified_unknown_type_follows(end, ctx))
                    || (end > start + 1
                        && self.incomplete_scope_name(start)
                        && (!matches!(
                            ctx,
                            DeclaratorContext::File | DeclaratorContext::Member
                        ) || self.qualified_unknown_type_follows(end, ctx))) =>
            {
                self.unknown_qualified_type_spec(ds, loc);
                true
            }
            Some((end, NameClass::Value(_), _))
                if matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
                    && self.nontype_scope_name(start)
                    && self.qualified_unknown_type_follows(end, ctx) =>
            {
                self.unknown_qualified_type_spec(ds, loc);
                true
            }
            Some((end, NameClass::Undeclared, name))
                if end == start + 1 && self.undeclared_template_type(end, ctx) =>
            {
                self.undeclared_template_spec(ds, name, loc)
            }
            Some((end, NameClass::Undeclared, name)) if end == start + 1 => {
                self.unknown_type_name_spec(ds, end, ctx, name, loc)
            }
            // `Und::x y;`, `X::type z;` with `X` a class template: at
            // namespace or class scope a qualified name starts a
            // decl-specifier, and parsing its qualifier reports the
            // component that names no scope ("use of undeclared
            // identifier 'Und'", "use of class template 'X' requires
            // template arguments"); the declaration goes on with an
            // invalid type (clang's invalid `CXXScopeSpec` in
            // `ParseDeclarationSpecifiers`), one error in all.
            // Followed by what is no declarator, the name is the
            // declarator-id ([`Parser::at_qualified_implicit_int_declarator`]).
            None if matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
                && self
                    .not_a_scope_name(start)
                    .is_some_and(|end| self.qualified_unknown_type_follows(end, ctx)) =>
            {
                self.unknown_qualified_type_spec(ds, loc);
                true
            }
            _ => false,
        }
    }

    /// Retains the terminal name of a type specifier until the friend
    /// declaration is known to declare a type or a function.
    fn note_friend_type_specifier(&self, ds: &mut DeclSpec, previous: Option<WrittenRefId>) {
        if ds.friend.is_some() && !ds.invalid && self.last_tname != previous {
            ds.friend_written_ref = self.last_tname;
        }
    }

    /// Sets the decl-spec's named base type `ty` (`None` when the name
    /// names no type), reporting a conflicting specifier.
    fn set_named_base(&mut self, ds: &mut DeclSpec, ty: Option<QualType>, loc: Loc) {
        if let Err(e) = ds.set_base(TypeSpecKind::Named, ty, loc) {
            ds.invalid = true;
            self.spec_error(&e, loc);
        }
    }

    /// A qualified type-name (`N::T`, `X<A>::type`): the qualifier is
    /// formed (and kept as sugar) by the parse proper.
    fn qualified_type_name_spec(&mut self, ds: &mut DeclSpec, ctx: DeclaratorContext, loc: Loc) {
        let (ty, head) = match self.parse_nested_name_nns() {
            Ok(Some(q)) => {
                self.check_missing_typename_in_class(q, ctx, loc);
                let via = ds.friend.is_some().then_some(&mut ds.friend_type_via);
                self.parse_qualified_type_rest(q, TagKeyword::None, via)
            }
            _ => (None, None),
        };
        ds.type_head = head;
        if ty.is_none() {
            ds.invalid = true;
        }
        self.set_named_base(ds, Some(ty.unwrap_or(QualType::ERROR)), loc);
    }

    /// An unqualified type-name ending before token `end`, classified as
    /// the type `ty` declared by `d` under the name `name`, with an
    /// optional pack index (`T...[index]`, C++26 [dcl.type.pack.index]).
    fn simple_type_name_spec(
        &mut self,
        ds: &mut DeclSpec,
        end: usize,
        (ty, d, name): (QualType, DeclId, Symbol),
        loc: Loc,
    ) {
        let name_span = self.tok().span;
        while self.pos() < end {
            self.bump();
        }
        // An ambiguous name recovers as the type `d` classified
        // as ([basic.lookup.general]/1, clang's `getTypeName`).
        if ds.friend.is_some() {
            ds.friend_type_via = self.s.diagnose_friend_type_name(name, None, d, loc);
        } else {
            self.s.diagnose_ambiguous_name(name, None, loc);
        }
        self.s.mark_type_referenced(d);
        self.s.check_type_name_access(name, None, d, loc);
        let kind = self.s.ast.decls.get(d).kind();
        if kind == kiln_ast::decl::DeclKind::UnresolvedUsingTypename {
            self.s.note_unresolved_using_loc(d, loc);
        }
        let ty = if kiln_sema::lookup::is_tag_kind(kind) {
            self.s.elaborated_tag_type(d, TagKeyword::None)
        } else {
            ty
        };
        let ty = match self.parse_pack_index(loc) {
            Ok(Some((ellipsis, index, _))) => self.s.act_pack_indexing_type(ty, ellipsis, index),
            Ok(None) => ty,
            Err(()) => QualType::ERROR,
        };
        if self.s.records_written_refs()
            && let Some(id) = self.s.note_written_type_found(
                name_span,
                Some(ty),
                None,
                RefRole::Type,
                RefQualifier::NONE,
                Some((name, None)),
            )
        {
            self.last_tname = Some(id);
            ds.type_head = Some(kiln_sema::performer::TypeHead::written(id, name_span.lo));
        }
        self.set_named_base(ds, Some(ty), loc);
    }

    /// Whether token `i` is `<`.
    pub(crate) fn next_is_less(&self, i: usize) -> bool {
        self.tok_at(i).kind == TokKind::Punct(Punct::Less)
    }

    /// The base class template specialization whose injected-class-name
    /// the (qualified) name at token `start` finds
    /// ([`kiln_sema::Sema::inherited_injected_class`]).
    fn inherited_injected_at(&self, start: usize) -> Option<DeclId> {
        let (_, _, class, name, qual) = self.scan_name_qual_at(start)?;
        if !matches!(class, NameClass::TypeTemplate(_)) {
            return None;
        }
        self.s.inherited_injected_class(name, qual)
    }

    /// The name at `start..end` is a base's injected-class-name, or a
    /// qualified one that is ambiguous between two bases.
    fn base_injected_at(&self, start: usize, end: usize) -> bool {
        self.inherited_injected_at(start).is_some()
            || (end > start + 1 && self.ambiguous_injected_at(start).is_some())
    }

    /// [`Sema::ambiguous_injected_class_in`] for the qualified name at
    /// token `start` (`D::B` with `B` the injected-class-names of two
    /// specializations found through different bases).
    fn ambiguous_injected_at(&self, start: usize) -> Option<DeclId> {
        let (_, _, _, name, qual) = self.scan_name_qual_at(start)?;
        self.s.ambiguous_injected_class_in(name, Some(qual?))
    }

    /// The injected-class-name of the class template `d` ([temp.local]/1).
    fn injected_class_name_spec(&mut self, ds: &mut DeclSpec, d: DeclId, loc: Loc) {
        let name_span = self.bump().span;
        let ty = self.s.injected_class_type(d);
        if self.s.records_written_refs() {
            ds.type_head =
                self.note_type_name(name_span, RefQualifier::NONE, ty, None, RefRole::Type);
        }
        self.set_named_base(ds, ty, loc);
    }

    /// A qualified name that names no type where only a type can be
    /// ([`Parser::parse_type_name_spec`]): the parse proper reports it,
    /// and the decl-spec recovers to an invalid `int`.
    fn unknown_qualified_type_spec(&mut self, ds: &mut DeclSpec, loc: Loc) {
        match self.parse_nested_name_nns() {
            Ok(Some(q)) => {
                let _ = self.parse_qualified_type_rest(q, TagKeyword::None, None);
            }
            // The specifier named an incomplete class or a component
            // that names no scope (diagnosed): the rest of it and the
            // final name, with its template arguments, belong to the
            // invalid type (clang annotates the invalid `CXXScopeSpec`).
            Err(()) => {
                self.skip_nested_name_rest();
                if self.ident().is_some() {
                    self.bump();
                    if self.at(Punct::Less)
                        && let Some((close, false)) = self.skip_template_args(self.pos())
                    {
                        while self.pos() <= close {
                            self.bump();
                        }
                    }
                }
            }
            Ok(None) => {}
        }
        ds.invalid = true;
        ds.type_error = true;
        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::INT), loc);
    }

    /// An undeclared unqualified name ending before token `end`: "unknown
    /// type name" and an invalid `int` when a declarator follows
    /// ([`Parser::unknown_type_follows`]), else false.
    fn unknown_type_name_spec(
        &mut self,
        ds: &mut DeclSpec,
        end: usize,
        ctx: DeclaratorContext,
        name: Symbol,
        loc: Loc,
    ) -> bool {
        // C89 3.5.2 implicit `int` (`register r`, `static x = 4`): with no
        // type-specifier yet, a name followed by what may follow a
        // declarator-id is the declarator-id (clang's `ParseImplicitInt`,
        // `isValidAfterIdentifierInDeclarator`).
        if self.s.is_c()
            && !self.s.c_at_least(kiln_lex::CStd::C23)
            && !ds.has_type_specifier()
            && matches!(
                Self::punct_of(self.tok_at(end)),
                Some(
                    Punct::LSquare
                        | Punct::LParen
                        | Punct::RParen
                        | Punct::Semi
                        | Punct::Comma
                        | Punct::Equal
                        | Punct::LBrace
                        | Punct::Colon
                )
            )
        {
            return false;
        }
        if !self.unknown_type_follows(end, ctx) {
            return false;
        }
        // A reachable type that is not visible ([module.reach]):
        // the missing-import error, then the type is used.
        if let Some(NameClass::Type(ty, d)) = self.s.module_hidden_type(name, None, loc) {
            self.bump();
            self.s.mark_type_referenced(d);
            let kind = self.s.ast.decls.get(d).kind();
            let ty = if kiln_sema::lookup::is_tag_kind(kind) {
                self.s.elaborated_tag_type(d, TagKeyword::None)
            } else {
                ty
            };
            if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), loc) {
                ds.invalid = true;
                self.spec_error(&e, loc);
            }
            return true;
        }
        if let Some(ty) = self.s.c_tag_without_keyword(name, loc) {
            self.bump();
            if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), loc) {
                ds.invalid = true;
                self.spec_error(&e, loc);
            }
            return true;
        }
        let text = self.s.ast.symbols().as_str(name).to_owned();
        let d = self.s.diag(DiagId::sema_unknown_typename, loc).arg(text);
        self.emit(d);
        let name_span = self.bump().span;
        if self.s.records_written_refs() {
            // A type name lookup did not find (spec/ast.md §18.4).
            ds.type_head =
                self.note_type_name(name_span, RefQualifier::NONE, None, None, RefRole::Type);
        }
        ds.invalid = true;
        ds.type_error = true;
        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::INT), loc);
        true
    }

    /// True if token `end`, after an unknown name in a decl-specifier,
    /// shows the name was meant as a type (a declarator follows).
    ///
    /// A ptr-operator counts in every declaration context (clang's
    /// `ParseImplicitInt`: `*`, `&` and `&&` are not valid after a
    /// declarator-id): at block scope the statement disambiguation chose
    /// a declaration for `u5 &r;` already
    /// ([`Scan::is_simple_declaration`](crate::tentative)), and after
    /// another decl-specifier (`const u7 &c;`) only a declaration is
    /// possible (WP-318).
    fn unknown_type_follows(&self, end: usize, ctx: DeclaratorContext) -> bool {
        let next = self.tok_at(end);
        self.ident_of(next).is_some()
            // A type-specifier keyword: `restrict int f();` (`restrict` is
            // no keyword in C++; clang's `ParseImplicitInt` default case).
            || (matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member | DeclaratorContext::Block)
                && self.kw_of(next).is_some_and(is_type_specifier_kw))
            || (matches!(
                ctx,
                DeclaratorContext::File
                    | DeclaratorContext::Member
                    | DeclaratorContext::Block
                    | DeclaratorContext::Condition
                    | DeclaratorContext::ForInit
            ) && matches!(Self::punct_of(next), Some(Punct::Star | Punct::Amp | Punct::AmpAmp)))
            // A parameter: clang's `ParseImplicitInt` diagnoses any
            // undeclared name where a decl-specifier is required in C++
            // (`void a(u1);`, `int e(u4 *p);`); `(`, `::` and `<` are
            // reported elsewhere.
            || (ctx == DeclaratorContext::Prototype
                && !matches!(
                    Self::punct_of(next),
                    Some(Punct::LParen | Punct::ColonColon | Punct::Less)
                ))
            // A bit-field width ([class.bit]/1) or, at namespace scope,
            // what clang's `ParseImplicitInt` treats the same way: `y : 3;`
            // is "unknown type name 'y'", then an anonymous bit-field
            // (namespace scope: "expected unqualified-id" at the `:`).
            || (matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
                && Self::punct_of(next) == Some(Punct::Colon))
            // A type-id (`new Zork`, `static_cast<Zork *>`, `using X =
            // Zork;`, a trailing return type or a default template
            // argument): only a type can start one, so clang's
            // `ParseImplicitInt` (a type-specifier context) diagnoses any
            // undeclared name (WP-186).
            || ctx == DeclaratorContext::TypeName
    }

    /// `foo<args> x` with `foo` undeclared ([`Parser::undeclared_template_type`]):
    /// "no template named", the arguments parsed and dropped, and an
    /// invalid `int` specifier (clang's `ParseImplicitInt` with
    /// `IsTemplateName`).
    fn undeclared_template_spec(&mut self, ds: &mut DeclSpec, name: Symbol, loc: Loc) -> bool {
        let text = self.s.ast.symbols().as_str(name).to_owned();
        let d = self.s.diag(DiagId::sema_no_template_named, loc).arg(text);
        self.emit(d);
        self.bump();
        let _ = self.parse_template_arg_list();
        ds.invalid = true;
        ds.type_error = true;
        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::INT), loc);
        true
    }

    /// True if the undeclared unqualified name before token `end` starts
    /// a template-id meant as a type ([temp.names]/3.3: lookup finding
    /// nothing before `<` makes it a template-name): at namespace or
    /// class scope only a declaration can follow, elsewhere a declarator
    /// follows the argument list ([`Parser::unknown_type_follows`]).
    fn undeclared_template_type(&self, end: usize, ctx: DeclaratorContext) -> bool {
        if Self::punct_of(self.tok_at(end)) != Some(Punct::Less) {
            return false;
        }
        let Some((close, false)) = self.skip_template_args(end) else { return false };
        matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
            || self.unknown_type_follows(close + 1, ctx)
    }

    /// True if an unknown qualified name in a decl-specifier, ending
    /// before token `end`, was meant as a type: at block scope the
    /// statement disambiguation chose a declaration already, elsewhere a
    /// declarator follows ([`Parser::unknown_type_follows`]) or, at
    /// namespace or class scope, `<` (a class template:
    /// `std::codecvt_utf8<wchar_t> c;`, clang's `ParseImplicitInt` with
    /// `IsTemplateName`; at block scope `N::f<int> x;` is an expression).
    /// At namespace scope a `(` that starts a declarator counts too
    /// (`N::f(v);`, `N::f(*p)[2];`; clang's `ParseImplicitInt` runs
    /// `TryParseDeclarator` after the name), while `N::f(1);` and
    /// `N::f(int);` declare `N::f` with no type.
    fn qualified_unknown_type_follows(&self, end: usize, ctx: DeclaratorContext) -> bool {
        ctx == DeclaratorContext::Block
            || self.unknown_type_follows(end, ctx)
            || (matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
                && Self::punct_of(self.tok_at(end)) == Some(Punct::Less))
            || (matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member)
                && Self::punct_of(self.tok_at(end)) == Some(Punct::LParen)
                && self.declarator_may_start_at(end))
    }

    // -- class and enum specifiers ----------------------------------------------------

    /// The optional nested-name-specifier of a tag specifier: `N::C`, or
    /// `X<A>::C` (the out-of-line definition of a member class of a class
    /// template, [temp.mem.class]); the scope is entered as clang's
    /// `ParseClassSpecifier` does.
    fn parse_tag_qualifier(&mut self, ds: &mut DeclSpec) -> Option<kiln_sema::using::Qualifier> {
        let template_id_qual = || {
            self.ident().is_some()
                && self.peek_is(1, Punct::Less)
                && matches!(self.skip_template_args(self.pos() + 1),
                    Some((close, false)) if self.tok_at(close + 1).kind
                        == TokKind::Punct(Punct::ColonColon))
        };
        if !(self.at(Punct::ColonColon)
            || (self.ident().is_some() && self.peek_is(1, Punct::ColonColon))
            || template_id_qual()
            || self.decltype_scope_end(self.pos()).is_some())
        {
            return None;
        }
        let saved = self.s.set_entering_context(true);
        let q = self.parse_nested_name_nns();
        self.s.set_entering_context(saved);
        q.unwrap_or_else(|()| {
            ds.invalid = true;
            self.skip_nested_name_rest();
            None
        })
    }

    /// `class-key M<args>` with `M` a template template parameter
    /// ([dcl.type.elab]/1, a dependent specialization; libc++'s
    /// `friend struct _MapOrSetSpecifics<...>;` in `<__node_handle>`): the
    /// type as written, a friend type in `friend class-key M<args>;`.
    /// False (nothing consumed) when the next tokens are not that form.
    fn parse_ttp_elaborated(
        &mut self,
        ds: &mut DeclSpec,
        kw_loc: Loc,
        ctx: DeclaratorContext,
    ) -> bool {
        let Some(n) = self.ident() else { return false };
        if Self::punct_of(self.tok_at(self.pos() + 1)) != Some(Punct::Less) {
            return false;
        }
        let NameClass::TypeTemplate(t) = self.s.classify_name(n, None) else { return false };
        if self.s.ast.decls.get(t).kind() != kiln_ast::decl::DeclKind::TemplateTemplateParm {
            return false;
        }
        let via = ds.friend.is_some().then_some(&mut ds.friend_type_via);
        let (ty, head) = self.parse_template_type_name(ctx, via);
        ds.type_head = head;
        if ty.is_none() {
            ds.invalid = true;
        }
        if let Err(e) =
            ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), kw_loc)
        {
            ds.invalid = true;
            self.spec_error(&e, kw_loc);
        }
        true
    }

    /// GNU `static template ...;` / `inline template ...;` (GCC:
    /// instantiate without the vtable or the static data members, or as
    /// inline): clang 22 ignores the keyword with
    /// -Wstatic-inline-explicit-instantiation and so does kiln (spec/parse.md
    /// §4 "GNU extensions: `static template`"). At `k`, before `template`.
    fn parse_gnu_static_inline_template(&mut self, k: Kw) {
        let at = self.bump().span.lo;
        let d = self
            .s
            .diag(DiagId::parse_static_inline_explicit_inst_ignored, at)
            .arg(u8::from(k == Kw::Inline));
        self.emit(d);
        self.parse_template_declaration(DeclaratorContext::File);
    }

    /// `class-key nested-name-specifier template simple-template-id`
    /// ([dcl.type.elab]/1), at `template` after the qualifier `q`. A
    /// dependent qualifier names a dependent template specialization
    /// (`friend class T::template B<int>;`, resolved at instantiation as
    /// `typename T::template B<int>`); a class template found in a
    /// non-dependent one is the same as without `template`: `template` is
    /// consumed and false returned, so the class-key's template-id path
    /// goes on at the name. A name that is no template is clang's
    /// "'X' following the 'template' keyword does not refer to a
    /// template"; no argument list after the name is [temp.names]/6's.
    fn parse_tag_template_kw(
        &mut self,
        ds: &mut DeclSpec,
        q: kiln_sema::using::Qualifier,
        keyword: TagKeyword,
        kw_loc: Loc,
    ) -> bool {
        let next = self.tok_at(self.pos() + 1);
        let Some(n) = self.ident_of(next) else {
            self.bump();
            self.error_here(DiagId::parse_expected_unqualified_id);
            ds.invalid = true;
            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            return true;
        };
        let name_loc = next.span.lo;
        if !self.peek_is(2, Punct::Less) {
            self.bump();
            self.bump();
            self.s.diag_missing_template_arg_list(name_loc);
            ds.invalid = true;
            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            return true;
        }
        let kw_span = self.tok().span;
        if self.s.is_dependent_ctx(q.ctx) || self.s.is_unentered_dependent_class(q.ctx) {
            let class_head = ds.friend.is_none()
                && self.s.in_template_declaration()
                && matches!(
                    self.s.classify_name(n, Some(q.ctx)),
                    NameClass::TypeTemplate(t)
                        if self.s.ast.decls.get(t).kind()
                            == kiln_ast::decl::DeclKind::ClassTemplate
                )
                && self.skip_template_args(self.pos() + 2).is_some_and(|(close, _)| {
                    let after = self.tok_at(close + 1);
                    matches!(after.kind, TokKind::Punct(Punct::LBrace | Punct::Colon | Punct::Semi))
                        || (after.kind == TokKind::Punct(Punct::LSquare)
                            && self.tok_at(close + 2).kind == TokKind::Punct(Punct::LSquare))
                        || self
                            .ident_of(after)
                            .is_some_and(|id| self.s.ast.symbols().as_str(id) == "final")
                });
            if class_head {
                self.bump();
                self.tag_template_kw = Some(kw_span);
                return false;
            }
            let previous_type_name = self.last_tname;
            let via = ds.friend.is_some().then_some(&mut ds.friend_type_via);
            let (ty, head) = self.parse_qualified_type_rest(q, keyword, via);
            ds.type_head = head;
            self.s.note_tag_keyword_loc(name_loc, kw_loc);
            ds.dependent_tag_name = Some(name_loc);
            if ty.is_none() {
                ds.invalid = true;
            }
            if let Err(e) =
                ds.set_base(TypeSpecKind::Named, Some(ty.unwrap_or(QualType::ERROR)), kw_loc)
            {
                ds.invalid = true;
                self.spec_error(&e, kw_loc);
            }
            self.note_friend_type_specifier(ds, previous_type_name);
            return true;
        }
        let class = self.s.classify_name(n, Some(q.ctx));
        self.bump();
        if matches!(class, NameClass::TypeTemplate(t)
            if self.s.ast.decls.get(t).kind() == kiln_ast::decl::DeclKind::ClassTemplate)
        {
            self.tag_template_kw = Some(kw_span);
            return false;
        }
        self.bump();
        let text = self.s.ast.symbols().as_str(n).to_owned();
        let mut d =
            self.s.diag(DiagId::sema_template_kw_refers_to_non_template, name_loc).arg(text);
        if let NameClass::Type(_, decl) | NameClass::Value(decl) = class {
            let at = self.s.ast.decls.get(decl).loc();
            d = d.with_note(self.s.diag(DiagId::note_declared_non_template, at));
        }
        self.emit(d);
        let _ = self.parse_template_arg_list();
        ds.invalid = true;
        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
        true
    }

    /// class-specifier, enum-specifier or elaborated-type-specifier
    /// ([class.pre], [dcl.enum], [dcl.type.elab]).
    /// `class-key T::X` with a dependent qualifier ([dcl.type.elab],
    /// [temp.dep.type]/6): a dependent name type with the class-key as its
    /// keyword, resolved (and its tag kind checked) at instantiation, as
    /// clang's `ActOnDependentTag`; with `friend`, a friend type
    /// ([class.friend]/3, libstdc++ generator:684
    /// `friend struct _Erased_promise::_Subyield_state;`).
    fn dependent_tag_reference(
        &mut self,
        ds: &mut DeclSpec,
        nns: kiln_ast::NnsId,
        (name, name_loc): (Symbol, Loc),
        keyword: TagKeyword,
        kw_loc: Loc,
    ) {
        let ty = self.s.act_dependent_name_at(nns, name, None, keyword, name_loc);
        self.s.note_tag_keyword_loc(name_loc, kw_loc);
        ds.dependent_tag_name = Some(name_loc);
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), kw_loc) {
            ds.invalid = true;
            self.spec_error(&e, kw_loc);
        }
    }

    /// An optional enum-base `: type-specifier-seq` ([dcl.enum]/2); the
    /// fixed underlying type, or `None` if absent or not a type.
    fn parse_enum_base(&mut self) -> Option<QualType> {
        if !self.at(Punct::Colon) {
            return None;
        }
        self.bump();
        let base = self.parse_decl_specifiers(DeclaratorContext::TypeName);
        if !base.has_type_specifier() {
            self.error_here(DiagId::parse_expected_type);
            return None;
        }
        let ty = self.s.type_from_declspec(&base);
        // [dcl.enum]/2, [dcl.spec.auto.general]/5.
        let at = base.type_loc.unwrap_or(base.loc);
        let ty = self.s.type_specifier_placeholder_check(ty, at);
        // clang: at the type's location, a `_BitInt`'s keyword.
        let at = base.bit_int_width.map_or(at, |(_, kw)| kw);
        self.s.check_enum_fixed_type(Some(ty), at)
    }

    /// `parse_tag_qualifier`, and whether it failed (diagnosed it named
    /// nothing): the template headers it would have matched are
    /// discarded with it.
    fn parse_tag_qualifier_checked(
        &mut self,
        ds: &mut DeclSpec,
    ) -> (Option<kiln_sema::using::Qualifier>, bool) {
        let was_invalid = ds.invalid;
        let qual = self.parse_tag_qualifier(ds);
        let failed = !was_invalid && ds.invalid;
        if failed {
            self.s.discard_spec_headers();
        }
        (qual, failed)
    }

    /// `struct NT<int> {}` naming a non-template (or after a qualifier
    /// that named nothing): [temp.expl.spec]/1 specializes a template,
    /// so this is clang's `err_explicit_spec_non_template`, "explicit
    /// instantiation of" after `[extern] template` ([temp.explicit]/3),
    /// "undeclared template" when an unqualified `NT` names nothing
    /// ([temp.names]/3; [`Sema::correct_class_template_typo`] found no
    /// correction). The arguments are skipped and `NT` itself declared;
    /// an explicit instantiation recovers as a plain declaration of it,
    /// as clang does (`template struct w<M>;` is `struct w;`, WP-2547),
    /// so no second error follows.
    fn skip_non_template_args(
        &mut self,
        keyword: TagKeyword,
        (n, nloc): (Symbol, Loc),
        qualifier: Option<DeclId>,
        qual_failed: bool,
    ) {
        if !self.at(Punct::Less)
            || !qual_failed
                && matches!(self.s.classify_name(n, qualifier), NameClass::TypeTemplate(_))
        {
            return;
        }
        let Some((close, false)) = self.skip_template_args(self.pos()) else { return };
        let what = format!("{} '{}'", keyword.spelling(), self.s.ast.symbols().as_str(n));
        let inst = self.s.has_explicit_inst_head();
        let undeclared = !qual_failed
            && qualifier.is_none()
            && self.s.classify_name(n, None) == NameClass::Undeclared;
        let d = self
            .s
            .diag(DiagId::sema_explicit_spec_non_template, nloc)
            .arg(u8::from(inst))
            .arg(u8::from(undeclared))
            .arg(what);
        self.emit(d);
        if inst {
            self.s.act_explicit_inst_end();
        }
        while self.pos() <= close && self.tok().kind != TokKind::Eof {
            self.bump();
        }
    }

    /// `class F::H;` with `F` incomplete: clang's `ActOnTag` rejects
    /// the qualified standalone declaration before it enters the
    /// incomplete scope (diagnosed by the specifier parse).
    fn incomplete_standalone_tag_qualifier(
        &mut self,
        ds: &DeclSpec,
        keyword: TagKeyword,
        qual_loc: Loc,
    ) -> bool {
        if ds.friend.is_none()
            && ds.storage.is_none()
            && self.incomplete_scope_name(self.pos())
            && let Some((end, ..)) = self.scan_name_qual_at(self.pos())
            && Self::punct_of(self.tok_at(end)) == Some(Punct::Semi)
        {
            self.s.check_standalone_tag_qualifier(keyword, qual_loc)
        } else {
            false
        }
    }

    /// The class-key or `enum` (with its `class`/`struct`) at `k`: the tag
    /// keyword and the enum's `EnumData` scoped flags.
    fn parse_tag_key(&mut self, ds: &mut DeclSpec, k: Kw) -> (TagKeyword, u32, Loc) {
        let keyword = match k {
            Kw::Struct => TagKeyword::Struct,
            Kw::Class => TagKeyword::Class,
            Kw::Union => TagKeyword::Union,
            _ => TagKeyword::Enum,
        };
        let mut scoped = 0;
        let mut scoped_loc = Loc::INVALID;
        if keyword == TagKeyword::Enum {
            if let Some(l) = self.eat_kw(Kw::Class) {
                scoped = EnumData::SCOPED;
                scoped_loc = l;
                ds.scoped_key_end = Some(l.with_offset(5));
            } else if let Some(l) = self.eat_kw(Kw::Struct) {
                scoped = EnumData::SCOPED | EnumData::SCOPED_STRUCT;
                scoped_loc = l;
                ds.scoped_key_end = Some(l.with_offset(6));
            }
        }
        (keyword, scoped, scoped_loc)
    }

    /// [`Self::parse_tag_specifier`]'s enum-key checks once the tag's use
    /// is known: an elaborated-type-specifier uses `enum`, not
    /// `enum class` ([dcl.type.elab]/1, clang `ext_elaborated_enum_class`),
    /// and `friend enum E;` befriends nothing. Returns the scoped bits to
    /// declare with: 0 when recovering as a plain `enum` reference (not
    /// an opaque-enum-declaration).
    fn enum_key_use(
        &mut self,
        (keyword, kw_loc): (TagKeyword, Loc),
        (scoped, scoped_loc): (u32, Loc),
        fixed: Option<QualType>,
        use_: TagUse,
    ) -> u32 {
        let elaborated_scoped =
            scoped != 0 && fixed.is_none() && matches!(use_, TagUse::Reference | TagUse::Friend);
        if elaborated_scoped {
            let e = self
                .s
                .diag(DiagId::sema_elaborated_enum_class, scoped_loc)
                .arg(u8::from(scoped & EnumData::SCOPED_STRUCT != 0));
            self.emit(e);
        }
        if keyword == TagKeyword::Enum && use_ == TagUse::Friend {
            self.diag_friend_enum(kw_loc, scoped);
        }
        if elaborated_scoped { 0 } else { scoped }
    }

    /// [dcl.type.elab]/4 (clang `warn_friend_enum`): `friend enum E;`
    /// befriends nothing; the note offers to drop the enum-key.
    fn diag_friend_enum(&mut self, kw_loc: Loc, scoped: u32) {
        let key = match scoped {
            0 => "enum",
            s if s & EnumData::SCOPED_STRUCT != 0 => "enum struct",
            _ => "enum class",
        };
        let note = self.s.diag(DiagId::note_remove_enum_friend, kw_loc).arg(key);
        let w = self.s.diag(DiagId::sema_friend_enum, kw_loc).with_note(note);
        self.emit(w);
    }

    /// The attributes after a class-key or enum-key. After a class-key,
    /// `_Nullable` (clang nullability on classes) may appear among them
    /// any number of times (clang `ParseClassSpecifier`); the other
    /// nullability keywords are not parsed here.
    /// `inst_head`: the class-key is the one right after an explicit
    /// instantiation's `template`.
    fn parse_tag_key_attrs(&mut self, keyword: TagKeyword, inst_head: bool) -> Vec<AttrId> {
        let mut attrs = Vec::new();
        self.parse_tag_attributes(&mut attrs);
        // clang `ParseClassSpecifier` (`ProhibitCXX11Attributes` of an
        // explicit instantiation; WP-2541): each standard attribute
        // after the class-key is "an attribute list cannot appear here",
        // at its name, and dropped (`template struct [[deprecated]]
        // C<int>;`, `template struct alignas(8) C<int>;`).
        if inst_head && keyword != TagKeyword::Enum {
            attrs.retain(|&a| {
                let n = *self.s.ast.attrs.get(a);
                // An annotation is the explicit instantiation's own
                // ([dcl.attr.annotation]/3, P3394).
                if !matches!(n.syntax, AttrSyntax::Cxx11 | AttrSyntax::Keyword)
                    || n.kind == AttrKind::ANNOTATION
                {
                    return true;
                }
                self.prohibit_attrs_at(Some(n.loc));
                false
            });
        }
        while keyword != TagKeyword::Enum && self.at_kw(Kw::Nullable) {
            let loc = self.loc();
            self.bump();
            attrs.push(self.s.act_on_class_nullable(loc));
            self.parse_tag_attributes(&mut attrs);
        }
        attrs
    }

    /// The [`TagSite`] of `ds` in context `ctx`: a type-id's
    /// decl-specifier-seq is a type-specifier-seq unless its caller said
    /// otherwise (clang's `DSC_type_specifier` from `ParseTypeName`).
    fn tag_site(ds: &DeclSpec, ctx: DeclaratorContext) -> TagSite {
        if ds.tag_site == TagSite::Context && ctx == DeclaratorContext::TypeName {
            TagSite::TypeSpecifier
        } else {
            ds.tag_site
        }
    }

    /// The checks on the class or enumeration `d`, about to be defined,
    /// that clang's `ActOnTag` makes before the body ([dcl.type.general]/3,
    /// [dcl.fct]/17; spec/sema.md §4.4.1): a type-specifier-seq, an
    /// enumerator, a function parameter scope (a named tag or any
    /// enumeration). An error makes the tag invalid there, so the
    /// declarator says nothing more. Returns whether one was reported.
    fn check_tag_declared_in(
        &mut self,
        ds: &mut DeclSpec,
        d: DeclId,
        keyword: TagKeyword,
        named: bool,
        ctx: DeclaratorContext,
    ) -> bool {
        // C declares a tag anywhere a type specifier may appear: a cast,
        // `sizeof`, `_Generic` (C17 6.7.2.3p6; clang `ActOnTag` checks
        // `CPlusPlus`). One in a parameter list is Sema's `-Wvisibility`
        // (`c_warn_tag_in_param_list`, C17 6.2.1p4).
        if self.s.is_c() {
            // Every tag defined in `__builtin_offsetof`'s type-id.
            if let Some(at) = self.offsetof_at {
                self.s.c_type_defined_in_offsetof(d, at);
            }
            return false;
        }
        let type_spec = Self::tag_site(ds, ctx) == TagSite::TypeSpecifier;
        let mut invalid = false;
        if type_spec {
            self.s.diag_type_defined_in(d, TagDefinedIn::TypeSpecifier, false);
            invalid = true;
        }
        if !invalid && self.s.tag_in_enum(d) {
            self.s.diag_type_defined_in(d, TagDefinedIn::Enum, false);
            invalid = true;
        }
        if (named || keyword == TagKeyword::Enum) && !type_spec && self.s.in_prototype_scope() {
            self.s.diag_type_defined_in(d, TagDefinedIn::ParamType, true);
            invalid = true;
        }
        if invalid {
            ds.invalid = true;
            ds.tag_rejected = true;
        }
        invalid
    }

    /// The checks on the class or enumeration `d` just defined that
    /// clang's `GetDeclSpecTypeForDeclarator` makes on the declarator
    /// (spec/sema.md §4.4.1): a type-id of `sizeof`, `alignof`, a C-style
    /// cast or a parenthesized new type-id, an exception-declaration, a
    /// parameter type (an unnamed class), a condition ([stmt.pre]/5), an
    /// alias template's type-id. The declarator is invalid.
    fn check_tag_defined_in(&mut self, ds: &mut DeclSpec, d: DeclId, ctx: DeclaratorContext) {
        // C defines a tag in any type name or parameter type (C17
        // 6.7.2.3p6, 6.2.1p4).
        if self.s.is_c() {
            return;
        }
        let rule = match (Self::tag_site(ds, ctx), ctx) {
            (TagSite::TypeId, _) => TagDefinedIn::TypeSpecifier,
            (TagSite::AliasTemplate, _) => TagDefinedIn::AliasTemplate,
            (TagSite::Context, DeclaratorContext::Prototype) => TagDefinedIn::ParamType,
            (TagSite::Context, DeclaratorContext::Condition) => TagDefinedIn::Condition,
            _ => return,
        };
        self.s.diag_type_defined_in(d, rule, false);
        ds.invalid = true;
        ds.tag_rejected = true;
    }

    /// Parses the declarator `d` of a decl-specifier-seq `ds`, then makes
    /// the [dcl.fct]/17 result-type check on it
    /// ([`Parser::check_tag_defined_in_result`]).
    pub(crate) fn parse_declarator_in_group(&mut self, ds: &DeclSpec, d: &mut Declarator) {
        if d.attr_mark.0 == u32::MAX {
            d.attr_mark.0 = self.s.ast.clause_extents.attr_mark();
        }
        self.parse_declarator(d);
        d.after = self.loc();
        self.check_tag_defined_in_result(ds, d);
        d.attr_mark.1 = self.s.ast.clause_extents.attr_mark();
    }

    /// [dcl.fct]/17: "cannot be defined in the result type of a function",
    /// once per function declarator chunk of `d` when its
    /// decl-specifier-seq defines a valid tag (clang's
    /// `GetFullTypeForDeclarator`).
    fn check_tag_defined_in_result(&mut self, ds: &DeclSpec, d: &Declarator) {
        // C17 6.9.1: a function's result type may define a tag (clang
        // `GetFullTypeForDeclarator` checks `CPlusPlus`).
        if self.s.is_c() {
            return;
        }
        let Some(t) = ds.tag.filter(|_| ds.tag_defined) else { return };
        for c in &d.chunks {
            if matches!(c, Chunk::Function { .. }) {
                self.s.diag_type_defined_in(t, TagDefinedIn::ResultType, false);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "the class-head and enum-head forms in one place")]
    fn parse_tag_specifier(&mut self, ds: &mut DeclSpec, k: Kw, ctx: DeclaratorContext) {
        // A tag this specifier creates or declares gets a declaration-extent
        // row (spec/ast.md §19).
        let decls_before = self.s.ast.decls.len();
        let inst_head = self.s.has_explicit_inst_head()
            && self.pos() > 0
            && self.kw_of(self.tok_at(self.pos() - 1)) == Some(Kw::Template);
        let kw_loc = self.bump().span.lo;
        let (keyword, scoped, scoped_loc) = self.parse_tag_key(ds, k);
        let tag_amark = self.s.ast.clause_extents.attr_mark();
        // The tag's head attributes, qualifier and name are claimed by the
        // tag it declares (spec/ast.md §18.3).
        let qmark = self.s.records_written_refs().then(|| self.s.ast.written_ref_mark());
        // The head's attributes read under a scope and an extent of their
        // own (a requested alignment, spec/ast.md §18.14.11): the tag they
        // declare is not known yet.
        let reads = self.s.begin_tag_head_reads();
        let mut attrs = self.parse_tag_key_attrs(keyword, inst_head);
        let mut head_missed = self.s.end_tag_head_reads(reads, None);
        // clang `ParseClassSpecifier`: `struct __is_void` makes a
        // revertible trait keyword an identifier for the rest of the
        // translation unit (`TryKeywordIdentFallback`), so library headers
        // can name class templates after the traits (spec/parse.md §1).
        if keyword == TagKeyword::Struct
            && let TokKind::Identifier(s) = self.tok().kind
            && self.kw.is_revertible_trait(s)
        {
            self.revert_trait_keyword(s);
        }
        let qual_loc = self.tok().span.lo;
        let incomplete_standalone = self.incomplete_standalone_tag_qualifier(ds, keyword, qual_loc);
        let splice_qual = self.at_splice().then_some(qual_loc);
        let qual_pos = self.pos();
        let (qual, mut qual_failed) = self.parse_tag_qualifier_checked(ds);
        let ext_qual = if self.pos() == qual_pos { Loc::INVALID } else { qual_loc };
        let qualifier = qual.map(|q| q.ctx);
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let partial_args =
            if qual.is_some() { std::mem::take(&mut self.nns_partial_args) } else { Vec::new() };
        if keyword != TagKeyword::Enum
            && qualifier.is_none()
            && self.parse_ttp_elaborated(ds, kw_loc, ctx)
        {
            // Elaborated all the same (a friend of it is no C++98
            // extension).
            ds.keyword = keyword;
            return;
        }
        // [dcl.type.elab]/1: `class-key nested-name-specifier template
        // simple-template-id`.
        if let Some(q) = qual
            && keyword != TagKeyword::Enum
            && self.at_kw(Kw::Template)
            && self.parse_tag_template_kw(ds, q, keyword, kw_loc)
        {
            ds.keyword = keyword;
            return;
        }
        if qual_failed
            && keyword != TagKeyword::Enum
            && self.at_kw(Kw::Template)
            && self.ident_of(self.peek(1)).is_some()
        {
            self.bump();
            self.bump();
            if self.at(Punct::Less)
                && let Some((close, false)) = self.skip_template_args(self.pos())
            {
                while self.pos() <= close && self.tok().kind != TokKind::Eof {
                    self.bump();
                }
            }
            ds.invalid = true;
            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            return;
        }
        let name = self.ident().map(|n| (n, self.bump().span.lo));
        let name_span = self.tok_at(self.pos().saturating_sub(1)).span;
        let name_end = self.prev_end();
        if name.is_none() && qualifier.is_some() {
            self.error_here(DiagId::parse_expected_unqualified_id);
            ds.invalid = true;
        }
        // clang `ParseEnumSpecifier`: a `:` after the name in a type-name
        // is not an enum-base (`_Generic(a, enum E: 1)`).
        let base_allowed = !(self.s.is_c() && ctx == DeclaratorContext::TypeName);
        // An enum-base reads under the head's scope and extent: the
        // underlying type it names is the enumeration's layout.
        let base_lo = self.s.written_ref_len();
        let fixed = if keyword == TagKeyword::Enum && base_allowed {
            let reads = self.s.begin_tag_head_reads();
            let fixed = if name.is_some() {
                self.with_decl_order_exempt(Self::parse_enum_base)
            } else {
                self.parse_enum_base()
            };
            head_missed |= self.s.end_tag_head_reads(reads, None);
            fixed
        } else {
            None
        };
        let base_hi = self.s.written_ref_len();
        let is_class = keyword != TagKeyword::Enum;
        if is_class
            && !qual_failed
            && self.at(Punct::Less)
            && let Some((n, nloc)) = name
            && let NameClass::TypeTemplate(t) = match qualifier {
                None => self.class_template_name(n, nloc, true),
                Some(_) => self.s.classify_name(n, qualifier),
            }
            && self.s.ast.decls.get(t).kind() == kiln_ast::decl::DeclKind::ClassTemplate
        {
            if ds.friend.is_some() {
                ds.friend_type_via = self.s.friend_type_name_via(n, qualifier, t);
            }
            self.ext_tag_qual = ext_qual;
            self.tag_link = link;
            self.tag_partial_args = partial_args;
            self.tag_mark = qmark;
            self.tag_head_missed = head_missed;
            self.parse_class_template_id_tag(
                ds,
                keyword,
                t,
                qual,
                nloc,
                kw_loc,
                &attrs,
                tag_amark,
                decls_before as u32,
                ctx,
            );
            return;
        }
        // [temp.names]/3: an unqualified name ordinary lookup does not
        // find is a template name before `<`; clang typo-corrects it to a
        // class template and goes on with that (WP-2547).
        if is_class
            && !qual_failed
            && qualifier.is_none()
            && self.at(Punct::Less)
            && let Some((n, nloc)) = name
            && self.s.classify_name(n, None) == NameClass::Undeclared
            && let Some(t) = self.s.correct_class_template_typo(n, nloc)
        {
            self.ext_tag_qual = ext_qual;
            self.tag_link = link;
            self.tag_mark = qmark;
            self.tag_head_missed = head_missed;
            self.parse_class_template_id_tag(
                ds,
                keyword,
                t,
                None,
                nloc,
                kw_loc,
                &attrs,
                tag_amark,
                decls_before as u32,
                ctx,
            );
            return;
        }
        if is_class && let Some(name) = name {
            self.skip_non_template_args(keyword, name, qualifier, qual_failed);
        }
        let mut final_loc = None;
        if is_class && name.is_some() {
            let reads = self.s.begin_tag_head_reads();
            self.parse_class_head_attrs(ds.storage.is_some(), &mut attrs);
            head_missed |= self.s.end_tag_head_reads(reads, None);
            final_loc = self.parse_class_virt_specifiers();
        }
        let tag_amark_end = self.s.ast.clause_extents.attr_mark();
        let use_ = self.tag_use(ds, is_class, final_loc, ctx);
        let scoped = self.enum_key_use((keyword, kw_loc), (scoped, scoped_loc), fixed, use_);
        // [temp.explicit]/3: `template class x {};` defines no
        // specialization; clang's error at the `{` (or `:`), recovering as
        // the plain class definition (WP-3846).
        if is_class && use_ == TagUse::Definition && !Self::nested_tag_context(ctx) {
            self.s.act_explicit_inst_class_definition(self.loc());
        }
        self.tag_template_kw = None;
        // [expr.prim.id.qual]/3: the nested-name-specifier of a
        // class-head-name or enum-head-name is declarative and cannot
        // contain a splice-scope-specifier; the definition declares
        // nothing.
        if let Some(at) = splice_qual
            && use_ == TagUse::Definition
            && !qual_failed
        {
            self.s.error(DiagId::sema_splice_declarative_scope, at);
            self.s.discard_spec_headers();
            ds.invalid = true;
            qual_failed = true;
        }
        if name.is_none() && use_ != TagUse::Definition {
            if !ds.invalid {
                self.error_here(DiagId::parse_expected_unqualified_id);
            }
            ds.invalid = true;
            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            return;
        }
        // A reference or friend is not entering the qualifier's scope
        // (clang `ActOnTag`: `computeDeclContext(SS, false)`): a class
        // template pattern reached only because the qualifier was parsed
        // entering context (`class B<T>::M` in another template, where
        // `B<T>`'s arguments happen to be `B`'s own parameters) is an
        // unknown specialization whose tag is looked up, and its kind
        // checked, at instantiation ([temp.dep.type]/6; else an explicit
        // or partial specialization's member is silently missed, WP-1054).
        if let (Some(q), Some((n, nloc)), TagUse::Reference | TagUse::Friend) = (qual, name, use_)
            && (self.s.is_dependent_ctx(q.ctx) || self.s.is_unentered_dependent_class(q.ctx))
        {
            self.dependent_tag_reference(ds, q.nns, (n, nloc), keyword, kw_loc);
            if use_ == TagUse::Reference && self.s.records_written_refs() {
                ds.type_head = self.note_type_name(name_span, link, ds.named, None, RefRole::Type);
            } else if self.s.records_written_refs() {
                // `friend class T::X;`: found at instantiation, each
                // specialization's row on its pattern node (§18.9.4).
                let id =
                    self.s.note_written_decl_name(name_span, None, RefRole::Elaborated, link, true);
                ds.friend_written_ref = id;
                if let Some(id) = id {
                    ds.type_head = Some(kiln_sema::performer::TypeHead::written(id, name_span.lo));
                }
                if let (Some(id), Some(t)) = (id, ds.named) {
                    self.s.note_written_type_node(id, t, name_span.lo);
                }
            }
            return;
        }
        if qual_failed && use_ != TagUse::Definition {
            // The qualifier named nothing (diagnosed): no tag is declared
            // or found (clang's invalid `CXXScopeSpec` recovery).
            if use_ == TagUse::Declaration && !incomplete_standalone {
                self.s.check_standalone_tag_qualifier(keyword, qual_loc);
            }
            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            return;
        }
        // A definition after a failed qualifier is parsed as an unnamed
        // class, declaring nothing (clear `qual` and `ext_qual` too so a
        // rejected splice-scope-specifier leaves no dangling qualifier on the
        // unnamed recovery tag).
        let (name, qual, qualifier, ext_qual) = if qual_failed {
            (None, None, None, Loc::INVALID)
        } else {
            (name, qual, qualifier, ext_qual)
        };
        // A class inside another declaration (a parameter, a type-id, a
        // condition) takes none of the template heads that declaration
        // will consume, and neither do its members ([temp.pre]/1).
        let nested = Self::nested_tag_context(ctx);
        self.s.nested_tag = nested;
        // [temp.pre]/5: a class defined by a template-declaration (a class
        // template, a partial or explicit specialization, or a member of a
        // class template defined out of line) takes no declarator.
        let templated = !nested && keyword != TagKeyword::Enum && self.s.in_template_declaration();
        let explicit_inst = !nested && self.s.has_explicit_inst_head();
        let wmark = self.s.written_ref_mark().filter(|_| self.s.records_written_refs());
        let explicit_instantiation = self.s.has_explicit_inst_head() && use_ == TagUse::Declaration;
        let Some(d) = self.s.act_on_tag_qual(keyword, name, qual, use_, scoped, fixed, kw_loc)
        else {
            if use_ == TagUse::Definition {
                self.skip_redefined_tag_body(ds, keyword, kw_loc);
            } else {
                ds.invalid = true;
                let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            }
            return;
        };
        let instantiation =
            explicit_instantiation.then(|| self.s.take_explicit_inst_named()).flatten();
        if fixed.is_some() {
            // The enum-base's part for selection coverage (spec/ast.md
            // §18.19).
            self.s.note_enum_base_region(d, base_lo, base_hi);
        }
        if matches!(use_, TagUse::Definition | TagUse::Declaration) {
            self.s.note_enclosing_partial_args(d, &partial_args);
        }
        if let Some((_, at)) = name {
            self.s.begin_declarator_ref(at);
        }
        if let Some(m) = wmark
            && use_ == TagUse::Reference
            && name.is_some()
        {
            if d.index() <= m.decls {
                let ty = self.s.elaborated_tag_type(d, keyword);
                ds.type_head = self.note_type_name(name_span, link, Some(ty), None, RefRole::Type);
            } else if self.s.ast.prev(d).is_some() {
                // An elaborated type specifier can redeclare a tag first
                // introduced by a hidden friend, even in a parameter type.
                let first = self.s.ast.entity_key(d);
                if let Some(id) = self.s.note_written_decl_name(
                    name_span,
                    Some(first),
                    RefRole::Elaborated,
                    link,
                    false,
                ) {
                    self.s.ast.written_refs.set_declared(id, d);
                    ds.type_head = Some(kiln_sema::performer::TypeHead::written(id, name_span.lo));
                }
            }
        } else if let Some(m) = wmark
            && use_ != TagUse::Reference
            && name.is_some()
        {
            // One that declares names what it redeclares: `struct S;`,
            // `friend class F;` (`elaborated`) or a qualified
            // class-head-name (`struct C::In {}`, `redecl`); a first
            // declaration's own name is not recorded (spec/ast.md §18.4).
            let first = self.s.ast.entity_key(d);
            let existed = (first.index() <= m.decls).then_some(first);
            let has_qual = link != RefQualifier::NONE;
            let role = match use_ {
                TagUse::Definition if has_qual || existed.is_some() => Some(RefRole::Redecl),
                TagUse::Definition => None,
                _ if instantiation.is_some() => Some(RefRole::SpecTarget),
                _ if has_qual || existed.is_some() => Some(RefRole::Elaborated),
                _ => None,
            };
            if let Some(role) = role {
                let id = self.s.note_written_decl_name(name_span, existed, role, link, false);
                if let Some(id) = id {
                    ds.type_head = Some(kiln_sema::performer::TypeHead::written(id, name_span.lo));
                }
                if use_ == TagUse::Friend {
                    ds.friend_written_ref = id;
                } else if let Some(id) = id {
                    self.s.ast.written_refs.set_declared(id, instantiation.unwrap_or(d));
                }
            }
            if let Some(q) = qmark
                && use_ != TagUse::Friend
            {
                self.s.claim_written_names(Some(q), Some(d));
            }
        }
        self.s.end_declarator_ref();
        // A friend or redeclaring elaborated-type-specifier that made no
        // declaration of its own (`friend struct S;` naming an existing
        // class) leaves the existing declaration's row alone.
        let reused = d.index() as usize <= decls_before
            && use_ != TagUse::Definition
            && self.s.ast.decl_extents.get(d).is_some();
        // A redeclaration the AST merged into the declaration it redeclares
        // (`enum class E : int;` twice) is a written declaration of its own:
        // a new row of `d` (spec/ast.md §19.1; WP-2470).
        let redeclared = reused && use_ == TagUse::Declaration;
        // A reference or friend has a row only when it declared the tag
        // itself (`struct S *p;` with `S` undeclared, [basic.scope.pdecl]/7;
        // `friend class F;` with `F` undeclared): a new declaration at this
        // name. One naming a class declared elsewhere declares nothing, not
        // even a member its qualifier made by instantiation
        // (`struct O<int>::S *p;`, spec/ast.md §19.1; WP-2629).
        let declared_here = || {
            d.index() as usize > decls_before
                && name.is_some_and(|(_, l)| self.s.ast.decls.get(d).loc() == l)
        };
        let ext = self.ext_on()
            && match use_ {
                TagUse::Reference | TagUse::Friend => declared_here(),
                _ => !reused || redeclared,
            };
        if ext {
            if redeclared {
                self.ext_redecl(d);
            }
            let name = name.map_or(Span::INVALID, |(_, l)| Span::new(l, name_end));
            self.ext_tag_head(d, kw_loc, ext_qual, name);
        }
        self.s.act_on_tag_attrs(d, &attrs, use_, explicit_inst);
        if head_missed && matches!(use_, TagUse::Declaration | TagUse::Definition) {
            self.s.note_tag_head_read_miss(d);
        }
        if use_ != TagUse::Reference {
            self.s.ast.clause_extents.bind_attrs_range(
                tag_amark,
                tag_amark_end,
                kiln_ast::clause_extents::AttrTarget::Decl(d),
            );
        }
        if !matches!(use_, TagUse::Reference | TagUse::Friend) {
            self.s.claim_written_proto_params(decls_before as u32, Some(d));
        }
        if use_ == TagUse::Definition && self.s.tag_body_skipped(d) {
            self.skip_redefined_tag_body(ds, keyword, kw_loc);
            return;
        }
        let heads = (nested && use_ == TagUse::Definition).then(|| self.s.hide_open_heads());
        let rejected = use_ == TagUse::Definition
            && self.check_tag_declared_in(ds, d, keyword, name.is_some(), ctx);
        if rejected {
            self.rejected_tag_body(ds, d, keyword, qualifier, final_loc, ctx, kw_loc);
            if let Some(h) = heads {
                self.s.restore_template_decl_state(&h);
            }
            return;
        }
        if use_ == TagUse::Definition {
            self.parse_tag_body(d, keyword, qualifier, final_loc, ctx);
            if let Some(h) = heads {
                self.s.restore_template_decl_state(&h);
            }
            self.check_tag_defined_in(ds, d, ctx);
            ds.tag_defined = true;
        }
        ds.tag = Some(d);
        ds.tag_qual_nns = qual.map(|q| q.nns);
        ds.tag_declares = use_ != TagUse::Reference;
        ds.tag_extent = ext.then_some(d);
        ds.keyword = keyword;
        let mut ty = self.s.elaborated_tag_type(d, keyword);
        if let (TagUse::Friend, Some(q)) = (use_, qual) {
            // A friend keeps its qualifier as written (`friend struct
            // ::G;`, `friend struct Bq<sizeof(f(T()))>::Y;`): its type is
            // the friend's written form (spec/ast.md §23.2).
            ty = self.s.friend_elaborated_type(ty, q.nns, q.loc);
        }
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), kw_loc) {
            ds.invalid = true;
            self.spec_error(&e, kw_loc);
        }
        if use_ == TagUse::Definition {
            // `keyword` is a class-key or `enum` here, never `None`.
            let could_be_bitfield = keyword == TagKeyword::Enum && ctx == DeclaratorContext::Member;
            self.end_tag_definition(keyword.spelling(), templated, could_be_bitfield);
        }
    }

    /// Whether a class or enumeration defined in a decl-specifier-seq of
    /// context `ctx` is nested in another declaration (a parameter, a
    /// type-id, a condition): it takes none of the template heads that
    /// declaration will consume ([temp.pre]/1).
    fn nested_tag_context(ctx: DeclaratorContext) -> bool {
        matches!(
            ctx,
            DeclaratorContext::Prototype
                | DeclaratorContext::TypeName
                | DeclaratorContext::Condition
        )
    }

    /// The body of the class or enumeration `d` being defined.
    fn parse_tag_body(
        &mut self,
        d: DeclId,
        keyword: TagKeyword,
        qualifier: Option<DeclId>,
        final_loc: Option<Loc>,
        ctx: DeclaratorContext,
    ) {
        // `struct A::B { ... }`: names in the body are looked up in `A`
        // too ([basic.lookup.unqual]/2, [class.nest]/3).
        let entered = qualifier.map_or(0, |q| self.s.act_on_enter_declarator_scope(q));
        if keyword == TagKeyword::Enum {
            self.parse_enum_body(d);
        } else {
            self.parse_record_body(d, final_loc, ctx == DeclaratorContext::TypeName);
        }
        self.s.act_on_exit_declarator_scope(entered);
    }

    /// What may follow the `}` of a class or enumeration definition.
    /// [temp.pre]/5: a template-declaration (`templated`) that defines a
    /// class has no declarator, so only `;` may follow the body (clang's
    /// `ParseClassSpecifier` with a template head).
    fn end_tag_definition(&mut self, spelling: &str, templated: bool, could_be_bitfield: bool) {
        if templated && !self.at(Punct::Semi) {
            self.expected_semi_after_tag(spelling);
        } else {
            self.check_after_tag_definition(spelling, could_be_bitfield);
        }
    }

    /// The body of the class or enumeration `d` whose definition
    /// [`Parser::check_tag_declared_in`] rejected. clang's `ActOnTag`
    /// returns no declaration then: an enumeration's body is skipped (its
    /// enumerators are not declared), a class's is parsed for its own
    /// errors, and the decl-specifier-seq names no type (`TST_error`, no
    /// "expected ';' after" check).
    #[allow(clippy::too_many_arguments)]
    fn rejected_tag_body(
        &mut self,
        ds: &mut DeclSpec,
        d: DeclId,
        keyword: TagKeyword,
        qualifier: Option<DeclId>,
        final_loc: Option<Loc>,
        ctx: DeclaratorContext,
        kw_loc: Loc,
    ) {
        if keyword == TagKeyword::Enum {
            if self.eat(Punct::LBrace).is_some() {
                self.skip_until(&[Punct::RBrace], true, true);
            }
        } else {
            let entered = qualifier.map_or(0, |q| self.s.act_on_enter_declarator_scope(q));
            self.parse_record_body(d, final_loc, ctx == DeclaratorContext::TypeName);
            self.s.act_on_exit_declarator_scope(entered);
        }
        ds.invalid = true;
        ds.type_error = true;
        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::INT), kw_loc);
    }

    /// How the tag specifier just parsed (up to its name and any
    /// class-virt-specifiers) is used, from the next token. In a type-id
    /// (`ctx`, an alias-declaration's `using Y = struct X<int>;`) a `;`
    /// ends the enclosing declaration: the specifier only refers (clang's
    /// `DSC_type_specifier` gives `TUK_Reference`).
    fn tag_use(
        &mut self,
        ds: &DeclSpec,
        is_class: bool,
        final_loc: Option<Loc>,
        ctx: DeclaratorContext,
    ) -> TagUse {
        // A new-type-id, a trailing return type or a template argument
        // admits no class-specifier: `new struct S {}` allocates `S` with
        // an initializer (clang's `isDefiningTypeSpecifierContext`).
        let can_define = Self::tag_site(ds, ctx) != TagSite::NoDefinition;
        let use_ = if can_define
            && (self.at(Punct::LBrace)
                // C has no base clause: `_Generic(e, struct S: 1)` names
                // `S` (clang `ParseClassSpecifier` checks `CPlusPlus`).
                || (is_class && self.at(Punct::Colon) && !self.s.is_c())
                || final_loc.is_some())
        {
            TagUse::Definition
        } else if self.at(Punct::Semi) && ds.storage.is_none() && ctx != DeclaratorContext::TypeName
        {
            if ds.friend.is_some() { TagUse::Friend } else { TagUse::Declaration }
        } else if ds.friend.is_some()
            && ds.storage.is_none()
            && (self.at(Punct::Comma) || self.at(Punct::Ellipsis))
        {
            // An element of a friend-type-specifier-list
            // ([class.friend]/3, P2893): `friend struct A, struct B;`.
            TagUse::Friend
        } else {
            TagUse::Reference
        };
        if use_ == TagUse::Definition && ds.friend.is_some() {
            // [class.friend]/2; clang skips the body and treats the
            // specifier as a reference.
            self.error_here(DiagId::parse_friend_decl_defines_type);
            self.skip_until(&[Punct::Semi], false, false);
            return TagUse::Friend;
        }
        use_
    }

    /// `class-key X<args>` with `X` a class template: a partial or
    /// explicit specialization, an explicit instantiation, or a
    /// reference to a specialization ([class.pre]/1, [dcl.type.elab]/1,
    /// [temp.spec.partial], [temp.expl.spec], [temp.explicit]).
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "a class-head template-id's forms in one place"
    )]
    fn parse_class_template_id_tag(
        &mut self,
        ds: &mut DeclSpec,
        keyword: TagKeyword,
        tmpl: DeclId,
        qual: Option<kiln_sema::using::Qualifier>,
        name_loc: Loc,
        kw_loc: Loc,
        attrs: &[AttrId],
        tag_amark: u32,
        tag_proto_decls: u32,
        ctx: DeclaratorContext,
    ) {
        let qualifier = qual.map(|q| q.ctx);
        // The template arguments of a partial or explicit specialization's
        // class-head are not access checked ([temp.spec.partial.general]/10,
        // [temp.spec.general]/6); a reference's join the declaration's.
        let level = self.s.delayed_access_level();
        self.s.begin_delayed_access();
        let mut attrs = attrs.to_vec();
        let ext_qual = std::mem::replace(&mut self.ext_tag_qual, Loc::INVALID);
        let link = std::mem::replace(&mut self.tag_link, RefQualifier::NONE);
        let mut head_missed = std::mem::take(&mut self.tag_head_missed);
        let qmark = self.tag_mark.take();
        let partial_args = std::mem::take(&mut self.tag_partial_args);
        let tag_template_kw = self.tag_template_kw.take();
        let tid_name = self.s.ast.decls.get(tmpl).name();
        let tid_cap =
            self.s.capture_template_id_from_decl(tmpl, qualifier, tag_template_kw.map(|sp| sp.lo));
        let mut name_end = Loc::INVALID;
        let arg_lo = self.s.written_ref_len();
        let mut arg_hi = arg_lo;
        let parsed = self.parse_template_arg_list().map(|a| {
            arg_hi = self.s.written_ref_len();
            name_end = self.prev_end();
            let reads = self.s.begin_tag_head_reads();
            self.parse_class_head_attrs(ds.storage.is_some(), &mut attrs);
            head_missed |= self.s.end_tag_head_reads(reads, None);
            let final_loc = self.parse_class_virt_specifiers();
            (a, final_loc, self.tag_use(ds, true, final_loc, ctx))
        });
        let tag_amark_end = self.s.ast.clause_extents.attr_mark();
        let declares = parsed
            .as_ref()
            .is_some_and(|p| matches!(p.2, TagUse::Definition | TagUse::Declaration));
        self.s.end_delayed_access_to_enclosing(level, declares);
        let Some(((args, l_angle, r_angle), final_loc, use_)) = parsed else {
            ds.invalid = true;
            let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
            return;
        };
        let tid = self.record_template_id(
            tid_cap,
            Some(tid_name),
            self.token_span_at(name_loc),
            (l_angle, r_angle),
            if matches!(use_, TagUse::Definition | TagUse::Declaration | TagUse::Friend) {
                kiln_ast::written_refs::TemplateIdContext::Declarator
            } else {
                kiln_ast::written_refs::TemplateIdContext::Type
            },
            qual.is_some(),
            false,
        );
        // [temp.pre]/5, as in `parse_tag_specifier`: a partial or explicit
        // specialization's definition takes no declarator. One nested in
        // another declaration takes none of its template heads ([temp.pre]/1;
        // clang then requires `template<>`).
        let nested = Self::nested_tag_context(ctx);
        let templated = !nested && self.s.in_template_declaration();
        let explicit_inst = !nested && self.s.has_explicit_inst_head();
        let heads = (nested && use_ == TagUse::Definition).then(|| self.s.hide_open_heads());
        let explicit_instantiation = self.s.has_explicit_inst_head() && use_ == TagUse::Declaration;
        let collecting = self.s.push_attempt_collector();
        let r = self.s.act_on_class_template_id_tag(
            keyword,
            tmpl,
            &args,
            qual,
            tag_template_kw,
            use_,
            name_loc,
            (l_angle, r_angle),
            kw_loc,
            (arg_lo, arg_hi),
        );
        let tag_attempts =
            if collecting { self.s.pop_attempt_collector() } else { kiln_sema::AttemptBuf::new() };
        let instantiation =
            explicit_instantiation.then(|| self.s.take_explicit_inst_named()).flatten();
        let named = instantiation.or_else(|| r.as_ref().ok().and_then(|(d, _)| *d));
        if self.s.records_written_refs() {
            // The template name: an explicit or partial specialization's
            // or an explicit instantiation's target (`spec-target`), else
            // a template-id naming a specialization (spec/ast.md §18.4).
            let role = match use_ {
                TagUse::Definition | TagUse::Declaration => RefRole::SpecTarget,
                TagUse::Friend if r.is_ok() => RefRole::Elaborated,
                _ => RefRole::Template,
            };
            let lookup = Some((self.s.ast.decls.get(tmpl).name().as_ident(), qualifier));
            let lookup = lookup.and_then(|(n, q)| n.map(|n| (n, q)));
            let range = self.token_span_at(name_loc);
            // Like a base-specifier, an unqualified elaborated type uses
            // type-only lookup. Capture its routes before assigning the
            // template-id's written role (spec/ast.md §18.4).
            let lookup_role =
                if qualifier.is_none() && matches!(role, RefRole::Template | RefRole::Elaborated) {
                    RefRole::Type
                } else {
                    role
                };
            let id =
                self.s.note_written_type_found(range, None, Some(tmpl), lookup_role, link, lookup);
            if let Some(id) = id {
                if lookup_role != role {
                    self.s.ast.written_refs.set_role(id, role);
                }
                self.s.note_written_formed(id, r.as_ref().ok().map(|&(_, t)| t));
                self.s.link_template_id_entry(tid, id);
                ds.type_head = Some(kiln_sema::performer::TypeHead::written(id, range.lo));
                if !tag_attempts.is_empty() {
                    self.s.attach_selection_attempts(
                        kiln_sema::performer::Performer::written_type(id, range.lo),
                        tag_attempts,
                    );
                }
            } else if !tag_attempts.is_empty() {
                self.s.propagate_selection_attempts(tag_attempts);
            }
            if role == RefRole::Elaborated {
                ds.friend_written_ref = id;
            } else if role == RefRole::SpecTarget
                && let (Some(id), Some(owner)) = (id, named)
            {
                self.s.ast.written_refs.set_declared(id, owner);
            }
            if let (Some(q), Some(d), RefRole::SpecTarget) = (qmark, named, role) {
                self.s.claim_written_names(Some(q), Some(d));
            }
        } else if !tag_attempts.is_empty() {
            self.s.propagate_selection_attempts(tag_attempts);
        }
        // Each written occurrence has its own extent, including a
        // rejected instantiation that names an existing specialization.
        // A friend or type reference does not write an extent here.
        if matches!(use_, TagUse::Declaration | TagUse::Definition)
            && let Some(d) = named
        {
            self.s.note_enclosing_partial_args(d, &partial_args);
            self.ext_redecl(d);
            self.ext_tag_head(d, kw_loc, ext_qual, Span::new(name_loc, name_end));
            ds.tag_extent = self.ext_on().then_some(d);
            self.ext_attrs(d, &attrs);
            self.s.ast.clause_extents.bind_decl_template_args(d, l_angle);
        }
        let ty = if let Ok((rec, ty)) = r {
            // A partial or explicit specialization's own attributes
            // ([class.pre]/1); a reference's appertain to nothing.
            if use_ != TagUse::Reference
                && let Some(d) = rec
            {
                self.s.ast.clause_extents.bind_attrs_range(
                    tag_amark,
                    tag_amark_end,
                    kiln_ast::clause_extents::AttrTarget::Decl(d),
                );
                self.s.act_on_tag_attrs(d, &attrs, use_, explicit_inst);
                if head_missed && matches!(use_, TagUse::Declaration | TagUse::Definition) {
                    self.s.note_tag_head_read_miss(d);
                }
            }
            if !matches!(use_, TagUse::Reference | TagUse::Friend) {
                self.s.claim_written_proto_params(tag_proto_decls, named);
            }
            if use_ == TagUse::Definition {
                match rec {
                    Some(d) => {
                        // `template<class T> template<class U> struct
                        // Outer<T>::Inner<U*> {...}`: names in the body
                        // are looked up in `Outer<T>` too ([class.nest]/3).
                        let entered =
                            qualifier.map_or(0, |q| self.s.act_on_enter_declarator_scope(q));
                        // Named, so never anonymous.
                        self.parse_record_body(d, final_loc, false);
                        self.s.act_on_exit_declarator_scope(entered);
                    }
                    None => self.skip_class_body(),
                }
            }
            if use_ != TagUse::Reference
                && let Some(d) = rec
            {
                ds.tag = Some(d);
                ds.tag_declares = true;
            }
            ds.tag_qual_nns = qual.map(|q| q.nns);
            if let (TagUse::Friend, Some(q)) = (use_, qual) {
                // A friend keeps its qualifier as written (`friend struct
                // m::X<int>;`, `friend class m::X<T>;`): its type is the
                // friend's written form (spec/ast.md §23.2.1).
                self.s.friend_elaborated_type(ty, q.nns, q.loc)
            } else {
                ty
            }
        } else {
            if use_ == TagUse::Definition {
                self.skip_class_body();
            }
            ds.invalid = true;
            QualType::ERROR
        };
        if let Some(h) = heads {
            self.s.restore_template_decl_state(&h);
        }
        ds.keyword = keyword;
        if let Err(e) = ds.set_base(TypeSpecKind::Named, Some(ty), kw_loc) {
            ds.invalid = true;
            self.spec_error(&e, kw_loc);
        }
        if use_ == TagUse::Definition {
            let spelling = match keyword {
                TagKeyword::Struct => "struct",
                TagKeyword::Class => "class",
                _ => "union",
            };
            self.end_tag_definition(spelling, templated, false);
        }
    }

    /// A discarded tag definition. Its body is skipped and the declarators
    /// it heads get an error type (spec/sema.md §4.4).
    fn skip_redefined_tag_body(&mut self, ds: &mut DeclSpec, keyword: TagKeyword, kw_loc: Loc) {
        self.skip_class_body();
        ds.invalid = true;
        let _ = ds.set_base(TypeSpecKind::Named, Some(QualType::ERROR), kw_loc);
        let spelling = match keyword {
            TagKeyword::Struct => "struct",
            TagKeyword::Class => "class",
            TagKeyword::Union => "union",
            _ => "enum",
        };
        self.check_after_tag_definition(spelling, false);
    }

    /// Skips a class body that is not defined (`[: bases] { ... }`).
    fn skip_class_body(&mut self) {
        self.skip_until(&[Punct::LBrace, Punct::Semi], true, false);
        if self.at(Punct::LBrace) {
            self.bump();
            self.skip_until(&[Punct::RBrace], false, true);
        }
    }

    /// class-virt-specifier ([class.pre]/1): `final` after the class
    /// name, recognised only before `{` or `:` (clang's
    /// `isCXX11FinalKeyword` lookahead). Repeats are diagnosed and
    /// dropped. Returns the first `final`.
    fn parse_class_virt_specifiers(&mut self) -> Option<Loc> {
        let mut i = self.pos();
        while self.is_final_tok(self.tok_at(i)) {
            i += 1;
        }
        let j = self.after_cxx11_attrs_at(i)?;
        if i == self.pos()
            || !matches!(Self::punct_of(self.tok_at(j)), Some(Punct::LBrace | Punct::Colon))
        {
            return None;
        }
        let first = self.bump().span.lo;
        while self.pos() < i {
            let loc = self.loc();
            self.bump();
            let d = self.s.diag(DiagId::parse_duplicate_class_virt_specifier, loc).arg("final");
            self.emit(d);
        }
        if j > i {
            // `struct S final [[x]] { }`: no attribute appertains here
            // ([class.pre]/1); clang reports and drops them.
            let at = self.loc();
            self.prohibit_attrs_at(Some(at));
            let mut dropped = Vec::new();
            self.parse_attributes(&mut dropped);
        }
        Some(first)
    }

    /// `{ enumerator-list }` ([dcl.enum]).
    pub(crate) fn parse_enum_body(&mut self, e: DeclId) {
        let open = self.bump().span.lo;
        self.s.act_on_start_enum_definition(e);
        while !self.at(Punct::RBrace) && !self.at_eof() {
            self.reject_unused_pragmas_expected("identifier");
            let Some(name) = self.ident() else {
                // An enumerator cannot start with an attribute
                // ([dcl.enum]/1: they follow its name); like clang, resume
                // at the next enumerator.
                let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("identifier");
                self.emit(d);
                self.skip_until(&[Punct::Comma, Punct::RBrace], false, false);
                if self.eat(Punct::Comma).is_some() {
                    continue;
                }
                break;
            };
            let loc = self.loc();
            self.bump();
            let name_hi = self.prev_end();
            // The enumerator claims the names of its attributes and value
            // (spec/ast.md §18.3).
            let wmark = self.s.written_ref_mark();
            let en_amark = self.s.ast.clause_extents.attr_mark();
            let mut attrs = Vec::new();
            self.parse_attributes(&mut attrs);
            let en_amark_end = self.s.ast.clause_extents.attr_mark();
            let mut init = None;
            let mut reads = None;
            if self.eat(Punct::Equal).is_some() {
                self.reject_unused_pragmas_expected("expression");
                // A read scope and extent (spec/ast.md §18.14.11, WP-5078,
                // WP-5095): the enumerator's bit.
                reads = Some(self.s.begin_part_extent_reads(
                    kiln_sema::PartRead::Enumerator,
                    None,
                    true,
                ));
                init = self.parse_constant_expr();
                if init.is_none() {
                    self.skip_until(&[Punct::Comma, Punct::RBrace], false, false);
                }
            }
            let en = self.s.act_on_enumerator(name, loc, init, &attrs);
            let owner = (en != self.s.ast.tu).then_some(en);
            if let Some(reads) = reads {
                self.s.end_part_extent_reads(reads, kiln_sema::PartRead::Enumerator, owner);
            }
            if en != self.s.ast.tu {
                self.s.claim_written_names(wmark, Some(en));
                self.s.ast.clause_extents.bind_attrs_range(
                    en_amark,
                    en_amark_end,
                    kiln_ast::clause_extents::AttrTarget::Decl(en),
                );
            }
            // An enumerator-definition, before its `,` (spec/ast.md §19.3).
            if self.ext_on() {
                self.ext_name_span(en, Loc::INVALID, Span::new(loc, name_hi));
                self.ext_finish_inner(Some(en), loc);
            }
            self.reject_unused_pragmas_expected(
                "'= constant-expression' or end of enumerator definition",
            );
            if self.eat_enumerator_comma().is_none() {
                if !self.at(Punct::RBrace) {
                    let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("',' or '}'");
                    self.emit(d);
                    self.skip_until(&[Punct::RBrace], false, false);
                }
                break;
            }
        }
        self.reject_unused_pragmas_expected("identifier");
        self.expect_closing(Punct::RBrace, Punct::LBrace, open);
        self.ext_body(Some(e), open);
        // clang `ParseEnumBody`: GNU attributes after the `}` appertain to
        // the enumeration, ahead of its underlying type (`packed`).
        if self.at_kw(Kw::Attribute) {
            let amark = self.s.ast.clause_extents.attr_mark();
            let mut attrs = Vec::new();
            let reads = self.s.begin_tag_head_reads();
            self.parse_gnu_attr_seq(&mut attrs);
            self.s.end_tag_head_reads(reads, Some(e));
            self.s
                .ast
                .clause_extents
                .bind_attrs_from(amark, kiln_ast::clause_extents::AttrTarget::Decl(e));
            self.s.act_on_record_trailing_attrs(e, &attrs);
        }
        self.s.act_on_finish_enum_definition(e);
    }

    // -- declarators ------------------------------------------------------------------

    /// declarator / abstract-declarator ([dcl.decl]). Chunks are recorded
    /// innermost first: pointer operators after the declarator they apply
    /// to, suffixes as written.
    pub(crate) fn parse_declarator(&mut self, d: &mut Declarator) {
        // A declarator's array bounds, parameters, noexcept-specifier and
        // trailing return type are a type's (spec/ast.md §18.12.8).
        self.in_mangled_type(|p| p.parse_declarator_in(d));
    }

    fn parse_declarator_in(&mut self, d: &mut Declarator) {
        if !self.stack_ok() {
            return;
        }
        let loc = self.loc();
        match Self::punct_of(self.tok()) {
            Some(Punct::Star) => {
                self.bump();
                let amark = self.s.ast.clause_extents.attr_mark();
                let (quals, nulls) = self.parse_ptr_quals();
                self.s.ast.clause_extents.bind_attrs_from(
                    amark,
                    kiln_ast::clause_extents::AttrTarget::DeclaratorPart { decl: None, at: loc },
                );
                let space = self.take_chunk_space();
                self.mark_chunk_fn_type_attrs();
                d.attrs.append(&mut self.chunk_decl_attrs);
                self.parse_declarator(d);
                d.push_chunk(Chunk::Pointer { quals, loc, space }, nulls);
            }
            Some(Punct::Amp) => {
                self.bump();
                let amark = self.s.ast.clause_extents.attr_mark();
                let nulls = self.parse_ref_quals();
                self.s.ast.clause_extents.bind_attrs_from(
                    amark,
                    kiln_ast::clause_extents::AttrTarget::DeclaratorPart { decl: None, at: loc },
                );
                self.mark_chunk_fn_type_attrs();
                d.attrs.append(&mut self.chunk_decl_attrs);
                self.parse_declarator(d);
                d.push_chunk(Chunk::LRef { loc }, nulls);
            }
            Some(Punct::AmpAmp) => {
                self.bump();
                let amark = self.s.ast.clause_extents.attr_mark();
                let nulls = self.parse_ref_quals();
                self.s.ast.clause_extents.bind_attrs_from(
                    amark,
                    kiln_ast::clause_extents::AttrTarget::DeclaratorPart { decl: None, at: loc },
                );
                self.mark_chunk_fn_type_attrs();
                d.attrs.append(&mut self.chunk_decl_attrs);
                self.parse_declarator(d);
                d.push_chunk(Chunk::RRef { loc }, nulls);
            }
            _ => {
                if let Some(star) = self.at_member_pointer() {
                    self.parse_member_pointer(d, star, Self::parse_declarator);
                    return;
                }
                self.reject_declarative_splice_scope(d);
                self.parse_direct_declarator(d);
            }
        }
    }

    /// True at `N::*` (a ptr-operator naming a member pointer): the index
    /// of the `*`. The components may be template-ids (`X<T>::*`).
    pub(crate) fn at_member_pointer(&self) -> Option<usize> {
        self.member_pointer_at(self.pos())
    }

    /// [`Parser::at_member_pointer`] at token `i`.
    pub(crate) fn member_pointer_at(&self, mut i: usize) -> Option<usize> {
        let mut any = false;
        if let Some(cc) = self.decltype_scope_end(i) {
            // `decltype(e)::*` (WP-119).
            i = cc + 1;
            any = true;
        } else if self.tok_at(i).kind == TokKind::Punct(Punct::ColonColon) {
            any = self.is_decltype_scope_at(i);
            i += 1;
        }
        loop {
            let k = usize::from(any && self.kw_of(self.tok_at(i)) == Some(Kw::Template));
            if self.ident_of(self.tok_at(i + k)).is_none() {
                break;
            }
            let next = match Self::punct_of(self.tok_at(i + k + 1)) {
                Some(Punct::ColonColon) => i + k + 1,
                Some(Punct::Less) => match self.skip_template_args(i + k + 1) {
                    Some((close, false)) => close + 1,
                    _ => return None,
                },
                _ => break,
            };
            if self.tok_at(next).kind != TokKind::Punct(Punct::ColonColon) {
                break;
            }
            i = next + 1;
            any = true;
        }
        (any && self.tok_at(i).kind == TokKind::Punct(Punct::Star)).then_some(i)
    }

    /// `nested-name-specifier * cv` ([dcl.mptr]) with the `*` at token
    /// `star`, then the rest of the declarator by `rest` (clang's
    /// `ParseDeclaratorInternal`). Sema checks that the qualifier names
    /// a class; after an error in the qualifier the chunk has no
    /// qualifier and the declarator is invalid.
    pub(crate) fn parse_member_pointer(
        &mut self,
        d: &mut Declarator,
        star: usize,
        rest: fn(&mut Self, &mut Declarator),
    ) {
        let loc = self.loc();
        let written_start = self.s.ast.written_refs.len();
        let saved = self.s.set_entering_context(false);
        let qual = self.parse_nested_name_nns();
        self.s.set_entering_context(saved);
        let written_end = self.s.ast.written_refs.len();
        let class_loc = self.nns_last_loc;
        let class_ref = match self.nns_link.link() {
            QualLink::Entry(w) => Some(w),
            _ => None,
        };
        let qual = match qual {
            Ok(Some(q)) if self.pos() == star => Some(q),
            _ => {
                d.invalid = true;
                while self.pos() < star && !self.at_eof() {
                    self.bump();
                }
                None
            }
        };
        let star_loc = self.tok_at(star).span.lo;
        if self.pos() == star {
            self.bump();
        }
        let amark = self.s.ast.clause_extents.attr_mark();
        let (quals, nulls) = self.parse_ptr_quals();
        self.s.ast.clause_extents.bind_attrs_from(
            amark,
            kiln_ast::clause_extents::AttrTarget::DeclaratorPart { decl: None, at: star_loc },
        );
        self.mark_chunk_fn_type_attrs();
        d.attrs.append(&mut self.chunk_decl_attrs);
        rest(self, d);
        d.push_chunk(
            Chunk::MemberPointer { qual, class_loc, class_ref, quals, loc, star: star_loc },
            nulls,
        );
        if written_start < written_end {
            if matches!(d.chunks.first(), Some(Chunk::Function { trailing: None, .. })) {
                d.returned_type_refs.push(written_start..written_end);
            } else if !matches!(d.chunks.first(), Some(Chunk::Function { .. }))
                && self.s.ast.written_refs.subst_keys_on()
            {
                d.declarator_type_refs.push(written_start..written_end);
            }
        }
    }

    /// Attributes appertaining to a type, after a ptr-operator or an
    /// array declarator ([dcl.ptr]/1, [dcl.array]/1): kiln attaches no
    /// type attribute there, and reports an `alignas` among them (not a
    /// type attribute, clang `err_attribute_not_type_attr`). A GNU
    /// declaration attribute (`__attribute__((may_alias))`) is kept in
    /// [`Parser::chunk_decl_attrs`] for the declarator.
    fn skip_type_position_attrs(&mut self) {
        let mut attrs = Vec::new();
        self.parse_attributes(&mut attrs);
        self.s.act_on_type_position_attrs(&mut attrs, true);
        attrs.retain(|&a| {
            let n = self.s.ast.attrs.get(a);
            n.syntax == AttrSyntax::Gnu && !n.kind.is_vector_type()
                || n.kind == AttrKind::ADDRESS_SPACE
        });
        self.chunk_decl_attrs.extend(attrs);
    }

    /// The address-space attributes after a `*` (left in
    /// [`Parser::chunk_decl_attrs`] by [`Parser::parse_ptr_quals`]),
    /// removed from there: they qualify that pointer (clang
    /// `processTypeAttrs` on the pointer chunk; WP-1803).
    pub(crate) fn take_chunk_space(&mut self) -> Option<AttrId> {
        let ast = &self.s.ast;
        let is_space = |a: &AttrId| ast.attrs.get(*a).kind == AttrKind::ADDRESS_SPACE;
        let spaces: Vec<AttrId> = self.chunk_decl_attrs.iter().copied().filter(is_space).collect();
        if spaces.is_empty() {
            return None;
        }
        self.chunk_decl_attrs.retain(|a| !spaces.contains(a));
        self.s.fold_space_attrs(&spaces)
    }

    /// The attributes after a grouping `(` of a declarator
    /// (`void (__attribute__((noreturn)) *fp)(int)`; clang
    /// `ParseParenDeclarator`): like those after a ptr-operator
    /// ([`Parser::skip_type_position_attrs`]), a GNU declaration
    /// attribute is kept for the declarator, so GNU `noreturn` makes the
    /// declared function type `noreturn` (spec/types.md §5.4, WP-708).
    ///
    /// clang eats only GNU attributes there: a `[[...]]` is "an attribute
    /// list cannot appear here" (`ParseDirectDeclarator`). An address
    /// space is returned (folded, [`Sema::fold_space_attrs`]): it
    /// qualifies the type at the parentheses (WP-1812).
    ///
    /// [`Sema::fold_space_attrs`]: kiln_sema::Sema::fold_space_attrs
    fn grouping_paren_attrs(&mut self, d: &mut Declarator) -> Option<AttrId> {
        if self.at(Punct::LSquare) && self.peek_is(1, Punct::LSquare) {
            self.discard_prohibited_cxx11_attrs();
        }
        let saved = std::mem::take(&mut self.chunk_decl_attrs);
        self.skip_type_position_attrs();
        let space = self.take_chunk_space();
        self.mark_chunk_fn_type_attrs();
        d.attrs.append(&mut self.chunk_decl_attrs);
        self.chunk_decl_attrs = saved;
        space
    }

    /// Marks the function type attributes among
    /// [`Parser::chunk_decl_attrs`] [`AttrNode::IN_CHUNK`]: clang applies
    /// them at their chunk, after the function type they reach was built
    /// and its parameter ABIs checked (WP-1827).
    ///
    /// [`AttrNode::IN_CHUNK`]: kiln_ast::attr::AttrNode::IN_CHUNK
    fn mark_chunk_fn_type_attrs(&mut self) {
        for &a in &self.chunk_decl_attrs {
            let n = *self.s.ast.attrs.get(a);
            if n.kind.is_fn_type_attr() {
                self.s.ast.attrs.set_flags(a, n.flags | kiln_ast::attr::AttrNode::IN_CHUNK);
            }
        }
    }

    /// The lookahead offset past GNU `__attribute__((...))` specifiers
    /// starting at offset `n`: clang's `ParseParenDeclarator` eats them
    /// before deciding between a grouping paren and a parameter list,
    /// so `void g(void (__attribute__((noreturn)) *p)(int))` groups.
    fn past_gnu_attrs(&self, n: usize) -> usize {
        let base = self.pos();
        let mut i = base + n;
        while self.kw_of(self.tok_at(i)) == Some(Kw::Attribute) {
            let Some(j) = self.skip_balanced(i + 1) else { break };
            i = j;
        }
        i - base
    }

    /// The cv-qualifiers, nullability qualifiers and attributes after a
    /// `*` ([dcl.ptr]/1; clang's `ParseTypeQualifierListOpt`).
    pub(crate) fn parse_ptr_quals(&mut self) -> (Quals, Vec<NullSpec>) {
        self.chunk_decl_attrs.clear();
        let mut q = Quals::NONE;
        let mut nulls = Vec::new();
        loop {
            let (add, sp) = match self.kw() {
                Some(Kw::Const) => (Quals::CONST, "const"),
                Some(Kw::Volatile) => (Quals::VOLATILE, "volatile"),
                Some(Kw::Restrict) => (Quals::RESTRICT, "restrict"),
                Some(k) if nullability_kw(k).is_some() => {
                    let loc = self.loc();
                    self.bump();
                    if let Some(kind) = nullability_kw(k) {
                        nulls.push(NullSpec { kind, loc });
                    }
                    continue;
                }
                _ if self.at_attr() => {
                    self.skip_type_position_attrs();
                    continue;
                }
                _ => return (q, nulls),
            };
            let loc = self.loc();
            self.bump();
            if q.contains(add) {
                let d = self.s.diag(DiagId::parse_duplicate_decl_spec, loc).arg(sp);
                self.emit(d);
            }
            q |= add;
        }
    }

    /// C99's `static` and type-qualifier-list in an array declarator's
    /// brackets, and the `[*]` of a variable length array of unspecified
    /// size (clang `ParseBracketDeclarator`, with the checks of
    /// `GetFullTypeForDeclarator`, all at the `[`; C17 6.7.6.2p1, p4):
    /// - `static` needs a bound ("may not be used without an array
    ///   size", at the `static`, which is dropped);
    /// - outside a parameter declaration they are "... outside of
    ///   function prototype" (in C++ that invalidates the declarator; C
    ///   drops them, as clang);
    /// - inside one but not on the outermost array derivation (an array,
    ///   pointer or reference chunk is closer to the name) they are
    ///   "... non-outermost array type derivation" and dropped;
    /// - on the outermost one they are an error in C++ ("... is a C99
    ///   feature"); in C they are recorded on the declarator
    ///   (`Declarator::array_param_quals`), for the adjusted pointer;
    /// - `[*]` outside a prototype is "star modifier used outside of
    ///   function prototype" and makes an array of unknown bound; inside
    ///   one it is recorded (`Declarator::array_stars`).
    ///
    /// A nullability qualifier there is a clang extension: it applies to
    /// the array, which only the parameter's outermost one may carry (it
    /// moves to the decayed pointer; spec/sema.md §4.1.1).
    fn parse_bracket_quals(&mut self, d: &mut Declarator, open: Loc) {
        let mut static_at = self.at_kw(Kw::Static).then(|| self.bump().span.lo);
        let (quals, nulls) = self.parse_ptr_quals();
        if static_at.is_none() && !quals.is_empty() && self.at_kw(Kw::Static) {
            static_at = Some(self.bump().span.lo);
        }
        let i = d.chunks.len();
        d.nullability.extend(nulls.into_iter().map(|n| (i, n)));
        let proto = d.ctx == DeclaratorContext::Prototype;
        // clang `hasOuterPointerLikeChunk`: chunk 0 is the outermost
        // derivation; a function chunk outside is invalid anyway.
        let outer = d.chunks.iter().any(|c| !matches!(c, Chunk::Function { .. }));
        let star = self.at(Punct::Star) && Self::punct_of(self.peek(1)) == Some(Punct::RSquare);
        if star {
            let at = self.bump().span.lo;
            if let Some(l) = static_at.take() {
                self.emit(self.s.diag(DiagId::parse_unspecified_vla_size_with_static, l));
            }
            if proto {
                d.array_stars.push((i, at));
            } else {
                self.emit(self.s.diag(DiagId::parse_array_star_outside_prototype, open));
            }
        } else if self.at(Punct::RSquare)
            && let Some(l) = static_at.take()
        {
            self.emit(self.s.diag(DiagId::parse_unspecified_size_with_static, l));
        }
        if static_at.is_none() && quals.is_empty() {
            return;
        }
        let c = self.s.is_c();
        let id = match (proto, outer, static_at.is_some()) {
            (false, _, true) => DiagId::parse_array_static_outside_prototype,
            (false, _, false) => DiagId::parse_array_qual_outside_prototype,
            (true, true, true) => DiagId::parse_array_static_not_outermost,
            (true, true, false) => DiagId::parse_array_qual_not_outermost,
            (true, false, _) if c => {
                d.array_param_quals = quals;
                d.array_param_static = static_at.map(|_| open);
                return;
            }
            (true, false, _) => DiagId::parse_c99_array_usage_cxx,
        };
        let mut diag = self.s.diag(id, open);
        if id == DiagId::parse_c99_array_usage_cxx {
            diag = diag.arg(u8::from(static_at.is_some()));
        } else if !proto && !c {
            d.invalid = true;
        }
        self.emit(diag);
    }

    /// The attributes, nullability qualifiers and GNU `__restrict`s after
    /// a `&` or `&&` ([dcl.ref]/1; a nullability qualifier there is
    /// diagnosed by sema). `__restrict` / `__restrict__` on a reference is
    /// a GNU extension clang accepts silently (`ParseTypeQualifierListOpt`
    /// then `DeclaratorChunk::getReference`); kiln drops it, as it is only
    /// an aliasing hint (spec/parse.md "GNU `__restrict` on references").
    /// The GNU attributes are left in [`Parser::chunk_decl_attrs`].
    pub(crate) fn parse_ref_quals(&mut self) -> Vec<NullSpec> {
        self.chunk_decl_attrs.clear();
        let mut nulls = Vec::new();
        loop {
            if self.at_kw(Kw::Restrict) {
                self.bump();
            } else if let Some(kind) = self.kw().and_then(nullability_kw) {
                let loc = self.loc();
                self.bump();
                nulls.push(NullSpec { kind, loc });
            } else if self.at_attr() {
                // [dcl.ref]/1: these appertain to the reference type, and
                // non-type C++11/keyword attributes (such as `alignas`) or
                // annotations ([dcl.attr.annotation]/1) cannot apply to types.
                let mut attrs = Vec::new();
                self.parse_attributes(&mut attrs);
                self.s.act_on_type_position_attrs(&mut attrs, true);
                // A GNU declaration or function type attribute is kept
                // for the declarator, as after a `*`
                // ([`Parser::skip_type_position_attrs`]; clang
                // `ProcessDeclAttributes` walks the chunks; WP-1827).
                attrs.retain(|&a| {
                    let n = self.s.ast.attrs.get(a);
                    n.syntax == AttrSyntax::Gnu
                        && !n.kind.is_vector_type()
                        && n.kind != AttrKind::ADDRESS_SPACE
                });
                self.chunk_decl_attrs.extend(attrs);
            } else {
                return nulls;
            }
        }
    }

    /// The `...` before a declarator-id ([`Self::parse_direct_declarator`]):
    /// whether it was before a ptr-operator, whose declarator it parsed.
    fn parse_leading_declarator_ellipsis(&mut self, d: &mut Declarator, in_catch: bool) -> bool {
        // `... declarator-id` / an abstract pack declarator
        // ([dcl.decl.general]/4, [dcl.fct]/14).
        if d.ctx == DeclaratorContext::Prototype && self.at(Punct::Ellipsis) {
            let named = self.ident_of(self.peek(1)).is_some()
                || matches!(Self::punct_of(self.peek(1)), Some(Punct::LSquare | Punct::LParen));
            if named || self.pack_hint {
                d.ellipsis = Some(self.bump().span.lo);
            }
        } else if in_catch && self.at(Punct::Ellipsis) {
            d.ellipsis = Some(self.bump().span.lo);
        } else if matches!(
            d.ctx,
            DeclaratorContext::File
                | DeclaratorContext::Member
                | DeclaratorContext::Block
                | DeclaratorContext::Condition
                | DeclaratorContext::ForInit
        ) && self.at(Punct::Ellipsis)
        {
            // [temp.variadic]/5: only a parameter declares a pack, but a
            // `...` before any declarator-id is taken (clang
            // `ParseDirectDeclarator`) and Sema drops it with "only
            // function and template parameters can be parameter packs".
            // Before a ptr-operator it is misplaced too (`int... *p`).
            let ellipsis = self.bump().span.lo;
            if matches!(Self::punct_of(self.tok()), Some(Punct::Star | Punct::Amp | Punct::AmpAmp))
                || self.at_member_pointer().is_some()
            {
                self.parse_declarator(d);
                self.misplaced_declarator_ellipsis(d, ellipsis);
                d.ellipsis.get_or_insert(ellipsis);
                return true;
            }
            d.ellipsis = Some(ellipsis);
        }
        false
    }

    /// [dcl.meaning]/1, [expr.prim.id.qual]/3: a splice-scope-specifier
    /// never begins a declarative nested-name-specifier. The declaration
    /// is dropped; the name after the qualifier is parsed for recovery.
    pub(crate) fn reject_declarative_splice_scope(&mut self, d: &mut Declarator) {
        if d.ctx != DeclaratorContext::TypeName
            && self.at_splice()
            && let Some(cc) = self.decltype_scope_end(self.pos())
        {
            self.s.error(DiagId::sema_splice_declarative_scope, self.loc());
            d.invalid = true;
            d.dropped = true;
            self.s.discard_spec_headers();
            while self.pos() <= cc {
                self.bump();
            }
            self.skip_nested_name_rest();
        }
    }

    /// noptr-declarator ([dcl.decl]): the declarator-id or `( declarator )`
    /// and the array and function suffixes.
    #[allow(clippy::too_many_lines, reason = "one arm per declarator-id form")]
    fn parse_direct_declarator(&mut self, d: &mut Declarator) {
        let abstract_ok =
            matches!(d.ctx, DeclaratorContext::Prototype | DeclaratorContext::TypeName);
        // An exception-declaration may be abstract ([except.pre]/1), so
        // `catch (int(...))` declares a function type (clang
        // `DeclaratorContext::CXXCatch`).
        let in_catch = std::mem::take(&mut self.catch_declarator);
        if self.parse_leading_declarator_ellipsis(d, in_catch) {
            return;
        }
        if self.at_decomposition_declarator(d) {
            self.parse_decomposition_declarator(d);
            return;
        }
        // The scopes a qualified declarator-id enters for the rest of the
        // declarator.
        let mut entered = 0;
        // A qualifier may begin with a decltype-specifier
        // (`friend void decltype(x)::g();`, [expr.prim.id.qual]/1, as clang
        // parses it; a non-friend one is diagnosed by sema,
        // `diagnose_qualified_declaration`).
        let decltype_qual =
            self.at_kw(Kw::Decltype) && self.decltype_scope_end(self.pos()).is_some();
        if (self.ident().is_some() || self.at(Punct::ColonColon) || decltype_qual)
            && d.ctx != DeclaratorContext::TypeName
        {
            let last_qual = self.last_qualifier_name();
            let global = self.at(Punct::ColonColon);
            // The declaration-extent name range (spec/ast.md §19).
            let (q_lo, q_pos) = (self.loc(), self.pos());
            let saved = self.s.set_entering_context(true);
            let qual = self.parse_nested_name_nns();
            self.s.set_entering_context(saved);
            d.partial_args_refs = std::mem::take(&mut self.nns_partial_args);
            d.id_qual = if self.pos() == q_pos { Loc::INVALID } else { q_lo };
            d.qual_last = self.nns_last_loc;
            if matches!(qual, Ok(Some(_))) {
                d.id_link = self.nns_link;
            }
            let qual = qual.unwrap_or_else(|()| {
                // An invalid qualifier declares nothing (clang's
                // `HandleDeclarator` returns no declaration).
                d.invalid = true;
                d.dropped = true;
                self.s.discard_spec_headers();
                self.skip_nested_name_rest();
                None
            });
            d.qualifier_nns = qual.map(|q| q.nns);
            let qual = qual.map(|q| q.ctx);
            d.global_qualifier = global && qual.is_some();
            // `friend void Bq<8>::template t<1>();`: the `template`
            // keyword before a qualified template-id ([temp.names]/5),
            // kept on the friend's row (spec/ast.md §23) and warned on
            // declarative nested-name-specifiers (`-Wtemplate-in-declaration-name`).
            if qual.is_some()
                && self.at_kw(Kw::Template)
                && ((self.ident_of(self.peek(1)).is_some() && self.peek_is(2, Punct::Less))
                    || self.operator_template_id_at(self.pos() + 1))
            {
                d.template_kw = true;
                d.template_kw_span = Some(self.bump().span);
            }
            // Start the unqualified-id name span after any `Q::template`
            // keyword ([temp.names]/5, spec/ast.md §19.2) so `extent.name.lo`
            // aligns with the declarative written-reference row at the name.
            let id_lo = self.loc();
            if self.at(Punct::Tilde) || self.at_kw(Kw::Operator) {
                d.qualifier = qual;
                entered = self.s.act_on_enter_declarator_suffix_scope(d);
                self.parse_declarator_special_id(d);
            } else if let Some(n) = self.ident() {
                // In a friend declaration with a type specifier the name
                // is no constructor (clang's `ParseDirectDeclarator`,
                // `AllowConstructorName`): `friend void S(T);` in class
                // `S` befriends a function. A member `int S();` stays a
                // constructor with a return type (an error).
                let ctor =
                    !(d.typed && d.friend) && self.names_constructor(n, last_qual, qual, d.ctx);
                // CWG2237: `X<T>(...)` in class `X`.
                let ctor_tid = !ctor
                    && !d.typed
                    && qual.is_none()
                    && self.names_constructor_template_id(n, d.ctx, d.friend);
                let ctor = ctor || ctor_tid;
                let guide = if ctor
                    || d.typed
                    || qual.is_some()
                    || !matches!(d.ctx, DeclaratorContext::File | DeclaratorContext::Member)
                {
                    None
                } else {
                    self.deduction_guide_at(self.pos())
                };
                let l = self.bump().span.lo;
                if ctor_tid {
                    let class = self.current_class_record();
                    if !self.parse_cdtor_template_id(n, l, class, None) {
                        d.invalid = true;
                    }
                }
                if ctor {
                    d.special = Some((SpecialName::Constructor(n), l));
                } else if let Some(t) = guide {
                    d.special = Some((SpecialName::DeductionGuide(t), l));
                } else {
                    d.name = Some((n, l));
                }
                d.qualifier = qual;
                if !ctor
                    && self.at(Punct::Less)
                    && (self.s.has_pending_head()
                        || self.s.has_explicit_spec_head()
                        || self.s.has_explicit_inst_head()
                        || d.friend)
                {
                    self.parse_specialization_declarator_id(d, n, l);
                }
                // Enter declarator scope after the entire declarator-id
                // (including any template-argument-list, [basic.lookup.unqual]/1, /6,
                // WP-3868).
                entered = self.s.act_on_enter_declarator_suffix_scope(d);
            } else if qual.is_some() {
                self.error_here(DiagId::parse_expected_unqualified_id);
                d.invalid = true;
            }
            if self.loc() != id_lo {
                self.set_declarator_id_span(d, Span::new(id_lo, self.prev_end()));
            }
            self.parse_declarator_id_attrs(d);
        } else if self.at(Punct::LParen)
            && !((abstract_ok || in_catch) && self.is_param_list_start(self.past_gnu_attrs(1)))
        {
            // Like clang's ParseParenDeclarator: grouping is in effect
            // only for the inner declarator, then restored.
            let had_grouping = d.grouping;
            d.grouping = true;
            // A `...` outside the parentheses is misplaced (`int ...(z)`;
            // clang `ParseParenDeclarator`).
            let ellipsis =
                if d.ctx == DeclaratorContext::Prototype { None } else { d.ellipsis.take() };
            let open = self.bump().span.lo;
            let space = self.grouping_paren_attrs(d);
            self.parse_declarator(d);
            if let Some(a) = space {
                d.paren_spaces.push((d.chunks.len(), a));
            }
            let close = self.expect_closing(Punct::RParen, Punct::LParen, open);
            d.grouping = had_grouping;
            if let Some(e) = ellipsis {
                self.misplaced_declarator_ellipsis(d, e);
                d.ellipsis.get_or_insert(e);
            }
            d.outer_paren = Some((d.chunks.len(), open));
            d.parens.push((d.chunks.len(), open, close));
            self.discard_prohibited_cxx11_attrs();
            // The inner declarator entered and left the scope of its
            // qualified declarator-id; the suffixes after the parentheses
            // (`X (*C<X>::f())(T)`) are still in it ([basic.lookup.unqual]/1,
            // [dcl.meaning]; clang's `ParseDirectDeclarator` re-enters it).
            if !d.invalid {
                entered = self.s.act_on_enter_declarator_suffix_scope(d);
            }
        } else if (self.at(Punct::Tilde) || self.at_kw(Kw::Operator))
            && d.ctx != DeclaratorContext::TypeName
        {
            let id_lo = self.loc();
            self.parse_declarator_special_id(d);
            self.set_declarator_id_span(d, Span::new(id_lo, self.prev_end()));
            self.parse_declarator_id_attrs(d);
        } else if abstract_ok && d.abstract_at.is_none() {
            d.abstract_at = Some(self.loc());
        } else if d.grouping
            && d.ctx == DeclaratorContext::Member
            && !d.invalid
            && let Some(r) = self.member_ds_range
        {
            // A member declarator in grouping parentheses with no
            // declarator-id (`S((int));`): clang's `ParseDirectDeclarator`
            // says so here, before the `)` it then expects.
            self.error_expected_member_name(r);
            d.invalid = true;
        }
        self.parse_declarator_suffixes(d, abstract_ok);
        self.s.act_on_exit_declarator_scope_for(entered, d);
    }

    /// The declarator-id of `d` was written at `span`, its last token the
    /// last one consumed: measured for its written-reference entry now,
    /// while the parser's recent-token window holds all of it (the entry
    /// is made with the declaration, after the parameters, trailing parts
    /// and body; spec/ast.md §18.2.1, WP-4973).
    fn set_declarator_id_span(&mut self, d: &mut Declarator, span: Span) {
        d.id_span = span;
        d.id_written = self.s.records_written_refs().then(|| self.s.measure_written_name(span));
    }

    /// `declarator-id attribute-specifier-seq(opt)` ([dcl.decl.general]/4,
    /// [class.mem.general]/1):
    /// the attributes appertain to the declared entity, for every kind of
    /// declarator-id (`f [[a]] (int)`, `operator() [[a]] (int)`,
    /// `~S [[a]] ()`).
    fn parse_declarator_id_attrs(&mut self, d: &mut Declarator) {
        // clang `ParseDirectDeclarator` (`MaybeParseCXX11Attributes`):
        // `alignas` too, so a bit-width may follow (`int b alignas(8) : 3`).
        if self.at_cxx11_attr() || self.at_kw(Kw::Alignas) {
            let start = d.attrs.len();
            self.parse_attributes(&mut d.attrs);
            // An SME type keyword here applies to the declared type
            // (`int v __arm_streaming;` is `only applies to function
            // types`; WP-1426).
            self.s.mark_sme_in_type(&d.attrs[start..]);
        }
    }

    /// The array and function declarator suffixes after a declarator-id
    /// or parenthesized declarator ([dcl.array], [dcl.fct]).
    fn parse_declarator_suffixes(&mut self, d: &mut Declarator, abstract_ok: bool) {
        loop {
            let fn_ret = matches!(d.chunks.first(), Some(Chunk::Function { trailing: None, .. }));
            let decl_ty = !matches!(d.chunks.first(), Some(Chunk::Function { .. }))
                && self.s.ast.written_refs.subst_keys_on();
            let start = (fn_ret || decl_ty).then(|| self.s.ast.written_refs.len());
            if self.at(Punct::LSquare) && !self.at_cxx11_attr() {
                let open = self.bump().span.lo;
                self.parse_bracket_quals(d, open);
                let mut size = None;
                if !self.at(Punct::RSquare) {
                    // An array bound is manifestly constant-evaluated.
                    let context = self.s.enter_array_bound();
                    size = self.parse_assignment_expr();
                    self.s.exit_constant_expression(size, context);
                    if size.is_none() {
                        d.invalid = true;
                        self.skip_until(&[Punct::RSquare], false, false);
                    }
                }
                if let Some(start) = start {
                    let end = self.s.ast.written_refs.len();
                    if start < end {
                        if fn_ret {
                            d.returned_type_refs.push(start..end);
                        } else if decl_ty {
                            d.declarator_type_refs.push(start..end);
                        }
                    }
                }
                self.expect_closing(Punct::RSquare, Punct::LSquare, open);
                // clang `ParseBracketDeclarator` takes only C++11
                // attributes here; GNU ones after the declarator apply to
                // the whole declared type (`int b[2] __attribute__((..))`).
                if self.at_cxx11_attr() || self.at_kw(Kw::Alignas) {
                    let amark = self.s.ast.clause_extents.attr_mark();
                    self.skip_type_position_attrs();
                    self.s.ast.clause_extents.bind_attrs_from(
                        amark,
                        kiln_ast::clause_extents::AttrTarget::DeclaratorPart {
                            decl: None,
                            at: open,
                        },
                    );
                }
                d.chunks.push(Chunk::Array { size, loc: open });
            } else if self.at(Punct::LParen) {
                let fn_open = self.loc();
                // [dcl.ambig.res]/1: after a name that could take a direct
                // initializer, the parentheses are a function declarator
                // only if they could be a parameter clause. A member
                // declarator has no direct-initializer (`direct_init` is
                // unset), so there `(` always starts its parameters. C has
                // no direct-initializer (clang `isCXXFunctionDeclarator`
                // runs for C++ only): `struct S f(s1, n)` with `s1` a
                // variable is a K&R identifier list.
                let mut ambiguous = false;
                if !abstract_ok
                    && d.direct_init
                    && !d.grouping
                    && d.name.is_some()
                    && !self.s.is_c()
                {
                    let (function, amb) = self.is_cxx_function_declarator(d.name.map(|n| n.0));
                    if !function {
                        break;
                    }
                    ambiguous = amb;
                }
                self.parse_function_suffix(d, ambiguous);
                if let Some(start) = start {
                    let end = self.s.ast.written_refs.len();
                    if start < end {
                        if fn_ret {
                            d.returned_type_refs.push(start..end);
                        } else if decl_ty
                            && !matches!(d.chunks.first(), Some(Chunk::Function { .. }))
                        {
                            d.declarator_type_refs.push(start..end);
                        }
                    }
                }
                // [dcl.fct]/1: an attribute-specifier-seq after the
                // parameter clause appertains to the function type.
                // GNU attributes after it are the declarator's (parsed
                // by the caller; clang `ParseFunctionDeclarator`).
                if self.at_cxx11_attr() || self.at_kw(Kw::Alignas) {
                    let amark = self.s.ast.clause_extents.attr_mark();
                    let mut attrs = Vec::new();
                    self.parse_cxx11_attr_seq(&mut attrs);
                    self.s.ast.clause_extents.bind_attrs_from(
                        amark,
                        kiln_ast::clause_extents::AttrTarget::DeclaratorPart {
                            decl: None,
                            at: fn_open,
                        },
                    );
                    let lb = self.s.take_fn_type_lifetimebound(&mut attrs);
                    self.s.act_on_type_position_attrs(&mut attrs, true);
                    d.attrs.extend(attrs);
                    d.attrs.extend(lb);
                }
            } else {
                break;
            }
        }
    }

    /// True at the `[` of a structured binding declaration's
    /// sb-identifier-list ([dcl.pre]/6; clang's
    /// `mayHaveDecompositionDeclarator` and the lookahead of
    /// `ParseDecompositionDeclarator`): a declaration, condition or
    /// for-init context, an identifier followed by `,`, `]`, `alignas`,
    /// an identifier or `[`, or an empty list before `=` or `{`. A C++26
    /// binding pack's `...` (P1061) is accepted too.
    fn at_decomposition_declarator(&self, d: &Declarator) -> bool {
        if !matches!(
            d.ctx,
            DeclaratorContext::File
                | DeclaratorContext::Block
                | DeclaratorContext::ForInit
                | DeclaratorContext::Condition
        ) || d.name.is_some()
            || !self.at(Punct::LSquare)
            || self.at_cxx11_attr()
        {
            return false;
        }
        let mut i = 1;
        if Self::punct_of(self.peek(1)) == Some(Punct::Ellipsis) {
            i = 2;
        }
        if self.ident_of(self.peek(i)).is_some() {
            let next = self.peek(i + 1);
            return matches!(
                Self::punct_of(next),
                Some(Punct::Comma | Punct::RSquare | Punct::LSquare)
            ) || self.ident_of(next).is_some()
                || self.kw_of(next) == Some(Kw::Alignas);
        }
        i == 1
            && Self::punct_of(self.peek(1)) == Some(Punct::RSquare)
            && matches!(Self::punct_of(self.peek(2)), Some(Punct::Equal | Punct::LBrace))
    }

    /// Whether a member-declarator starts like a structured binding
    /// declaration (the lookahead of [`Self::at_decomposition_declarator`]).
    pub(crate) fn at_member_decomposition(&self) -> bool {
        self.at_decomposition_declarator(&Declarator::new(DeclaratorContext::Block, self.loc()))
    }

    /// `[ sb-identifier-list ]` (clang's `ParseDecompositionDeclarator`).
    fn parse_decomposition_declarator(&mut self, d: &mut Declarator) {
        let lbracket = self.bump().span.lo;
        let mut ids: Vec<BindingId> = Vec::new();
        let mut closed = true;
        while !self.at(Punct::RSquare) {
            if !ids.is_empty() && self.eat(Punct::Comma).is_none() {
                if self.ident().is_some() {
                    let d = self.s.diag(DiagId::parse_expected, self.prev_end()).arg("','");
                    self.emit(d);
                } else {
                    self.error_here(DiagId::parse_expected_comma_or_rsquare);
                }
                if self.ident().is_none() {
                    self.skip_until(&[Punct::RSquare, Punct::Comma], true, false);
                    if self.eat(Punct::Comma).is_none() {
                        closed = false;
                        break;
                    }
                }
            }
            if self.at_cxx11_attr() {
                self.skip_attributes();
            }
            let ellipsis = self.eat(Punct::Ellipsis);
            if let Some(e) = ellipsis
                && self.std < Std::Cxx26
            {
                // P1061: clang `ext_cxx_binding_pack`.
                let w = self.s.diag(DiagId::parse_ext_binding_pack, e);
                self.emit(w);
            }
            let Some(name) = self.ident() else {
                let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("identifier");
                self.emit(d);
                closed = false;
                break;
            };
            let loc = self.loc();
            self.bump();
            let mut attrs = Vec::new();
            if self.at_cxx11_attr() {
                self.parse_attributes(&mut attrs);
            }
            ids.push(BindingId { name, loc, ellipsis, attrs });
        }
        let rbracket = if closed {
            self.bump().span.lo
        } else {
            self.skip_until(&[Punct::RSquare], true, false);
            self.eat(Punct::RSquare).unwrap_or(self.loc())
        };
        if closed && ids.is_empty() {
            self.s.error(DiagId::parse_decomp_decl_empty, rbracket);
        }
        d.decomp = Some(Decomposition { lbracket, rbracket, ids });
    }

    /// `name<args>` as the declarator-id after a template head, when
    /// `name` is a function or variable template: an explicit or partial
    /// specialization ([temp.expl.spec]/1, [temp.spec.partial]/1). The
    /// arguments are parsed and recorded on the declarator, or it is
    /// dropped ([`Sema::act_on_specialization_declarator_id`]).
    fn parse_specialization_declarator_id(&mut self, d: &mut Declarator, name: Symbol, loc: Loc) {
        let t = match self.s.classify_name(name, d.qualifier) {
            NameClass::FunctionTemplate(t) | NameClass::VarTemplate(t) => t,
            // `friend void f<>(int);` with no function template `f`
            // ([temp.friend]/1.3, [temp.names]/3.3), or an unqualified
            // `template<class T> friend void f<>(...)` (function template
            // partial specialization).
            NameClass::Value(_) | NameClass::Undeclared if d.friend => {
                if self.parse_template_arg_list().is_none() {
                    d.invalid = true;
                    return;
                }
                d.direct_init = false;
                if self.s.has_pending_head() && d.qualifier.is_none() {
                    self.s.error(DiagId::sema_function_partial_spec, loc);
                } else {
                    self.s.act_on_friend_spec_without_template(
                        DeclName::ident(name),
                        d.qualifier,
                        loc,
                    );
                }
                d.dropped = true;
                return;
            }
            _ => return,
        };
        let tid_cap = self.s.capture_template_id_from_decl(t, d.qualifier, None);
        let arg_lo = self.s.written_ref_len();
        let Some((args, l, r)) = self.parse_template_arg_list() else {
            d.invalid = true;
            return;
        };
        let tid = self.record_template_id(
            tid_cap,
            Some(DeclName::ident(name)),
            self.token_span_at(loc),
            (l, r),
            kiln_ast::written_refs::TemplateIdContext::Declarator,
            d.qualifier.is_some(),
            false,
        );
        // A template-id declarator-id takes no direct-initializer (clang
        // `Declarator::mayBeFollowedByCXXDirectInit` is false for a
        // non-identifier name): `template int v<char>(1);` is a function
        // declarator with a bad parameter clause, as in clang.
        d.direct_init = false;
        if self.s.reject_ambiguous_variable_template_specialization(t, d.qualifier, loc) {
            d.dropped = true;
            return;
        }
        let arg_hi = self.s.written_ref_len();
        if self.s.records_written_refs() {
            // The template an explicit specialization or instantiation
            // names, after its arguments' names; a friend's befriends one
            // of its specializations (spec/ast.md §18.4). Lookup's first
            // template until the declaration says which one it matched
            // (`note_declarator_ref`, `Sema::note_written_friend_spec`).
            let role = if d.friend { RefRole::Elaborated } else { RefRole::SpecTarget };
            let range = self.token_span_at(loc);
            d.id_ref = self.s.note_written_decl_name(range, Some(t), role, d.id_link, false);
            if let Some(id) = d.id_ref {
                self.s.link_template_id_entry(tid, id);
            }
            d.id_ref_loc = range.lo;
            d.id_recorded = true;
            // A friend's template arguments are kept nowhere else when
            // its match waits for the instantiation (§18.11.2).
            if d.friend
                && let Some(id) = d.id_ref
            {
                self.s.ast.written_refs.set_args(id, l, r);
            }
        }
        d.spec_langle = l;
        d.spec_id = self.s.act_on_specialization_declarator_id(t, &args, loc, r);
        if let Some(sid) = d.spec_id.as_mut() {
            sid.arg_refs = (arg_lo, arg_hi);
        } else {
            d.dropped = true;
        }
    }

    /// True if the token `n` ahead (after a `(` where an abstract
    /// declarator may start) begins a parameter-declaration-clause rather
    /// than grouping parentheses (clang's `ParseParenDeclarator`): `)`,
    /// `...)`, a decl-specifier or `[[`. An undeclared name followed by an
    /// identifier is taken as a misspelled type. A class template's
    /// injected-class-name is a type name ([temp.local]/1), so
    /// `void(CT)` in its class is a function type ([dcl.ambig.res]/3).
    pub(crate) fn is_param_list_start(&self, n: usize) -> bool {
        let t = self.peek(n);
        match t.kind {
            TokKind::Punct(Punct::RParen) => true,
            // `(...)`; `(...x)` groups a pack's declarator-id
            // ([dcl.decl.general]/4).
            TokKind::Punct(Punct::Ellipsis) => {
                self.peek(n + 1).kind == TokKind::Punct(Punct::RParen)
            }
            TokKind::Punct(Punct::LSquare) => {
                self.peek(n + 1).kind == TokKind::Punct(Punct::LSquare)
            }
            TokKind::Punct(Punct::ColonColon) => self.names_type_at(self.pos() + n),
            TokKind::Identifier(s) => match self.kw_of(t) {
                // An explicit object parameter ([dcl.fct]/6) starts with
                // `this` followed by its decl-specifiers.
                // `T *p(this);` in a member function body stays an initializer.
                Some(Kw::This) => {
                    self.peek(n + 1).kind != TokKind::Punct(Punct::RParen)
                        && self.is_param_list_start(n + 1)
                }
                Some(k) => is_decl_specifier_kw(k),
                None if self.names_type_at(self.pos() + n) => true,
                None => match self.scan_name(self.pos() + n) {
                    Some((end, NameClass::Undeclared, _)) => {
                        let _ = s;
                        self.ident_of(self.tok_at(end)).is_some()
                    }
                    _ => false,
                },
            },
            _ => false,
        }
    }

    /// Does the (possibly qualified) name at token `i` name a type: a
    /// type name, or a class template's injected-class-name in its own
    /// scope not followed by `<` ([temp.local]/1; clang annotates both
    /// as `annot_typename`)?
    pub(crate) fn names_type_at(&self, i: usize) -> bool {
        match self.scan_name(i) {
            Some((_, NameClass::Type(..), _)) => true,
            Some((end, NameClass::TypeTemplate(d), _)) => {
                end == i + 1
                    && Self::punct_of(self.tok_at(end)) != Some(Punct::Less)
                    && self.s.names_injected_class(d)
            }
            _ => false,
        }
    }

    /// `( parameter-declaration-clause )` ([dcl.fct]) and what may follow it.
    /// `ambiguous`: the parentheses could also have been a direct
    /// initializer ([dcl.ambig.res]/1).
    pub(crate) fn parse_function_suffix(&mut self, d: &mut Declarator, ambiguous: bool) {
        // Only a member declarator whose function suffix applies to the
        // name directly saves its default arguments and noexcept.
        let delayable = d.ctx == DeclaratorContext::Member && d.chunks.is_empty();
        let delay_args = delayable && self.late_fn.delay_args;
        let open = self.bump().span.lo;
        // C17 6.7.6.3p14: before C23 empty parentheses declare a function
        // without a prototype.
        let pre_c23 = self.s.is_c() && !self.s.c_at_least(kiln_lex::CStd::C23);
        let no_proto = pre_c23 && self.at(Punct::RParen);
        if pre_c23 && d.chunks.is_empty() && d.name.is_some() && self.at_knr_identifier_list() {
            self.parse_knr_identifier_list(d, open, ambiguous);
            return;
        }
        self.s.act_on_start_prototype();
        let (params, variadic) = self.parse_param_clause(d, delay_args, DeclSite::Plain);
        let rparen = self.expect_closing(Punct::RParen, Punct::LParen, open);
        let (exc, quals, ref_qual, trailing) = self.parse_function_qualifiers(d, delayable);
        self.s.act_on_end_prototype();
        let params = self.s.act_on_param_list(params, variadic, open);
        d.chunks.push(Chunk::Function {
            params,
            variadic,
            loc: open,
            rparen,
            exc,
            quals,
            ref_qual,
            trailing,
            ambiguous,
            no_proto,
        });
    }

    /// C before C23: an identifier that names no type, followed by `,` or
    /// `)`, starts a K&R identifier list (clang
    /// `isFunctionDeclaratorIdentifierList`; C17 6.7.6.3p11).
    /// At C `auto`: true if it is C23 type deduction (`auto x = 1;`), the
    /// next token not starting a type-specifier (`auto int x;`).
    fn c23_auto_deduces(&self) -> bool {
        let next = self.pos() + 1;
        self.s.c_at_least(kiln_lex::CStd::C23)
            && !self.kw_of(self.tok_at(next)).is_some_and(is_type_specifier_kw)
            && !self.names_type_at(next)
    }

    /// Before C++11 (in C++), the `;`s that follow on the same line as an
    /// extra `;` just consumed: true if they make one C++11-extension
    /// report (clang `ConsumeExtraSemi`), all consumed.
    pub(crate) fn cxx98_extra_semis(&mut self) -> bool {
        if self.std >= Std::Cxx11 || self.s.is_c() {
            return false;
        }
        while self.at(Punct::Semi) && !self.tok().flags.contains(TokFlags::START_OF_LINE) {
            self.bump();
        }
        true
    }

    /// Consumes an empty-declaration `;` at `loc`. C++11 added it
    /// ([dcl.pre]/1); before it clang's `ConsumeExtraSemi(OutsideFunction)`.
    fn extra_semi_outside_function(&mut self, loc: Loc) {
        self.bump();
        if self.cxx98_extra_semis() {
            self.s.error(DiagId::parse_ext_extra_semi_cxx11, loc);
        }
    }

    /// The `,` after an enumerator. C++11 allows a trailing comma
    /// ([dcl.enum]/1); before it clang's `ext_enumerator_list_comma_cxx`
    /// at the comma.
    fn eat_enumerator_comma(&mut self) -> Option<Loc> {
        let comma = self.eat(Punct::Comma);
        if let Some(c) = comma
            && self.at(Punct::RBrace)
            && self.std < Std::Cxx11
            && !self.s.is_c()
        {
            self.s.error(DiagId::parse_ext_enumerator_list_comma, c);
        }
        comma
    }

    /// C++ before C++11: `auto` followed by a type-specifier keyword other
    /// than a cv-qualifier is the storage class (clang `ParseDeclarationSpecifiers`
    /// sets `SCS_auto` and recovers to `TST_auto` when no type follows).
    fn cxx98_auto_storage(&self) -> bool {
        !self.s.is_c()
            && self.std < Std::Cxx11
            && self.kw_of(self.tok_at(self.pos() + 1)).is_some_and(|k| {
                is_type_specifier_kw(k)
                    && !matches!(
                        k,
                        Kw::Const | Kw::Volatile | Kw::Restrict | Kw::Auto | Kw::Nonnull
                    )
            })
    }

    /// C17 6.9.1p6: a K&R definition's declaration list, before its body
    /// (clang warns the definition has no prototype).
    fn parse_knr_definition_params(&mut self, d: &mut Declarator) {
        if d.knr_idents.as_ref().is_some_and(|i| !i.is_empty())
            && (self.at_knr_declaration_list() || self.at(Punct::LBrace))
        {
            self.parse_knr_param_declarations(d);
            let m = self.s.diag(DiagId::sema_c_non_prototype_definition, d.name_loc());
            self.emit(m);
        }
    }

    /// C17 6.7.6.3p3: an identifier list in a declaration that is not a
    /// definition (clang `err_ident_list_in_fn_declaration`).
    fn knr_ident_list_outside_definition(&mut self, d: &Declarator) {
        if let Some(&(_, l)) = d.knr_idents.as_ref().and_then(|i| i.first()) {
            self.s.error(DiagId::sema_c_ident_list_in_fn_declaration, l);
        }
    }

    fn at_knr_identifier_list(&self) -> bool {
        self.ident().is_some()
            && self.kw_of(self.tok()).is_none()
            && !self.names_type_at(self.pos())
            && matches!(Self::punct_of(self.peek(1)), Some(Punct::Comma | Punct::RParen))
    }

    /// The identifier list of a K&R function declarator after its `(`
    /// (clang `ParseFunctionDeclaratorIdentifierList`): a function type
    /// without a prototype whose parameters the definition's declaration
    /// list types ([`Parser::parse_knr_param_declarations`]).
    fn parse_knr_identifier_list(&mut self, d: &mut Declarator, open: Loc, ambiguous: bool) {
        let mut ids: Vec<(Symbol, Loc)> = Vec::new();
        while let Some(name) = self.ident() {
            let loc = self.loc();
            self.bump();
            if ids.iter().any(|&(n, _)| n == name) {
                let m = self
                    .s
                    .diag(DiagId::sema_param_redefinition, loc)
                    .arg(self.s.ast.symbols().as_str(name).to_owned());
                self.emit(m);
            } else {
                ids.push((name, loc));
            }
            if self.eat(Punct::Comma).is_none() {
                break;
            }
        }
        let rparen = self.expect_closing(Punct::RParen, Punct::LParen, open);
        let (exc, quals, ref_qual, trailing) = self.parse_function_qualifiers(d, false);
        d.chunks.push(Chunk::Function {
            params: Vec::new(),
            variadic: false,
            loc: open,
            rparen,
            exc,
            quals,
            ref_qual,
            trailing,
            ambiguous,
            no_proto: true,
        });
        d.knr_idents = Some(ids);
    }

    /// The declaration list of a K&R function definition, up to its `{`
    /// (C17 6.9.1p6; clang `ParseKNRParamDeclarations` and
    /// `ActOnFinishKNRParamDeclarations`): each declarator names an
    /// identifier of the list, once; an undeclared one is an `int`. The
    /// parameters, in list order, replace the function chunk's.
    pub(crate) fn parse_knr_param_declarations(&mut self, d: &mut Declarator) {
        let Some(ids) = d.knr_idents.clone() else { return };
        let mut decl: Vec<Option<(DeclSpec, Declarator)>> = vec![None; ids.len()];
        while !self.at(Punct::LBrace) && !self.at_eof() {
            let start = self.loc();
            let ds = self.parse_decl_specifiers(DeclaratorContext::Prototype);
            if ds.is_empty() {
                self.error_here(DiagId::parse_expected_semi_declaration);
                self.skip_until(&[Punct::LBrace], false, true);
                break;
            }
            loop {
                let mut pd = Declarator::new(DeclaratorContext::Prototype, start);
                self.parse_declarator_in_group(&ds, &mut pd);
                if let Some((n, l)) = pd.name {
                    match ids.iter().position(|&(m, _)| m == n) {
                        None => {
                            let m = self
                                .s
                                .diag(DiagId::sema_c_knr_param_missing, l)
                                .arg(self.s.ast.symbols().as_str(n).to_owned());
                            self.emit(m);
                        }
                        Some(i) => {
                            if let Some((_, prev)) = &decl[i] {
                                let m =
                                    self.s
                                        .diag(DiagId::sema_param_redefinition, l)
                                        .arg(self.s.ast.symbols().as_str(n).to_owned())
                                        .with_note(self.s.diag(
                                            DiagId::note_previous_declaration,
                                            prev.name_loc(),
                                        ));
                                self.emit(m);
                            } else {
                                decl[i] = Some((ds.clone(), pd));
                            }
                        }
                    }
                }
                if self.eat(Punct::Comma).is_none() {
                    break;
                }
            }
            if self.eat(Punct::Semi).is_none() {
                self.error_here(DiagId::parse_expected_semi_declaration);
                self.skip_until(&[Punct::Semi, Punct::LBrace], false, true);
                let _ = self.eat(Punct::Semi);
            }
        }
        // clang reports the undeclared ones last to first.
        if self.s.c_at_least(kiln_lex::CStd::C99) {
            for (i, &(n, l)) in ids.iter().enumerate().rev() {
                if decl[i].is_none() {
                    let m = self
                        .s
                        .diag(DiagId::sema_c_knr_param_not_declared, l)
                        .arg(self.s.ast.symbols().as_str(n).to_owned());
                    self.emit(m);
                }
            }
        }
        self.s.act_on_start_prototype();
        let mut params = Vec::with_capacity(ids.len());
        for (slot, &(n, l)) in decl.into_iter().zip(&ids) {
            let (ds, pd) = slot.unwrap_or_else(|| {
                let mut ds = DeclSpec::default();
                let _ = ds.set_base(TypeSpecKind::Int, None, l);
                let mut pd = Declarator::new(DeclaratorContext::Prototype, l);
                pd.name = Some((n, l));
                (ds, pd)
            });
            let mut p = self.param_declarator(&ds, &pd, true);
            self.s.act_on_prototype_param(&mut p);
            p.range = (pd.loc, pd.name_loc());
            params.push(p);
        }
        self.s.act_on_end_prototype();
        let params = self.s.act_on_param_list(params, false, Loc::INVALID);
        if let Some(Chunk::Function { params: ps, .. }) = d.chunks.first_mut() {
            *ps = params;
        }
    }

    /// The parameter-declaration-clause of a function declarator
    /// ([dcl.fct]/1) after the `(` (and `act_on_start_prototype`), up to
    /// the `)`: the parameters and whether `...` ends the list. With
    /// `delay_args`, default arguments are saved in `late_fn`.
    /// An abstract declarator's identifier location is where the name
    /// would be (clang `ParseDirectDeclarator`): the token at its
    /// innermost position (`(*)` gives the `)`), else the first array
    /// bound, else the token after the declarator. Named declarators keep
    /// theirs.
    pub(crate) fn set_abstract_loc(&self, d: &mut Declarator) {
        if d.name.is_none() && d.special.is_none() && d.decomp.is_none() {
            d.loc = d.abstract_at.unwrap_or_else(|| {
                d.chunks
                    .iter()
                    .find_map(|c| match c {
                        Chunk::Array { loc, .. } => Some(*loc),
                        _ => None,
                    })
                    .unwrap_or_else(|| self.loc())
            });
        }
    }

    pub(crate) fn parse_param_clause(
        &mut self,
        d: &mut Declarator,
        delay_args: bool,
        site: DeclSite,
    ) -> (Vec<ParamInfo>, bool) {
        // A function type's parameters, also a lambda's (spec/ast.md
        // §18.12.8).
        self.in_mangled_type(|p| p.parse_param_clause_in(d, delay_args, site))
    }

    #[allow(clippy::too_many_lines, reason = "one step per parameter-declaration part")]
    fn parse_param_clause_in(
        &mut self,
        d: &mut Declarator,
        delay_args: bool,
        site: DeclSite,
    ) -> (Vec<ParamInfo>, bool) {
        let mut params = Vec::new();
        let mut variadic = false;
        let fn_decl = is_function_declaration_clause(d, site);
        let record_param_refs =
            fn_decl && !self.in_exception_decl && self.s.ast.written_refs.subst_keys_on();
        loop {
            if self.at(Punct::RParen) || self.at_eof() {
                break;
            }
            if let Some(l) = self.eat(Punct::Ellipsis) {
                self.c_check_ellipsis_first(d, params.is_empty(), l);
                variadic = true;
                break;
            }
            let start = self.loc();
            // explicit-object-parameter-declaration ([dcl.fct]/3, P0847).
            let this_loc = self.eat_kw(Kw::This);
            if let (Some(l), true) = (this_loc, self.std < Std::Cxx23) {
                // clang `err_cxx20_deducing_this`; parsing continues as C++23.
                let m = self.s.diag(DiagId::parse_explicit_object_pre_cxx23, l);
                self.emit(m);
            }
            // [temp.res.general]/4.2: only a member-declaration's, a
            // qualified declarator-id's, a lambda's or a requires-
            // expression's parameters take `X<T>::m` as a type. So does
            // the first parameter of a namespace-scope deduction guide, as
            // in clang (its constructor-declarator lookahead annotates
            // that one only).
            let needs_typename = site == DeclSite::Plain
                && matches!(d.ctx, DeclaratorContext::File | DeclaratorContext::Block)
                && d.qualifier.is_none()
                && !(matches!(d.special, Some((SpecialName::DeductionGuide(_), _)))
                    && params.is_empty());
            let mode =
                if needs_typename { ParamTypename::Required } else { ParamTypename::Implicit };
            let saved = std::mem::replace(&mut self.param_typename, mode);
            // clang disambiguates the first parameter of a non-member
            // declarator tentatively ([dcl.ambig.res]/1).
            let first = Some(needs_typename && params.is_empty());
            let saved_recovery = std::mem::replace(&mut self.param_recovery, first);
            let wmark = self.s.written_ref_mark();
            let param_lo = if record_param_refs { self.s.written_ref_len() } else { 0 };
            let promoted_mark = self.promoted_wrefs.len();
            let specs_pos = self.pos();
            let mut ds = self.parse_decl_specifiers(DeclaratorContext::Prototype);
            let specs_end = self.ext_specs_end(specs_pos);
            let decl_lo = self.loc();
            self.param_recovery = saved_recovery;
            if self.param_typename == ParamTypename::Missing {
                d.missing_typename = true;
            }
            self.param_typename = saved;
            if std::mem::take(&mut self.param_abort) {
                self.promoted_wrefs.truncate(promoted_mark);
                d.invalid = true;
                break;
            }
            if ds.is_empty() {
                self.promoted_wrefs.truncate(promoted_mark);
                // clang `err_missing_param`: the clause ends here and the
                // caller's missing `)` skips the rest; the declarator
                // stays valid (`template int v<char>(1);` then names a
                // function). Kept out of deduplication so that `)`, also
                // `parse_expected` at this token, is reported too.
                let e = self
                    .s
                    .diag(DiagId::parse_expected, self.loc())
                    .arg("parameter declarator")
                    .allow_duplicate();
                self.emit(e);
                break;
            }
            let mut pd = Declarator::new(DeclaratorContext::Prototype, start);
            pd.site = site;
            pd.explicit_object = this_loc;
            let placeholder = matches!(ds.base, TypeSpecKind::Auto);
            let hint = placeholder
                || (ds.base == TypeSpecKind::Named
                    && ds.named.is_some_and(|t| self.s.has_unexpanded_pack(t)));
            let saved = std::mem::replace(&mut self.pack_hint, hint);
            self.parse_declarator_in_group(&ds, &mut pd);
            self.pack_hint = saved;
            self.set_abstract_loc(&mut pd);
            self.param_placeholders(&mut ds, &mut pd, start, fn_decl, site, d.qualifier);
            if self.at_attr() {
                self.parse_attributes(&mut pd.attrs);
                pd.attr_mark.1 = self.s.ast.clause_extents.attr_mark();
            }
            self.misplaced_param_pack_ellipsis(&ds, &mut pd, site);
            pd.after = self.loc();
            let mut p = self.param_declarator(&ds, &pd, fn_decl);
            // The point of declaration: before the default argument
            // ([basic.scope.pdecl]/1).
            self.s.act_on_prototype_param(&mut p);
            self.ext_locus(p.decl, self.prev_end());
            // An exception-declaration always declares an exception variable
            // (never a function), so parameters of a function-type catch
            // handler (`catch (R fn(P))` / `catch (R (P))`) are prototype
            // parameters owned by the catch handler (`[except.handle]/2`).
            if (!fn_decl || self.in_exception_decl)
                && let Some(decl) = p.decl
            {
                self.s.note_written_proto_param(decl);
            }
            if let Some(decl) = p.decl
                && self.s.ast.clause_extents.is_on()
            {
                if ds.attr_mark.0 < ds.attr_mark.1 {
                    self.s.ast.clause_extents.bind_attrs_range(
                        ds.attr_mark.0,
                        ds.attr_mark.1,
                        kiln_ast::clause_extents::AttrTarget::Decl(decl),
                    );
                }
                if pd.attr_mark.0 < pd.attr_mark.1 {
                    self.s.ast.clause_extents.bind_attrs_range(
                        pd.attr_mark.0,
                        pd.attr_mark.1,
                        kiln_ast::clause_extents::AttrTarget::Decl(decl),
                    );
                    self.s.ast.clause_extents.bind_declarator_part_decl(
                        pd.attr_mark.0,
                        pd.attr_mark.1,
                        decl,
                    );
                }
            }
            if record_param_refs {
                let param_hi = self.s.written_ref_len();
                if let Ok(idx) = u16::try_from(params.len()) {
                    d.param_type_refs.push((idx, param_lo, param_hi));
                } else {
                    d.param_type_refs_overflow = true;
                }
            }
            // Record the parameter's written type place BEFORE parsing any
            // default argument so default-argument expressions can never
            // shadow the parameter's type ref and default-arg conversion
            // immediately resolves `decl_type_performer(p.decl)`.
            if let Some(decl) = p.decl {
                let place = self.s.performer_from_type_head(ds.type_head);
                self.s.note_decl_type_place(decl, place);
            }
            if self.at(Punct::Equal) {
                if delay_args {
                    // Complete-class context ([class.mem.general]/7):
                    // replayed after the class (spec/parse.md §2.4).
                    let eq = self.loc();
                    let toks = self.capture_default_arg();
                    let arg = toks.second_loc(eq);
                    p.default_arg = DefaultArg::Unparsed(eq, arg);
                    self.late_fn.default_args.push((params.len(), toks));
                } else {
                    let default_lo = self.s.written_ref_len();
                    self.parse_default_argument(&mut p);
                    if fn_decl && let Some(param) = p.decl {
                        self.s.note_function_default_region(param, default_lo);
                    }
                }
                // [dcl.fct.default]/3: only the parameter clause of a
                // function declaration (or a lambda) takes default
                // arguments. clang's `CheckExtraCXXDefaultArguments` is
                // not run for an exception-declaration.
                if !fn_decl && site != DeclSite::RequiresParam && !self.in_exception_decl {
                    let at = pd.name.map_or(pd.loc, |(_, l)| l);
                    self.s.act_on_nonfunc_default_arg(&mut p, at);
                }
            }
            p.range = (start, self.prev_end());
            self.s.claim_written_refs(wmark, p.decl);
            self.claim_promoted_wrefs_since(promoted_mark, p.decl);
            // A parameter's range ends before its `,` or `)` (spec/ast.md
            // §19.3); a default argument is part of it.
            if self.ext_on() {
                self.ext_declarator(p.decl, &pd, specs_end);
                self.ext_finish_inner(p.decl, start);
                // The declarator follows the decl-specifier-seq (`pd`
                // starts at the parameter, for its diagnostics).
                if let Some(x) = p.decl
                    && let Some(e) = self.ext_row(x)
                {
                    e.own.lo = decl_lo;
                }
            }
            let pack_like = pd.ellipsis.is_some() || self.s.has_unexpanded_pack(p.ty);
            params.push(p);
            if let Some(ellipsis) = self.eat(Punct::Ellipsis) {
                // [dcl.fct]/3, [depr.ellipsis.comma] (C++26, P3176): a
                // varargs ellipsis without a preceding comma (clang
                // `warn_deprecated_missing_comma_before_ellipsis`).
                if self.std >= Std::Cxx26 {
                    let w = self
                        .s
                        .diag(DiagId::parse_deprecated_missing_comma_before_ellipsis, ellipsis);
                    self.emit(w);
                }
                if pack_like {
                    self.misplaced_ellipsis_vararg(&pd, ellipsis);
                }
                variadic = true;
                break;
            }
            if self.eat(Punct::Comma).is_none() {
                break;
            }
        }
        (params, variadic)
    }

    /// `act_on_param_declarator`, then [dcl.attr.depend]/1 for a parameter
    /// of a function declarator that declares no function or lambda
    /// (`fn_decl`; an exception declaration counts as one) (WP-954).
    fn param_declarator(&mut self, ds: &DeclSpec, pd: &Declarator, fn_decl: bool) -> ParamInfo {
        let mut p = self.s.act_on_param_declarator(ds, pd);
        self.s.act_on_param_decl_attrs(&mut p, fn_decl || self.in_exception_decl);
        p
    }

    /// A `...` after parameter declarator `pd` that names an unexpanded
    /// pack is a misplaced pack ellipsis ([dcl.decl.general]/4: the `...`
    /// of a declarator-id or abstract-pack-declarator comes first):
    /// clang 22's "'...' must immediately precede declared identifier"
    /// (named) or "must be innermost component of anonymous pack
    /// declaration" (abstract), and the parameter becomes the pack (`Ts
    /// a...`, `Ts (*)()...`, `Ts......a`). As in clang
    /// (`DiagnoseMisplacedEllipsisInDeclarator` in the parser), this is
    /// decided syntactically and reported before the parameter's Sema
    /// action, so it precedes any type diagnostic of the parameter, and a
    /// parameter whose type became invalid is then "type 'int' of function
    /// parameter pack does not contain any unexpanded parameter packs".
    /// Not when `)` follows a declarator that already has its `...`
    /// (`Ts......`), or in a lambda one without (`[](Ts a...)`): those are
    /// the varargs `...` of -Wambiguous-ellipsis. A placeholder type names
    /// no pack yet.
    fn misplaced_param_pack_ellipsis(
        &mut self,
        ds: &DeclSpec,
        pd: &mut Declarator,
        site: DeclSite,
    ) {
        if !self.at(Punct::Ellipsis)
            || matches!(ds.base, TypeSpecKind::Auto | TypeSpecKind::DecltypeAuto)
            || !self.s.declarator_has_unexpanded_pack(ds, pd)
        {
            return;
        }
        let before_rparen = self.peek_is(1, Punct::RParen);
        if before_rparen && (pd.ellipsis.is_some() || site == DeclSite::LambdaParam) {
            return;
        }
        let ellipsis = self.loc();
        self.bump();
        self.misplaced_declarator_ellipsis(pd, ellipsis);
        if pd.ellipsis.is_none() {
            pd.ellipsis = Some(ellipsis);
        }
    }

    /// Diagnoses the misplaced `...` at `ellipsis` after declarator `pd`
    /// (clang `DiagnoseMisplacedEllipsis`).
    pub(crate) fn misplaced_declarator_ellipsis(&mut self, pd: &Declarator, ellipsis: Loc) {
        let anonymous = if pd.name.is_some() { "0" } else { "1" };
        let e =
            self.s.diag(DiagId::parse_misplaced_ellipsis_in_declaration, ellipsis).arg(anonymous);
        self.emit(e);
    }

    /// [dcl.fct]/3 (P3176): the varargs `...` at `ellipsis` follows a
    /// parameter that declares, or looks like it was meant to declare, a
    /// function parameter pack (`Ts......`): clang's
    /// `-Wambiguous-ellipsis` with a note at the pack's own `...` (or
    /// where it would go) and the insert-a-comma note.
    fn misplaced_ellipsis_vararg(&mut self, pd: &Declarator, ellipsis: Loc) {
        let mut w = self
            .s
            .diag(DiagId::parse_misplaced_ellipsis_vararg, ellipsis)
            .arg(if pd.ellipsis.is_some() { "1" } else { "0" });
        let note = if let Some(at) = pd.ellipsis {
            self.s.diag(DiagId::note_misplaced_ellipsis_vararg_existing_ellipsis, at)
        } else {
            let (sel, at) = pd.name.map_or(("1", pd.loc), |(_, at)| ("0", at));
            self.s.diag(DiagId::note_misplaced_ellipsis_vararg_add_ellipsis, at).arg(sel)
        };
        w = w.with_note(note);
        let w =
            w.with_note(self.s.diag(DiagId::note_misplaced_ellipsis_vararg_add_comma, ellipsis));
        self.emit(w);
    }

    /// The placeholders of parameter `ds pd` (which started at `start`):
    /// an abbreviated function template's invented parameter, or the
    /// misplaced-placeholder error ([dcl.fct]/22); `fn_decl` as
    /// [`is_function_declaration_clause`] says, `qualifier` the function
    /// declarator's.
    fn param_placeholders(
        &mut self,
        ds: &mut DeclSpec,
        pd: &mut Declarator,
        start: Loc,
        fn_decl: bool,
        site: DeclSite,
        qualifier: Option<DeclId>,
    ) {
        let decltype_auto = ds.base == TypeSpecKind::DecltypeAuto;
        // GNU `__auto_type` invents no template parameter: as
        // `decltype(auto)`, it is never a parameter's type.
        let gnu = ds.base == TypeSpecKind::GnuAutoType;
        let placeholder = ds.base == TypeSpecKind::Auto;
        // A decl-specifier `auto` of a declarator with a trailing
        // return type is that function type's `auto`, not a
        // placeholder for the parameter ([dcl.fct]/2, /22).
        let trailing =
            pd.chunks.iter().any(|c| matches!(c, Chunk::Function { trailing: Some(_), .. }));
        let at = ds.type_loc.unwrap_or(start);
        if (placeholder || decltype_auto || gnu) && !ds.invalid && !trailing {
            if let Some(why) = self.s.param_placeholder_site(decltype_auto || gnu, fn_decl, site) {
                let kw = match ds.base {
                    TypeSpecKind::Auto => AutoKeyword::Auto,
                    TypeSpecKind::DecltypeAuto => AutoKeyword::DecltypeAuto,
                    _ => AutoKeyword::GnuAutoType,
                };
                let int = self.s.act_on_misplaced_param_placeholder(at, kw, why);
                ds.auto_constraint = None;
                ds.base = TypeSpecKind::Named;
                ds.named = Some(int);
            } else {
                // An abbreviated function template's invented
                // parameter ([dcl.fct]/22).
                self.s.reject_placeholder_restrict(ds);
                let constraint = ds.auto_constraint.take().map(|(c, a)| (c, a, ds.constraint_loc));
                let pname = pd.name.map(|(n, _)| n);
                let ty = self.s.act_on_invented_template_param(
                    at,
                    pd.ellipsis.is_some(),
                    constraint,
                    pname,
                    qualifier,
                );
                self.s.note_invented_constraint_span(ds.constraint_refs);
                ds.base = TypeSpecKind::Named;
                ds.named = Some(ty);
            }
        }
        if trailing && !ds.invalid {
            self.trailing_return_placeholders(pd, at, fn_decl, site, qualifier);
        }
    }

    /// The placeholder in a trailing return type of parameter declarator
    /// `pd` (clang's `GetFullTypeForDeclarator`): `decltype(auto)` and an
    /// `auto` of a clause that declares no function are reported at the
    /// decl-specifier `at` and become `int`; any other `auto` is replaced
    /// by an invented template parameter ([dcl.fct]/22: `void f(auto (*p)()
    /// -> auto)` is an abbreviated function template). Only placeholders
    /// under pointer and reference declarators are rewritten.
    fn trailing_return_placeholders(
        &mut self,
        pd: &mut Declarator,
        at: Loc,
        fn_decl: bool,
        site: DeclSite,
        qualifier: Option<DeclId>,
    ) {
        let pname = pd.name.map(|(n, _)| n);
        let pack = pd.ellipsis.is_some();
        let cloc = pd.trailing_constraint;
        let crefs = pd.trailing_constraint_refs;
        for c in &mut pd.chunks {
            let Chunk::Function { trailing: Some((t, tloc)), .. } = c else { continue };
            let Some((decltype_auto, constraint)) = self.s.trailing_return_placeholder(*t) else {
                continue;
            };
            let with = if let Some(why) =
                self.s.param_placeholder_site(decltype_auto, fn_decl, site)
            {
                let kw = if decltype_auto { AutoKeyword::DecltypeAuto } else { AutoKeyword::Auto };
                self.s.act_on_misplaced_param_placeholder(at, kw, why)
            } else {
                let constraint = constraint.map(|(c, a)| (c, a, cloc));
                let loc = if tloc.is_valid() { *tloc } else { at };
                let constrained = constraint.is_some();
                let ty =
                    self.s.act_on_invented_template_param(loc, pack, constraint, pname, qualifier);
                if constrained {
                    self.s.note_invented_constraint_span(crefs);
                }
                ty
            };
            *t = self.s.replace_trailing_return_placeholder(*t, with);
        }
    }

    /// `= initializer-clause` after a parameter-declaration
    /// ([dcl.fct.default]/1). At the `=`.
    fn parse_default_argument(&mut self, p: &mut ParamInfo) {
        p.default_loc = self.loc();
        self.bump();
        // clang rejects a default argument that starts with `({` outright
        // (`err_stmt_expr_in_default_arg`), skipping to the next `,`/`)`.
        if self.at(Punct::LParen) && self.peek_is(1, Punct::LBrace) {
            self.error_here(DiagId::parse_stmt_expr_in_default_arg);
            p.invalid = true;
            self.skip_until(&[Punct::Comma, Punct::RParen], true, false);
            return;
        }
        // clang 19 corrects a default argument's delayed typos before it
        // converts it to the parameter type (WP-408).
        let typos = self.begin_typo_correction();
        let mark = self.s.enter_default_init();
        // A read scope and extent (spec/ast.md §18.14.11, WP-5078, WP-5095):
        // the parameter's bit; for a templated function, kept on the parameter
        // alone so calls passing an explicit argument are not over-charged.
        let observed = !self.s.in_template() || p.decl.is_none();
        let reads =
            self.s.begin_part_extent_reads(kiln_sema::PartRead::DefaultArg, p.decl, observed);
        let init = if self.at(Punct::LBrace) {
            self.parse_init_list().ok().map(Initializer::List)
        } else {
            self.parse_assignment_expr().map(Initializer::Expr)
        };
        self.correct_typos(typos, init.is_some());
        if let Some(init) = init {
            self.s.act_on_param_default_init(p, init);
            self.s.end_part_extent_reads(reads, kiln_sema::PartRead::DefaultArg, p.decl);
            let arg = match p.default_arg {
                DefaultArg::Parsed(e) if !p.invalid => Some(e),
                _ => None,
            };
            self.s.exit_default_init(mark, arg);
        } else {
            self.s.end_part_extent_reads(reads, kiln_sema::PartRead::DefaultArg, p.decl);
            self.s.exit_default_init(mark, None);
            p.invalid = true;
            self.skip_until(&[Punct::Comma, Punct::RParen], false, false);
        }
    }

    /// cv- and ref-qualifiers, the exception specification and trailing
    /// return type after a parameter list ([dcl.fct]/1, [dcl.decl]/4).
    /// The exception specification is returned (`ExcSpec::None` when
    /// absent); for a delayable member declarator (see
    /// [`Self::parse_function_suffix`]) a parenthesized one is saved in
    /// `late_fn` and `d.late_noexcept` set instead (spec/parse.md §2.4).
    /// A second specification ends the declarator (clang then expects a
    /// function body).
    fn parse_function_qualifiers(
        &mut self,
        d: &mut Declarator,
        delayable: bool,
    ) -> (ExcSpec, Quals, RefQual, Option<(QualType, Loc)>) {
        // C has none of them (clang `ParseFunctionDeclarator` parses them
        // only in C++): a `const` after a K&R declarator starts its
        // declaration list (C17 6.9.1p6).
        if self.s.is_c() {
            return (ExcSpec::default(), Quals::NONE, RefQual::None, None);
        }
        let mut exc = None;
        let mut quals = Quals::NONE;
        let mut ref_qual = RefQual::None;
        let mut trailing = None;
        let record_fn_refs = d.chunks.is_empty() && self.s.ast.written_refs.subst_keys_on();
        loop {
            let loc = self.loc();
            match self.kw() {
                // GNU `__restrict` is a method qualifier too: `this` is
                // then a restrict pointer (clang `ParseTypeQualifierListOpt`
                // in `ParseFunctionDeclarator`).
                Some(k @ (Kw::Const | Kw::Volatile | Kw::Restrict))
                    if exc.is_none() && ref_qual == RefQual::None =>
                {
                    let (q, sp, slot) = match k {
                        Kw::Const => (Quals::CONST, "const", 0),
                        Kw::Volatile => (Quals::VOLATILE, "volatile", 1),
                        _ => (Quals::RESTRICT, "restrict", 3),
                    };
                    self.bump();
                    if d.chunks.is_empty() {
                        d.fn_qual_locs[slot].get_or_insert(loc);
                    }
                    if quals.contains(q) {
                        let diag = self.s.diag(DiagId::parse_duplicate_decl_spec, loc).arg(sp);
                        self.emit(diag);
                    }
                    quals |= q;
                }
                // A clang nullability keyword after the parameter list is
                // parsed and dropped (clang keeps it on the declarator's
                // method qualifiers, outside the type); only the
                // "cannot have '' qualifier" checks see it.
                Some(k)
                    if exc.is_none()
                        && ref_qual == RefQual::None
                        && nullability_kw(k).is_some() =>
                {
                    self.bump();
                    if d.chunks.is_empty() {
                        d.fn_nullability.get_or_insert(loc);
                    }
                }
                Some(Kw::Noexcept | Kw::Throw) if exc.is_none() => {
                    if delayable && self.late_fn.delay_noexcept && self.peek_is(1, Punct::LParen) {
                        d.late_noexcept = Some(loc);
                        self.late_fn.noexcept = Some(self.capture_exception_spec());
                        exc = Some(ExcSpec::None);
                    } else {
                        exc = Some(self.parse_immediate_exception_spec(d, quals, record_fn_refs));
                    }
                    // [except.spec]/2 (C++14): no exception specification
                    // in a typedef or alias-declaration (clang
                    // `err_exception_spec_in_typedef`; the type keeps it).
                    let alias = d.site == DeclSite::Alias;
                    if self.std < Std::Cxx17 && (d.typedef || alias) {
                        let e = self
                            .s
                            .diag(DiagId::sema_exception_spec_in_typedef, loc)
                            .arg(u8::from(alias));
                        self.emit(e);
                    }
                }
                _ if exc.is_none()
                    && ref_qual == RefQual::None
                    && (self.at(Punct::Amp) || self.at(Punct::AmpAmp)) =>
                {
                    ref_qual = if self.at(Punct::Amp) { RefQual::LValue } else { RefQual::RValue };
                    if d.chunks.is_empty() {
                        d.fn_qual_locs[2] = Some(loc);
                    }
                    self.bump();
                }
                _ if self.at(Punct::Arrow) && trailing.is_none() => {
                    self.bump();
                    // A failed type-id was diagnosed: the declarator is
                    // invalid.
                    let ret_lo = if record_fn_refs { self.s.written_ref_len() } else { 0 };
                    let ty = self.parse_trailing_return_type(d, quals);
                    if record_fn_refs {
                        d.trailing_return_refs = Some((ret_lo, self.s.written_ref_len()));
                    }
                    trailing = Some((ty, loc));
                    return (exc.unwrap_or_default(), quals, ref_qual, trailing);
                }
                _ => return (exc.unwrap_or_default(), quals, ref_qual, trailing),
            }
        }
    }

    fn parse_immediate_exception_spec(
        &mut self,
        d: &mut Declarator,
        quals: Quals,
        record_fn_refs: bool,
    ) -> ExcSpec {
        let exc_lo = if record_fn_refs { self.s.written_ref_len() } else { 0 };
        let this =
            !d.friend && self.s.act_on_start_this_scope(d.ctx == DeclaratorContext::Member, quals);
        // A read scope and extent (spec/ast.md §18.14.11, WP-5078, WP-5095):
        // the function's bit, once it is declared.
        let reads = self.s.begin_part_extent_reads(kiln_sema::PartRead::ExceptionSpec, None, true);
        let spec = self.parse_exception_spec();
        if self.s.end_part_extent_reads(reads, kiln_sema::PartRead::ExceptionSpec, None)
            && d.chunks.is_empty()
        {
            d.noexcept_read_missed = true;
        }
        self.s.act_on_end_this_scope(this);
        if record_fn_refs {
            d.noexcept_refs = Some((exc_lo, self.s.written_ref_len()));
        }
        spec
    }

    /// The type-id of a trailing return type, after `->`, with `this` in
    /// scope for a member function ([expr.prim.this]/2).
    fn parse_trailing_return_type(&mut self, d: &mut Declarator, quals: Quals) -> QualType {
        // [expr.prim.this]/2: `this` may appear in a member
        // function's trailing return type; a friend is no
        // member (clang's `InitCXXThisScopeForDeclaratorIfRelevant`).
        let this =
            !d.friend && self.s.act_on_start_this_scope(d.ctx == DeclaratorContext::Member, quals);
        // A static member function may not use it
        // ([expr.prim.this]/3): the first use is kept for the
        // declaration, which knows (WP-1572).
        let watch = this.then(|| self.s.act_on_start_this_watch());
        self.type_id_constraint = Loc::INVALID;
        self.type_id_constraint_refs = None;
        let mark = self.s.lambda_mark();
        let tloc = self.loc();
        let mut ty = self.parse_type_id_no_ctad().unwrap_or(QualType::ERROR);
        if self.s.gnu_auto_type_return_check(ty, tloc) {
            ty = QualType::ERROR;
        }
        self.s.act_on_trailing_return_type(ty, mark);
        if !d.trailing_constraint.is_valid() {
            d.trailing_constraint = self.type_id_constraint;
            d.trailing_constraint_refs = self.type_id_constraint_refs;
        }
        if let Some(w) = watch {
            let used = self.s.act_on_end_this_watch(w);
            d.this_use = d.this_use.or(used);
        }
        self.s.act_on_end_this_scope(this);
        ty
    }

    /// noexcept-specifier ([except.spec]/1): `noexcept`,
    /// `noexcept ( constant-expression )`, or the dynamic `throw ( )` /
    /// `throw ( type-id-list )` (C++17 removed the latter; it is
    /// diagnosed by Sema). At the `noexcept` or `throw` keyword.
    pub(crate) fn parse_exception_spec(&mut self) -> ExcSpec {
        // Part of a function type, also when replayed after its class
        // (spec/ast.md §18.12.8).
        self.in_mangled_type(Self::parse_exception_spec_in)
    }

    fn parse_exception_spec_in(&mut self) -> ExcSpec {
        let is_throw = self.at_kw(Kw::Throw);
        let loc = self.bump().span.lo;
        if is_throw {
            let Some(open) = self.eat(Punct::LParen) else {
                let d = self
                    .s
                    .diag(DiagId::parse_expected_after, self.expected_loc())
                    .arg("'throw'")
                    .arg("'('");
                self.emit(d);
                return ExcSpec::None;
            };
            let mut types = Vec::new();
            let mut ok = true;
            while !self.at(Punct::RParen) && !self.at_eof() {
                let begin = self.loc();
                let Some(t) = self.parse_type_id() else {
                    ok = false;
                    self.skip_until(&[Punct::RParen], false, false);
                    break;
                };
                // `throw(Ts...)`: a pack expansion ([except.spec]/1 as of
                // C++14, [temp.variadic]/5), expanded on substitution.
                let t = match self.eat(Punct::Ellipsis) {
                    Some(l) => self.s.act_pack_expansion_type(t, l),
                    None => t,
                };
                types.push((t, begin));
                if self.eat(Punct::Comma).is_none() {
                    break;
                }
            }
            let rparen = self.expect_closing(Punct::RParen, Punct::LParen, open);
            return self.s.act_on_dynamic_exception_spec(&types, ok, loc, rparen);
        }
        let Some(open) = self.eat(Punct::LParen) else {
            return ExcSpec::BasicNoexcept;
        };
        let start = self.loc();
        let Some(e) = self.parse_constant_expr() else {
            self.skip_until(&[Punct::RParen], false, true);
            return ExcSpec::None;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        self.s.act_on_noexcept_spec(e, loc, start)
    }

    /// type-id ([dcl.name]).
    pub(crate) fn parse_type_id(&mut self) -> Option<QualType> {
        self.parse_type_id_into(None, DeclSite::Plain)
    }

    /// [`Self::parse_type_id`] together with the type-specifier's [`TypeHead`].
    pub(crate) fn parse_type_id_headed(
        &mut self,
    ) -> Option<(QualType, Option<kiln_sema::performer::TypeHead>)> {
        self.parse_type_id_into_headed(None, DeclSite::Plain)
    }

    /// A type-id whose class or enumeration definition is parsed and then
    /// rejected by its declarator (`sizeof`, `alignof`, a C-style cast:
    /// clang parses these with `DSC_normal`; [`TagSite::TypeId`]), together
    /// with the type-specifier's [`TypeHead`].
    pub(crate) fn parse_type_id_checked_headed(
        &mut self,
    ) -> Option<(QualType, Option<kiln_sema::performer::TypeHead>)> {
        self.next_tag_site = Some(TagSite::TypeId);
        self.parse_type_id_into_headed(None, DeclSite::Plain)
    }

    /// A type-id where clang's parser forms no placeholder for a deduced
    /// class type (a trailing return type, a template argument;
    /// [dcl.type.class.deduct]/2): a class template name alone lacks its
    /// arguments.
    pub(crate) fn parse_type_id_no_ctad(&mut self) -> Option<QualType> {
        // A trailing return type admits no class-specifier.
        self.next_tag_site = Some(TagSite::NoDefinition);
        self.parse_type_id_into(None, DeclSite::NoDeduction)
    }

    /// A type-id whose vector attributes in the decl-specifiers
    /// (`int __attribute__((ext_vector_type(4)))`) move to `out`, as clang
    /// `ParseTypeName`'s `Attrs` hands them to an alias-declaration;
    /// without `out` they modify the decl-specifier type (a cast, `sizeof`,
    /// a template argument; clang `processTypeAttrs`).
    pub(crate) fn parse_type_id_into(
        &mut self,
        out: Option<&mut Vec<AttrId>>,
        site: DeclSite,
    ) -> Option<QualType> {
        self.parse_type_id_full(out, site).map(|p| p.ty)
    }

    /// [`Self::parse_type_id_into`] together with the type-specifier's [`TypeHead`].
    pub(crate) fn parse_type_id_into_headed(
        &mut self,
        out: Option<&mut Vec<AttrId>>,
        site: DeclSite,
    ) -> Option<(QualType, Option<kiln_sema::performer::TypeHead>)> {
        self.parse_type_id_full(out, site).map(|p| (p.ty, p.type_head))
    }

    fn parse_type_id_full(
        &mut self,
        out: Option<&mut Vec<AttrId>>,
        site: DeclSite,
    ) -> Option<ParsedTypeId> {
        // A type (spec/ast.md §18.12.8).
        self.in_mangled_type(|p| p.parse_type_id_full_in(out, site))
    }

    fn parse_type_id_full_in(
        &mut self,
        out: Option<&mut Vec<AttrId>>,
        site: DeclSite,
    ) -> Option<ParsedTypeId> {
        let warn_mode = !std::mem::take(&mut self.named_cast_type_id);
        let keep_attrs = self.type_id_attrs.take();
        let mut ds = self.parse_decl_specifiers(DeclaratorContext::TypeName);
        if let Some(mut kept) = keep_attrs {
            kept.extend(ds.attrs.iter().copied());
            self.type_id_attrs = Some(kept);
        }
        if let Some(out) = out {
            // An address space stays: a type attribute, it qualifies the
            // decl-specifier type (`using P = int __attribute__((
            // address_space(1))) *;` points into the space; WP-1812).
            let ast = &self.s.ast;
            let is_vec = |a: &AttrId| {
                let k = ast.attrs.get(*a).kind;
                k.is_vector_type() && k != AttrKind::ADDRESS_SPACE
            };
            out.extend(ds.attrs.iter().copied().filter(is_vec));
            ds.attrs.retain(|a| !is_vec(a));
        }
        if !ds.has_type_specifier() {
            // `using A = S::nope;`, `template<class T = S::nope>`: where
            // only a type can be, a qualified name that names no type is
            // the lookup error ("no type named 'nope' in 'S'"; clang's
            // `DiagnoseUnknownTypeName` from `ParseTypeName`), not a syntax
            // error, and the type-id goes on with an invalid type.
            if matches!(site, DeclSite::Alias | DeclSite::TypeParamDefault)
                && self.qualified_non_type_here()
            {
                let loc = self.name_begin();
                self.unknown_qualified_type_spec(&mut ds, loc);
            } else {
                self.error_here(DiagId::parse_expected_type);
                return None;
            }
        }
        let mut d = Declarator::new(DeclaratorContext::TypeName, self.loc());
        d.site = site;
        self.parse_declarator_in_group(&ds, &mut d);
        let base = self.s.type_from_declspec(&ds);
        let base = self.s.apply_type_id_vector_attrs(base, &ds, warn_mode);
        (self.type_id_constraint, self.type_id_constraint_refs) =
            if ds.auto_constraint.is_some() && ds.constraint_loc.is_valid() {
                (ds.constraint_loc, ds.constraint_refs)
            } else {
                (d.trailing_constraint, d.trailing_constraint_refs)
            };
        if ds.type_error || ds.tag_rejected {
            // "unknown type name" or "cannot be defined in" was reported:
            // the type-id is clang's invalid type, so a cast or trait of it
            // says nothing more (WP-186, WP-946).
            return Some(ParsedTypeId {
                ty: QualType::ERROR,
                declared_tag: None,
                anon_tag: None,
                type_head: None,
            });
        }
        // Set after the declarator's own type-ids were parsed.
        self.type_id_spec_loc = ds.type_loc.unwrap_or(Loc::INVALID);
        let ty = self.s.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), &d);
        // A calling convention among the decl-specifiers applies to the
        // function type as one after the declarator does (clang
        // `distributeFunctionTypeAttrFromDeclSpec`; WP-1745).
        let ast = &self.s.ast;
        let mut attrs: Vec<AttrId> = ds
            .attrs
            .iter()
            .copied()
            .filter(|&a| ast.attrs.get(a).kind == AttrKind::CALLING_CONV)
            .collect();
        attrs.extend(d.attrs.iter().copied());
        let ty = self.s.act_on_type_id_decl_attrs(ty, &attrs);
        let ty = self.s.check_qualified_fn_type(ty, &ds, &d);
        let declared_tag = ds.tag.filter(|_| ds.tag_declares);
        let anon_tag = declared_tag
            .filter(|_| {
                d.chunks.is_empty()
                    && ds.cv.is_empty()
                    && ds.atomic_qual.is_none()
                    && ds.nullability.is_empty()
                    && ty.quals().is_empty()
            })
            .map(|t| (t, ds.keyword));
        Some(ParsedTypeId { ty, declared_tag, anon_tag, type_head: ds.type_head })
    }

    /// Whether the current token starts a name qualified by a
    /// non-dependent class or namespace in which it names no type
    /// ([`Parser::unknown_qualified_type_spec`] reports it).
    fn qualified_non_type_here(&self) -> bool {
        let start = self.pos();
        match self.scan_name(start) {
            Some((end, NameClass::Undeclared, _)) => {
                end > start + 1
                    && (self.unresolved_scope_name(start) || self.incomplete_scope_name(start))
            }
            Some((end, NameClass::Value(_), _)) => {
                self.nontype_scope_name(start)
                    && Self::punct_of(self.tok_at(end)) != Some(Punct::Less)
            }
            _ => false,
        }
    }

    /// True if a type-id starts at token index `i`.
    pub(crate) fn is_type_id_start(&self, i: usize) -> bool {
        let t = self.tok_at(i);
        match self.kw_of(t) {
            Some(k) => is_type_specifier_kw(k),
            None => {
                (self.ident_of(t).is_some() || t.kind == TokKind::Punct(Punct::ColonColon))
                    && matches!(self.scan_name(i), Some((_, NameClass::Type(..), _)))
            }
        }
    }

    // -- simple declarations ------------------------------------------------------------

    /// Whether a declarator in `ctx` with storage class `storage` may take
    /// a parenthesized initializer, so `T x(...)` is tentatively parsed
    /// as a possible variable (clang's `mayHaveDirectInit`).
    /// A new declarator of a simple-declaration with decl-specifiers `ds`
    /// in context `ctx`, before its first token.
    fn group_declarator(&self, ctx: DeclaratorContext, ds: &DeclSpec) -> Declarator {
        let mut d = Declarator::new(ctx, self.loc());
        d.direct_init = Self::may_have_direct_init(ctx, ds.storage);
        d.typedef = ds.is_typedef();
        d.typed = ds.has_type_specifier();
        d
    }

    fn may_have_direct_init(ctx: DeclaratorContext, storage: Option<(StorageSpec, Loc)>) -> bool {
        match storage {
            Some((StorageSpec::Typedef, _)) => false,
            Some((StorageSpec::Extern, _)) => ctx == DeclaratorContext::File,
            _ => matches!(
                ctx,
                DeclaratorContext::File | DeclaratorContext::Block | DeclaratorContext::ForInit
            ),
        }
    }

    /// The initializer form the current token starts, if any. Before
    /// C++11 a `{` starts none (clang `ParseDeclarationAfterDeclarator`
    /// takes a braced-init-list only in C++11): the declaration ends
    /// there with "expected ';' at end of declaration" and the braces are
    /// skipped (`S b[n]{};` at `-std=c++98`, WP-1512).
    fn init_style_here(&self) -> Option<InitStyle> {
        match Self::punct_of(self.tok()) {
            Some(Punct::Equal) => Some(InitStyle::C),
            Some(Punct::LParen) => Some(InitStyle::Call),
            Some(Punct::LBrace) if self.s.is_c() || self.std >= Std::Cxx11 => Some(InitStyle::List),
            _ => None,
        }
    }

    /// The initializer of declarator `d` (declared as `v`) and its
    /// semantic action. `Err` when the declaration cannot continue.
    fn parse_declarator_initializer(
        &mut self,
        d: &Declarator,
        v: Option<DeclId>,
        ds_place: Option<kiln_sema::performer::Performer>,
    ) -> Result<(), ()> {
        // The initializer of a qualified declarator-id is in the scope of
        // its qualifier ([basic.scope.class]/1).
        let entered = match (v, d.qualifier) {
            (Some(v), Some(_)) => self.s.act_on_enter_decl_initializer(v),
            _ => 0,
        };
        // The initializer, with its conversions, is potentially evaluated.
        let quiet = self.s.enter_var_initializer(v, d.init_style.is_some());
        // clang 19 corrects the initializer's delayed typos with the
        // initialization as the filter: a correction stands only if the
        // variable can be initialized from it (`int (*p)(int) = val<int>;`
        // is corrected to `::val`, `long (*q)(int) = val<int>;` is not,
        // WP-399).
        let typos = (self.s.clang_compat < 22).then(|| self.s.begin_delayed_typos());
        let outer_invalid = std::mem::replace(&mut self.expr_invalid, false);
        let init_wmark = self.s.ast.written_refs.len() as u32;
        let reads = self.s.begin_written_var_init_reads(v);
        let init = self.parse_initializer(d.init_style, d.is_function_declarator());
        // clang's `ParseDeclarationAfterDeclaratorAndAttributes`: an
        // invalid `= expression` (`ExprError`, `expr_invalid`) skips to
        // the next declarator's `,` or the `;`, with no "expected ';'"
        // for what is left of it (`int q = 1 + v<S>{};`).
        if std::mem::replace(&mut self.expr_invalid, outer_invalid)
            && d.init_style == Some(InitStyle::C)
            && matches!(init, Ok(Some(Initializer::Expr(_))))
        {
            self.skip_until(&[Punct::Comma], true, false);
        }
        self.s.act_on_exit_declarator_scope(entered);
        // clang 19's `AddInitializerToDecl` corrects an undeduced
        // variable's initializer before deducing, with no filter
        // (`decltype(auto) z = val<int>;`, WP-408).
        let typos = match (typos, v) {
            (Some(m), Some(v)) if self.s.has_undeduced_type(v) => {
                self.s.flush_delayed_typos(m);
                None
            }
            (t, _) => t,
        };
        let r = self.finish_declarator_initializer(d, v, init, ds_place);
        if let Some(v) = v {
            self.s.end_var_init_reads(reads, v);
        }
        if r.is_ok()
            && let Some(v) = v
        {
            self.s.note_var_init_region(v, init_wmark);
        }
        if let Some(m) = typos {
            self.s.end_delayed_typos(m);
        }
        self.s.exit_var_initializer(quiet);
        r
    }

    /// The semantic action of declarator `d`'s parsed initializer `init`.
    fn finish_declarator_initializer(
        &mut self,
        d: &Declarator,
        v: Option<DeclId>,
        init: Result<Option<Initializer>, ()>,
        ds_place: Option<kiln_sema::performer::Performer>,
    ) -> Result<(), ()> {
        match init {
            Ok(init) => {
                self.s.with_selection_place(ds_place, |s| match (v, init) {
                    (Some(v), Some(i)) => s.act_on_init(v, i),
                    (Some(v), None) => s.act_on_uninit(v),
                    _ => {}
                });
                Ok(())
            }
            // A malformed braced-init-list without `=` was skipped
            // through its `}` (clang's `ParseBraceInitializer`), a
            // malformed expression-list through its `)` (clang's
            // `ParseDeclarationAfterDeclaratorAndAttributes`: `void
            // f4(=) {}`); the declaration continues, so a missing `;` is
            // reported.
            Err(())
                if matches!(
                    d.init_style,
                    Some(InitStyle::List | InitStyle::Call | InitStyle::ParenList)
                ) =>
            {
                Ok(())
            }
            Err(()) => Err(()),
        }
    }

    /// simple-declaration or function-definition ([dcl.pre], [dcl.fct.def]):
    /// returns the declarations made (including a tag the decl-specifiers
    /// declare), for a declaration statement.
    pub(crate) fn parse_simple_declaration(
        &mut self,
        ctx: DeclaratorContext,
        allow_fn_def: bool,
    ) -> Vec<DeclId> {
        // [class.access]/7: the names in the decl-specifiers and the first
        // declarator are checked in the context of the declared entity
        // (`A::I A::f()`, a befriended `A::I g(A::I)`; clang's
        // `ParsingDeclSpec`), together with those of a template head.
        let level = match self.template_delay_level.take() {
            Some(l) => l,
            None => self.s.delayed_access_level(),
        };
        let delay_in_fn = matches!(ctx, DeclaratorContext::Block | DeclaratorContext::ForInit)
            && match self.kw() {
                Some(
                    Kw::Const
                    | Kw::Volatile
                    | Kw::Restrict
                    | Kw::Static
                    | Kw::Extern
                    | Kw::ThreadLocal
                    | Kw::Register
                    | Kw::Mutable
                    | Kw::Inline
                    | Kw::Constexpr
                    | Kw::Constinit
                    | Kw::Typedef,
                ) => true,
                Some(Kw::Signed | Kw::Unsigned | Kw::Short | Kw::Long) => {
                    !self.peek_is(1, Punct::LParen)
                }
                _ => false,
            };
        self.s.begin_delayed_access_with_fn_depr(delay_in_fn);
        let decls = self.parse_simple_declaration_delayed(ctx, allow_fn_def, level);
        self.s.end_delayed_access_to(level, None);
        decls
    }

    /// The leading C++11 attribute-specifier-seq of a declaration
    /// without declarators (`[[nodiscard]] struct S { };`, `[[x]] int;`)
    /// would appertain to no entity ([dcl.pre]/5): at namespace scope,
    /// before a class or enum specifier, clang reports `misplaced
    /// attributes; expected attributes here` after the class-key, where
    /// they would appertain to the class ([class.pre]/1, [dcl.enum]/1;
    /// at compat 22 after the `class`/`struct` of a scoped enum),
    /// and otherwise `an attribute list cannot appear here` at their
    /// start; at block scope always the latter. They are dropped. (In
    /// a class they reach [`Sema::act_on_decl_spec_only`], which warns.)
    fn prohibit_free_standing_lead_attrs(&mut self, ds: &mut DeclSpec, ctx: DeclaratorContext) {
        let Some(at) = ds.lead_cxx11 else { return };
        if ds.is_empty() && ds.tag.is_none() {
            // An attribute-declaration ([dcl.pre]/10).
            return;
        }
        let key_len = match ds.keyword {
            TagKeyword::Struct => 6,
            TagKeyword::Class | TagKeyword::Union => 5,
            TagKeyword::Enum => 4,
            _ => 0,
        };
        match ctx {
            DeclaratorContext::File if ds.tag.is_some() && key_len > 0 => {
                // clang 22 inserts after `enum class` / `enum struct`.
                let fix = match ds.scoped_key_end {
                    Some(e) if self.s.clang_compat >= 22 => e,
                    _ => ds.type_loc.unwrap_or(at).with_offset(key_len),
                };
                self.s.error(DiagId::parse_attributes_misplaced, fix);
            }
            DeclaratorContext::File | DeclaratorContext::Block => {
                self.s.error(DiagId::parse_attributes_not_allowed, at);
            }
            _ => return,
        }
        Self::drop_lead_cxx11(&self.s.ast.attrs, ds);
    }

    /// Drops the C++11 attributes (`[[...]]`, `alignas`) of `ds`, whose
    /// leading attribute-specifier-seq was reported.
    pub(crate) fn drop_lead_cxx11(attrs: &kiln_ast::attr::AttrArena, ds: &mut DeclSpec) {
        ds.attrs
            .retain(|&a| !matches!(attrs.get(a).syntax, AttrSyntax::Cxx11 | AttrSyntax::Keyword));
        ds.lead_cxx11 = None;
    }

    /// True at a declarator that may follow an empty decl-specifier-seq
    /// in context `ctx`: a special member's, or at namespace scope `y;`,
    /// a declarator without a type declared as an invalid `int` (clang's
    /// `err_missing_type_specifier`).
    fn at_declarator_without_specifiers(&mut self, ctx: DeclaratorContext) -> bool {
        self.at_special_declarator(ctx, false)
            || (ctx == DeclaratorContext::File
                && (self.at_implicit_int_declarator()
                    || self.at_qualified_implicit_int_declarator()))
    }

    /// At namespace scope, a qualified name for which lookup finds a
    /// non-type or nothing (`R::f(1);`, `R::f;`, `R::h(int);`), followed
    /// by what clang's `ParseImplicitInt` takes as the rest of a
    /// declarator with no type: `;` `=` `,` `[` `{` `asm`, or a `(` that
    /// cannot start a declarator (else the name was meant as a type,
    /// [`Self::qualified_unknown_type_follows`]). The name is the
    /// declarator-id of an invalid `int` declaration, after "a type
    /// specifier is required" (WP-411).
    pub(crate) fn at_qualified_implicit_int_declarator(&self) -> bool {
        let i = self.pos();
        let Some((end, false, class, _, Some(q))) = self.scan_name_qual_at(i) else {
            // A qualifier component that names no scope (`Und::f();`):
            // the declarator's qualifier reports it.
            return self.not_a_scope_name(i).is_some_and(|end| self.implicit_int_follows(end));
        };
        if end <= i + 1
            || self.s.is_dependent_ctx(q)
            || !matches!(class, NameClass::Value(_) | NameClass::Undeclared)
        {
            return false;
        }
        self.implicit_int_follows(end)
    }

    /// Whether token `end`, after a qualified name, continues a declarator
    /// with no type ([`Self::at_qualified_implicit_int_declarator`]).
    pub(crate) fn implicit_int_follows(&self, end: usize) -> bool {
        match Self::punct_of(self.tok_at(end)) {
            Some(Punct::Semi | Punct::Equal | Punct::Comma | Punct::LSquare | Punct::LBrace) => {
                true
            }
            Some(Punct::LParen) => !self.declarator_may_start_at(end),
            _ => self.kw_of(self.tok_at(end)) == Some(Kw::Asm),
        }
    }

    /// [temp.explicit]/3: declarator `d` of an explicit instantiation
    /// (`function`: before a function body) is followed by a definition
    /// or initializer (`Sema::act_explicit_inst_with_definition`).
    fn explicit_inst_with_definition(
        &mut self,
        kind: Option<TemplateDeclKind>,
        d: &Declarator,
        function: bool,
    ) {
        if kind == Some(TemplateDeclKind::ExplicitInstantiation) {
            self.s.act_explicit_inst_with_definition(d, self.loc(), function);
        }
    }

    #[allow(clippy::too_many_lines, reason = "clang's ParseDeclGroup in its order")]
    fn parse_simple_declaration_delayed(
        &mut self,
        ctx: DeclaratorContext,
        allow_fn_def: bool,
        level: usize,
    ) -> Vec<DeclId> {
        let tmpl_kind = self.template_decl_kind.take();
        let ds_depr_mark = self.s.delayed_deprecation_mark();
        let start = self.pos();
        // The declaration's first token (spec/ast.md §19).
        let begin = self.ext_begin();
        // Each declarator claims the written names of the declaration
        // (spec/ast.md §18.3).
        let wmark = self.s.written_ref_mark();
        let mut ds = self.parse_decl_specifiers(ctx);
        let file_scope = ctx == DeclaratorContext::File;
        if file_scope {
            // Every declarator reads the decl-specifiers (spec/ast.md
            // §18.14.11, WP-5062).
            self.s.act_on_namespace_decl_specifiers();
        }
        let ds_place = self.s.performer_from_type_head(ds.type_head);
        let specs_end = self.ext_specs_end(start);
        let mut tmpl_group = self.template_group(tmpl_kind);
        let mut decls: Vec<DeclId> = ds.tag.filter(|_| ds.tag_declares).into_iter().collect();
        if self.at(Punct::Semi) {
            if ds.tag.is_some()
                && matches!(
                    tmpl_kind,
                    Some(
                        TemplateDeclKind::ExplicitSpecialization
                            | TemplateDeclKind::ExplicitInstantiation
                    )
                )
            {
                self.s.discard_delayed_deprecations_since(ds_depr_mark);
            }
            if ctx == DeclaratorContext::File
                && ds.is_empty()
                && ds.tag.is_none()
                && ds.attrs.is_empty()
                && self.pos() > start
            {
                // `[[]] [[]];`, `__attribute__(()) [[]];`: an
                // attribute-declaration whose specifiers are all empty
                // ([dcl.pre]/10) declares nothing, silently (clang 22,
                // GCC 16.1; WP-1466).
                self.bump();
                self.s.end_delayed_access_to(level, None);
                return decls;
            }
            self.prohibit_free_standing_lead_attrs(&mut ds, ctx);
            self.bump();
            decls.extend(self.s.act_on_decl_spec_only(&ds));
            if let (Some(m), Some(&d)) = (wmark, decls.first()) {
                self.s.claim_written_proto_params(m.decls, Some(d));
            }
            self.s.end_delayed_access_to(level, ds.tag);
            let group = Self::ext_group(&ds, &decls);
            self.ext_finish(&group, begin);
            return decls;
        }
        if ds.is_empty() && !self.at_declarator_without_specifiers(ctx) {
            self.error_here(self.expected_declarator_name_id());
            self.skip_to_semi();
            return decls;
        }
        let mut base_ty: Option<QualType> = None;
        // [dcl.spec.auto.general]/3, /8: checked at the end of the group.
        let mut group = self.s.group_after_specifiers(wmark);
        // [dcl.pre]/6 (clang's `BuildDeclaratorGroup`): a structured
        // binding declaration is alone in its group.
        let mut first_decomp: Option<(Loc, Option<DeclId>)> = None;
        let (mut declarators, mut restrict) = (0usize, None);
        let _ = self.s.take_declarator_type_invalid();
        let mut type_invalid = false;
        let mut semi_at = None;
        // The specializations and members the declarators of an explicit
        // instantiation of functions or variables named: each a written
        // declaration with its row (spec/ast.md §19.1; WP-2470).
        let mut named: Vec<DeclId> = Vec::new();
        loop {
            let mut d = self.group_declarator(ctx, &ds);
            // clang's `ParseDeclGroup`: a later init-declarator may begin
            // with GNU attributes, which belong to it alone
            // (`int a, __attribute__((unused)) b;`).
            d.attr_mark.0 = self.s.ast.clause_extents.attr_mark();
            let before_attrs = self.attr_serial;
            let before_other_attrs = self.other_attr_serial;
            if declarators > 0 {
                self.parse_declarator_gnu_attr_seq(&mut d);
            }
            let depr_mark = self.s.delayed_deprecation_mark();
            self.parse_declarator_in_group(&ds, &mut d);
            let mut decl_locus = self.prev_end();
            if tmpl_kind == Some(TemplateDeclKind::ExplicitSpecialization) {
                // Clang wraps `ParseDeclarator` of an explicit specialization
                // in `SuppressAccessChecks`, discarding delayed availability
                // diagnostics in the declarator (qualifier, template args,
                // parameters, trailing return type, exception spec, array
                // bounds) while preserving decl-specifier and body diagnostics.
                self.s.discard_delayed_deprecations_since(depr_mark);
            } else if tmpl_kind == Some(TemplateDeclKind::ExplicitInstantiation) {
                // Clang suppresses delayed availability diagnostics across
                // both decl-specifiers and declarator of an explicit
                // instantiation.
                self.s.discard_delayed_deprecations_since(ds_depr_mark);
            }
            let contracts = self.parse_requires_and_contract_specs(&mut d);
            self.set_declarator_end(&mut d);
            self.diagnose_virt_specifiers_outside_class(&d);
            let base = *base_ty.get_or_insert_with(|| self.group_base_type(&ds, &d));
            if self.parse_asm_label_and_gnu_attrs(&mut d, declarators, &mut restrict).is_err() {
                self.skip_until(&[], true, false);
                break;
            }
            d.attr_mark.1 = self.s.ast.clause_extents.attr_mark();
            d.had_attr_syntax = self.attr_serial != before_attrs;
            d.had_other_attr_syntax = self.other_attr_serial != before_other_attrs;
            if !d.has_name() {
                if !d.invalid {
                    self.error_here(self.expected_declarator_name_id());
                }
                // clang's `SkipMalformedDecl`: a braced group ends the
                // declaration (`extern "C++" { ... }` at block scope).
                self.skip_malformed_decl();
                return decls;
            }
            // A function definition has no asm label: after one, `{` is
            // an initializer (clang's order of checks:
            // `isDeclarationAfterDeclarator`, `isStartOfFunctionDefinition`).
            if declarators == 0 && d.is_function_declarator() && d.asm_label.is_none() {
                if allow_fn_def {
                    let before_knr = self.pos();
                    self.parse_knr_definition_params(&mut d);
                    if self.pos() > before_knr {
                        decl_locus = self.prev_end();
                    }
                }
                if allow_fn_def && self.at_function_definition_start() {
                    self.explicit_inst_with_definition(tmpl_kind, &d, true);
                    let n = decls.len();
                    let made = self.parse_function_definition_after_declarator(
                        &ds,
                        (base, ds_place),
                        &mut d,
                        &mut decls,
                        level,
                        contracts,
                    );
                    self.note_declarator_ref(made, &d);
                    self.s.claim_written_refs(wmark, decls.last().copied());
                    if decls.len() > n {
                        self.ext_locus(decls.last().copied(), decl_locus);
                        self.ext_declarator(decls.last().copied(), &d, specs_end);
                    }
                    let group = Self::ext_group(&ds, &decls);
                    self.ext_finish(&group, begin);
                    return decls;
                }
                if !allow_fn_def && self.at(Punct::LBrace) {
                    self.error_here(DiagId::parse_function_definition_not_allowed);
                    self.skip_unsupported_declaration();
                    return decls;
                }
                if self.missing_fn_body(ctx) {
                    return decls;
                }
            }
            self.knr_ident_list_outside_definition(&d);
            // clang's `ParseDeclGroup`: a later declarator of a
            // decl-specifier that named no type is parsed, not declared,
            // and takes no initializer (`u1 &a, &b;` reports `a` only).
            // So is one after a declarator whose type named an
            // unexpanded pack (`Ts a, b;` reports `a` only).
            if declarators > 0 && (ds.type_error || type_invalid) {
                if self.eat(Punct::Comma).is_some() {
                    continue;
                }
                // clang's tentative `isCXXFunctionDeclarator` took the `(`
                // before reverting, leaving `PrevTokLocation` on it: the
                // missing `;` is reported after the `(` (`R::f(v), g(v);`;
                // WP-411).
                semi_at = self.at(Punct::LParen).then(|| self.tok().span.hi);
                break;
            }
            d.after_comma = declarators > 0;
            d.init_style = self.init_style_here();
            if !self.at(Punct::Semi) {
                self.explicit_inst_with_definition(tmpl_kind, &d, false);
            }
            let decl_place = d
                .id_ref
                .map(|id| kiln_sema::performer::Performer::written_type(id, d.id_ref_loc))
                .or(ds_place);
            let collecting = decl_place.is_none() && self.s.push_attempt_collector();
            let v = self.s.with_selection_place(decl_place, |s| s.act_on_declarator(&ds, base, &d));
            let decl_attempts = if collecting {
                self.s.pop_attempt_collector()
            } else {
                kiln_sema::AttemptBuf::new()
            };
            if let Some(vd) = v
                && ds_place.is_some()
                && (self.s.in_template()
                    || self.s.ast.decls.get(vd).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
                    || matches!(
                        self.s.ast.decls.get(vd).kind(),
                        kiln_ast::decl::DeclKind::Function
                    )
                    || self
                        .s
                        .ast
                        .decls
                        .get(vd)
                        .ty()
                        .is_some_and(|t| self.s.ast.types.as_record(t).is_some()))
            {
                self.s.note_decl_type_place(vd, ds_place);
            }
            self.ext_locus_with_bindings(v, decl_locus);
            let decl_ref = self.note_declarator_ref(v, &d);
            if !decl_attempts.is_empty() {
                if let Some(head) = decl_ref {
                    self.s.attach_selection_attempts(
                        kiln_sema::performer::Performer::from_type_head(head),
                        decl_attempts,
                    );
                } else {
                    self.s.finish_decl_init_attempts(v, d.name_loc(), decl_attempts);
                }
            }
            self.s.claim_written_refs(wmark, v);
            let inst_named =
                if v.is_none() && tmpl_kind == Some(TemplateDeclKind::ExplicitInstantiation) {
                    self.s.take_explicit_inst_named()
                } else {
                    None
                };
            if let Some(x) = inst_named {
                self.s.ast.clause_extents.bind_decl_template_args(x, d.spec_langle);
                self.ext_redecl(x);
                self.ext_locus(Some(x), decl_locus);
            }
            if v.is_none()
                && tmpl_kind == Some(TemplateDeclKind::ExplicitInstantiation)
                && let Some(m) = wmark
            {
                if let Some(x) = inst_named {
                    // An explicit instantiation of a function or variable that
                    // matches a specialization or member holds its written
                    // names (decl-specifiers, qualifier, template arguments,
                    // declarator-id, trailing return type, exception
                    // specification, attributes) and adopts its declarator
                    // parameters onto the directive's written declaration
                    // (spec/ast.md §18.3, §18.3.2, WP-5011).
                    self.s.adopt_explicit_inst_params(&d, x);
                    self.s.claim_written_names(Some(m), Some(x));
                } else {
                    // An ill-formed explicit instantiation that matched no
                    // declaration falls back to the lexically enclosing
                    // context (never the qualifier scope), leaving prototype
                    // parameters unowned (spec/ast.md §18.3, §18.3.2).
                    let ctx = self.s.context();
                    self.s.adopt_explicit_inst_params(&d, ctx);
                    if self.s.records_written_refs() {
                        self.s.ast.written_refs.claim(m, ctx);
                    }
                }
            }
            self.end_declaration_with_contracts(v, &d, contracts);
            // A declarator without a type is invalid too (`static y, z;`).
            type_invalid |= self.s.take_declarator_type_invalid()
                || (!ds.has_type_specifier() && !is_untyped_special(&d));
            if let Some(v) = v {
                self.s.act_on_group_declarator(&mut group, v);
            }
            declarators += 1;
            if first_decomp.is_none()
                && let Some(b) = &d.decomp
            {
                first_decomp = Some((b.lbracket, v));
            }
            if file_scope {
                self.s.act_on_namespace_declarator_init(v);
            }
            let init = self.parse_declarator_initializer(&d, v, ds_place);
            self.s.end_delayed_access_to(level, v);
            self.s.claim_written_refs(wmark, v);
            self.ext_declarator(v, &d, specs_end);
            if let Some(v) = v {
                self.ext_bindings(v);
            }
            if let Some(x) = inst_named
                && self.ext_on()
            {
                self.ext_declarator(Some(x), &d, specs_end);
                self.ext_attrs(x, ds.attrs.iter().chain(&d.attrs));
                named.push(x);
            }
            if file_scope {
                self.s.act_on_namespace_declarator(v);
            }
            if init.is_err() {
                decls.extend(v);
                self.skip_to_semi();
                let mut group = Self::ext_group(&ds, &decls);
                group.append(&mut named);
                self.ext_finish(&group, begin);
                return decls;
            }
            decls.extend(v);
            if !self.next_declarator(&mut tmpl_group) {
                break;
            }
        }
        self.s.act_on_end_group(group, &ds);
        if let Some((l, v)) = first_decomp.filter(|_| declarators > 1) {
            self.s.act_on_decomposition_not_alone(l, v);
        }
        self.expect_declaration_semi(ctx, semi_at);
        let group = Self::ext_group(&ds, &decls);
        let mut group = self.ext_with_bindings(group);
        group.append(&mut named);
        self.ext_finish(&group, begin);
        decls
    }

    /// clang forms each declarator's type from the decl-specifier-seq
    /// anew: its "restrict requires a pointer or reference" is reported
    /// once per declarator (`__restrict int a, b;`). The first declarator
    /// (`first`) takes the error of the group's type; later ones repeat it.
    pub(crate) fn repeat_declspec_errors(
        &mut self,
        restrict_error: &mut Option<(Loc, QualType)>,
        first: bool,
    ) {
        if first {
            *restrict_error = self.s.take_declspec_restrict_error();
        } else if let Some(r) = *restrict_error {
            self.s.report_restrict_not_pointer(r);
        }
    }

    /// Sets `d.end` right after `parse_declarator` (and a trailing
    /// requires-clause): the start of its last token (clang's
    /// `PrevTokLocation` once `ParseDeclarator` returns), not counting a
    /// trailing C++11 attribute-specifier-seq. An asm label, GNU
    /// attributes and virt-specifiers extend it later.
    pub(crate) fn set_declarator_end(&self, d: &mut Declarator) {
        let e = self.prev_lo();
        d.end = if e == self.cxx11_attr_run.1 { self.cxx11_attr_run.0 } else { e };
    }

    /// Records the end of bodiless function declaration `f`'s declarator
    /// `d`, where notes about it point (`ColdDeclData::declarator_end`);
    /// also the end of a block-scope variable's declarator that ends
    /// after its name (`int (*fp)(int)`), where the uninitialized-use
    /// fix-it inserts (spec/sema.md §7.14).
    pub(crate) fn record_declarator_end(&mut self, f: Option<DeclId>, d: &Declarator) {
        if let Some(v) = f
            && d.end != Loc::INVALID
            && self.s.ast.decls.var(v).is_some()
            && self.s.ast.decls.get(v).loc() != d.end
            && self
                .s
                .ast
                .decls
                .get(v)
                .ctx()
                .is_some_and(|c| self.s.ast.decls.get(c).kind().is_function())
        {
            let _ = self.s.ast.decls.cold.declarator_end.insert(v, d.end);
        }
        self.record_fn_end(f, d.end);
    }

    /// Records `end` as the end of bodiless function declaration `f`
    /// (`ColdDeclData::declarator_end`).
    pub(crate) fn record_fn_end(&mut self, f: Option<DeclId>, end: Loc) {
        if let Some(f) = f
            && end != Loc::INVALID
            && self.s.ast.decls.function(f).is_some_and(|x| x.body.is_none())
        {
            let _ = self.s.ast.decls.cold.declarator_end.insert(f, end);
        }
    }

    /// The GNU asm label (clang's `ParseAsmAttributesAfterDeclarator`;
    /// `Err` when malformed, which drops the declarator) and GNU
    /// attributes after a non-member declarator; both extend `d.end`.
    /// Only GNU attributes follow (clang's `MaybeParseGNUAttributes` in
    /// `ParseDeclGroup`): a C++11 attribute-specifier-seq here ends the
    /// declarator, and the `;` (or function body) expected there is
    /// reported by the caller. First repeats the decl-specifiers' errors
    /// for this declarator ([`Parser::repeat_declspec_errors`]).
    /// `index` is the declarator's index in its group.
    fn parse_asm_label_and_gnu_attrs(
        &mut self,
        d: &mut Declarator,
        index: usize,
        restrict_error: &mut Option<(Loc, QualType)>,
    ) -> Result<(), ()> {
        let first = index == 0;
        self.repeat_declspec_errors(restrict_error, first);
        self.gnu_attr_end = Loc::INVALID;
        if first && d.is_function_declarator() {
            self.parse_declarator_gnu_attr_seq(d);
        }
        let label = self.parse_asm_label()?;
        if label.is_some() {
            d.end = self.prev_lo();
            self.gnu_attr_end = Loc::INVALID;
        }
        d.asm_label = label;
        self.parse_declarator_gnu_attr_seq(d);
        if self.gnu_attr_end != Loc::INVALID {
            d.end = self.gnu_attr_end;
        }
        Ok(())
    }

    /// clang `ParseDeclGroup`: at namespace scope, a first function
    /// declarator followed by neither a declaration's continuation
    /// (`isDeclarationAfterDeclarator`: `=`, `,`, `;`, an asm label, GNU
    /// attributes, `(` in C++) nor a function body nor a decl-specifier
    /// (or `namespace`) that starts a declaration after a missing `;`, is
    /// reported as a missing body: a C++11 attribute-specifier-seq after
    /// its GNU attributes (`void f() __attribute__((cold)) [[nodiscard]];`)
    /// or an identifier (`void C::f(int) noexcept;` before C++11, where
    /// `noexcept` is one). The declaration is skipped through its `;` and
    /// declares nothing (true).
    fn missing_fn_body(&mut self, ctx: DeclaratorContext) -> bool {
        if ctx != DeclaratorContext::File {
            return false;
        }
        let continues = match Self::punct_of(self.tok()) {
            Some(Punct::Equal | Punct::Comma | Punct::Semi) => true,
            Some(Punct::LParen) => !self.s.is_c(),
            _ => matches!(self.kw(), Some(Kw::Asm | Kw::Attribute)),
        };
        let missing = self.at_cxx11_attr()
            || self.at_kw(Kw::Alignas)
            || !(continues
                || self.at_function_definition_start()
                || self.is_decl_spec_start()
                || self.at_kw(Kw::Namespace));
        if !missing {
            return false;
        }
        self.error_here(DiagId::parse_expected_fn_body);
        // clang's `SkipUntil(tok::semi)` consumes a `}` it starts at.
        if self.at(Punct::RBrace) {
            self.bump();
        } else {
            self.skip_to_semi();
        }
        true
    }

    /// The type of decl-specifier-seq `ds`, formed once the first
    /// declarator `d` of its group is known: clang reports a missing type
    /// specifier at its name. Constructors, destructors and conversion
    /// functions have none ([class.ctor.general]/1, [class.dtor]/1,
    /// [class.conv.fct]/1).
    fn group_base_type(&mut self, ds: &DeclSpec, d: &Declarator) -> QualType {
        // A constructor name `C::C` ([class.qual]/2) whose parameter had
        // an error (`X<T>::X(nosuch) {}`: the lookahead could not take it
        // for a constructor) is typed as one, so the invalid declaration
        // reports nothing more: one error for one mistake.
        let untyped = !ds.has_type_specifier()
            && (is_untyped_special(d) || self.ctor_name_with_invalid_param(d));
        if untyped && is_deduction_guide(d) {
            self.s.plain_auto_type()
        } else if untyped {
            QualType::VOID
        } else if (d.invalid || !d.has_name()) && !ds.has_type_specifier() {
            // A declarator with no name is reported as "expected
            // unqualified-id" alone: clang never builds its type
            // (`extern "C"` at block scope, [dcl.link]/4).
            QualType::ERROR
        } else {
            let t = self.s.type_from_declspec_at(ds, d.name_loc());
            self.s.rebuild_in_current_instantiation(t, d, ds.type_specifier_refs.clone())
        }
    }

    /// Whether function declarator `d` is `C::C(...)` (its name the
    /// qualifier's class name, so a constructor name, [class.qual]/2)
    /// with a parameter whose error was already reported.
    fn ctor_name_with_invalid_param(&self, d: &Declarator) -> bool {
        let (Some(q), Some((n, _))) = (d.qualifier, d.name) else { return false };
        self.s.ast.decls.get(q).name().as_ident() == Some(n)
            && d.function_params().is_some_and(|ps| ps.iter().any(|p| p.invalid))
    }

    /// A virt-specifier-seq after function declarator `d` outside a
    /// member-specification ([class.mem.general]/1 allows one only in a
    /// member-declarator): each `final`/`override` is diagnosed and
    /// skipped (clang's `err_virt_specifier_outside_class`).
    fn diagnose_virt_specifiers_outside_class(&mut self, d: &Declarator) {
        while d.is_function_declarator() {
            let t = self.tok();
            let sp = if self.is_final_tok(t) {
                "final"
            } else if self.is_override_tok(t) {
                "override"
            } else {
                return;
            };
            let loc = self.loc();
            self.bump();
            let diag = self.s.diag(DiagId::parse_virt_specifier_outside_class, loc).arg(sp);
            self.emit(diag);
        }
    }

    /// The `;` ending a simple-declaration.
    fn expect_declaration_semi(&mut self, ctx: DeclaratorContext, at: Option<Loc>) {
        if !self.eat_extraneous_before_semi() && self.eat(Punct::Semi).is_none() {
            let id = if ctx == DeclaratorContext::File {
                DiagId::parse_expected_semi_toplevel
            } else {
                DiagId::parse_expected_semi_declaration
            };
            // clang's `ExpectAndConsume`: the `;` is inserted where it is
            // reported, after the previous token.
            let at = at.unwrap_or_else(|| self.expected_loc());
            let msg = self.s.diag(id, at).fixit(FixIt::insert(at, ";"));
            self.s.emit(msg);
            // clang's `ParseDeclGroup`: `SkipMalformedDecl`, which stops
            // after a braced body (`void f4(=) {}`).
            if !self.is_decl_spec_start() {
                self.skip_malformed_decl();
            }
        }
    }

    /// True at the start of a function-body or `= default` / `= delete`
    /// after a function declarator ([dcl.fct.def.general]/1).
    /// A decl-specifier after a K&R declarator: its declaration list
    /// (clang `isStartOfFunctionDefinition`).
    fn at_knr_declaration_list(&self) -> bool {
        match self.kw_of(self.tok()) {
            Some(k) => is_decl_specifier_kw(k),
            None => self.names_type_at(self.pos()),
        }
    }

    fn at_function_definition_start(&self) -> bool {
        match Self::punct_of(self.tok()) {
            Some(Punct::LBrace | Punct::Colon) => true,
            Some(Punct::Equal) => {
                matches!(self.kw_of(self.peek(1)), Some(Kw::Default | Kw::Delete))
            }
            _ => self.at_kw(Kw::Try),
        }
    }

    /// The function-body or `= default ;` / `= delete ;` of a namespace-
    /// scope function definition whose declarator `d` was just parsed.
    /// Returns the declaration sema made for `d`, a function or not: an
    /// invalid declarator's non-function (an unknown return type, say)
    /// still is what its declarator-id declares for the written-reference
    /// entry, as on the non-definition path.
    fn parse_function_definition_after_declarator(
        &mut self,
        ds: &DeclSpec,
        (base, ds_place): (QualType, Option<kiln_sema::performer::Performer>),
        d: &mut Declarator,
        decls: &mut Vec<DeclId>,
        level: usize,
        contracts: Option<LateToks>,
    ) -> Option<DeclId> {
        d.defaulted = self.at_eq_default();
        if !self.at(Punct::Equal) {
            self.s.warn_gnu_attrs_on_definition(&d.attrs);
        }
        self.s.act_function_def_next(true);
        let decl_place = Some(
            d.id_ref
                .map(|id| kiln_sema::performer::Performer::written_type(id, d.id_ref_loc))
                .or(ds_place)
                .unwrap_or(kiln_sema::performer::Performer::unswept(
                    kiln_sema::performer::SiteKind::TypeHead,
                )),
        );
        let made = self.s.with_selection_place(decl_place, |s| s.act_on_declarator(ds, base, d));
        self.s.act_function_def_next(false);
        self.s.end_delayed_access_to(level, made);
        // An invalid declarator sema did not make a function (an unknown
        // return type, say): the error is reported; the body is skipped.
        let f = made.filter(|&f| self.s.ast.decls.function(f).is_some());
        if let Some(fd) = f
            && ds_place.is_some()
        {
            self.s.note_decl_type_place(fd, ds_place);
        }
        decls.extend(f);
        if self.at(Punct::Equal) {
            // A defaulted or deleted definition ends at its declarator
            // too (clang `getEndLoc`; an implicit definition's body is
            // located there).
            self.record_declarator_end(f, d);
            let how = if self.kw_of(self.peek(1)) == Some(Kw::Delete) {
                ContractDeclKind::Deleted
            } else {
                ContractDeclKind::Defaulted
            };
            self.replay_contract_specs(contracts, d, f, how);
            self.parse_defaulted_or_deleted(f);
            return made;
        }
        // [dcl.contract.res]/2: a result name of a deduced return type is
        // typed once the body has deduced it.
        let after = f.is_some_and(|f| self.s.contract_return_undeduced(f));
        let mut contracts = contracts;
        if !after {
            self.replay_contract_specs(contracts.take(), d, f, ContractDeclKind::Definition);
        }
        match f {
            Some(f) => {
                let ctor = matches!(d.special, Some((SpecialName::Constructor(_), _)));
                // `-ftime-trace`: clang's `ParseFunctionDefinition` (not
                // for the late-parsed member bodies, as clang).
                let _trace =
                    kiln_source::trace::Scope::with_detail("ParseFunctionDefinition", || {
                        self.decl_name(f)
                    });
                self.s.act_on_function_definition_declarator(f);
                let body_lo = self.loc();
                self.parse_function_definition(f, ctor);
                self.ext_body(Some(f), body_lo);
            }
            None => self.skip_function_body(),
        }
        if after {
            self.replay_contract_specs(contracts, d, f, ContractDeclKind::Definition);
        }
        made
    }

    /// The trailing requires-clause of `d`, then (a function declarator)
    /// its *function-contract-specifier-seq*, captured for replay
    /// ([dcl.contract.func]/1: after the requires-clause).
    fn parse_requires_and_contract_specs(&mut self, d: &mut Declarator) -> Option<LateToks> {
        self.parse_trailing_requires(d);
        if d.is_function_declarator() { self.capture_contract_specs() } else { None }
    }

    /// Records the end of `d`, which declared `v` without defining it,
    /// then replays its captured contract specifiers.
    fn end_declaration_with_contracts(
        &mut self,
        v: Option<DeclId>,
        d: &Declarator,
        contracts: Option<LateToks>,
    ) {
        self.record_declarator_end(v, d);
        if d.is_function_declarator() {
            let f = v.filter(|&f| self.s.ast.decls.function(f).is_some());
            self.replay_contract_specs(contracts, d, f, ContractDeclKind::Declaration);
        }
    }

    /// A GNU asm label after a declarator (`asm("name")`, also spelled
    /// `__asm`/`__asm__`; clang's `ParseSimpleAsm(ForAsmLabel)`): `Ok(None)`
    /// when there is none, `Err` (reported) when it is malformed. The
    /// adjacent string literals concatenate ([lex.string]/7); the result
    /// must be an ordinary, non-empty literal.
    pub(crate) fn parse_asm_label(&mut self) -> Result<Option<(ExprId, Span)>, ()> {
        if !self.at_kw(Kw::Asm) {
            return Ok(None);
        }
        self.bump();
        let Some(lparen) = self.eat(Punct::LParen) else {
            let d = self.s.diag(DiagId::parse_expected_after, self.loc()).arg("'asm'").arg("'('");
            self.emit(d);
            return Err(());
        };
        let start = self.loc();
        let label = if self.at_string() {
            self.parse_string_literal(false).and_then(|e| {
                let span = Span::new(start, self.prev_end());
                let ast = &self.s.ast;
                if ast.exprs.get(e).kind() != ExprKind::StringLiteral {
                    return None;
                }
                let lit = ast.exprs.string_lit(e);
                let which = match ast.strings.encoding(lit) {
                    StringEncoding::Ordinary if ast.strings.unit_count(lit) == 0 => "2",
                    StringEncoding::Ordinary => return Some((e, span)),
                    StringEncoding::Wide16 | StringEncoding::Wide32 => "1",
                    _ => "0",
                };
                let d =
                    self.s.diag(DiagId::parse_asm_string_kind, self.loc()).arg(which).range(span);
                self.emit(d);
                None
            })
        } else {
            let d = self.s.diag(DiagId::parse_expected_string_literal_in, self.loc()).arg("'asm'");
            self.emit(d);
            None
        };
        let Some(l) = label else {
            if self.skip_until(&[Punct::RParen], true, false) {
                self.bump();
            }
            return Err(());
        };
        self.expect_closing(Punct::RParen, Punct::LParen, lparen);
        Ok(Some(l))
    }

    /// True if the current token can start a decl-specifier-seq.
    pub(crate) fn is_decl_spec_start(&self) -> bool {
        match self.kw() {
            Some(k) => is_decl_specifier_kw(k),
            None => self.is_type_id_start(self.pos()),
        }
    }

    /// The initializer after a declarator, per the style peeked before the
    /// declaration was created. `Err` after a syntax error.
    pub(crate) fn parse_initializer(
        &mut self,
        style: Option<InitStyle>,
        is_function: bool,
    ) -> Result<Option<Initializer>, ()> {
        match style {
            None => Ok(None),
            Some(InitStyle::C) => {
                self.bump();
                // clang's `ParseDeclarationAfterDeclaratorAndAttributes`:
                // only the first declarator of a function definition can
                // be defaulted or deleted.
                if let Some(k @ (Kw::Delete | Kw::Default)) = self.kw() {
                    let l = self.bump().span.lo;
                    let id = match (k, is_function) {
                        (_, true) => DiagId::parse_default_delete_in_multiple_declaration,
                        (Kw::Delete, false) => DiagId::parse_deleted_non_function,
                        _ => DiagId::parse_default_special_members,
                    };
                    let mut diag = self.s.diag(id, l);
                    if is_function {
                        diag = diag.arg(if k == Kw::Delete { "delete" } else { "default" });
                    } else if k == Kw::Default {
                        diag = diag.arg(u8::from(self.std >= Std::Cxx20));
                    }
                    self.emit(diag);
                    if k == Kw::Delete {
                        self.skip_deleted_function_body();
                    }
                    return Ok(None);
                }
                if self.at(Punct::LBrace) {
                    return Ok(Some(Initializer::List(self.parse_init_list()?)));
                }
                Ok(Some(Initializer::Expr(self.parse_assignment_expr().ok_or(())?)))
            }
            Some(InitStyle::Call | InitStyle::ParenList) => {
                let l = self.bump().span.lo;
                // An expression-list of initializer-clauses: braced lists
                // and pack expansions ([dcl.init.general], [temp.variadic]/5).
                let v = if self.at(Punct::RParen) {
                    Vec::new()
                } else {
                    self.parse_expr_list(Punct::RParen).ok_or(())?
                };
                let r = self.expect_closing(Punct::RParen, Punct::LParen, l);
                Ok(Some(Initializer::Paren(v, l, r)))
            }
            Some(InitStyle::List) => Ok(Some(Initializer::List(self.parse_init_list()?))),
        }
    }

    /// Whether the `[` at the current token in a braced-init-list starts
    /// a (C99) array designator rather than a lambda (clang
    /// `MayBeDesignationStart`): `[=`, `[...` and `[]` begin a lambda;
    /// after `[&`, `[*` or `[name` it is a designator when the matching
    /// `]` is followed by `=`; anything else is a designator.
    fn array_designator_start(&self) -> bool {
        match self.peek(1).kind {
            TokKind::Punct(Punct::Equal | Punct::Ellipsis | Punct::RSquare) => false,
            TokKind::Punct(Punct::Amp | Punct::Star) | TokKind::Identifier(_) => {
                let mut depth = 0usize;
                let mut n = 0;
                loop {
                    match self.peek(n).kind {
                        TokKind::Punct(Punct::LSquare | Punct::LParen | Punct::LBrace) => {
                            depth += 1;
                        }
                        TokKind::Punct(Punct::RSquare | Punct::RParen | Punct::RBrace) => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                return self.peek_is(n + 1, Punct::Equal);
                            }
                        }
                        TokKind::Eof => return false,
                        _ => {}
                    }
                    n += 1;
                }
            }
            _ => true,
        }
    }

    /// braced-init-list ([dcl.init.general]), with C++20 designators.
    /// A list with an invalid designation (or containing such a list) is
    /// parsed through its `}` and then dropped, as clang's
    /// `ParseBraceInitializer` does: `Err` without further diagnostics.
    pub(crate) fn parse_init_list(&mut self) -> Result<InitList, ()> {
        match self.parse_init_list_checked()? {
            (l, true) => Ok(l),
            (_, false) => Err(()),
        }
    }

    /// C17 6.7.6/1: a parameter-type-list names a parameter before the
    /// `...` at `l`; C23 allows `(...)` (clang `err_ellipsis_first_param`).
    /// In a declaration the check waits for its attributes (an
    /// `overloadable` function may, WP-1331: `Sema::act_on_declarator`);
    /// elsewhere (a type-id, a parameter) it is reported here.
    fn c_check_ellipsis_first(&mut self, d: &mut Declarator, first: bool, l: Loc) {
        if first && self.s.is_c() && !self.s.c_at_least(kiln_lex::CStd::C23) {
            if matches!(
                d.ctx,
                DeclaratorContext::File | DeclaratorContext::Block | DeclaratorContext::Member
            ) {
                d.c_ellipsis_first.push(l);
            } else {
                self.s.error(DiagId::parse_ellipsis_first_param, l);
            }
        }
    }

    /// The missing declarator name's error (clang
    /// `ParseDirectDeclarator`): "expected identifier or '('" in C
    /// (`err_expected_either`; WP-1312), "expected unqualified-id" in C++.
    fn expected_declarator_name_id(&self) -> DiagId {
        if self.s.is_c() {
            DiagId::parse_expected_ident_or_lparen
        } else {
            DiagId::parse_expected_unqualified_id
        }
    }

    /// The C99 designators of one initializer (`.name`, `[index]`, GNU
    /// `[first ... last]`), appended to `designator`. On an error the list
    /// is skipped through its `}` and `Err` returned.
    fn parse_designators(&mut self, designator: &mut Vec<Designator>) -> Result<(), ()> {
        loop {
            if self.at(Punct::Period) {
                let dot = self.bump().span.lo;
                let Some(n) = self.ident() else {
                    self.error_here(DiagId::parse_expected_unqualified_id);
                    self.skip_until(&[Punct::RBrace], false, true);
                    return Err(());
                };
                let sp = self.bump().span;
                // Found in the aggregate when the initialization is
                // checked (spec/ast.md §18.4).
                self.s.note_written_designator(sp);
                designator.push(Designator::Field(n, sp.lo, dot));
            } else if self.at(Punct::LSquare)
                && (!designator.is_empty() || self.array_designator_start())
            {
                let l = self.bump().span.lo;
                let Some(e) = self.parse_constant_expr() else {
                    self.skip_until(&[Punct::RBrace], false, true);
                    return Err(());
                };
                // A GNU array range designator `[first ... last]`.
                let range = if let Some(ellipsis) = self.eat(Punct::Ellipsis) {
                    let d = self.s.diag(DiagId::sema_gnu_array_range, ellipsis);
                    self.emit(d);
                    let Some(last) = self.parse_constant_expr() else {
                        self.skip_until(&[Punct::RBrace], false, true);
                        return Err(());
                    };
                    Some((last, ellipsis))
                } else {
                    None
                };
                self.expect_closing(Punct::RSquare, Punct::LSquare, l);
                designator.push(match range {
                    Some((last, ellipsis)) => Designator::Range(e, last, l, ellipsis),
                    None => Designator::Index(e, l),
                });
            } else {
                break;
            }
        }
        Ok(())
    }

    /// [`Self::parse_init_list`], with whether the designations were
    /// valid instead of dropping the list.
    fn parse_init_list_checked(&mut self) -> Result<(InitList, bool), ()> {
        if !self.stack_ok() {
            return Err(());
        }
        let lbrace = self.bump().span.lo;
        // C23 6.7.10p1: `{}` is an initializer from C23 on (clang
        // `ext_c_empty_initializer`, in `ParseBraceInitializer`).
        if self.s.is_c() && self.at(Punct::RBrace) && !self.s.c_at_least(kiln_lex::CStd::C23) {
            let d = self.s.diag(DiagId::parse_c_empty_initializer, lbrace);
            self.emit(d);
        }
        // [expr.const]/21: the elements are potentially constant evaluated
        // even in an unevaluated operand (clang enters the context after a
        // `{` that has elements).
        let mark = if self.at(Punct::RBrace) { None } else { self.s.enter_init_list() };
        let r = self.parse_init_list_items(lbrace);
        self.s.exit_init_list(mark);
        r
    }

    /// The elements of the braced-init-list opened at `lbrace`, and its
    /// `}`.
    #[allow(
        clippy::too_many_lines,
        reason = "the designator forms and the list recovery in one loop"
    )]
    fn parse_init_list_items(&mut self, lbrace: Loc) -> Result<(InitList, bool), ()> {
        let mut items = Vec::new();
        let mut valid = true;
        while !self.at(Punct::RBrace) && !self.at_eof() {
            let mut designator = Vec::new();
            // A GNU old-style field designator `name: value` (clang
            // `ParseInitializerWithPotentialDesignator`), in C and C++:
            // `.name = value`, with no `=` and nothing after it.
            let old_style = self.peek_is(1, Punct::Colon) && self.ident().is_some();
            if old_style && let Some(n) = self.ident() {
                let name = self.bump().span;
                let colon = self.bump().span;
                let fix = format!(".{} = ", self.s.ast.symbols().as_str(n));
                let d = self
                    .s
                    .diag(DiagId::parse_gnu_old_style_field_designator, name.lo)
                    .range(Span::new(name.lo, colon.hi))
                    .fixit(FixIt::replace(Span::new(name.lo, colon.hi), fix));
                self.emit(d);
                self.s.note_written_designator(name);
                designator.push(Designator::Field(n, name.lo, name.lo));
            }
            if !old_style {
                self.parse_designators(&mut designator)?;
            }
            if !designator.is_empty() && !self.s.act_on_designation(&designator) {
                valid = false;
            }
            if !designator.is_empty()
                && !old_style
                && !self.at(Punct::LBrace)
                && self.expect(Punct::Equal).is_none()
            {
                self.skip_until(&[Punct::RBrace], false, true);
                return Err(());
            }
            let mut value = if self.at(Punct::LBrace) {
                let Ok((l, ok)) = self.parse_init_list_checked() else {
                    // The inner list skipped through its `}`; skip
                    // through ours too (clang's `ParseBraceInitializer`).
                    self.skip_until(&[Punct::RBrace], false, true);
                    return Err(());
                };
                valid &= ok;
                InitValue::List(l)
            } else {
                // clang 19's `ParseBraceInitializer` corrects each
                // element's delayed typos as it is parsed (WP-408).
                let typos = self.begin_typo_correction();
                let e = self.parse_assignment_expr();
                self.correct_typos(typos, e.is_some());
                let Some(e) = e else {
                    self.skip_until(&[Punct::RBrace], false, true);
                    return Err(());
                };
                InitValue::Expr(self.s.act_on_init_clause(e))
            };
            if let Some(l) = self.eat(Punct::Ellipsis) {
                // An initializer-clause pack expansion ([temp.variadic]/5.4).
                match value {
                    InitValue::Expr(e) => value = InitValue::Expr(self.s.act_pack_expansion(e, l)),
                    InitValue::List(n) => {
                        value = InitValue::Expr(self.s.act_pack_expansion_list(&n, l));
                    }
                }
            }
            items.push(InitItem { designator, value });
            if self.eat(Punct::Comma).is_none() {
                break;
            }
        }
        let rbrace = self.expect_closing(Punct::RBrace, Punct::LBrace, lbrace);
        let l = InitList { items, lbrace, rbrace, kept: false };
        if valid {
            self.s.act_on_init_list_syntax(&l);
        }
        Ok((l, valid))
    }
}

/// True if `d` names a constructor, destructor or conversion function,
/// which take no type specifier.
pub(crate) fn is_untyped_special(d: &Declarator) -> bool {
    matches!(
        d.special,
        Some((
            SpecialName::Constructor(_)
                | SpecialName::Destructor(_)
                | SpecialName::Conversion(_)
                | SpecialName::DeductionGuide(_),
            _
        ))
    )
}

/// True for a deduction-guide declarator, whose declared return type is
/// the placeholder its trailing return type replaces
/// ([temp.deduct.guide]/1, [dcl.fct]/2).
pub(crate) fn is_deduction_guide(d: &Declarator) -> bool {
    matches!(d.special, Some((SpecialName::DeductionGuide(_), _)))
}

/// `constexpr`, `consteval` or `constinit`: at most one of them
/// ([dcl.spec]/2, clang's `SetConstexprSpec`).
fn set_constexpr_kind(ds: &mut DeclSpec, k: Kw, loc: Loc) -> Result<(), SpecError> {
    let prev =
        [(ds.constexpr, "constexpr"), (ds.consteval, "consteval"), (ds.constinit, "constinit")]
            .into_iter()
            .find_map(|(l, sp)| l.map(|_| sp));
    if let Some(prev) = prev {
        let id = if prev == k.spelling() {
            DiagId::parse_duplicate_decl_spec
        } else {
            DiagId::parse_invalid_decl_spec_combination
        };
        return Err(SpecError { id, args: vec![prev.into()] });
    }
    let slot = match k {
        Kw::Constexpr => &mut ds.constexpr,
        Kw::Consteval => &mut ds.consteval,
        _ => &mut ds.constinit,
    };
    *slot = Some(loc);
    Ok(())
}

/// Records a function or variable specifier written at most once.
fn set_flag(slot: &mut Option<Loc>, loc: Loc, spelling: &str) -> Result<(), SpecError> {
    if slot.is_some() {
        return Err(SpecError {
            id: DiagId::parse_duplicate_decl_spec,
            args: vec![spelling.into()],
        });
    }
    *slot = Some(loc);
    Ok(())
}

/// clang's `FunctionDeclarationScope`: the parameter clause of the
/// function declarator being added to `d` belongs to the function a
/// declaration declares (`isFunctionDeclaratorAFunctionDeclaration`: not
/// a `typedef`, and only grouping parentheses lie between the name and
/// this function declarator) or to a lambda. `auto` is a placeholder for
/// an invented template parameter only there ([dcl.fct]/22,
/// [expr.prim.lambda.closure]/3).
fn is_function_declaration_clause(d: &Declarator, site: DeclSite) -> bool {
    site == DeclSite::LambdaParam
        || (matches!(
            d.ctx,
            DeclaratorContext::File
                | DeclaratorContext::Member
                | DeclaratorContext::Block
                | DeclaratorContext::ForInit
        ) && !d.typedef
            && d.chunks.is_empty())
}
