// [expr.prim.req.general]/4: the type of a parameter of a
// requires-expression is determined as for a function parameter
// ([dcl.fct]/4-5): a substituted `void` is invalid, so the expression is
// false, and an array or function type becomes a pointer (WP-6276).
//@ expect: run
//@ std: c++20
//@ stdout: any object object any object
extern "C" int printf(const char *, ...);
template <class A, class B> inline constexpr bool same = false;
template <class A> inline constexpr bool same<A, A> = true;
template <class T> struct Id { using type = T; };
template <class T> using Alias = T;
using V = void;
struct Incomplete;
struct Abstract { virtual void f() = 0; };

template <class T> concept Named = requires(T t) { 1; };
template <class T> concept Unnamed = requires(T) { 1; };
template <class T> concept Second = requires(int, T t) { 1; };
template <class T> concept Const = requires(const T t) { 1; };
template <class T> concept ViaAlias = requires(Alias<T>) { 1; };
template <class T> concept ViaMember = requires(typename Id<T>::type) { 1; };
template <class T> concept Paren = requires(T(t)) { 1; };
template <class... T> concept Pack = requires(T... t) { 1; };
template <class T> concept Nested = requires { requires requires(T t) { 1; }; };
template <class T> concept Not = !requires(T t) { 1; };

// void in every form of the parameter
static_assert(!Named<void> && !Named<const void> && !Named<volatile void> && !Named<V>);
static_assert(!Unnamed<void> && !Second<void> && !Const<void> && !ViaAlias<void> && !ViaMember<void>);
static_assert(!Paren<void> && !Nested<void> && Not<void>);
static_assert(!Pack<void> && !Pack<int, void> && !Pack<void, int>);
// what is no void parameter
static_assert(Named<void *> && Named<void()> && Named<void (&)()> && Named<Incomplete>);
static_assert(Named<int[]> && Named<Incomplete[]> && Named<int[3]> && Named<int &>);
static_assert(Named<Abstract> && Unnamed<Abstract> && Pack<> && Pack<int, int>);

// an array or a function becomes a pointer
template <class T, class P> concept Is = requires(T t) { requires same<decltype(t), P>; };
static_assert(Is<int[3], int *> && !Is<int[3], int[3]> && Is<int[], int *> && Is<int[2][3], int (*)[3]>);
static_assert(Is<const int[3], const int *> && Is<int(char), int (*)(char)> && Is<const int, const int>);
static_assert(Is<int (&)[3], int (&)[3]>);
// a written const: on the parameter itself, on the elements of an array
template <class T, class E> concept ConstIs = requires(const T t) { requires same<decltype((t)), E>; };
static_assert(ConstIs<int, const int &> && ConstIs<int[3], const int *&> && ConstIs<Incomplete, const Incomplete &>);
static_assert(ConstIs<Incomplete[2], const Incomplete *&> && ConstIs<int(), int (*&)()>);
template <class T> concept Increments = requires(T t) { ++t; };
static_assert(Increments<int[3]> && Increments<int[]> && !Increments<int (&)[3]> && !Increments<int()>);
template <class T> concept TakesNull = requires(T t) { t = nullptr; };
static_assert(TakesNull<int[3]> && TakesNull<const int[3]> && TakesNull<int()> && !TakesNull<int *const>);
template <class... T> concept AllPointers = requires(T... t) { requires (... && (sizeof(t) == sizeof(void *))); };
static_assert(AllPointers<int[3], char[1], void()> && !AllPointers<int *, char>);

// an unnamed pack
template <class... T> concept Bare = requires(T...) { 1; };
template <class... T> concept BareAfter = requires(int, T...) { 1; };
template <class... T> concept BarePointers = requires(T *...) { 1; };
template <class... T> concept BareReferences = requires(T &...) { 1; };
static_assert(Bare<> && Bare<int, char> && !Bare<int, void> && BareAfter<> && BareAfter<int> && !BareAfter<void>);
static_assert(BarePointers<void, int> && !BarePointers<int &> && BareReferences<int, char> && !BareReferences<void>);

// an array of void is no parameter type either
template <class T> concept ArrayOf = requires(T t[]) { 1; };
static_assert(ArrayOf<int> && ArrayOf<int[3]> && !ArrayOf<int &>);

// two levels: the class template's argument first, the member's later
template <class T> struct Outer {
  template <class U> static constexpr bool both = requires(T t, U u) { 1; };
  template <class U, class P, class Q>
  static constexpr bool are = requires(T t, U u) { requires same<decltype(t), P>; requires same<decltype(u), Q>; };
  template <class... U> static constexpr bool pack = requires(T t, U... u) { 1; };
};
static_assert(Outer<int>::both<int> && !Outer<int>::both<void> && !Outer<void>::both<int> && !Outer<void>::both<void>);
static_assert(Outer<int[3]>::are<char(), int *, char (*)()> && Outer<char()>::are<int[3], char (*)(), int *>);
static_assert(Outer<int>::pack<> && Outer<int>::pack<int[2]> && !Outer<int>::pack<int, void> && !Outer<void>::pack<>);

// overload choice: a constraint, and the more constrained of two
template <class T> const char *kind() { return "any"; }
template <class T> requires requires(T t) { 1; } const char *kind() { return "object"; }
template <class T> concept Any = true;
template <class T> concept Object = Any<T> && Named<T>;
template <Any T> const char *order(T *) { return "any"; }
template <Object T> const char *order(T *) { return "object"; }
auto generic = []<class T>(T *) { return requires(T t) { ++t; } ? "object" : "any"; };
int main() {
  void *p = nullptr;
  int i = 0;
  int a[3] = {};
  printf("%s %s %s %s %s\n", kind<void>(), kind<int>(), generic(&a), order(p), order(&i));
}
