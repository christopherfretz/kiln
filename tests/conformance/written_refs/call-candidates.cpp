// The candidates a call's lookups gave overload resolution, those it did not
// select among them (spec/ast.md §18.13.11, WP-5763): ` cand=` lists what the
// unqualified lookup (`ord`) and argument-dependent lookup (`adl`) found when
// that is more than the selected function.
//@ std: c++20
//@ written-refs: call-candidates.refs

// P1: the argument type decides which namespace is searched, and with it
// whether `acme::touch`, never selected, instantiates `K<int>`.
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme {
int touch(const K<int> &);
struct E { int v; };
} // namespace acme
namespace legacy { struct E { int v; }; }
int p1a = sizeof(touch(acme::E{}));
int p1b = sizeof(touch(legacy::E{}));

// P2: a candidate whose deduction fails, or whose arity cannot match, is one.
int weigh(...);
namespace acme {
template <class U> auto weigh(U) -> decltype(K<int>(), typename U::nope());
void weigh(E, E);
} // namespace acme
int p2 = sizeof(weigh(acme::E{}));

// P3: hidden friends, inline namespaces, and a using-declaration.
int size(...);
namespace acme {
inline namespace v1 { int size(E, int); }
struct H {
  friend int size(H, int, int) { return 2; }
};
} // namespace acme
namespace other { int size(int); }
using other::size;
int p3a = size(acme::H{});
int p3b = size(acme::E{});
int p3c = size(1);

// P4: exactly the selected candidate, so no field; a class member function
// is outside the record.
namespace acme { int only(E); }
struct M { int f(int); int f(long); };
int p4a = only(acme::E{});
int p4b = M().f(1);
int p4c = acme::touch(K<int>{});

// P5: a dependent call: the definition's set and each instantiation's.
template <class T> int call(T t) { return touch(t); }
int p5 = call(acme::E{}) + call(legacy::E{});

// P6: operators; `!=` through `==`.
struct Any { template <class T> Any(T); };
namespace acme {
int operator+(E, Any);
int operator+(Any, E) = delete;
bool operator==(E, int);
bool operator==(E, long);
} // namespace acme
int operator+(Any, Any);
int p6a = legacy::E{} + 1;
int p6b = acme::E{} + 1;
bool p6c = acme::E{} != 1;
template <class T> int plus(T t) { return t + 1; }
int p6d = plus(acme::E{}) + plus(legacy::E{});

// P7: the calls a range-based `for` and a structured binding make.
namespace acme {
struct R {};
int *begin(R &);
int *begin(R &, int);
int *end(R &);
int *end(...);
struct B { int v; };
template <int I> int get(B);
template <int I, class T> int get(T, int);
} // namespace acme
namespace std {
template <class T> struct tuple_size;
template <int I, class T> struct tuple_element;
template <> struct tuple_size<acme::B> { static constexpr int value = 1; };
template <> struct tuple_element<0, acme::B> { using type = int; };
} // namespace std
int p7(acme::R r, acme::B b) {
  for (int i : r)
    return i;
  auto [v] = b;
  return v;
}

// P8: a call in the signature of a candidate that is not selected.
template <class T, int = sizeof(touch(T{}))> int outer(T, long);
template <class T, int = sizeof(touch(T{}))> typename T::none outer(T, int);
int outer(acme::E, int);
int p8 = outer(acme::E{}, 'c');

// P9: a block-scope function declaration turns argument-dependent lookup off.
int p9() {
  int touch(...);
  return touch(acme::E{});
}

// P10: a template-id as an argument: g++ also searches the associated
// entities of its explicit template arguments ([basic.lookup.argdep]/3), so
// the set is marked; not when they have none, nor when they are searched
// anyway.
template <class T> void handler(int);
int use(void (*)(int), ...);
int p10a = use(handler<acme::E>);
int p10b = use(handler<int>);
int p10c = use(handler<acme::E>, acme::E{});
// A dependent argument is known in the instantiation; through an alias it
// is not dependent.
template <class T> int p10d() { return use(handler<T>); }
int p10e = p10d<acme::E>() + p10d<int>();
template <class, class T> using second = T;
template <class T> int p10f() {
  return use(handler<second<T, int>>) + use(handler<second<T, acme::E>>);
}
// Not known: a class that cannot be completed has unknown bases.
template <class T> struct Undefined;
Undefined<int> *undefined();
int p10g = use(handler<Undefined<int>>, undefined());
