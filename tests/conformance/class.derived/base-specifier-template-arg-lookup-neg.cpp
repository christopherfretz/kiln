// [class.derived.general]/2: type-only lookup applies to the class-name of a
// base-specifier itself, NOT to qualified names inside a base-specifier's
// template-argument-list or decltype operand, which still use ordinary lookup
// (and ordinary constructor-name rules).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 33:19 error "member 'In' found in multiple base classes of different types"
//@ diag: 24:19 note "member type 'X::In' found by ambiguous name lookup"
//@ diag: 25:29 note "member found by ambiguous name lookup"
//@ diag: 34:19 error "member 'In' found in multiple base classes of different types"
//@ diag: 24:19 note "member type 'X::In' found by ambiguous name lookup"
//@ diag: 25:29 note "member found by ambiguous name lookup"
//@ diag: 35:45 error "member 'In' found in multiple base classes of different types"
//@ diag: 24:19 note "member type 'X::In' found by ambiguous name lookup"
//@ diag: 25:29 note "member found by ambiguous name lookup"
//@ diag: 36:28 error "member 'In' found in multiple base classes of different types"
//@ diag: 24:19 note "member type 'X::In' found by ambiguous name lookup"
//@ diag: 25:29 note "member found by ambiguous name lookup"
//@ diag: 37:24 error "qualified reference to 'C' is a constructor name rather than a template name in this context"
//@ diag: 38:20 error "qualified reference to 'C2' is a constructor name rather than a type in this context"

struct X { struct In { struct Sub {}; }; };
struct Y { static const int In = 1; };
struct Z : X, Y {};
template <class T> struct WT { struct type {}; };
template <int N> struct Base { struct type {}; };
template <int N> Base<N> make_base();
template <class T> struct C {};
struct C2 {};

struct N1 : WT<Z::In>::type {};
struct N2 : WT<Z::In> {};
struct N3 : WT<decltype(make_base<sizeof(Z::In)>())>::type {};
struct N4 : decltype(WT<Z::In>{})::type {};
struct N5 : WT<C<int>::C<int> > {};
struct N6 : WT<C2::C2>::type {};

// Positive controls: direct base-specifier class-name and NNS qualifier still
// use type-only / nested-name lookup.
struct Ok1 : Z::In {};
struct Ok2 : Z::In::Sub {};
template <class T> struct Outer {
  struct A { struct type {}; };
  struct B { static const int type = 1; };
  struct D : A, B {};
};
struct Ok3 : Outer<int>::D::type {};

int main() {}
