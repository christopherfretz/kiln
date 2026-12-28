// [temp.expl.spec]/7, [temp.point]/1: the braced-init-list in an
// unevaluated operand is a point of instantiation of the constexpr
// function it names: it cannot be explicitly specialized after it, and a
// definition that follows is not used (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13:27 error "explicit specialization of 'f<int>' after instantiation"
//@ diag: 12:15 note "implicit instantiation first required here"
//@ diag: 16:15 error "non-constant-expression cannot be narrowed from type 'int' to 'char' in initializer list"

template <class T> constexpr int f() { return 5; }
decltype(char{f<int>()}) *p1;
template <> constexpr int f<int>() { return 6; }

template <class T> constexpr int later();
decltype(char{later<int>()}) *p2;
template <class T> constexpr int later() { return 5; }
