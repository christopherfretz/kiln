//! Variables of static or thread storage duration: what kind, and how they
//! are initialized.

use super::{Cell, MARK, every, every_text};

every! {
    /// The kind of variable.
    enum Kind {
        Namespace,
        Internal,
        Inline,
        InlineOfNamespace,
        StaticMember,
        StaticMemberOfClassTemplate,
        VariableTemplate,
        ThreadLocal,
        InlineThreadLocal,
        ThreadLocalMember,
        ThreadLocalTemplate,
        StaticLocal,
        StaticLocalOfTemplate,
        ThreadLocalLocal,
        PartialSpecialization,
        ConstantTemplate,
        ConstantInlineTemplate,
        ConstantThreadLocalTemplate,
        ConstantMemberTemplate,
        ConstantPartialSpecialization,
        // First declared `extern`: no g++ defines a specialization.
        ExternTemplate,
        ExternThreadLocalTemplate,
        ConstantExternTemplate,
        ConstantExternThreadLocalTemplate,
    }
}

every_text! {
    /// The initializer.
    enum Form: (&'static str, &'static str) {
        Constant => ("int @", " = 3"),
        Zero => ("int @", ""),
        Literal => ("const char* @", " = \"text\""),
        Address => ("D* @", " = &global"),
        Call => ("int @", " = sink(1)"),
        CallOfInline => ("int @", " = inlined(1)"),
        CallOfConstexpr => ("int @", " = folded(1)"),
        CallWithObject => ("int @", " = by(D(1))"),
        Arithmetic => ("int @", " = sink(1) * 2 + -sink(2)"),
        Conditional => ("int @", " = sink(1) ? 2 : sink(3)"),
        Lambda => ("auto @", " = [] { return 1; }"),
        LambdaCall => ("int @", " = [] { return sink(1); }() //@\n"),
        New => ("D* @", " = new D(1)"),
        Member => ("int @", " = global.x"),
        Constructor => ("D @", "(1)"),
        DefaultConstructor => ("D @", ""),
        ConstantConstructor => ("C @", "(1)"),
        CopyOfTemporary => ("D @", " = D(1)"),
        BracedConstructor => ("D @", "{1}"),
        FoldedConstructor => ("F @", "(1)"),
        Array => ("int @[2]", " = {1, sink(2)}"),
        ArrayOfObjects => ("D @[2]", " = {D(1), D(2)}"),
        ArrayOfConstantObjects => ("C @[2]", " = {C(1), C(2)}"),
        Aggregate => ("P @", " = {1, sink(2)}"),
        AggregateOfObjects => ("Two<D> @", " = {D(1), D(2)}"),
        AggregateOfConstantObjects => ("Two<C> @", " = {C(1), C(2)}"),
        InitializerList => ("std::initializer_list<D> @", " = {D(1), D(2)}"),
        InitializerListOfConstants => ("std::initializer_list<C> @", " = {C(1), C(2)}"),
        InitializerListOfNumbers => ("std::initializer_list<int> @", " = {1, sink(2)}"),
        InitializerListArgument => ("L @", "{D(1), D(2)}"),
        AggregateHoldingReference => ("R<D> @", "{D(1)}"),
        AggregateHoldingConstantReference => ("R<C> @", "{C(1)}"),
        AggregateHoldingNumberReference => ("R<int> @", "{sink(1)}"),
        AggregateHoldingBoundReference => ("R<D> @", "{bound(1)}"),
        NestedAggregateHoldingReference => ("N<C> @", "{sink(1), {C(1)}}"),
        ArrayHoldingReference => ("R<D> @[2]", "{{D(1)}, {D(2)}}"),
        ParenthesizedAggregateHoldingReference => ("R<D> @", "(D(1))"),
        DefaultMemberHoldingReference => ("M @", "{}"),
        ReferenceToTemporary => ("const D& @", " = D(1)"),
        ReferenceToConstantTemporary => ("const C& @", " = C(1)"),
        RvalueReferenceToTemporary => ("D&& @", " = D(1)"),
        ReferenceToNumber => ("const int& @", " = sink(1)"),
        ReferenceToConstantNumber => ("const int& @", " = 1"),
        ReferenceToMember => ("const int& @", " = D(1).x"),
        ReferenceToList => ("const std::initializer_list<C>& @", " = {C(1)}"),
        ReferenceToObject => ("D& @", " = global"),
        ReferenceToCall => ("const D& @", " = bound(1)"),
        ReferenceThroughConditional => ("const D& @", " = sink(1) ? D(1) : D(2)"),
        ReferenceThroughComma => ("const D& @", " = (sink(1), D(1))"),
        Load => ("int @", " = counter"),
        LoadOfConstant => ("int @", " = fixed"),
        /// Of the function a static local is in.
        LoadOfParameter => ("int @", " = p"),
        LoadOfMember => ("int @", " = object.a"),
        LoadOfConstantMember => ("int @", " = object.c"),
        LoadThroughReference => ("int @", " = alias"),
        ConvertedLoad => ("long @", " = counter"),
        LoadThroughAddress => ("int @", " = *&counter"),
        LoadOfElement => ("int @", " = table[1]"),
        LoadTimesZero => ("int @", " = counter * 0"),
        LoadTimesOne => ("int @", " = counter * 1"),
        Difference => ("int @", " = counter - counter"),
        SelfComparison => ("bool @", " = counter == counter"),
        SameArms => ("int @", " = counter ? 3 : 3"),
        KnownAnd => ("bool @", " = counter && 0"),
        KnownOr => ("bool @", " = counter || 1"),
        CallTimesZero => ("int @", " = sink(1) * 0"),
        CallAndConstant => ("int @", " = (sink(1), 3)"),
        CallAndKnown => ("bool @", " = sink(1) && 0"),
        KnownAndCall => ("bool @", " = 0 && sink(1)"),
        CallInArm => ("int @", " = counter ? sink(1) : 3"),
        ConstantFunction => ("int @", " = settled(1) * 0"),
        PureFunction => ("int @", " = watched(1) * 0"),
        LibraryFunction => ("int @", " = abs(-3)"),
        LibraryFunctionOfFloat => ("double @", " = sin(1.0)"),
        BuiltinFunction => ("int @", " = __builtin_popcount(sink(1)) * 0"),
        Overflow => ("int @", " = 2147483647 + 1"),
        DivisionByZero => ("int @", " = 1 / 0"),
        TooFarShift => ("int @", " = 1 << 40"),
        AddressComparison => ("bool @", " = &counter == &fixed"),
        CastOfAddress => ("int @", " = (int)(long)&counter"),
        CopyOfObject => ("P @", " = pair"),
        ValueOfClass => ("P @", " = P()"),
        DefaultArgument => ("int @", " = given()"),
        DefaultMember => ("U @", "{}"),
        DefaultMemberOfConstants => ("V @", "{}"),
        DefaultMemberReadingMember => ("W @", "{1}"),
        MissingMember => ("Two<int> @", "{sink(1)}"),
        ParenthesizedAggregate => ("P @", "(1, sink(2))"),
        MemberFunction => ("int @", " = D(1).get()"),
        OverloadedOperator => ("int @", " = D(1) + 2"),
        Literals => ("int @", " = take(1.5, 'c', true, nullptr, \"text\")"),
        Casts => ("long @", " = long(sink(1)) + (long)sink(2) + static_cast<long>(sink(3)) + (sink(4))"),
        ValueOfType => ("int @", " = int() + sink(1)"),
        Sizes => ("int @", " = sizeof(int) + sizeof(sink(1)) + sink(2)"),
        SizeOfCall => ("int @", " = sizeof(sink(1))"),
        NoexceptOfCall => ("bool @", " = noexcept(sink(1))"),
        Element => ("int @", " = table[sink(1)]"),
        NewArray => ("D* @", " = new D[2]"),
        NewOfNumber => ("int* @", " = new int(3)"),
        ValueOfNew => ("int @", " = *new int(3)"),
        NewAndDelete => ("int @", " = Owner(new int(3)).get()"),
        ConstantFunctionOfCall => ("int @", " = folded(sink(1))"),
        ConstantFunctionCalling => ("int @", " = calling(1)"),
        ConstantFunctionBranching => ("int @", " = branching(1)"),
        ConstantFunctionThrowing => ("int @", " = branching(0)"),
        ConstantFunctionLooping => ("int @", " = looping(300000)"),
        ConstantDestructor => ("K @", "{1}"),
        ConstantObjectWithDestructor => ("const K @", "{1}"),
        LambdaWithStatic => ("int @", " = [] { static int q = 3; return q; }()"),
        LambdaWithCapture => ("int @", " = [q = sink(1)] { return q; }() //@\n"),
        LambdaOfConstant => ("int @", " = [](int q) { return q; }(1)"),
        Requirement => ("int @", " = sink(1) + int(requires { sink(2); })"),
        LambdaAndRequirement => ("int @", " = [] { return sink(1); }() + int(requires { [] { return 1; }(); })"),
        ReferenceInMember => ("H @", "{1}"),
    }
}

const PRELUDE: &str = "namespace std { template <class T> class initializer_list { const T* p; decltype(sizeof 0) n; public: const T* begin() const { return p; } }; }
int sink(int);
inline int inlined(int x) { return x + 1; }
constexpr int folded(int x) { return x + 1; }
struct D { int x; D(); D(int); D(const D&); ~D(); int get() const; int operator+(int) const; };
struct C { int x; constexpr C(int v) : x(v) {} ~C(); };
struct F { int x; F(int v) : x(v) {} };
struct P { int a, b; };
struct L { L(std::initializer_list<D>); };
template <class T> struct Two { T a, b; };
template <class T> struct R { const T& r; };
template <class T> struct N { int i; R<T> r; };
struct M { const D& r = D(7); };
extern D global;
int by(const D&);
const D& bound(int);
struct O { int a; const int c = 3; };
struct U { int a = sink(1); };
struct V { int a = 1; };
struct W { int a; int b = a + sink(1); };
struct K { int v; constexpr K(int x) : v(x) {} constexpr ~K() {} };
struct Owner { int* p; constexpr Owner(int* q) : p(q) {} constexpr ~Owner() { delete p; } constexpr int get() const { return *p; } };
struct H { const D& r; H(int x) : r(bound(x)) {} };
extern int counter;
const int fixed = sink(1);
extern int table[3];
extern O object;
extern P pair;
static int& alias = counter;
[[gnu::const]] int settled(int);
[[gnu::pure]] int watched(int);
extern \"C\" int abs(int);
extern \"C\" double sin(double);
int given(const D& = D(1), int = sink(2));
int take(double, char, bool, decltype(nullptr), const char*);
constexpr int calling(int x) { int y = x; return sink(y); }
constexpr int branching(int x) { if (x) return x; return sink(x); }
constexpr int looping(int x) { int r = 0; for (int i = 0; i < x; i++) r += i & 1; return r; }
";

impl Form {
    /// Whether the variable extends the lifetime of a temporary. Every g++
    /// fails with an internal error on one of a template first declared
    /// `extern`.
    fn extends_a_temporary(self) -> bool {
        matches!(
            self,
            Form::InitializerList
                | Form::InitializerListOfConstants
                | Form::AggregateHoldingReference
                | Form::AggregateHoldingConstantReference
                | Form::NestedAggregateHoldingReference
                | Form::ArrayHoldingReference
                | Form::DefaultMemberHoldingReference
                | Form::ReferenceToTemporary
                | Form::ReferenceToConstantTemporary
                | Form::RvalueReferenceToTemporary
                | Form::ReferenceToMember
                | Form::ReferenceToList
                | Form::ReferenceThroughConditional
                | Form::ReferenceThroughComma
        )
    }
}

impl Kind {
    /// Whether the variable is defined in a class, where no initializer is
    /// in parentheses.
    fn in_class(self) -> bool {
        matches!(
            self,
            Kind::StaticMember | Kind::StaticMemberOfClassTemplate | Kind::ThreadLocalMember
        )
    }

    fn is_local(self) -> bool {
        matches!(self, Kind::StaticLocal | Kind::StaticLocalOfTemplate | Kind::ThreadLocalLocal)
    }

    /// Whether the template of the variable is `const`.
    fn is_constant(self) -> bool {
        matches!(
            self,
            Kind::ConstantTemplate
                | Kind::ConstantInlineTemplate
                | Kind::ConstantThreadLocalTemplate
                | Kind::ConstantMemberTemplate
                | Kind::ConstantPartialSpecialization
                | Kind::ConstantExternTemplate
                | Kind::ConstantExternThreadLocalTemplate
        )
    }

    /// Whether the template of the variable is first declared `extern`.
    fn is_extern(self) -> bool {
        matches!(
            self,
            Kind::ExternTemplate
                | Kind::ExternThreadLocalTemplate
                | Kind::ConstantExternTemplate
                | Kind::ConstantExternThreadLocalTemplate
        )
    }

    /// Whether there is such a variable.
    fn has(self, i: Form) -> bool {
        let (ty, init) = i.text();
        // A reference is not `const`, nor is anything twice.
        let is_constant = ty.contains("& @") || ty.starts_with("const K");
        !(self.in_class() && init.starts_with('(')
            || i == Form::LoadOfParameter && !self.is_local()
            || self.is_constant() && (is_constant || i == Form::Zero)
            || self.is_extern() && i.extends_a_temporary()
            || (self.is_extern() || self == Kind::ConstantMemberTemplate) && ty.starts_with("auto"))
    }

    /// The definition of such a variable named `v`, and the expression that
    /// names it.
    fn definition(self, i: Form, v: &str) -> (String, String) {
        let (ty, init) = i.text();
        let ty = if self.is_constant() { ty.replace('@', "const @") } else { ty.to_owned() };
        let named = |name: &str| ty.replace('@', name);
        // The initializer is on a line of its own; `used` keeps a constant.
        let of = |name: &str| format!("{} __attribute__((used)) {MARK}\n{init};", named(name));
        let d = of(v);
        match self {
            Kind::Namespace => (d, v.to_owned()),
            Kind::Internal => (format!("static {d}"), v.to_owned()),
            Kind::Inline => (format!("inline {d}"), v.to_owned()),
            Kind::InlineOfNamespace => (format!("namespace n {{ inline {d} }}"), format!("n::{v}")),
            Kind::StaticMember => {
                (format!("struct S{v} {{\nstatic inline {d}\n}};"), format!("S{v}::{v}"))
            }
            Kind::StaticMemberOfClassTemplate => (
                format!("template <class T> struct S{v} {{\nstatic inline {d}\n}};"),
                format!("S{v}<int>::{v}"),
            ),
            Kind::VariableTemplate | Kind::ConstantTemplate => {
                (format!("template <class T> {d}"), format!("{v}<int>"))
            }
            Kind::ConstantInlineTemplate => {
                (format!("template <class T> inline {d}"), format!("{v}<int>"))
            }
            Kind::ThreadLocal => (format!("thread_local {d}"), v.to_owned()),
            Kind::InlineThreadLocal => (format!("inline thread_local {d}"), v.to_owned()),
            Kind::ThreadLocalMember => (
                format!("struct S{v} {{\nstatic inline thread_local {d}\n}};"),
                format!("S{v}::{v}"),
            ),
            Kind::ThreadLocalTemplate | Kind::ConstantThreadLocalTemplate => {
                (format!("template <class T> thread_local {d}"), format!("{v}<int>"))
            }
            Kind::StaticLocal => (
                format!("inline void* f{v}(int p) {{\nstatic {d}\nreturn (void*)&{v}; }}"),
                format!("*(int*)f{v}(1)"),
            ),
            Kind::StaticLocalOfTemplate => (
                format!(
                    "template <class T> void* f{v}(int p) {{\nstatic {d}\nreturn (void*)&{v}; }}"
                ),
                format!("*(int*)f{v}<int>(1)"),
            ),
            Kind::ThreadLocalLocal => (
                format!(
                    "inline void* f{v}(int p) {{\nstatic thread_local {d}\nreturn (void*)&{v}; }}"
                ),
                format!("*(int*)f{v}(1)"),
            ),
            Kind::ConstantMemberTemplate => (
                format!(
                    "struct S{v} {{ template <class T> static {}; }};\ntemplate <class T> {}",
                    named(v),
                    of(&format!("S{v}::{v}"))
                ),
                format!("S{v}::{v}<int>"),
            ),
            Kind::PartialSpecialization | Kind::ConstantPartialSpecialization => (
                format!(
                    "template <class T> int {v} = 1;\ntemplate <class T> {}",
                    of(&format!("{v}<T*>"))
                ),
                format!("{v}<int*>"),
            ),
            Kind::ExternTemplate | Kind::ConstantExternTemplate => (
                format!("template <class T> extern {};\ntemplate <class T> {d}", named(v)),
                format!("{v}<int>"),
            ),
            Kind::ExternThreadLocalTemplate | Kind::ConstantExternThreadLocalTemplate => (
                format!(
                    "template <class T> extern thread_local {};\ntemplate <class T> thread_local {d}",
                    named(v)
                ),
                format!("{v}<int>"),
            ),
        }
    }

    /// The program that defines such variables of the names `vs` and uses
    /// them.
    fn cell(self, i: Form, vs: &[&str]) -> Option<Cell> {
        if !self.has(i) {
            return None;
        }
        let of = |v: &&str| {
            let (definition, name) = self.definition(i, v);
            (definition + "\n", format!("(void*)&{name}, "))
        };
        let (definitions, uses): (Vec<_>, Vec<_>) = vs.iter().map(of).unzip();
        let src = format!(
            "{PRELUDE}{}void* use(int i) {{ void* all[] = {{{}}}; return all[i]; }}\n",
            definitions.concat(),
            uses.concat()
        );
        let name = format!("{self:?}-{i:?}{}", if vs.len() > 1 { "-Two" } else { "" });
        Some(Cell { name, src, undefined: self.is_extern() })
    }
}

/// Every initializer of every kind, and some for two variables, whose guards
/// are not to be exchanged.
pub(super) fn cells() -> Vec<Cell> {
    let mut out = Vec::new();
    for &k in Kind::ALL {
        out.extend(Form::ALL.iter().filter_map(|&i| k.cell(i, &["v"])));
        for i in [Form::Call, Form::CopyOfTemporary] {
            out.extend(k.cell(i, &["v", "w"]));
        }
    }
    out
}
