//! The names that tell which entities a namespace-scope declaration
//! declares, and whether it asks what they mean (spec/modules.md §6 "What
//! the names mean", WP-5893).
//!
//! Outside the bodies and initializers of a declaration, a form whose value
//! or type may hang on more than the declarations of the names in it (a
//! call, an operator, `sizeof`, `requires`: a class may be complete in one
//! unit only) is not compared: such a declaration *asks*. So does one that
//! names an alias template that asks, or a template with a default argument
//! that does: the form is not in its own tokens. A body or an initializer is
//! part of an entity's one definition ([basic.def.odr]).
//!
//! The scan knows no declarations, and errs to one side: a token or a
//! keyword it does not know, and an expression it cannot tell from a type,
//! ask.

use kiln_ast::names::{DeclName, OverloadedOperator as O};
use kiln_lex::literal::{NumberClass, classify_number, ud_suffix_name};
use kiln_lex::{Punct, Std, TokFlags, TokKind, Token};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashSet;
use kiln_source::symbol::{Interner, Symbol};

use crate::keywords::{Keywords, Kw};

/// What a token needs to be read.
#[derive(Clone, Copy)]
pub(crate) struct NameEnv<'e> {
    pub(crate) kw: &'e Keywords,
    pub(crate) syms: &'e Interner,
    pub(crate) sm: &'e SourceManager,
    pub(crate) std: Std,
}

/// The names of the templates whose declarations ask, in whatever scope.
#[derive(Debug, Default)]
pub(crate) struct Asking {
    /// Alias and class templates: who names one asks.
    types: FxHashSet<Symbol>,
    /// Others: who names one in a template argument, which picks a
    /// specialization.
    others: FxHashSet<Symbol>,
}

impl Asking {
    pub(crate) fn add(&mut self, name: Symbol, of_type: bool) {
        if of_type { self.types.insert(name) } else { self.others.insert(name) };
    }
}

/// An open bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Parameters, or a declarator in parentheses.
    Params,
    /// Parameters, in a default argument.
    Default,
    /// An expression, or a type where an expression may stand.
    Expr,
    /// `<`: template parameters or arguments.
    Angle,
    /// An attribute: its brackets, its list, or what they contain.
    Attribute,
    Attributes,
    /// Braces of an expression or of a requirement.
    Braces,
}

/// The token before, as far as the next one depends on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Prev {
    /// At the start.
    #[default]
    Start,
    Other,
    Ident,
    /// The name of a built-in type.
    Type,
    /// `*`, `&` or `&&` where a multiplication could stand.
    Star,
    /// A `[` that opens a bound, and another one: an attribute's or a
    /// binding's.
    Bound,
    Bracket,
    /// A `)`, `]` or `}`; the `>` of arguments.
    Close,
    Angled,
    /// `export`, or a string after `extern`: a `{` opens declarations.
    Lead,
    Extern,
    /// `requires`, or the `)` of its parameters: a `{` opens requirements.
    Requires,
    Template,
    Operator,
    /// The string of a literal operator without a suffix.
    LiteralOperator,
    Attribute,
    /// `decltype`, and its `(`.
    Decltype,
    DecltypeOpen,
    /// `noexcept`, its `(`, and a `true` or `false` after that.
    Noexcept,
    NoexceptOpen,
    NoexceptKnown,
}

/// The part of a declaration the scan is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Head,
    /// An initializer, with the open brackets in it.
    Init(u32),
    /// A base clause or what a constructor initializes: up to a `{` or `;`.
    Bases,
    /// A body, with the open braces.
    Body(u32),
}

/// What is declared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum What {
    #[default]
    Other,
    Namespace,
    /// `using`: a type or a name follows a `=`.
    Alias,
    Class,
    Concept,
}

/// A run over the tokens of namespace-scope declarations.
#[derive(Debug, Default)]
pub(crate) struct NameScan {
    /// The names met, and whether an expression may stand there; an empty
    /// one: the declaration asks.
    pub(crate) names: Vec<(DeclName, bool)>,
    pub(crate) asking: Asking,
    open: Vec<Open>,
    prev: Prev,
    part: Part,
    what: What,
    /// It is a template; an explicit specialization or instantiation.
    template: bool,
    explicit: bool,
    /// It asks.
    asks: bool,
    /// What it declares, as far as known, and whether that is its name.
    name: Option<Symbol>,
    named: bool,
    /// The scan of a member template.
    member: Option<Box<NameScan>>,
}

impl NameScan {
    /// The next declaration starts.
    pub(crate) fn restart(&mut self) {
        self.open.clear();
        self.member = None;
        (self.prev, self.part, self.what) = Default::default();
        (self.template, self.explicit, self.asks) = Default::default();
        (self.name, self.named) = Default::default();
    }

    /// The declaration's name is known: notes it if it is a template that
    /// asks.
    fn head_ends(&mut self) {
        if self.template
            && self.asks
            && let Some(name) = self.name.filter(|_| self.what != What::Concept)
        {
            self.asking.add(name, matches!(self.what, What::Alias | What::Class));
        }
    }

    fn ask(&mut self) {
        self.asks = true;
        self.names.push((DeclName::EMPTY, false));
    }

    /// Whether an expression may stand here.
    fn in_expr(&self) -> bool {
        matches!(self.open.last(), Some(Open::Angle | Open::Expr | Open::Default | Open::Braces))
    }

    /// The next token.
    pub(crate) fn token(&mut self, t: &Token, env: NameEnv<'_>) {
        match self.part {
            Part::Head => self.head(t, env),
            Part::Init(open) => self.init(t, open),
            Part::Bases if is(t, Punct::LBrace) => self.part = Part::Body(1),
            Part::Bases if is(t, Punct::Semi) => self.restart(),
            Part::Bases => {}
            Part::Body(open) => self.body(t, open, env),
        }
    }

    fn body(&mut self, t: &Token, open: u32, env: NameEnv<'_>) {
        match t.kind {
            TokKind::Punct(Punct::LBrace) => self.part = Part::Body(open + 1),
            TokKind::Punct(Punct::RBrace) if open == 1 => return self.restart(),
            TokKind::Punct(Punct::RBrace) => self.part = Part::Body(open - 1),
            _ => {}
        }
        if let Some(m) = &mut self.member {
            std::mem::swap(&mut m.asking, &mut self.asking);
            m.token(t, env);
            std::mem::swap(&mut m.asking, &mut self.asking);
            m.names.clear();
            if m.prev == Prev::Start && m.part == Part::Head {
                self.member = None;
            }
        } else if self.what == What::Class {
            let start = matches!(t.kind, TokKind::Identifier(s) if env.kw.get(s) == Some(Kw::Template));
            if start {
                let mut m = Box::new(NameScan::default());
                m.token(t, env);
                self.member = Some(m);
            }
        }
    }

    fn init(&mut self, t: &Token, open: u32) {
        let TokKind::Punct(p) = t.kind else { return };
        match p {
            Punct::LParen | Punct::LSquare | Punct::LBrace => self.part = Part::Init(open + 1),
            Punct::RParen | Punct::RSquare | Punct::RBrace => {
                self.part = Part::Init(open.saturating_sub(1));
            }
            Punct::Semi if open == 0 => self.restart(),
            // Another declarator, or an argument of a template.
            Punct::Comma if open == 0 => self.part = Part::Head,
            _ => {}
        }
    }

    fn head(&mut self, t: &Token, env: NameEnv<'_>) {
        let prev = std::mem::replace(&mut self.prev, Prev::Other);
        match prev {
            Prev::Decltype | Prev::Attribute if !is(t, Punct::LParen) => self.ask(),
            Prev::NoexceptKnown if !is(t, Punct::RParen) => self.ask(),
            Prev::Bracket if !is(t, Punct::LSquare) => self.ask(),
            _ => {}
        }
        if self.explicit && !self.open.is_empty() && !is(t, Punct::Greater) {
            self.explicit = false;
        }
        match t.kind {
            TokKind::Identifier(s) => match env.kw.get(s) {
                Some(k) => self.keyword(k, prev),
                None => self.ident(s, prev, env),
            },
            TokKind::Punct(p) => self.punct(p, prev),
            TokKind::PpNumber => {
                let text = env.sm.span_text(t.span).unwrap_or("");
                let suffix = text.bytes().any(|c| c.is_ascii_alphabetic() || c == b'_' || c >= 0x80)
                    && match classify_number(text, env.std).class {
                        NumberClass::Integer(i) => i.ud_suffix.is_some(),
                        NumberClass::Floating(f) => f.ud_suffix.is_some(),
                        NumberClass::Invalid => true,
                    };
                if suffix || matches!(prev, Prev::Star | Prev::NoexceptOpen | Prev::DecltypeOpen) {
                    self.ask();
                }
            }
            TokKind::CharLit(_) | TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                let suffix = t.flags.contains(TokFlags::UD_SUFFIX).then(|| {
                    let text = env.sm.span_text(t.span).unwrap_or("");
                    text.rfind(['"', '\'']).map_or("", |i| &text[i + 1..])
                });
                match (prev, suffix) {
                    (Prev::Operator, Some(s)) => {
                        let sym = env.syms.intern(&ud_suffix_name(s));
                        self.names.push((DeclName::literal_operator(sym), false));
                    }
                    (Prev::Operator, None) => self.prev = Prev::LiteralOperator,
                    (Prev::Extern, None) => self.prev = Prev::Lead,
                    (Prev::Star | Prev::NoexceptOpen | Prev::DecltypeOpen, _) | (_, Some(_)) => {
                        self.ask();
                    }
                    _ => {}
                }
            }
            _ => self.ask(),
        }
    }

    fn ident(&mut self, s: Symbol, prev: Prev, env: NameEnv<'_>) {
        let of = match prev {
            Prev::LiteralOperator => DeclName::literal_operator(s),
            _ => DeclName::ident(s),
        };
        self.names.push((of, self.in_expr()));
        self.prev = Prev::Ident;
        if std::mem::take(&mut self.explicit) {
            self.ask();
        }
        let arg = self.open.last() == Some(&Open::Angle);
        if env.kw.builtin(s).is_some()
            || env.syms.as_str(s).starts_with("__builtin_")
            || self.asking.types.contains(&s)
            || arg && self.asking.others.contains(&s)
            || matches!(prev, Prev::Star | Prev::NoexceptOpen | Prev::DecltypeOpen)
            || prev == Prev::Template && !self.template
        {
            self.ask();
        }
        // What is declared: the first name after `using`, the last one
        // outside brackets of a class, the one before the parameters.
        if self.open.is_empty() && !self.named && s != env.kw.final_ {
            self.name = Some(s);
            self.named = self.what == What::Alias;
        }
    }

    fn keyword(&mut self, k: Kw, prev: Prev) {
        if prev == Prev::Operator {
            let of: &[O] = match k {
                Kw::New => &[O::New, O::ArrayNew],
                Kw::Delete => &[O::Delete, O::ArrayDelete],
                Kw::CoAwait => &[O::Coawait],
                _ => return self.ask(),
            };
            self.names.extend(of.iter().map(|&o| (DeclName::operator(o), false)));
            return;
        }
        // An explicit instantiation, or `template<>`, of a function or of a
        // variable: of which template hangs on more than its name.
        if self.explicit || prev == Prev::Template && !self.template {
            self.explicit = matches!(k, Kw::Template | Kw::Inline | Kw::Constexpr);
            if !self.explicit && !matches!(k, Kw::Class | Kw::Struct | Kw::Union) {
                self.ask();
            }
        }
        let expr = self.in_expr();
        match k {
            Kw::Auto if prev == Prev::DecltypeOpen => {}
            _ if prev == Prev::DecltypeOpen => self.ask(),
            Kw::True | Kw::False if prev == Prev::NoexceptOpen => self.prev = Prev::NoexceptKnown,
            _ if prev == Prev::NoexceptOpen => self.ask(),
            Kw::Decltype => self.prev = Prev::Decltype,
            Kw::Noexcept => self.prev = Prev::Noexcept,
            Kw::Export => self.prev = Prev::Lead,
            Kw::Extern => self.prev = Prev::Extern,
            Kw::Template => self.prev = Prev::Template,
            Kw::Operator => self.prev = Prev::Operator,
            Kw::Attribute => self.prev = Prev::Attribute,
            Kw::Requires => {
                self.ask();
                self.prev = Prev::Requires;
            }
            Kw::Concept => {
                self.ask();
                self.what = What::Concept;
            }
            Kw::Namespace if self.what == What::Other => self.what = What::Namespace,
            Kw::Namespace => {}
            Kw::Using => self.what = What::Alias,
            Kw::Class | Kw::Struct | Kw::Union | Kw::Enum => {
                if self.open.is_empty() && self.what == What::Other {
                    self.what = What::Class;
                    self.name = None;
                }
            }
            Kw::Bool | Kw::Char | Kw::Char8 | Kw::Char16 | Kw::Char32 | Kw::Double | Kw::Float
            | Kw::Float128 | Kw::Float16 | Kw::Float32 | Kw::Float64 | Kw::StdFloat128
            | Kw::Float32x | Kw::Float64x | Kw::Bf16 | Kw::Fp16 | Kw::Int | Kw::Int128 | Kw::Long
            | Kw::Short | Kw::Signed | Kw::Unsigned | Kw::Void | Kw::WChar | Kw::Complex
            | Kw::Imaginary | Kw::Decimal32 | Kw::Decimal64 | Kw::Decimal128 => {
                if prev == Prev::Star {
                    self.ask();
                }
                self.prev = Prev::Type;
            }
            Kw::Const | Kw::Volatile | Kw::Restrict | Kw::Nonnull | Kw::Nullable
            | Kw::NullUnspecified | Kw::NullableResult => {
                // `A const (*p)`: no call.
                self.prev = Prev::Type;
            }
            Kw::True | Kw::False | Kw::Nullptr | Kw::GnuNull => {
                if prev == Prev::Star {
                    self.ask();
                }
            }
            Kw::Asm | Kw::Atomic | Kw::Auto | Kw::Consteval | Kw::Constexpr | Kw::Constinit | Kw::Friend
            | Kw::Inline | Kw::Mutable | Kw::Noreturn | Kw::Register | Kw::Static
            | Kw::ThreadLocal | Kw::Throw | Kw::Typedef | Kw::Typename | Kw::Virtual
            | Kw::Extension | Kw::ArmStreaming | Kw::ArmStreamingCompatible | Kw::ArmIn
            | Kw::ArmOut | Kw::ArmInout | Kw::ArmPreserves | Kw::ArmAgnostic
            | Kw::ArmLocallyStreaming | Kw::ArmNew
                if !expr || !matches!(prev, Prev::Star) => {}
            _ => self.ask(),
        }
    }

    fn punct(&mut self, p: Punct, prev: Prev) {
        if prev == Prev::Operator && !matches!(p, Punct::LParen | Punct::LSquare) {
            match crate::parser::Parser::single_token_operator(p) {
                Some(o) => self.names.push((DeclName::operator(o), false)),
                None => self.ask(),
            }
            // As after a name: a `<` begins arguments.
            self.prev = Prev::Close;
            return;
        }
        match p {
            Punct::LBrace => self.left_brace(prev),
            Punct::LParen => self.left_paren(prev),
            Punct::LSquare => {
                self.open.push(Open::Expr);
                if matches!(prev, Prev::Bound | Prev::Bracket) {
                    let n = self.open.len();
                    self.open[n - 2] = Open::Attribute;
                    self.open[n - 1] = Open::Attributes;
                } else {
                    let bound = matches!(
                        prev,
                        Prev::Ident | Prev::Close | Prev::Angled | Prev::Type | Prev::Operator
                    );
                    self.prev = if bound { Prev::Bound } else { Prev::Bracket };
                }
                return;
            }
            Punct::RParen | Punct::RSquare | Punct::RBrace => self.right(),
            Punct::Semi if self.open.iter().all(|&o| o == Open::Angle) => {
                if !self.open.is_empty() {
                    self.ask();
                }
                self.head_ends();
                self.restart();
                return;
            }
            Punct::Less if matches!(prev, Prev::Ident | Prev::Template | Prev::Close) => {
                // The arguments of a specialization, which is not named.
                if self.open.is_empty() && self.what == What::Class {
                    self.name = None;
                }
                if prev == Prev::Template && self.open.is_empty() {
                    self.template = true;
                    self.explicit = true;
                } else if prev == Prev::Close && !self.open.is_empty() {
                    self.ask();
                }
                self.open.push(Open::Angle);
                return;
            }
            Punct::Greater if self.open.last() == Some(&Open::Angle) => {
                self.open.pop();
                self.prev = Prev::Angled;
                return;
            }
            Punct::GreaterGreater
                if self.open.ends_with(&[Open::Angle, Open::Angle]) =>
            {
                self.open.truncate(self.open.len() - 2);
                self.prev = Prev::Angled;
                return;
            }
            Punct::Equal => match self.open.last() {
                None if matches!(self.what, What::Other | What::Class) => {
                    self.head_ends();
                    self.part = Part::Init(0);
                    return;
                }
                Some(Open::Params) => {
                    *self.open.last_mut().expect("there is one") = Open::Default;
                }
                _ => {}
            },
            Punct::Comma => {
                if let Some(o @ Open::Default) = self.open.last_mut() {
                    *o = Open::Params;
                }
            }
            Punct::Star | Punct::Amp | Punct::AmpAmp => {
                if self.in_expr() {
                    self.prev = Prev::Star;
                } else {
                    // `T (&)(int)`, `auto &[a, b]`.
                    self.prev = Prev::Other;
                }
            }
            Punct::ColonColon | Punct::Ellipsis => {
                if prev == Prev::Star && p == Punct::ColonColon {
                    self.ask();
                }
            }
            Punct::Colon if self.open.is_empty() => {
                self.head_ends();
                self.part = Part::Bases;
                return;
            }
            // A destructor, a trailing return type.
            Punct::Tilde | Punct::Arrow if self.open.is_empty() => {}
            _ => self.ask(),
        }
        if prev == Prev::NoexceptOpen || prev == Prev::DecltypeOpen {
            self.ask();
        }
    }

    fn left_brace(&mut self, prev: Prev) {
        if !self.open.is_empty() || prev == Prev::Requires {
            if prev != Prev::Requires {
                self.ask();
            }
            self.open.push(Open::Braces);
        } else if prev == Prev::Lead || self.what == What::Namespace {
            self.restart();
        } else {
            self.head_ends();
            self.part = Part::Body(1);
        }
    }

    fn left_paren(&mut self, prev: Prev) {
        let expr = self.in_expr();
        if self.open.is_empty() && matches!(prev, Prev::Ident | Prev::Close) {
            self.named = true;
        }
        let in_attribute = match self.open.last() {
            Some(Open::Attribute) => Some(Open::Attributes),
            Some(Open::Attributes) => Some(Open::Expr),
            _ => None,
        };
        let o = match prev {
            _ if in_attribute.is_some() => in_attribute.unwrap_or(Open::Expr),
            Prev::Attribute => Open::Attribute,
            Prev::Decltype => {
                self.prev = Prev::DecltypeOpen;
                Open::Expr
            }
            Prev::Noexcept => {
                self.prev = Prev::NoexceptOpen;
                Open::Expr
            }
            _ if expr => {
                // A function type or a declarator; else a call, a cast or a
                // grouped expression.
                if !matches!(prev, Prev::Type | Prev::Close) {
                    self.ask();
                }
                Open::Expr
            }
            _ => Open::Params,
        };
        self.open.push(o);
    }

    /// A `)`, `]` or `}`: closes up to its partner.
    fn right(&mut self) {
        while self.open.last() == Some(&Open::Angle) {
            // `<` was an operator.
            self.ask();
            self.open.pop();
        }
        if self.open.pop().is_none() {
            // The end of a namespace.
            self.restart();
            return;
        }
        self.prev = Prev::Close;
    }
}

fn is(t: &Token, p: Punct) -> bool {
    t.kind == TokKind::Punct(p)
}
