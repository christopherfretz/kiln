// [basic.lookup.qual.general]/2, [expr.ref]/4, [temp.inst]/2: the member access
// completes the class of its object, so a class template specialization that
// nothing else instantiated is instantiated before the first name of the qualifier
// is looked up in it, and a name in a dependent base is found (WP-5661).
// clang 19 and 22 agree on every value. g++ 13 and 16.1 keep the name the
// definition found, also for a specialization that was used before: they reject
// `single_candidate` and `body` (`A` is not a base), and without those two they give
// 1 for each 4 and for the 2, and 0 for the concepts.
//@ expect: run
//@ stdout: return_type=4 instantiated_before=4 single_candidate=4 trailing_reference=4 body=4 body_namespace=2 concept=1 requires_parameter=1 partial_specialization=4
extern "C" int printf(const char *, ...);

struct A { char size; };
struct Z { int size; };
template <class T> T dv() noexcept;
template <class W> struct Y { using A = ::Z; };

namespace return_type {
template <class W> struct SS : Y<W>, Z {};
template <class T> auto fn(int) -> decltype(dv<T *>()->A::size);
template <class T> char fn(...);
int run() { return sizeof(fn<SS<int>>(0)); }
}  // namespace return_type

namespace instantiated_before {
template <class W> struct SS : Y<W>, Z {};
int first = sizeof(SS<int>);
template <class T> auto fn(int) -> decltype(dv<T *>()->A::size);
template <class T> char fn(...);
int run() { return sizeof(fn<SS<int>>(0)); }
}  // namespace instantiated_before

namespace single_candidate {
template <class W> struct SS : Y<W>, Z {};
template <class T> auto fn(int) -> decltype(dv<T *>()->A::size);
int run() { return sizeof(fn<SS<int>>(0)); }
}  // namespace single_candidate

namespace trailing_reference {
template <class W> struct SS : Y<W>, Z {};
template <class T> auto fn(int) -> decltype(dv<T &>().A::size);
template <class T> char fn(...);
int run() { return sizeof(fn<SS<int>>(0)); }
}  // namespace trailing_reference

namespace body {
template <class W> struct SS : Y<W>, Z {};
template <class T> constexpr int k() { return sizeof(dv<T *>()->A::size); }
int run() { return k<SS<int>>(); }
}  // namespace body

namespace legacy { struct B { int m() { return 1; } }; }
namespace body_namespace {
struct B2 { int m() { return 2; } };
template <class W> struct Names { struct legacy { using B = B2; }; };
template <class W> struct SS : Names<W>, legacy::B, B2 {};
template <class T> int k(T *p) { return p->legacy::B::m(); }
extern SS<int> object;
int run() { return k(&object); }
SS<int> object;
}  // namespace body_namespace

namespace in_concept {
template <class W> struct SS : Y<W>, Z {};
template <class T> concept C = requires { dv<T *>()->A::size; };
bool run() { return C<SS<int>>; }
}  // namespace in_concept

namespace requires_parameter {
template <class W> struct SS : Y<W>, Z {};
template <class T> concept C = requires(T *p) { p->A::size; };
bool run() { return C<SS<int>>; }
}  // namespace requires_parameter

namespace partial_specialization {
template <class W> struct SS : Y<W>, Z {};
template <class T, class = void> struct P { static constexpr int v = 1; };
template <class T> struct P<T, decltype(void(dv<T *>()->A::size))> { static constexpr int v = 4; };
int run() { return P<SS<int>>::v; }
}  // namespace partial_specialization

int main() {
  printf("return_type=%d instantiated_before=%d ", return_type::run(), instantiated_before::run());
  printf("single_candidate=%d trailing_reference=%d ", single_candidate::run(), trailing_reference::run());
  printf("body=%d body_namespace=%d ", body::run(), body_namespace::run());
  printf("concept=%d requires_parameter=%d ", in_concept::run(), requires_parameter::run());
  printf("partial_specialization=%d\n", partial_specialization::run());
}
