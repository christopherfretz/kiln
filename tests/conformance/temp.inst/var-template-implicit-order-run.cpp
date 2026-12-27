//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ 13, 14 and 16 order the variables of some of these expressions differently
// WP-5674: the uses that a braced list, `new`, `delete`, a reversed comparison
// and a written temporary make in a template come in clang's order (22 and 19):
// the destructor of a list's element before its constructor, the destructor
// before the deallocation function, the operands of a comparison as they are
// written, and the destructor of a written temporary before what it is made of
// unless it initializes something. The order is unspecified
// ([basic.start.dynamic]/1), but programs see it.
#include <cstddef>
extern "C" int printf(const char *, ...);
inline int order[200], count;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } };
template<class T> T v = T();
#define V(N) v<S<N>>.id
#define L2(N, T) v<S<N + sizeof(T) - 4>>.id
#define L(N) v<S<N + sizeof(T) - 4>>.id
template<int N, class T> struct ToInt { int a; operator int() const { return L(N) - N + a; } };
// Constructor N + 1, destructor N.
template<int N, class T> struct Element { int a; Element(int x) : a(x + L(N + 1)) {} ~Element() { a = L(N); } int get() { return a; } };
template<int N> struct List { Element<N, int> e; int n; };
template<int N> int list(List<N> l) { return l.n; }
template<int N> int by_value(Element<N, int> e, int n) { return n; }
template<int N, class T> struct Members { int a, b = L(N); };
// Constructor N, allocation N + 1, deallocation N + 2, destructor N.
template<int N, class T> struct Allocated {
  int a;
  Allocated(int x) : a(x + L(N)) {}
  ~Allocated() { a = L(N + 3); }
  static void *operator new(std::size_t, int) { alignas(int) static char b[64]; (void)L(N + 1); return b; }
  static void operator delete(void *) { (void)L(N + 2); }
};
template<int N, class T> struct Deleted {
  ~Deleted() { (void)L(N); }
  static void operator delete(void *) { (void)L(N + 1); }
};
template<int N, class T> struct Compared {
  int a;
  bool operator==(int x) const { return a + L(N) == x; }
  int operator<=>(int x) const { return a + L(N + 1) - x; }
};
template<class U> int element() { return List<3>{V(1), V(2)}.n; }
template<class U> int braced_argument() { return list<7>({V(5), ToInt<9, int>{V(6)}}); }
template<class U> int member_default() { return Members<12, int>{ToInt<11, int>{V(10)}}.b; }
template<class U> int allocated() { return (new (V(13)) Allocated<16, int>(ToInt<15, int>{V(14)}))->a; }
template<class U> int deleted() { delete (V(20), (Deleted<21, int> *)nullptr); return V(23); }
template<class U> int reversed() { return (V(24) == Compared<26, int>{V(25)}) + V(27); }
template<class U> int spaceship() { return (V(28) < Compared<30, int>{V(29)}) + V(32); }
template<class U> int object() { return Element<33, int>{V(34)}.get() + V(36); }
template<class U> int argument() { return by_value<39>(Element<39, int>{V(37)}, V(38)); }
// A parenthesized list: the default member initializer before the conversions,
// a member's destructor after its conversion.
template<class U> int parenthesized() { return Members<42, int>(ToInt<43, int>{V(41)}).b; }
struct Pair { Element<44, int> e; Members<47, int> m; int n; };
template<class U> int kept() { return (new Pair(V(40), {V(46)}, ToInt<48, int>{V(49)}))->n; }
// A temporary that initializes nothing next to a dependent operand: the
// destructor before the function that returns it.
template<int N> struct Made { int a; ~Made() { a = V(N); } operator int() { return V(N + 3) - N - 3 + a; } };
template<int N> Made<N> make(int x) { return Made<N>{x + V(N + 1)}; }
template<class U> int left() { return make<50>(1) + L2(52, U); }
template<class U> int comma() { return (make<54>(1), L2(56, U)); }
template<class U> int right() { return L2(58, U) + make<60>(1); }
template<class U> int condition() { return make<64>(1) ? L2(66, U) : 0; }
// The same where it initializes an object that is converted from it, and in a
// braced list; the destructor comes after the function where the temporary
// itself is the object or the argument of its constructor.
struct From { int n; From(const Made<80> &m) : n(m.a) {} };
template<class T> struct Both { int n; Both(int a, int b) : n(a + b) {} Both(const Made<84> &m, int b) : n(m.a + b) {} };
template<class U> int converted() { int n = make<68>(1); return n; }
template<class U> int same() { Made<72> m = make<72>(1); return m.a; }
template<class U> int elements() { Made<76> m[] = {make<76>(1)}; return m[0].a; }
template<class U> int converting() { From f = make<80>(1); return f.n; }
template<class U> int unresolved() { return Both<U>(make<84>(1), 2).n; }
template<class U> int unresolved_list() { return Both<U>{make<88>(1), 2}.n; }
// A member template of an object that is not dependent: after its argument.
struct Members2 { template<class T> int get(T x) { return x + V(92) - 92; } template<class T> static int make(T x) { return x + V(94) - 94; } };
template<class U> int member_template() { return Members2{}.get(L2(93, U)) + (Members2{}.template make<int>)(L2(95, U)); }
// The call is formed again, its callee is shared: after the arguments too.
#define VD(N, T) (V(N) + 0 * (int)sizeof(T))
struct Members3 { int a; template<class T> int get(T x) { return x + V(98) - 98; } template<class T> static int make(T x) { return x + V(101) - 101; } };
template<class U> int value_dependent_argument() {
  return Members3{V(96)}.get(VD(97, U)) + (Members3{V(99)}.template make<int>)(VD(100, U)) + Members3{V(102)}.get(Members3{V(103)}.make(VD(104, U)));
}
// Default member initializers of a class that is not a template, and an element
// that is a reference, which uses no destructor.
struct Plain { int a, b = V(105); };
struct PlainInParens { int a, b = V(108); };
template<int N> Element<N, int> &refer() { alignas(int) static char b[64]; return (Element<N, int> &)b; }
struct Refers { Element<111, int> &e; int n; };
static_assert(sizeof(Element<111, int>));
template<class U> int plain() { return Plain{ToInt<107, int>{V(106)}}.b + PlainInParens(ToInt<110, int>{V(109)}).b; }
template<class U> int refers() { return Refers(refer<111>(), ToInt<114, int>{V(113)}).n; }
// The operand that a list in parentheses, an operator function, its
// conversion or an object's `operator()` takes.
template<int N> struct Callable { int a; ~Callable() { a = V(N); } int operator()(int x) { return a + x; } };
template<int N> Callable<N> callable(int x) { return Callable<N>{x + V(N + 1)}; }
struct Any { int n; template<int N> Any(Made<N> &&m) : n(m.a) {} };
struct AnyInList { Any a; int n; };
template<class T> struct Listed { int n; template<int N> Listed(const Made<N> &m, int b) : n(m.a + b) {} };
template<int N> int operator-(const Made<N> &m, int x) { return m.a - x; }
int operator*(Any a, Pair *) { return a.n; }
template<class U> int listed() { Listed<U> l(make<120>(1), 2); return l.n; }
template<class U> int called() { return callable<115>(1)(VD(117, U)); }
template<class U> int qualified() { return make<124>(1) - VD(126, U); }
template<class U> int converted_operand() { return make<128>(1) * (Pair *)(VD(130, U) * 0L); }
template<class U> int in_list() { return AnyInList{make<131>(1), VD(133, U)}.n; }
int main() {
  element<int>(), braced_argument<int>(), member_default<int>(), allocated<int>(), deleted<int>(), reversed<int>(), spaceship<int>(), object<int>(), argument<int>();
  parenthesized<int>(), kept<int>(), left<int>(), comma<int>(), right<int>(), condition<int>();
  converted<int>(), same<int>(), elements<int>(), converting<int>(), unresolved<int>(), unresolved_list<int>(), member_template<int>(), value_dependent_argument<int>();
  plain<int>(), refers<int>(), listed<int>(), called<int>(), qualified<int>(), converted_operand<int>(), in_list<int>();
  // The default member initializers of `Members`, which is not dependent in
  // the templates that use it, come first.
  int want[] = {12, 42, 47, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 31, 32, 33, 34, 36, 37, 40, 39, 38, 41, 43, 46, 49, 45, 44, 48, 50, 51, 52, 53, 54, 55, 56, 58, 61, 60, 63, 64, 65, 66, 67, 68, 69, 71, 73, 72, 76, 77, 81, 80, 85, 84, 88, 89, 91, 93, 92, 95, 94, 96, 97, 98, 99, 100, 101, 102, 103, 104, 106, 107, 105, 109, 108, 110, 113, 114, 121, 120, 115, 116, 117, 125, 124, 126, 129, 128, 130, 131, 132, 133};
  for (int i = 0; i < count; ++i)
    if (i >= 109 || order[i] != want[i]) return printf("%d is number %d\n", order[i], i), 1;
  return count == 109 ? 0 : 2;
}
