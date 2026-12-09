// [namespace.udecl], [temp.variadic] (WP-4920):
// Positive cases for pack-expanded using-declarations (`using Ms::fn...;`):
// - non-empty pack instantiation succeeds,
// - empty pack beside an own member declared earlier succeeds,
// - empty pack in a complete-class context beside a later own member succeeds,
// - empty pack beside another non-empty dependent using-declaration succeeds,
// - empty pack in a `requires` expression SFINAEs cleanly to `false`.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

struct BaseM {
    static constexpr int fn(double) { return 7; }
};
struct BaseP {
    static constexpr int fn(int) { return 9; }
};

// 1. Non-empty pack and complete-class body with later own member.
template<class... Ms> struct PackWithLaterOwn : Ms... {
    using Ms::fn...;
    static constexpr int w = fn(0);
    static constexpr int in_body() { return fn(0); }
    static constexpr int fn(int) { return 8; }
};
static_assert(PackWithLaterOwn<BaseM>::w == 7);
static_assert(PackWithLaterOwn<>::in_body() == 8);
static_assert(PackWithLaterOwn<BaseM>::in_body() == 8);

// 2. Empty pack beside an own member declared before the use.
template<class... Ms> struct PackWithEarlierOwn : Ms... {
    using Ms::fn...;
    static constexpr int fn(int) { return 8; }
    static constexpr int w = fn(0);
    constexpr int call_this() const { return this->fn(0); }
};
static_assert(PackWithEarlierOwn<>::w == 8);
static_assert(PackWithEarlierOwn<BaseM>::w == 8);
static_assert(PackWithEarlierOwn<>{}.call_this() == 8);

// 3. Empty pack beside a non-empty dependent using-declaration.
template<class P, class... Ms> struct PackAndSingle : P, Ms... {
    using Ms::fn...;
    using P::fn;
    static constexpr int w = fn(0);
};
static_assert(PackAndSingle<BaseP>::w == 9);
static_assert(PackAndSingle<BaseM, BaseP>::w == 9);

// 4. Empty pack in `requires` expressions evaluates to `false` without error.
template<class... Ms> struct PackRequires : Ms... {
    using Ms::fn...;
    static constexpr bool r_unqual = requires { fn(0); };
    static constexpr bool r_dot = requires(PackRequires x) { x.fn(0); };
    static constexpr bool r_arrow = requires(PackRequires* p) { p->fn(0); };
};
static_assert(!PackRequires<>::r_unqual);
static_assert(!PackRequires<>::r_dot);
static_assert(!PackRequires<>::r_arrow);
static_assert(PackRequires<BaseM>::r_unqual);
static_assert(PackRequires<BaseM>::r_dot);
static_assert(PackRequires<BaseM>::r_arrow);

// 5. Pack-expanded `using typename Ms::type...;` positive and SFINAE cases.
struct TypeA {
    using type = int;
};
struct TypeB {
    using type = int;
};
template<class... Ms> struct PackTypename : Ms... {
    using typename Ms::type...;
    static constexpr int w = sizeof(type);
    static constexpr bool r_unqual = requires { sizeof(type); };
    static constexpr bool r_qual = requires { typename PackTypename::type; };
};
static_assert(PackTypename<TypeA>::w == sizeof(int));
static_assert(PackTypename<TypeA, TypeB>::w == sizeof(int));
static_assert(!PackTypename<>::r_unqual);
static_assert(!PackTypename<>::r_qual);
static_assert(PackTypename<TypeA>::r_unqual);
static_assert(PackTypename<TypeA>::r_qual);
