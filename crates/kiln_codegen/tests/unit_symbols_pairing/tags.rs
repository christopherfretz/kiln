//! Abi tags: what has the tag, how a type reaches it, and what is declared
//! with that type.
//!
//! A program has one carrier and one path, and every subject that can have
//! them, each at a line of its own and under a name of its own.

use std::fmt::Write as _;

use super::{Cell, every, every_text};

every_text! {
    /// What has the tag. The type that reaches it is `X`.
    enum Carrier: &'static str {
        /// Nothing: what is named without any tag.
        None => "struct X { BODY };",
        Class => "struct TAG(\"t\") X { BODY };",
        TwoTags => "struct TAG(\"t\", \"a\") X { BODY };",
        InlineNamespace => "inline namespace TAG(\"t\") in { struct X { BODY }; }",
        InlineNamespaceOfNamespace => "namespace out { inline namespace TAG(\"t\") in { struct X { BODY }; } }
using out::X;",
        ClassTemplate => "template <class T> struct TAG(\"t\") Of { BODY };\nusing X = Of<int>;",
        PartialSpecialization => "template <class T> struct Of;
template <class T> struct TAG(\"t\") Of<T*> { BODY };\nusing X = Of<int*>;",
        ExplicitSpecialization => "template <class T> struct Of;
template <> struct TAG(\"t\") Of<int> { BODY };\nusing X = Of<int>;",
        SpecializationOfTagged => "template <class T> struct TAG(\"t\") Of;
template <> struct Of<int> { BODY };\nusing X = Of<int>;",
        /// The tag is on the first declaration only.
        ForwardDeclared => "struct TAG(\"t\") X;\nstruct X { BODY };",
        ReopenedNamespace => "inline namespace TAG(\"t\") in {}\ninline namespace in { struct X { BODY }; }",
        DefaultTemplateArgument => "struct TAG(\"t\") Out {};
template <class T = Out> struct Of { BODY };\nusing X = Of<>;",
        MemberOfClass => "struct TAG(\"t\") Out { struct X { BODY }; };\nusing X = Out::X;",
        MemberOfClassTemplate => "template <class T> struct TAG(\"t\") Out { struct X { BODY }; };
using X = Out<int>::X;",
        TaggedMemberOfClassTemplate => "template <class T> struct Out { struct TAG(\"t\") X { BODY }; };
using X = Out<int>::X;",
        MemberDefinedOutside => "template <class T> struct Out { struct TAG(\"t\") X; };
template <class T> struct Out<T>::X { BODY };\nusing X = Out<int>::X;",
        DerivedClass => "struct TAG(\"t\") Base {};\nstruct X : Base { BODY };",
        Enumeration => "enum TAG(\"t\") X { x };",
        ScopedEnumeration => "enum class TAG(\"t\") X { x };",
        EnumerationOfClass => "struct TAG(\"t\") Out { enum X { x }; };\nusing X = Out::X;",
    }
}

every_text! {
    /// How type `F` of a subject reaches `X`.
    enum Path: &'static str {
        Value => "X",
        Pointer => "X*",
        Reference => "X&",
        ConstantReference => "const X&",
        RvalueReference => "X&&",
        ParameterOfFunction => "int (*)(X)",
        ResultOfFunction => "X (*)(int)",
        PointerToMember => "int X::*",
        TemplateArgument => "Box<X>",
        NestedTemplateArgument => "Box<Box<X>*>",
        PackArgument => "Pack<int, X>",
        TypeOfValueArgument => "Address<nullptr>",
        EntityOfValueArgument => "Any<&entity>",
        MemberOfValueArgument => "Any<&X::s>",
        PointerToMemberArgument => "Any<&X::v>",
        Enumerator => "Any<X::x>",
        MemberOfSpecialization => "Box<X>::In",
        AliasOfSpecialization => "Same<Box<X>>",
        /// `X` itself, through a member that is an alias.
        AliasMember => "Box<X>::type",
    }
}

every_text! {
    /// What is declared with type `F`. `#` makes a name unique, and what
    /// follows `use:` is evaluated in an external function.
    enum Subject: &'static str {
        // Functions.
        Parameter => "int f#(F) { return 1; } //@",
        TwoParameters => "int f#(F, F) { return 1; } //@",
        Result => "F f#() { return made<F>(); } //@",
        ParameterAndResult => "F f#(F) { return made<F>(); } //@",
        PointerResult => "Box<F>* f#() { return nullptr; } //@",
        TrailingResult => "auto f#() -> F { return made<F>(); } //@",
        DeducedResult => "auto f#() { return made<F>(); } //@",
        DeducedResultOfParameter => "auto f#(F) { return made<F>(); } //@",
        DeducedPointer => "auto* f#() { return (Box<F>*)nullptr; } //@",
        DeclaredTypeOfResult => "decltype(auto) f#() { return made<F>(); } //@",
        InlineParameter => "inline int f#(F) { return 1; } //@\nuse: f#(made<F>())",
        InlineResult => "inline F f#() { return made<F>(); } //@\nuse: f#()",
        InlineDeducedResult => "inline auto f#() { return made<F>(); } //@\nuse: f#()",
        InternalParameter => "static int f#(F) { return 1; } //@\nuse: f#(made<F>())",
        InternalResult => "static F f#() { return made<F>(); } //@\nuse: f#()",
        InternalDeducedResult => "static auto f#() { return made<F>(); } //@\nuse: f#()",
        UnnamedNamespaceResult => "namespace { F f#() { return made<F>(); } } //@\nuse: f#()",
        NamespaceResult => "namespace n { F f#() { return made<F>(); } } //@",
        NamespaceDeducedResult => "namespace n { auto f#() { return made<F>(); } } //@",
        NamespaceParameter => "namespace n { int f#(F) { return 1; } } //@",
        CResult => "extern \"C\" F f#() { return made<F>(); } //@",
        LabelledResult => "F f#() asm(\"label#\");\nF f#() { return made<F>(); } //@",
        FriendResult => "struct S# {\n friend F f#(S#) { return made<F>(); } }; //@\nuse: f#(S#())",
        FriendDeducedResult => "struct S# {\n friend auto f#(S#) { return made<F>(); } }; //@\nuse: f#(S#())",
        // Function templates.
        Argument => "template <class T> int f#() { return 1; } //@\ntemplate int f#<F>();",
        DeducedArgument => "template <class T> int f#(T) { return 1; } //@\ntemplate int f#<F>(F);",
        ArgumentAsResult => "template <class T> T f#() { return made<T>(); } //@\ntemplate F f#<F>();",
        ArgumentAsDeducedResult => "template <class T> auto f#() { return made<T>(); } //@\ntemplate auto f#<F>();",
        ResultOfTemplate => "template <class T> F f#(T) { return made<F>(); } //@\ntemplate F f#<int>(int);",
        DeducedResultOfTemplate => "template <class T> auto f#(T) { return made<F>(); } //@\ntemplate auto f#<int>(int);",
        ParameterOfTemplate => "template <class T> int f#(T, F) { return 1; } //@\ntemplate int f#<int>(int, F);",
        DefaultArgument => "template <class T = F> int f#(int) { return 1; } //@\nuse: f#(1)",
        ExplicitSpecialization => "template <class T> int f#(T);\ntemplate <> int f#<F>(F) { return 1; } //@",
        ExplicitSpecializationResult => "template <class T> T f#();\ntemplate <> F f#<F>() { return made<F>(); } //@",
        ExplicitSpecializationOfDeduced => "template <class T> auto f#(T) { return 1; }\ntemplate <> auto f#<int>(int) { return made<F>(); } //@",
        InternalDeducedResultOfTemplate => "template <class T> static auto f#(T) { return made<F>(); } //@\nuse: f#(1)",
        InternalPointerResultOfTemplate => "template <class T> static auto* f#(T) { return (Box<F>*)nullptr; } //@\nuse: f#(1)",
        InternalTemplate => "template <class T> static T f#() { return made<T>(); } //@\nuse: f#<F>()",
        ConstrainedTemplate => "template <class T> requires (sizeof(T) > 0) F f#(T) { return made<F>(); } //@\nuse: f#(1)",
        AbbreviatedTemplate => "inline F f#(auto) { return made<F>(); } //@\nuse: f#(1)",
        // Members.
        MemberParameter => "struct S# { int m(F); };\nint S#::m(F) { return 1; } //@",
        MemberResult => "struct S# { F m(); };\nF S#::m() { return made<F>(); } //@",
        MemberDeducedResult => "struct S# { auto m(); };\nauto S#::m() { return made<F>(); } //@",
        InlineMemberResult => "struct S# {\n F m() const { return made<F>(); } }; //@\nuse: S#().m()",
        StaticMemberResult => "struct S# {\n static F m() { return made<F>(); } }; //@\nuse: S#::m()",
        OperatorResult => "struct S# {\n F operator+(int) { return made<F>(); } }; //@\nuse: S#() + 1",
        CallOperatorParameter => "struct S# {\n int operator()(F) { return 1; } }; //@\nuse: S#()(made<F>())",
        Conversion => "struct S# {\n operator F() { return made<F>(); } }; //@\nuse: S#().operator F()",
        ConversionToPointer => "struct S# {\n operator Box<F>*() { return nullptr; } }; //@\nuse: S#().operator Box<F>*()",
        ConversionTemplate => "struct S# {\n template <class T> operator Box<T>*() { return nullptr; } }; //@\nuse: S#().operator Box<F>*()",
        ConversionOfTemplate => "template <class T> struct S# {\n operator T() { return made<T>(); } }; //@\ntemplate struct S#<F>;",
        MemberTemplateResult => "struct S# {\n template <class T> F m(T) { return made<F>(); } }; //@\nuse: S#().m(1)",
        MemberTemplateArgument => "struct S# {\n template <class T> T m() { return made<T>(); } }; //@\nuse: S#().m<F>()",
        MemberOfTemplate => "template <class T> struct S# {\n int m() { return 1; } }; //@\ntemplate struct S#<F>;",
        MemberOfTemplateResult => "template <class T> struct S# {\n T m() { return made<T>(); } }; //@\ntemplate struct S#<F>;",
        MemberOfTemplateOwnResult => "template <class T> struct S# {\n F m() { return made<F>(); } }; //@\ntemplate struct S#<int>;",
        MemberOfTemplateDeducedResult => "template <class T> struct S# {\n auto m() { return made<T>(); } }; //@\ntemplate struct S#<F>;",
        MemberOfTemplateOwnDeducedResult => "template <class T> struct S# {\n auto m() { return made<F>(); } }; //@\ntemplate struct S#<int>;",
        MemberOfTemplateOutside => "template <class T> struct S# { T m(); };\ntemplate <class T> T S#<T>::m() { return made<T>(); } //@\ntemplate struct S#<F>;",
        MemberOfNestedClass => "template <class T> struct S# {\n struct In {\n int m() { return 1; } }; }; //@\ntemplate struct S#<F>;",
        Constructor => "struct S# { S#(F); };\nS#::S#(F) {} //@",
        InlineConstructor => "struct S# {\n S#(F) {} }; //@\nuse: (S#(made<F>()), 0)",
        ConstructorTemplate => "struct S# {\n template <class T> S#(T) {} }; //@\nuse: (S#(made<F>()), 0)",
        ConstructorOfTemplate => "template <class T> struct S# {\n S#(int) {} //@\n ~S#() {} //@\n};\ntemplate struct S#<F>;",
        // Variables.
        Variable => "F v# = made<F>(); //@",
        ConstantVariable => "extern const F v#;\nconst F v# = made<F>(); //@",
        DeducedVariable => "auto v# = (Box<F>*)counted(); //@",
        NamespaceVariable => "namespace n { F v# = made<F>(); } //@",
        InternalVariable => "static F v# = made<F>(); //@\nuse: &v#",
        UnnamedNamespaceVariable => "namespace { F v# = made<F>(); } //@\nuse: &v#",
        InlineVariable => "inline F v# = made<F>(); //@\nuse: &v#",
        InlineVariableOfNamespace => "namespace n { inline F v# = made<F>(); } //@\nuse: &n::v#",
        ThreadLocal => "thread_local F v# = made<F>(); //@\nuse: &v#",
        InlineThreadLocal => "inline thread_local F v# = made<F>(); //@\nuse: &v#",
        CVariable => "extern \"C\" { F v# = made<F>(); } //@",
        StaticMember => "struct S# { static F v; };\nF S#::v = made<F>(); //@",
        InlineStaticMember => "struct S# {\n static inline F v = made<F>(); }; //@\nuse: &S#::v",
        StaticMemberOfTemplate => "template <class T> struct S# { static T v; };\ntemplate <class T> T S#<T>::v = made<T>(); //@\ntemplate struct S#<F>;",
        OtherStaticMemberOfTemplate => "template <class T> struct S# { static int v; };\ntemplate <class T> int S#<T>::v = counted(); //@\ntemplate struct S#<F>;",
        OwnStaticMemberOfTemplate => "template <class T> struct S# { static F v; };\ntemplate <class T> F S#<T>::v = made<F>(); //@\ntemplate struct S#<int>;",
        // Variable templates.
        VariableTemplateOfArgument => "template <class T> T v# = made<T>(); //@\nuse: &v#<F>",
        VariableTemplateOverArgument => "template <class T> int v# = counted(); //@\nuse: &v#<F>",
        VariableTemplateOfType => "template <class T> F v# = made<F>(); //@\nuse: &v#<int>",
        InlineVariableTemplateOfType => "template <class T> inline F v# = made<F>(); //@\nuse: &v#<int>",
        ThreadLocalTemplateOfType => "template <class T> thread_local F v# = made<F>(); //@\nuse: &v#<int>",
        PartialSpecializationOfType => "template <class T> int v# = 1;\ntemplate <class T> F v#<T*> = made<F>(); //@\nuse: &v#<int*>",
        ExplicitVariableSpecialization => "template <class T> int v# = 1;\ntemplate <> F v#<int> = made<F>(); //@",
        ExplicitVariableSpecializationOver => "template <class T> int v# = 1;\ntemplate <> int v#<F> = counted(); //@",
        MemberVariableTemplateOfType => "struct S# {\n template <class T> static inline F v = made<F>(); }; //@\nuse: &S#::v<int>",
        // Static locals, of the type and beside it.
        StaticLocal => "inline int f#() { //@\n static F s = made<F>(); //@\n return 1; }\nuse: f#()",
        StaticLocalOfExternal => "int f#() { //@\n static F s = made<F>(); //@\n return 1; }",
        StaticLocalOfInternal => "static int f#() { //@\n static F s = made<F>(); //@\n return 1; }\nuse: f#()",
        StaticLocalBesideParameter => "inline int f#(F) { //@\n static F s = made<F>(); //@\n return 1; }\nuse: f#(made<F>())",
        StaticLocalBesideResult => "inline F f#() { //@\n static F s = made<F>(); //@\n return made<F>(); }\nuse: f#()",
        OtherStaticLocalBesideParameter => "inline int f#(F) { //@\n static int s = counted(); //@\n return ++s; }\nuse: f#(made<F>())",
        OtherStaticLocalBesideResult => "inline F f#() { //@\n static int s = counted(); //@\n ++s; return made<F>(); }\nuse: f#()",
        OtherStaticLocalBesideDeducedResult => "inline auto f#() { //@\n static int s = counted(); //@\n ++s; return made<F>(); }\nuse: f#()",
        StaticLocalOfTemplate => "template <class T> int f#() { //@\n static T s = made<T>(); //@\n return 1; }\ntemplate int f#<F>();",
        OtherStaticLocalOfTemplate => "template <class T> int f#() { //@\n static F s = made<F>(); //@\n return 1; }\ntemplate int f#<int>();",
        StaticLocalOfTemplateResult => "template <class T> T f#() { //@\n static int s = counted(); //@\n ++s; return made<T>(); }\ntemplate F f#<F>();",
        StaticLocalOfMember => "struct S# {\n F m() { //@\n static F s = made<F>(); //@\n return made<F>(); } };\nuse: S#().m()",
        StaticLocalOfMemberOfTemplate => "template <class T> struct S# {\n T m() { //@\n static int s = counted(); //@\n ++s; return made<T>(); } };\ntemplate struct S#<F>;",
        StaticLocalOfConstructor => "struct S# {\n S#(F) { //@\n static F s = made<F>(); //@\n } };\nuse: (S#(made<F>()), 0)",
        StaticLocalOfConversion => "struct S# {\n operator F() { //@\n static int s = counted(); //@\n ++s; return made<F>(); } };\nuse: S#().operator F()",
        StaticLocalOfC => "extern \"C\" F f#() { //@\n static F s = made<F>(); //@\n return made<F>(); }",
        ThreadLocalLocal => "inline int f#() { //@\n static thread_local F s = made<F>(); //@\n return s, 1; }\nuse: f#()",
        // Closure types.
        ClosureParameter => "inline int f#() { return //@\n [](F) { return 1; }(made<F>()); } //@\nuse: f#()",
        ClosureResult => "inline int f#() { //@\n []() -> F { return made<F>(); }(); //@\n return 1; }\nuse: f#()",
        ClosureDeducedResult => "inline int f#() { //@\n [] { return made<F>(); }(); //@\n return 1; }\nuse: f#()",
        ClosureOfExternal => "int f#() { return //@\n [](F) { return 1; }(made<F>()); } //@",
        GenericClosure => "inline int f#() { return //@\n [](auto&& p) { return 1; }(made<F>()); } //@\nuse: f#()",
        GenericClosureResult => "inline int f#() { //@\n [](auto) { return made<F>(); }(1); //@\n return 1; }\nuse: f#()",
        ClosureBesideParameter => "inline int f#(F) { return //@\n [](int) { return 1; }(1); } //@\nuse: f#(made<F>())",
        ClosureBesideResult => "inline F f#() { //@\n [](int) { return 1; }(1); //@\n return made<F>(); }\nuse: f#()",
        ClosureOfTemplate => "template <class T> int f#() { return //@\n [](T) { return 1; }(made<T>()); } //@\ntemplate int f#<F>();",
        ClosureConverted => "inline int f#() { return //@\n (+[](F) { return 1; })(made<F>()); } //@\nuse: f#()",
        ClosureOfVariable => "inline int v# = //@\n [](F) { return counted(); }(made<F>()); //@\nuse: &v#",
        ClosureOfTaggedVariable => "inline F v# = //@\n []() -> decltype(auto) { return made<F>(); }(); //@\nuse: &v#",
        ClosureOfExternalVariable => "auto v# = //@\n [](F) { return 1; }; //@\nuse: v#(made<F>())",
        ClosureOfMember => "struct S# {\n int v =\n [](F) { return 1; }(made<F>()); }; //@\nuse: S#().v",
        ClosureOfTaggedMember => "struct S# {\n F v =\n []() -> decltype(auto) { return made<F>(); }(); }; //@\nuse: (S#(), 0)",
        GenericClosureOfTaggedMember => "struct S# {\n F v =\n [](auto) -> decltype(auto) { return made<F>(); }(1); }; //@\nuse: (S#(), 0)",
        GenericClosureOfVariable => "inline int v# = //@\n [](auto&& p) { return counted(); }(made<F>()); //@\nuse: &v#",
        StaticLocalOfClosure => "inline int f#() { return //@\n [](F) { //@\n static F s = made<F>(); //@\n return 1; }(made<F>()); }\nuse: f#()",
        StaticLocalOfClosureResult => "inline int f#() { //@\n [] { //@\n static int s = counted(); //@\n ++s; return made<F>(); }();\n return 1; }\nuse: f#()",
        ClosureAsArgument => "template <class T> int g#(T) { return 1; } //@\ninline int f#() { return g#( //@\n [](F) { return 1; }); }\nuse: f#()",
        LocalClass => "inline int f#(F) { struct L {\n F m() { return made<F>(); } }; L().m(); return 1; } //@\nuse: f#(made<F>())",
        // With a tag of their own.
        Tagged => "TAG(\"u\") int f#() { return 1; } //@",
        TaggedParameter => "TAG(\"u\") int f#(F) { return 1; } //@",
        TaggedResult => "TAG(\"u\") F f#() { return made<F>(); } //@",
        SameTagResult => "TAG(\"t\") F f#() { return made<F>(); } //@",
        TaggedVariable => "TAG(\"u\") F v# = made<F>(); //@",
        SameTagVariable => "TAG(\"t\") F v# = made<F>(); //@",
        TaggedInlineVariable => "TAG(\"u\") inline int v# = counted(); //@\nuse: &v#",
        TaggedTemplate => "template <class T> TAG(\"u\") int f#(T) { return 1; } //@\ntemplate int f#<F>(F);",
        TaggedVariableTemplate => "template <class T> TAG(\"u\") int v# = counted(); //@\nuse: &v#<F>",
        TaggedMember => "struct S# {\n TAG(\"u\") int m(F) { return 1; } }; //@\nuse: S#().m(made<F>())",
        TaggedMemberOfTemplate => "template <class T> struct S# {\n TAG(\"u\") int m(T) { return 1; } }; //@\ntemplate struct S#<F>;",
        TaggedMemberOutside => "template <class T> struct S# { TAG(\"u\") int m(T); };\ntemplate <class T> int S#<T>::m(T) { return 1; } //@\ntemplate struct S#<F>;",
        TaggedMemberOfSpecialization => "template <class T> struct S# { TAG(\"u\") int m() { return 1; } };\ntemplate <> int S#<F>::m() { return 2; } //@",
        TaggedStaticMemberOfTemplate => "template <class T> struct S# { TAG(\"u\") static int v; };\ntemplate <class T> int S#<T>::v = counted(); //@\ntemplate struct S#<F>;",
        TaggedStaticMemberOfSpecialization => "template <class T> struct S# { TAG(\"u\") static int v; };\ntemplate <> int S#<F>::v = counted(); //@",
        SpecializationOfTagged => "template <class T> TAG(\"u\") int f#(T) { return 1; }\ntemplate <> int f#<F>(F) { return 2; } //@",
        TaggedSpecialization => "template <class T> int f#(T) { return 1; }\ntemplate <> TAG(\"u\") int f#<F>(F) { return 2; } //@",
        SpecializationOfTaggedVariable => "template <class T> TAG(\"u\") int v# = 1;\ntemplate <> int v#<F> = counted(); //@",
        TaggedSpecializationOfVariable => "template <class T> int v# = 1;\ntemplate <> TAG(\"u\") int v#<F> = counted(); //@",
        TaggedConstructor => "struct S# {\n TAG(\"u\") S#(F) {} }; //@\nuse: (S#(made<F>()), 0)",
        StaticLocalOfTagged => "TAG(\"u\") inline int f#() { //@\n static F s = made<F>(); //@\n return 1; }\nuse: f#()",
        ClosureOfTagged => "TAG(\"u\") inline int f#() { return //@\n [](F) { return 1; }(made<F>()); } //@\nuse: f#()",
        MemberOfTaggedTemplate => "template <class T> struct TAG(\"u\") S# {\n int m() { return 1; } //@\n static int v; };\ntemplate <class T> int S#<T>::v = counted(); //@\ntemplate struct S#<F>;",
        MemberOfTaggedNamespace => "namespace n { inline namespace TAG(\"u\") w# {\n int f#(F) { return 1; } //@\n F g#() { return made<F>(); } //@\n F v# = made<F>(); //@\n} }",
        TaggedDeclaration => "TAG(\"u\") int f#(F);\nint f#(F) { return 1; } //@",
    }
}

/// The members of `X`: those a subject may be named after, and those that
/// are subjects.
const BODY: &str = "int v; X_(const X_&); ~X_();
int get() { return 1; } //@
static int of(X_*) { return 1; } //@
template <class U> int as(U) { return 1; } //@
static int s;
static inline int t = counted(); //@
";

const PRELUDE: &str = "#define TAG(...) __attribute__((abi_tag(__VA_ARGS__)))
int counted();
template <class T> T made();
template <class T> struct Box { T* p; struct In { T* p; In(const In&); ~In(); }; using type = T; Box(const Box&); ~Box(); };
template <class T> struct Box<T&> { T* p; struct In { T* p; In(const In&); ~In(); }; using type = T&; Box(const Box&); ~Box(); };
template <class T> struct Box<T&&> { T* p; struct In { T* p; In(const In&); ~In(); }; using type = T&&; Box(const Box&); ~Box(); };
template <class... T> struct Pack { int v; Pack(const Pack&); ~Pack(); };
template <auto V> struct Any { int v; Any(const Any&); ~Any(); };
template <class T> using Same = T;
";

impl Carrier {
    /// Whether `X` is an enumeration.
    fn is_enumeration(self) -> bool {
        matches!(
            self,
            Carrier::Enumeration | Carrier::ScopedEnumeration | Carrier::EnumerationOfClass
        )
    }

    /// The declaration of `X`, and what uses its members.
    fn declared(self) -> (String, &'static str) {
        let injected = match self {
            Carrier::ClassTemplate
            | Carrier::PartialSpecialization
            | Carrier::ExplicitSpecialization
            | Carrier::SpecializationOfTagged
            | Carrier::DefaultTemplateArgument => "Of",
            _ => "X",
        };
        let text = self.text().replace("BODY", &BODY.replace("X_", injected));
        let used = "made<X*>()->get(); X::of(made<X*>()); made<X*>()->as(1); (void)&X::t;\n";
        (text, if self.is_enumeration() { "" } else { used })
    }
}

impl Path {
    /// Whether there is such a type for `carrier`.
    fn is_of(self, carrier: Carrier) -> bool {
        match self {
            Path::PointerToMember | Path::MemberOfValueArgument | Path::PointerToMemberArgument => {
                !carrier.is_enumeration()
            }
            Path::Enumerator => carrier.is_enumeration(),
            _ => true,
        }
    }
}

/// How many subjects a program has. `nm` loses the lines of functions in
/// sections of their own when there are too many of them: with 30 subjects
/// some have none.
const TOGETHER: usize = 16;

/// Without `KILN_PAIRING_FULL`, one program in how many is judged.
const SHARE: usize = 4;

/// The program of `subjects`.
fn program(carrier: Carrier, path: Path, subjects: &[Subject]) -> String {
    let (declared, mut used) = {
        let (d, u) = carrier.declared();
        (d, u.to_owned())
    };
    let mut src = format!(
        "{PRELUDE}{declared}\nextern X entity;
template <X* P> struct Address {{ int v; Address(const Address&); ~Address(); }};
using F = {};\n",
        path.text()
    );
    for (i, s) in subjects.iter().enumerate() {
        let text = s.text().replace('#', &i.to_string());
        let (text, expression) = text.split_once("\nuse: ").unwrap_or((&text, ""));
        src.push_str(text);
        src.push('\n');
        if !expression.is_empty() {
            let _ = writeln!(used, "(void)({expression});");
        }
    }
    src + "void use() {\n" + &used + "}\n"
}

/// Every subject with every carrier and with every path; with `full`, with
/// every pair of a carrier and a path.
pub(super) fn cells(full: bool) -> Vec<Cell> {
    let mut out = Vec::new();
    for (n, &c) in Carrier::ALL.iter().enumerate() {
        for (m, &p) in Path::ALL.iter().enumerate().filter(|(_, p)| p.is_of(c)) {
            for (i, subjects) in Subject::ALL.chunks(TOGETHER).enumerate() {
                if !full && (n + m + i) % SHARE != 0 {
                    continue;
                }
                out.push(Cell {
                    name: format!("{c:?}-{p:?}-{i}"),
                    src: program(c, p, subjects),
                    undefined: false,
                });
            }
        }
    }
    out
}
