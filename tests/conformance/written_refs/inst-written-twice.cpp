// Per-specialization entries (spec/ast.md §18.9.4, WP-3919): a dependent
// type written more than once in a template gets its row at each
// occurrence, not all at the nearest one (spec/sema-templates.md §5.8):
// two declarations and their initializers (`h1`, `h3`, `g2`), functional
// casts, `static_cast`, `new`, `sizeof` and member accesses on them
// (`h2`, `h4`, `g3`, `f4`, `g5`), two parameters' types and a default
// argument (`g4`, `f5`, `fd`), a discarded `if constexpr` branch before
// the used one (`g6`, `g9`: only the used occurrence gets a row), a
// qualifier written twice in one expression's template arguments (`q1`),
// a function template's return type and parameter (`r1`), an alias
// template's aliased type (`A2`), a base-specifier (`C2`), a variable
// template's initializer (`vv`), a requires-expression's type
// requirements (`HQ`), a concept-id's arguments (`HC`), and a pack
// expansion written twice, whose every element resolves at each of the
// two occurrences (`AV`, `SV`, `fv`). Nothing is a miss.
//@ written-refs: inst-written-twice.refs
//@ std: c++20
struct Base { struct X { int v; }; template <class> struct B { struct Y {}; }; };
namespace n { struct S : Base { struct X { int v; }; template <class U> struct B { struct Y {}; }; }; }
namespace m { struct T : Base {}; }
template <class A, class B> struct P { static constexpr bool value = true; };
template <class T> struct R { using type = T; };
template <class T> int h1(T) { auto a = typename T::X{}; auto b = typename T::X{}; return a.v + b.v; }
template <class T> int h2(T) { int a = typename T::X{}.v; int b = typename T::X{}.v; return a + b; }
template <class T> int h3(T) { typename T::X a; a = typename T::X{}; return a.v; }
template <class T> int h4(T) { return (typename T::X{}).v + (typename T::X{}).v; }
template <class T> int g2(T) { typename T::X a = typename T::X{}; return a.v; }
template <class T> int g3(T) { return typename T::X{}.v + typename T::X{}.v; }
template <class T> int g4(T, typename T::X = {}, typename T::X = {}) { return 0; }
template <class T> int g5(T) { return sizeof(typename T::X) + sizeof(typename T::X); }
template <class T> int f3(T) { auto p = new typename T::X; int v = p->v; delete p; return v; }
template <class T> int f4(T) { return static_cast<typename T::X>(typename T::X{}).v; }
template <class T> int f5(T, typename T::X y = typename T::X{}) { return y.v; }
template <class T> int fd(T, typename T::template B<int>::Y y = typename T::template B<int>::Y{}) { return 0; }
template <class T> int g6(T) {
  if constexpr (sizeof(T) == 0) { return typename T::X{}.v; }
  return typename T::X{}.v;
}
template <class T> int g9(T) {
  if constexpr (sizeof(T) == 0) { typename T::X a{}; return a.v; } return typename T::
                                                                                      X{}.v; }
template <class T> bool q1(T) { return P<typename R<T>::type, int>::value && P<typename R<T>::type, long>::value; }
template <class T> typename T::X r1(T, typename T::X x) { return x; }
template <class T> using A2 = P<typename T::X, typename T::X>;
template <class T> struct C2 : P<typename T::X, typename T::X> {};
template <class T> int vv = sizeof(P<typename T::X, typename T::X>);
template <class T> concept HQ = requires { typename T::X; typename T::X; };
template <class A, class B> concept Same = __is_same(A, B);
template <class T> concept HC = Same<typename T::X, typename T::X>;
template <class T> requires HC<T> int hc(T) { return 0; }
template <class... A> struct V {};
template <class... Ts> using AV = V<typename Ts::X..., typename Ts::X...>;
template <class... Ts> struct SV { V<typename Ts::X..., typename Ts::X...> a; };
template <class... Ts> int fv(Ts...) { return sizeof(V<typename Ts::X..., typename Ts::X...>); }
int a = h1(n::S{}) + h2(n::S{}) + h3(n::S{}) + h4(n::S{}) + g2(n::S{}) + g3(n::S{}) + g4(n::S{})
      + g5(n::S{}) + f3(n::S{}) + f4(n::S{}) + f5(n::S{}) + fd(m::T{}) + g6(n::S{}) + g9(m::T{})
      + q1(1) + r1(n::S{}, {}).v + vv<n::S> + hc(n::S{}) + fv(n::S{}, m::T{});
A2<n::S> a2;
AV<n::S, m::T> av;
SV<n::S, m::T> sv;
C2<n::S> c2;
static_assert(HQ<n::S>);
