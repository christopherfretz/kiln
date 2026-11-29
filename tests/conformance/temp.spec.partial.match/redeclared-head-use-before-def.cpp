// [temp.spec.partial.match]: partial specialization matching uses the most
// recent declaration's head at the point of instantiation.
//@ std: c++20
//@ expect: compile-ok
//@ skip(gcc): GCC matches against the first declaration's constraints rather than the most recent declaration's

// Naming the specialization between declarations does not trigger matching;
// completing it after the definition uses the definition's head.
namespace named_before_def {
char f(int);
template <class T> struct P { static constexpr int v = 0; };
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
using A = P<long*>;
long f(long);
template <class T> requires (sizeof(f(T())) == 1) struct P<T*> { static constexpr int v = 1; };
static_assert(A::v == 0);
static_assert(P<long*>::v == 0);
static_assert(P<int*>::v == 1);
} // namespace named_before_def

// A second forward declaration updates the head before any definition is seen.
namespace second_fwd {
char f(int);
template <class T> struct P { static constexpr int v = 0; };
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
long f(long);
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
static_assert(P<long*>::v == 0);
} // namespace second_fwd

// Instantiating before the definition when the first declaration does not match
// completes from the primary; later instantiations see the definition's head.
namespace inst_before_def {
long f(long);
template <class T> struct P { static constexpr int v = 0; };
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
static_assert(P<int*>::v == 0);
char f(int);
template <class T> requires (sizeof(f(T())) == 1) struct P<T*> { static constexpr int v = 1; };
static_assert(P<int*>::v == 0);
static_assert(P<short*>::v == 1);
} // namespace inst_before_def
