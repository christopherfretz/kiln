// [basic.scope.class]/2, [class.mem.general]/7, [temp.dep.expr] (WP-4869):
// Inside a class template, a dependent member reference in a non-complete-class
// context (static data member initializer, nested type alias, member template
// default argument, trailing return type, etc.) binds to the definition-time
// found set (the `UnresolvedUsingValue` declarations and/or class members
// visible at that point) rather than re-looking up in the complete class at
// instantiation. Complete-class contexts (member function bodies, default
// member initializers, member function default arguments, exception
// specifications) still see declarations that appear later in the class body.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

struct BaseM {
    static constexpr int fn(double) { return 7; }
    template<class U> static constexpr int tfn(double) { return 7; }
};
struct BaseP {
    static constexpr int fn(int) { return 8; }
    template<class U> static constexpr int tfn(int) { return 8; }
};
struct BaseQ {
    static constexpr int fn(const char*) { return 9; }
};

// 1. Two dependent using-declarations: side A (both before w) vs side B (P::fn after w).
template<class M, class P>
struct TwoUsingsBefore : M, P {
    using M::fn;
    using P::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    static constexpr int in_defarg(int v = fn(0)) { return v; }
    int dmi = fn(0);
    static constexpr bool in_noexcept() noexcept(fn(0) == 8) { return noexcept(in_noexcept()); }
    using AliasTy = int[fn(0)];
    template<int N = fn(0)> struct TplDefArg { static constexpr int val = N; };
};

template<class M, class P>
struct TwoUsingsAfter : M, P {
    using M::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    static constexpr int in_defarg(int v = fn(0)) { return v; }
    int dmi = fn(0);
    static constexpr bool in_noexcept() noexcept(fn(0) == 8) { return noexcept(in_noexcept()); }
    using AliasTy = int[fn(0)];
    template<int N = fn(0)> struct TplDefArg { static constexpr int val = N; };
    using P::fn;
};

static_assert(TwoUsingsBefore<BaseM, BaseP>::w == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>::in_body() == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>::in_defarg() == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>{}.dmi == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>::in_noexcept());
static_assert(sizeof(TwoUsingsBefore<BaseM, BaseP>::AliasTy) / sizeof(int) == 8);
static_assert(TwoUsingsBefore<BaseM, BaseP>::TplDefArg<>::val == 8);

static_assert(TwoUsingsAfter<BaseM, BaseP>::w == 7);
static_assert(TwoUsingsAfter<BaseM, BaseP>::in_body() == 8);
static_assert(TwoUsingsAfter<BaseM, BaseP>::in_defarg() == 8);
static_assert(TwoUsingsAfter<BaseM, BaseP>{}.dmi == 8);
static_assert(TwoUsingsAfter<BaseM, BaseP>::in_noexcept());
static_assert(sizeof(TwoUsingsAfter<BaseM, BaseP>::AliasTy) / sizeof(int) == 7);
static_assert(TwoUsingsAfter<BaseM, BaseP>::TplDefArg<>::val == 7);

// 2. Dependent using-declaration + class's own static member function.
template<class M>
struct UsingAndOwnBefore : M {
    using M::fn;
    static constexpr int fn(int) { return 8; }
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    static constexpr int in_defarg(int v = fn(0)) { return v; }
    int dmi = fn(0);
    using AliasTy = int[fn(0)];
};

template<class M>
struct UsingAndOwnAfter : M {
    using M::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    static constexpr int in_defarg(int v = fn(0)) { return v; }
    int dmi = fn(0);
    using AliasTy = int[fn(0)];
    static constexpr int fn(int) { return 8; }
};

static_assert(UsingAndOwnBefore<BaseM>::w == 8);
static_assert(UsingAndOwnBefore<BaseM>::in_body() == 8);
static_assert(UsingAndOwnBefore<BaseM>::in_defarg() == 8);
static_assert(UsingAndOwnBefore<BaseM>{}.dmi == 8);
static_assert(sizeof(UsingAndOwnBefore<BaseM>::AliasTy) / sizeof(int) == 8);

static_assert(UsingAndOwnAfter<BaseM>::w == 7);
static_assert(UsingAndOwnAfter<BaseM>::in_body() == 8);
static_assert(UsingAndOwnAfter<BaseM>::in_defarg() == 8);
static_assert(UsingAndOwnAfter<BaseM>{}.dmi == 8);
static_assert(sizeof(UsingAndOwnAfter<BaseM>::AliasTy) / sizeof(int) == 7);

// 3. Dependent using-declaration + class's own member function template.
template<class M>
struct UsingAndOwnTplBefore : M {
    using M::fn;
    template<class T> static constexpr int fn(T) { return 8; }
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
};

template<class M>
struct UsingAndOwnTplAfter : M {
    using M::fn;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    int dmi = fn(0);
    template<class T> static constexpr int fn(T) { return 8; }
};

static_assert(UsingAndOwnTplBefore<BaseM>::w == 8);
static_assert(UsingAndOwnTplBefore<BaseM>::in_body() == 8);
static_assert(UsingAndOwnTplBefore<BaseM>{}.dmi == 8);

static_assert(UsingAndOwnTplAfter<BaseM>::w == 7);
static_assert(UsingAndOwnTplAfter<BaseM>::in_body() == 8);
static_assert(UsingAndOwnTplAfter<BaseM>{}.dmi == 8);

// 4. Current-instantiation qualified lookup (`QualMid::fn(1)`).
template<class M, class P>
struct QualMidBefore : M, P {
    using M::fn;
    using P::fn;
    static constexpr int w = QualMidBefore::fn(1);
    static constexpr int in_body() { return QualMidBefore::fn(1); }
};

template<class M, class P>
struct QualMidAfter : M, P {
    using M::fn;
    static constexpr int w = QualMidAfter::fn(1);
    static constexpr int in_body() { return QualMidAfter::fn(1); }
    using P::fn;
};

static_assert(QualMidBefore<BaseM, BaseP>::w == 8);
static_assert(QualMidBefore<BaseM, BaseP>::in_body() == 8);
static_assert(QualMidAfter<BaseM, BaseP>::w == 7);
static_assert(QualMidAfter<BaseM, BaseP>::in_body() == 8);

// 5. Template-id (`tfn<int>(1)`) with two dependent usings + own member template.
template<class M, class P>
struct TplIdBefore : M, P {
    using M::tfn;
    using P::tfn;
    template<class U> static constexpr int tfn(const char*) { return 9; }
    static constexpr int w = tfn<int>(1);
    static constexpr int in_body() { return tfn<int>(1); }
};

template<class M, class P>
struct TplIdAfter : M, P {
    using M::tfn;
    template<class U> static constexpr int tfn(const char*) { return 9; }
    static constexpr int w = tfn<int>(1);
    static constexpr int in_body() { return tfn<int>(1); }
    using P::tfn;
};

static_assert(TplIdBefore<BaseM, BaseP>::w == 8);
static_assert(TplIdBefore<BaseM, BaseP>::in_body() == 8);
static_assert(TplIdAfter<BaseM, BaseP>::w == 7);
static_assert(TplIdAfter<BaseM, BaseP>::in_body() == 8);

// 6. Variadic pack-expanded using-declaration (`using Ms::fn...;`).
template<class P, class... Ms>
struct PackUsingsBefore : P, Ms... {
    using Ms::fn...;
    using P::fn;
    static constexpr int w = fn(1);
    static constexpr int w2 = fn("hi");
    static constexpr int in_body() { return fn(1); }
};

template<class P, class... Ms>
struct PackUsingsAfter : P, Ms... {
    using Ms::fn...;
    static constexpr int w = fn(1);
    static constexpr int w2 = fn("hi");
    static constexpr int in_body() { return fn(1); }
    using P::fn;
};

static_assert(PackUsingsBefore<BaseP, BaseM, BaseQ>::w == 8);
static_assert(PackUsingsBefore<BaseP, BaseM, BaseQ>::w2 == 9);
static_assert(PackUsingsBefore<BaseP, BaseM, BaseQ>::in_body() == 8);
static_assert(PackUsingsAfter<BaseP, BaseM, BaseQ>::w == 7);
static_assert(PackUsingsAfter<BaseP, BaseM, BaseQ>::w2 == 9);
static_assert(PackUsingsAfter<BaseP, BaseM, BaseQ>::in_body() == 8);

// 7. Nested class referencing enclosing class's dependent using-declarations.
template<class M, class P>
struct OuterBefore : M, P {
    using M::fn;
    using P::fn;
    struct Inner {
        static constexpr int w = fn(1);
        static constexpr int in_body() { return fn(1); }
    };
};

template<class M, class P>
struct OuterAfter : M, P {
    using M::fn;
    struct Inner {
        static constexpr int w = fn(1);
        static constexpr int in_body() { return fn(1); }
    };
    using P::fn;
};

static_assert(OuterBefore<BaseM, BaseP>::Inner::w == 8);
static_assert(OuterBefore<BaseM, BaseP>::Inner::in_body() == 8);
static_assert(OuterAfter<BaseM, BaseP>::Inner::w == 7);
static_assert(OuterAfter<BaseM, BaseP>::Inner::in_body() == 8);

// 8. Non-static member functions in trailing return type (implicit and explicit `this->`)
//    vs complete-class contexts (body and DMI).
struct RetM { char fn(double) const; };
struct RetP { long long fn(int) const; };

template<class M, class P>
struct NSRetBefore : M, P {
    using M::fn;
    using P::fn;
    auto tr_impl() const -> decltype(fn(1));
    auto tr_expl() const -> decltype(this->fn(1));
    constexpr auto body_sz() const { return sizeof(decltype(fn(1))); }
    int dmi_sz = sizeof(decltype(fn(1)));
};

template<class M, class P>
struct NSRetAfter : M, P {
    using M::fn;
    auto tr_impl() const -> decltype(fn(1));
    auto tr_expl() const -> decltype(this->fn(1));
    constexpr auto body_sz() const { return sizeof(decltype(fn(1))); }
    int dmi_sz = sizeof(decltype(fn(1)));
    using P::fn;
};

static_assert(sizeof(decltype(NSRetBefore<RetM, RetP>{}.tr_impl())) == sizeof(long long));
static_assert(sizeof(decltype(NSRetBefore<RetM, RetP>{}.tr_expl())) == sizeof(long long));
static_assert(NSRetBefore<RetM, RetP>{}.body_sz() == sizeof(long long));
static_assert(NSRetBefore<RetM, RetP>{}.dmi_sz == sizeof(long long));

static_assert(sizeof(decltype(NSRetAfter<RetM, RetP>{}.tr_impl())) == sizeof(char));
static_assert(sizeof(decltype(NSRetAfter<RetM, RetP>{}.tr_expl())) == sizeof(char));
static_assert(NSRetAfter<RetM, RetP>{}.body_sz() == sizeof(long long));
static_assert(NSRetAfter<RetM, RetP>{}.dmi_sz == sizeof(long long));
