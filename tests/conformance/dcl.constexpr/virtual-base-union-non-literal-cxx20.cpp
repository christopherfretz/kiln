// [basic.types.general]/10, [class.dtor]/9 (C++20): a class with a virtual base
// is not a literal type and has no constexpr destructor before C++26 (P3533R2).
// A union or class whose implicit or defaulted destructor subobjects include
// such a class (directly or through a wrapper class) also lacks a constexpr
// destructor in C++20, making the union (or enclosing struct with an anonymous
// union) non-literal and rejecting a defaulted `constexpr` destructor. WP-3948.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 37:13 error "constexpr variable cannot have non-literal type 'const U'"
//@ diag: 36:20 note "'U' is not literal because it has data member 'd' of non-literal type 'D'"
//@ diag: 40:14 error "constexpr variable cannot have non-literal type 'const U2'"
//@ diag: 39:21 note "'U2' is not literal because it has data member 'd' of non-literal type 'D'"
//@ diag: 44:14 error "constexpr variable cannot have non-literal type 'const UW'"
//@ diag: 43:21 note "'UW' is not literal because it has data member 'w' of non-literal type 'W'"
//@ diag: 47:14 error "constexpr variable cannot have non-literal type 'const AU'"
//@ diag: 46:13 note "'AU' is not literal because it has data member 'AU::(anonymous union at"
//@ diag: 49:17 error "defaulted definition of destructor cannot be marked constexpr before C++23"
//@ diag: 52:13 error "constexpr variable cannot have non-literal type 'const C'"
//@ diag: 51:8 note "struct with virtual base class is not a literal type"
//@ diag: 50:12 note "virtual base class declared here"
//@ diag: 53:24 error "default constructor cannot be 'constexpr' in a class with virtual base class"
//@ diag: 53:12 note "virtual base class declared here"
//@ diag: 54:19 error "constexpr function's 1st parameter type 'D' is not a literal type"
//@ diag: 34:8 note "struct with virtual base class is not a literal type"
//@ diag: 34:12 note "virtual base class declared here"
//@ diag: 55:25 error "variable of non-literal type 'D' cannot be defined in a constexpr function before C++23"
//@ diag: 34:8 note "struct with virtual base class is not a literal type"
//@ diag: 34:12 note "virtual base class declared here"
//@ diag: 56:25 error "variable of non-literal type 'D' cannot be defined in a constexpr function before C++23"
//@ diag: 34:8 note "struct with virtual base class is not a literal type"
//@ diag: 34:12 note "virtual base class declared here"
struct V { int x; };
struct D : virtual V {};
static_assert(!__is_literal_type(D));
union U { int a; D d; };
constexpr U u{.a = 1};
static_assert(!__is_literal_type(U));
union U2 { int a; D d; ~U2() = default; };
constexpr U2 u2{.a = 1};
static_assert(!__is_literal_type(U2));
struct W { D d; };
union UW { int a; W w; };
constexpr UW uw{.a = 1};
static_assert(!__is_literal_type(UW));
struct AU { union { int a; D d; }; };
constexpr AU au{.a = 1};
static_assert(!__is_literal_type(AU));
struct S { W w; constexpr ~S() = default; };
struct B : virtual V {};
struct C : B {};
constexpr C c{};
struct P : virtual V { constexpr P() = default; };
constexpr int fn(D) { return 0; }
constexpr int fn2() { D d; return 0; }
consteval int fn3() { D d; return 0; }
