// [over.match.copy]/1.2, [temp.inst]/2: a conversion function yielding a
// class derived from the target is a candidate of a copy-initialization.
// Whether its result is derived depends on the result's completeness, so a
// class template specialization it yields is implicitly instantiated then,
// and the answer does not depend on whether it was instantiated before:
// `D<long>`, `D<short>`, `D<char>` and `D<unsigned>` are first instantiated
// by the conversion, `D<int>` beforehand (WP-5056). Matches clang 19 and 22
// and GCC 16.1.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};

// Not instantiated before the conversion.
struct Src { operator D<long>() const; };
static_assert(__is_convertible(Src, Meta), "");
Meta f(Src s) { Meta m = s; return m; }

// Instantiated before: the same answers.
using force = decltype(sizeof(D<int>));
struct Src2 { operator D<int>() const; };
static_assert(__is_convertible(Src2, Meta), "");
Meta f2(Src2 s) { Meta m = s; return m; }

// An lvalue result, a function argument, a return value.
struct Src3 { operator D<short>&() const; };
static_assert(__is_convertible(Src3, Meta), "");
void take(Meta);
void f3(Src3 s) { take(s); }
struct Src4 { operator D<char>() const; };
Meta f4(Src4 s) { return s; }

// A SFINAE copy-initialization.
template <class T, class = decltype(take(T()))> char probe(int);
template <class T> int probe(...);
struct Src5 { operator D<unsigned>() const; };
struct Other {};
static_assert(sizeof(probe<Src5>(0)) == 1, "");
static_assert(sizeof(probe<Other>(0)) == sizeof(int), "");
