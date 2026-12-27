// [expr.prim.req.general]/5, [temp.deduct]/8: every error in this file is WRONG
// (WP-6355). The noexcept-specifier of a lambda in a `requires` uses the
// enumeration, which is incomplete in its own list: a substitution failure, so
// the value is 2, as in clang 19 and 22 (and GCC 16.1, but for `M(0)`). kiln
// reports it as an error of the program. It does the same without an
// enumeration: `requires { [](T &q) noexcept(noexcept(q.nosuch)) {}; }`.
// Before WP-5944 it accepted all of these but the last.
//@ std: c++20
//@ skip(clang): clang accepts the program (WP-6355)
//@ skip(gcc): GCC 16.1 accepts all but one
//@ expect: compile-fail
//@ diag: 19:98 error "incomplete type 'M' where a complete type is required"
//@ diag: 21:91 error "invalid argument type 'M' to unary expression"
//@ diag: 23:92 error "'M' is an incomplete type"
//@ diag: 25:83 error "invalid application of 'sizeof' to an incomplete type 'M'"
//@ diag: 27:103 error "invalid argument type 'M' to unary expression"
//@ diag: 29:92 error "invalid argument type 'M' to unary expression"
//@ diag: 31:99 error "member reference base type 'int' is not a structure or union"
template <class T> struct Assign { enum M { X = 1, Y = requires { [](M &q) noexcept(noexcept(q = q)) {}; } ? 7 : 2 }; };
template struct Assign<int>;
template <class T> struct Not { enum M { X = 1, Y = requires { [](M &q) noexcept(noexcept(!q)) {}; } ? 7 : 2 }; };
template struct Not<int>;
template <class T> struct Cast { enum M { X = 1, Y = requires { [](M &q) noexcept(noexcept(M(0))) {}; } ? 7 : 2 }; };
template struct Cast<int>;
template <class T> struct Size { enum M { X = 1, Y = requires { [](M &q) noexcept(sizeof(M) > 1) {}; } ? 7 : 2 }; };
template struct Size<int>;
template <class T> int local() { struct L { enum M { X = 1, Y = requires { [](M &q) noexcept(noexcept(!q)) {}; } ? 7 : 2 }; }; return L::Y; }
template int local<int>();
template <class T> int block() { enum M { X = 1, Y = requires { [](M &q) noexcept(noexcept(!q)) {}; } ? 7 : 2 }; return Y; }
template int block<int>();
template <class T> struct Plain { static constexpr int Y = requires { [](T &q) noexcept(noexcept(q.nosuch)) {}; } ? 7 : 2; };
template struct Plain<int>;
