// A partial specialization match whose written argument copy-initializes
// an array element from a braced list, with a scoped enumeration that no
// converting constructor of the element's class accepts, is a substitution
// failure in the immediate context ([temp.deduct.general]/8,
// [dcl.init.aggr]/4.2): the failed key's root has a `failed` slot for that
// argument and the rest not reached, rather than the list built over a
// recovered element. B1 initializes the element from a nested list
// (copy-list-initialization of the class); the _Build_FUN shape from a
// brace-elided array member of an aggregate (copy-initialization). The
// twins (an unscoped enumeration, an explicit and a deleted constructor, a
// non-array list, an aggregate element) fail or match as clang decides
// (WP-5119; reduced from real code).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-braced-element.refs

template <class T> T &&declval();
template <class...> using void_t = void;
template <class T> using Arr = T[];
struct SV { SV(const char *); };
struct SE { explicit SE(int); };
struct SD { SD(int) = delete; };
struct SI { SI(int); };
struct Agg { SV s; };
enum class X { a };
enum U { u };

template <class T, class Ti, class = void> struct B1 { static constexpr int v = 0; };
template <class T, class Ti>
struct B1<T, Ti, void_t<decltype(Arr<Ti>{{declval<T>()}})>> { static constexpr int v = 1; };
static_assert(B1<X, SV>::v == 0);
static_assert(B1<U, SV>::v == 0);
static_assert(B1<int, SE>::v == 0);
static_assert(B1<int, SD>::v == 0);
static_assert(B1<X, SI>::v == 0);
static_assert(B1<U, SI>::v == 1);
static_assert(B1<X, Agg>::v == 0);
static_assert(B1<const char *, Agg>::v == 1);

template <class Ti> struct Box { Ti m[1]; };
template <unsigned long I, class T, class Ti, class = void> struct Build {
  static constexpr int v = 0;
};
template <unsigned long I, class T, class Ti>
struct Build<I, T, Ti, void_t<decltype(Box<Ti>{{declval<T>()}})>> {
  static constexpr int v = 1;
};
static_assert(Build<0, X &&, SV>::v == 0);
static_assert(Build<0, int &&, SD>::v == 0);
static_assert(Build<0, int &&, SE>::v == 0);
static_assert(Build<0, const char *&&, SV>::v == 1);

template <class T, class Ti, class = void> struct B3 { static constexpr int v = 0; };
template <class T, class Ti>
struct B3<T, Ti, void_t<decltype(Ti{declval<T>()})>> { static constexpr int v = 1; };
static_assert(B3<X, SV>::v == 0);
static_assert(B3<int, SD>::v == 0);
static_assert(B3<int, SE>::v == 1);
static_assert(B3<X, Agg>::v == 0);

// The same failed list checked while another braced list is being
// initialized: B1's match is instantiated by the default template argument
// of Q's constructor template, which an element of that outer list needs.
// The inner list has its own error state (clang's per-list hadError), so
// it fails its match as it does at the top level, and the outer list,
// whose element Q(T) is still viable, is not affected. One enumeration
// per shape, so each match is first instantiated there; N11 is matched
// first at the top level, N12 in a function body instantiated at the end
// of the translation unit.
struct Q { template <class T, int = B1<T, SV>::v> Q(T); };
enum class N1 { a };
enum class N2 { a };
enum class N3 { a };
enum class N4 { a };
enum class N5 { a };
enum class N6 { a };
enum class N7 { a };
enum class N8 { a };
enum class N9 { a };
enum class N10 { a };
enum class N11 { a };
enum class N12 { a };
enum class N13 { a };
namespace std {
template <class E> class initializer_list {
  const E *b;
  decltype(sizeof 0) n;
};
} // namespace std
struct QS { Q m; };
struct QT { QS s; };
struct QL { QL(std::initializer_list<Q>); };
struct QN { Q m[1] = {N7::a}; };
Q q1[] = {N1::a};
Q q2 = N2::a;
QS q3{N3::a};
QT q4{{N4::a}};
QS q5[] = {{N5::a}};
QL q6{N6::a};
QN q7;
void fd(const Q (&)[1] = {N8::a});
void use_fd() { fd(); }
template <class En, int = sizeof(decltype(Arr<Q>{En::a}))> struct DT { static constexpr int v = 1; };
static_assert(DT<N9>::v == 1);
int q10[] = {[] { Q q[] = {N10::a}; return 0; }()};
static_assert(B1<N11, SV>::v == 0);
Q q11[] = {N11::a};
template <class En> int fq() { Q q[] = {En::a}; return 0; }
int q12 = fq<N12>();
// A list in a match whose element's deduction checks the failing list:
// Q(N13) stays viable, so B1<N13, Q> matches.
static_assert(B1<N13, Q>::v == 1);
static_assert(B1<N1, SV>::v == 0 && B1<N3, SV>::v == 0 && B1<N4, SV>::v == 0);
static_assert(B1<N5, SV>::v == 0 && B1<N6, SV>::v == 0 && B1<N7, SV>::v == 0);
static_assert(B1<N8, SV>::v == 0 && B1<N9, SV>::v == 0 && B1<N10, SV>::v == 0);
static_assert(B1<N2, SV>::v == 0 && B1<N13, SV>::v == 0);

// A scalar element: a scoped enumeration does not convert to int, from a
// nested list or as a scalar's braced list.
static_assert(B1<X, int>::v == 0);
static_assert(B3<X, int>::v == 0);
static_assert(B1<int, int>::v == 1 && B3<int, int>::v == 1);
