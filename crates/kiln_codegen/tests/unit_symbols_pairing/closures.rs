//! Closure types: what holds a lambda-expression, and where a second one
//! stands between two that are the subject.

use super::{Cell, every, every_text};

use Text::{Declared, Empty, Operand, Statement};

every! {
    /// What the lambda-expressions stand in.
    enum Holder {
        InlineFunction,
        ExternFunction,
        MemberFunction,
        FunctionTemplate,
        MemberOfClassTemplate,
        ConstructorBody,
        ConstructorInitializer,
        ConstructorInitializerOfClassTemplate,
        CallOperator,
        GenericCallOperator,
        InlineVariable,
        PlainVariable,
        InternalVariable,
        StaticMember,
        StaticMemberOfClassTemplate,
        VariableTemplate,
        DefaultMemberInitializer,
        DefaultMemberInitializerOfClassTemplate,
    }
}

every_text! {
    /// Where the second lambda-expression stands.
    enum Position: Text {
        None => Empty,
        Plain => Operand("[] { return sink(1); }() //@"),
        OtherSignature => Operand("[](int q) { return sink(q); }(1) //@"),
        Generic => Operand("[](auto q) { return sink(q); }(1)"),
        StaticOperator => Operand("[]() static { return sink(1); }() //@"),
        Captureless => Operand("(+[] { return sink(1); })() //@"),
        DefaultArgument => Operand("[](int q =\n [] { return sink(1); }() //@\n) { return q; }()"),
        DefaultArgumentOfCallee => Declared(
                "inline int callee(int q = [] { return sink(1); }()) { return q; }",
                "callee()",
            ),
        DefaultTemplateArgumentOfCallee => Declared(
                "template <class U = decltype([] { return 1; })> int callee() { return U()(); }",
                "callee()",
            ),
        DefaultMemberInitializerOfAggregate => Declared(
                "struct A { int a; int m = [] { return sink(1); }(); };",
                "A{1}.m",
            ),
        ParameterType => Operand("[](decltype([] { return 1; })* p) { return p ? 1 : 2; }(nullptr)"),
        DefaultTemplateArgument => Operand("[]<class U = decltype([] { return 1; })>() { return 1; }()"),
        FunctionTypeCast => Operand("((int (*)(decltype([] { return 1; })))nullptr == nullptr)"),
        FunctionTypeSizeof => Operand("int(sizeof(int (*)(decltype([] { return 1; }))))"),
        FunctionTypeArgument => Operand("Size<int(decltype([] { return 1; }))>::value"),
        Sizeof => Operand("int(sizeof [] { return 1; }())"),
        SizeofType => Operand("int(sizeof(decltype([] { return 1; })))"),
        Alignof => Operand("int(alignof(decltype([] { return 1; })))"),
        NoexceptOperator => Operand("int(noexcept([] { return 1; }()))"),
        NoexceptSpecifier => Operand("[]() noexcept(noexcept([] { return 1; }())) { return 1; }()"),
        // g++ 14 counts it by its other parameters: with the subjects.
        ExplicitObject => Operand("[](this Any self) { return 1; }()"),
        // g++ 14 counts it apart from the generic one after it.
        GenericExplicitObject => Operand("[](this auto self) { return 1; }() + [](auto q) { //@\n static int s = sink(q); //@\n return ++s; }(1)"),
        // In the pattern only: the instantiation discards it.
        DiscardedExplicitObject => Operand("({ if constexpr (sizeof(T) == 1) { auto n = [](this auto self) { return 1; }; n(); } 1; })"),
        InitCapture => Operand("[q =\n [] { return sink(1); }() //@\n] { return q; }()"),
        TrailingReturnType => Operand("[]() -> decltype([] { return 1; }()) { return 1; }()"),
        TemplateArgument => Operand("Value<[] { return 1; }>::value"),
        TemplateTypeArgument => Operand("Size<decltype([] { return 1; })>::value"),
        Nested => Operand("[] { return\n [] { return sink(1); }(); }() //@"),
        NestedDefaultArgument => Operand("[] { return [](int q = [] { return sink(1); }()) { return q; }(); }()"),
        // g++ 13 and 14 lose what stands beside this one.
        RequiresExpression => Operand("int(requires { [] {}; })"),
        RequiresParameter => Operand("int(requires (decltype([] { return 1; }) q) { q; })"),
        RequiresClause => Operand("[]<class U>(U t) requires (sizeof([] { return 1; }) == 1) { return t; }(1)"),
        Decltype => Operand("decltype([] { return 1; }())(1)"),
        Typeid => Operand("(&typeid([] { return 1; }) != nullptr)"),
        Parenthesized => Operand("([] { return sink(1); }()) //@"),
        FunctionalCast => Operand("int([] { return sink(1); }()) //@"),
        BracedCast => Operand("int{[] { return sink(1); }()} //@"),
        CStyleCast => Operand("(int)[] { return sink(1); }() //@"),
        StaticCast => Operand("static_cast<int>([] { return sink(1); }()) //@"),
        CallArgument => Operand("id([] { return sink(1); }()) //@"),
        LambdaArgument => Operand("apply([] { return sink(1); }) //@"),
        BracedArgument => Operand("sum({1, [] { return sink(1); }()}) //@"),
        Aggregate => Operand("Pair{1, [] { return sink(1); }()}.b //@"),
        AggregateObject => Operand("Pair{.a = 1, .b = [] { return sink(1); }()}.b //@"),
        ParenthesizedAggregate => Operand("Pair(1, [] { return sink(1); }()).b //@"),
        TemporaryObject => Operand("Num([] { return sink(1); }()).v //@"),
        DestroyedObject => Operand("Gone([] { return sink(1); }()).v //@"),
        BracedObject => Operand("Num{[] { return sink(1); }()}.v //@"),
        MemberCall => Operand("Num(1).get([] { return sink(1); }()) //@"),
        OverloadedOperator => Operand("(Num(1) + Num([] { return sink(1); }())) //@"),
        ArrayIndex => Operand("\"ab\"[([] { return sink(1); }())] //@"),
        Condition => Operand("([] { return sink(1); }() ? 1 : 2) //@"),
        TrueArm => Operand("(sink(3) ? [] { return sink(1); }() : 2) //@"),
        FalseArm => Operand("(sink(3) ? 1 : [] { return sink(1); }()) //@"),
        OmittedArm => Operand("([] { return sink(1); }() ?: 2) //@"),
        LogicalAnd => Operand("(sink(3) && [] { return sink(1); }()) //@"),
        LogicalOr => Operand("([] { return sink(1); }() || sink(3)) //@"),
        Comma => Operand("(sink(3), [] { return sink(1); }()) //@"),
        Unary => Operand("-[] { return sink(1); }() //@"),
        NewInitializer => Operand("*new int([] { return sink(1); }()) //@"),
        NewSize => Operand("*new int[([] { return sink(1); }())] //@"),
        Throw => Operand("(sink(3) ? 1 : throw [] { return sink(1); }()) //@"),
        // Several in one construct.
        Arguments => Operand("pick(\n [] { return sink(1); }(), //@\n [] { return sink(4); }()) //@"),
        BracedArguments => Operand("sum({\n [] { return sink(1); }(), //@\n [] { return sink(4); }()}) //@"),
        Initializers => Operand("Pair{\n [] { return sink(1); }(), //@\n [] { return sink(4); }()}.b //@"),
        ParenthesizedInitializers => Operand("Pair(\n [] { return sink(1); }(), //@\n [] { return sink(4); }()).b //@"),
        Arms => Operand("(\n [] { return sink(1); }() ? //@\n [] { return sink(4); }() : //@\n [] { return sink(5); }()) //@"),
        Operands => Operand("(\n [] { return sink(1); }() * //@\n [] { return sink(4); }()) //@"),
        OverloadedOperands => Operand("(Num(\n [] { return sink(1); }()) + //@\n Num([] { return sink(4); }())) //@"),
        Commas => Operand("(\n [] { return sink(1); }(), //@\n [] { return sink(4); }()) //@"),
        ObjectAndArgument => Operand("Num(\n [] { return sink(1); }()).get( //@\n [] { return sink(4); }()) //@"),
        CalleeAndArgument => Operand("[](int x) { return x; }( //@\n [] { return sink(4); }()) //@"),
        Captures => Operand("[x =\n [] { return sink(1); }(), y = //@\n [] { return sink(4); }()] { return //@\n x + y + [] { return sink(5); }(); }() //@"),
        SizeAndInitializer => Operand("*new int[(\n [] { return sink(1); }())]{ //@\n [] { return sink(4); }()} //@"),
        // Statements.
        StatementExpression => Statement("r += ({ [] { return sink(1); }(); }); //@"),
        Expression => Statement("[] { return sink(1); }(); //@"),
        CopyInitializer => Statement("int x = [] { return sink(1); }(); //@\nr += x;"),
        ParenthesizedInitializer => Statement("int x([] { return sink(1); }()); //@\nr += x;"),
        BracedInitializer => Statement("int x{[] { return sink(1); }()}; //@\nr += x;"),
        ObjectInitializer => Statement("Num x([] { return sink(1); }()); //@\nr += x.v;"),
        LambdaVariable => Statement("auto x = [] { return sink(1); }; //@\nr += x();"),
        ReferenceInitializer => Statement("const int& x = [] { return sink(1); }(); //@\nr += x;"),
        StaticLocalInitializer => Statement(
                "static int x = //@
 [] { return sink(1); }(); //@\nr += ++x;",
            ),
        DecltypeVariable => Statement("decltype([] { return 1; }()) x = 1;\nr += x;"),
        AliasDeclaration => Statement("using X = decltype([] { return 1; });\nr += Size<X>::value;"),
        ArrayBound => Statement("int x[sizeof([] { return 1; })] = {};\nr += x[0];"),
        StaticAssert => Statement("static_assert([] { return 1; }());"),
        StructuredBinding => Statement("auto [x, y] = Pair{1, [] { return sink(1); }()}; //@\nr += x + y;"),
        LocalClass => Statement(
                "struct L { int m() { return\n [] { return sink(1); }(); } }; //@\nr += L().m();",
            ),
        IfInitializer => Statement("if (int x = [] { return sink(1); }(); x) //@\n r += x;"),
        IfCondition => Statement("if ([] { return sink(1); }()) //@\n ++r;"),
        IfVariable => Statement("if (int x = [] { return sink(1); }()) //@\n r += x;"),
        IfThen => Statement("if (r)\n r += [] { return sink(1); }(); //@"),
        IfElse => Statement("if (r) ++r; else\n r += [] { return sink(1); }(); //@"),
        ConstantIf => Statement("if constexpr (sizeof(r) != 0)\n r += [] { return sink(1); }(); //@"),
        DiscardedIf => Statement("if constexpr (sizeof(r) == 0) r += [] { return sink(1); }();"),
        SwitchCondition => Statement("switch ([] { return sink(1); }()) { //@\n case 1: ++r; }"),
        SwitchBody => Statement("switch (r) { case 1:\n r += [] { return sink(1); }(); } //@"),
        WhileCondition => Statement("while ([] { return sink(1); }()) //@\n ++r;"),
        WhileBody => Statement("while (++r < 2)\n r += [] { return sink(1); }(); //@"),
        DoBody => Statement("do\n r += [] { return sink(1); }(); //@\nwhile (++r < 2);"),
        DoCondition => Statement("do ++r;\nwhile ([] { return sink(1); }()); //@"),
        ForInitializer => Statement("for (int x = [] { return sink(1); }(); x; x = 0) //@\n ++r;"),
        ForCondition => Statement("for (; [] { return sink(1); }();) //@\n ++r;"),
        ForIncrement => Statement("for (; r < 2; r += [] { return sink(1); }()) //@\n ++r;"),
        ForBody => Statement("for (; r < 2;)\n r += [] { return sink(1); }(); //@"),
        RangeInitializer => Statement(
                "using A = int[1];\nfor (int x : A{[] { return sink(1); }()}) //@\n r += x;",
            ),
        RangeBody => Statement(
                "int a[1] = {1};\nfor (int x : a)\n r += x + [] { return sink(1); }(); //@",
            ),
        ThrowStatement => Statement("if (r) throw\n [] { return sink(1); }(); //@"),
        TryBody => Statement("try {\n r += [] { return sink(1); }(); //@\n} catch (int) { }"),
        CatchBody => Statement("try { sink(1); } catch (int) {\n r += [] { return sink(1); }(); } //@"),
        Labelled => Statement("if (r) goto x;\nx: r += [] { return sink(1); }(); //@"),
        Attributed => Statement("if (r) [[likely]]\n r += [] { return sink(1); }(); //@"),
        // Several in one construct.
        Assignment => Statement("int a[2] = {};\na[(\n [] { return sink(1); }()) & 1] = //@\n [] { return sink(4); }(); //@\nr += a[0];"),
        CompoundAssignment => Statement("int a[2] = {};\na[([] { return sink(1); }()) & 1] += //@\n [] { return sink(4); }(); //@\nr += a[0];"),
        Declarators => Statement("int x =\n [] { return sink(1); }(), y( //@\n [] { return sink(4); }()); //@\nr += x + y;"),
        IfParts => Statement("if (int x =\n [] { return sink(1); }(); //@\n [] { return sink(4); }()) //@\n r +=\n [] { return sink(5); }(); else r += //@\n [] { return sink(6); }(); //@"),
        SwitchParts => Statement("switch (int x =\n [] { return sink(1); }(); //@\n [] { return sink(4); }()) { case 1: //@\n r += [] { return sink(5); }(); break; default: //@\n r += [] { return sink(6); }(); } //@"),
        ForParts => Statement("for (int x =\n [] { return sink(1); }(); //@\n [] { return sink(4); }(); //@\n [] { return sink(5); }()) //@\n r += [] { return sink(6); }(); //@"),
        WhileParts => Statement("while (\n [] { return sink(1); }()) //@\n r += [] { return sink(4); }(); //@"),
        DoParts => Statement("do r +=\n [] { return sink(1); }(); while ( //@\n [] { return sink(4); }()); //@"),
        RangeParts => Statement("using A = int[1];\nfor (int y =\n [] { return sink(1); }(); //@\n int x : A{[] { return sink(4); }()}) //@\n r += y + x +\n [] { return sink(5); }(); //@"),
        TryParts => Statement("try { r +=\n [] { return sink(1); }(); //@\n} catch (int) { r +=\n [] { return sink(4); }(); //@\n} catch (...) { r +=\n [] { return sink(5); }(); } //@"),
    }
}

/// The text of a position.
enum Text {
    /// Nothing.
    Empty,
    /// An `int` operand.
    Operand(&'static str),
    /// The same, after a declaration of its own.
    Declared(&'static str, &'static str),
    /// A statement, `r` being an `int` variable.
    Statement(&'static str),
}

const PRELUDE: &str = "namespace std { struct type_info; }
int sink(int);
template <class T> struct Size { static constexpr int value = 1; };
template <auto F> struct Value { static constexpr int value = 1; };
template <class F> inline int apply(F f) { return f(); }
inline int id(int x) { return x; }
inline int pick(int x, int y) { return x - y; }
struct Any { template <class T> Any(T) {} };
struct Pair { int a, b; };
inline int sum(Pair p) { return p.a + p.b; }
struct Num { int v; Num(int x) : v(x) {} int get(int x) const { return v + x; } };
struct Gone { int v; Gone(int x); ~Gone(); };
inline int operator+(Num a, Num b) { return a.v + b.v; }
";

/// The subject: its call operator, a static local in it, and its guard.
const SUBJECT: &str = "[] { //@
  static int s = sink(2); //@
  return ++s; }()
";

/// The subject converted to a pointer to function: with the conversion
/// function, and the function that returns.
const CONVERTED: &str = "(+[] { //@
  static int s = sink(2); //@
  return ++s; })()
";

impl Holder {
    /// The holder around an `int` expression.
    fn around(self, e: &str) -> String {
        let returned = format!("{{ return\n{e}; }}");
        match self {
            Holder::InlineFunction
            | Holder::ExternFunction
            | Holder::MemberFunction
            | Holder::FunctionTemplate
            | Holder::MemberOfClassTemplate
            | Holder::CallOperator
            | Holder::GenericCallOperator => self.with_body(&returned).expect("a body"),
            Holder::ConstructorBody => {
                let body = format!("{{ v =\n{e}; }}");
                self.with_body(&body).expect("a body")
            }
            Holder::ConstructorInitializer => format!(
                "struct H {{ int u, v; H(); }};
H::H() : v( //@
{e}), u(
[] {{ return sink(5); }}()) //@
{{}}
int use() {{ return H().v; }}
"
            ),
            Holder::ConstructorInitializerOfClassTemplate => format!(
                "template <class T> struct H {{ int u, v;
H() : v( //@
{e}), u(
[] {{ return sink(5); }}()) //@
{{}} }};
int use() {{ return H<int>().v; }}
"
            ),
            Holder::InlineVariable => {
                format!("inline int v = //@\n{e};\nint use() {{ return v; }}\n")
            }
            Holder::PlainVariable => {
                format!("namespace n {{ int v = //@\n{e}; }}\nint use() {{ return n::v; }}\n")
            }
            Holder::InternalVariable => {
                format!("static int v = //@\n{e};\nint use() {{ return v; }}\n")
            }
            Holder::StaticMember => format!(
                "struct H {{ static inline int v = //@\n{e}; }};\nint use() {{ return H::v; }}\n"
            ),
            Holder::StaticMemberOfClassTemplate => format!(
                "template <class T> struct H {{ static inline int v = //@\n{e}; }};
int use() {{ return H<int>::v; }}\n"
            ),
            Holder::VariableTemplate => {
                format!("template <class T> int v = //@\n{e};\nint use() {{ return v<int>; }}\n")
            }
            Holder::DefaultMemberInitializer => {
                format!("struct H {{ int v =\n{e}; }};\nint use() {{ return H().v; }}\n")
            }
            Holder::DefaultMemberInitializerOfClassTemplate => format!(
                "template <class T> struct H {{ int v =\n{e}; }};
int use() {{ return H<int>().v; }}\n"
            ),
        }
    }

    /// The holder with `body` for its function body, if it has one.
    fn with_body(self, body: &str) -> Option<String> {
        Some(match self {
            Holder::InlineFunction => {
                format!("inline int h() //@\n{body}\nint use() {{ return h(); }}\n")
            }
            Holder::ExternFunction => format!("int h() //@\n{body}\n"),
            Holder::MemberFunction => {
                format!("struct H {{\nint h() //@\n{body} }};\nint use() {{ return H().h(); }}\n")
            }
            Holder::FunctionTemplate => format!(
                "template <class T> int h() //@\n{body}\nint use() {{ return h<int>(); }}\n"
            ),
            Holder::MemberOfClassTemplate => format!(
                "template <class T> struct H {{\nint h() //@\n{body} }};
int use() {{ return H<int>().h(); }}\n"
            ),
            Holder::ConstructorBody => format!(
                "struct H {{ int v; H(); }};\nH::H() //@\n{body}\nint use() {{ return H().v; }}\n"
            ),
            Holder::CallOperator => format!("int h() //@\n{{ return [] //@\n{body}(); }}\n"),
            Holder::GenericCallOperator => {
                format!("int h() //@\n{{ return [](auto) //@\n{body}(1); }}\n")
            }
            Holder::ConstructorInitializer
            | Holder::ConstructorInitializerOfClassTemplate
            | Holder::InlineVariable
            | Holder::PlainVariable
            | Holder::InternalVariable
            | Holder::StaticMember
            | Holder::StaticMemberOfClassTemplate
            | Holder::VariableTemplate
            | Holder::DefaultMemberInitializer
            | Holder::DefaultMemberInitializerOfClassTemplate => return None,
        })
    }

    /// Whether it is a function with a template parameter `T` around it.
    fn is_templated_function(self) -> bool {
        matches!(
            self,
            Holder::FunctionTemplate
                | Holder::MemberOfClassTemplate
                | Holder::ConstructorInitializerOfClassTemplate
        )
    }

    /// The program with a second lambda-expression at `position`, between
    /// two of `subject`.
    fn program(self, position: Position, subject: &str) -> Option<String> {
        if position == Position::DiscardedExplicitObject && !self.is_templated_function() {
            return None;
        }
        let (declared, text) = match position.text() {
            Empty => ("", self.around(&format!("{subject}+ {subject}"))),
            Operand(e) => ("", self.around(&format!("{subject}+ {e}\n+ {subject}"))),
            Declared(d, e) => (d, self.around(&format!("{subject}+ {e}\n+ {subject}"))),
            Statement(s) => {
                let end = if self == Holder::ConstructorBody { "v = r;" } else { "return r;" };
                let body =
                    format!("{{ int r = 0;\nr += {subject};\n{s}\nr += {subject};\n{end} }}");
                ("", self.with_body(&body)?)
            }
        };
        Some(format!("{PRELUDE}{declared}\n{text}"))
    }
}

/// Every position in every holder that can have it, and some with subjects
/// that are converted.
pub(super) fn cells() -> Vec<Cell> {
    let mut out = Vec::new();
    for &h in Holder::ALL {
        for &p in Position::ALL {
            if let Some(src) = h.program(p, SUBJECT) {
                out.push(Cell { name: format!("{h:?}-{p:?}"), src, undefined: false });
            }
        }
        for p in [Position::None, Position::Plain, Position::Nested, Position::DefaultArgument] {
            if let Some(src) = h.program(p, CONVERTED) {
                out.push(Cell { name: format!("{h:?}-{p:?}-Converted"), src, undefined: false });
            }
        }
    }
    out
}
