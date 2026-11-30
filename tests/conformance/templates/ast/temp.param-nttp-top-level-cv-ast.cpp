//@ expect: ast
//@ oracle: clang
//@ std: c++20
// [temp.param]/6: top-level cv-qualifiers are stripped from a non-type
// template parameter's type (matching clang's CheckNonTypeTemplateParameterType).
using I = int;
using CI = const int;
constexpr int K = 1;
template <int> struct X;
template <const int k> struct X;
template <volatile int k> struct X;
template <const I k> struct T1;
template <CI k> struct T2;
template <decltype(K) k> struct T3;
template <int* const p> struct T4;
template <const int* p> struct T5;
template <const int& r> struct T6;
template <class T, const T v> struct T7;
template <const auto v> struct T8;
