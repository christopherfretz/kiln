// [basic.scope.pdecl], [dcl.enum]/1, [temp.inst]/3: an enumeration is declared before its
// enumerator list, so the value of an enumerator of a class template's member enumeration
// names the enumeration being instantiated. The values, the size and the
// signedness are those of the same enumeration outside a template. WP-5944.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
template <class E> constexpr int plus5(E e) { return int(e) + 5; }
template <class E> struct Size { static constexpr int v = sizeof(E); };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

#define FIXED_VALUES                                                          \
  X = 1, Ptr = sizeof(M *), Size = sizeof(M), Fn = int(M(5)), Qual = int(M::X) + 3, \
  Cast = int(static_cast<M>(6)), CStyle = int((M)7), Call = plus5(M(4)),      \
  Pre = sizeof(decltype(M::X)), Dep = sizeof(M) + sizeof(T), Targ = ::Size<M>::v, \
  Lam = [] { return (int)M(4); }(), Und = sizeof(__underlying_type(M)),       \
  Two = (int)M(int(M(2)) + 1)
#define CHECK(M, size)                                                        \
  static_assert(int(M::Ptr) == sizeof(void *) && int(M::Size) == size);       \
  static_assert(int(M::Fn) == 5 && int(M::Qual) == 4 && int(M::Cast) == 6);   \
  static_assert(int(M::CStyle) == 7 && int(M::Call) == 9);                    \
  static_assert(int(M::Pre) == size && int(M::Dep) == size + sizeof(int));    \
  static_assert(int(M::Targ) == size && int(M::Lam) == 4);                    \
  static_assert(int(M::Und) == size && int(M::Two) == 3);                     \
  static_assert(sizeof(M) == size && same<decltype(M::X), M>)

template <class T> struct Class {
  enum M : int { FIXED_VALUES };
};
CHECK(Class<int>::M, 4);
template <class T> struct Uchar {
  enum M : unsigned char { FIXED_VALUES };
};
CHECK(Uchar<int>::M, 1);
template <class T> struct Dependent {
  enum M : T { FIXED_VALUES };
};
CHECK(Dependent<int>::M, 4);
template <class T> struct Nested {
  struct In { enum M : long long { FIXED_VALUES }; };
};
CHECK(Nested<int>::In::M, 8);
template <class T> struct Partial;
template <class T> struct Partial<T *> {
  enum M : short { FIXED_VALUES };
};
CHECK(Partial<int *>::M, 2);
template <class U> struct Outer {
  template <class T> struct In { enum M : int { FIXED_VALUES }; };
};
CHECK(Outer<char>::In<int>::M, 4);
template <class T> struct Scoped {
  enum class M { FIXED_VALUES };
};
CHECK(Scoped<int>::M, 4);
template <class T> struct OutOfClass {
  enum M : int;
  enum class S : int;
};
template <class T> enum OutOfClass<T>::M : int { FIXED_VALUES };
CHECK(OutOfClass<int>::M, 4);

// Without a fixed type the enumeration is incomplete in its list, but it
// can be named, and an earlier enumerator is found through it. Before the
// closing brace an enumerator has the type of its value.
template <class T> struct Unscoped {
  enum M {
    X = T(1),
    Ptr = sizeof(M *),
    Qual = M::X + 3,
    Class = sizeof(typename Unscoped<T>::M *),
    Through = Unscoped<T>::M::X + 1,
    Pre = sizeof(X)
  };
};
static_assert(Unscoped<long long>::Ptr == sizeof(void *) && Unscoped<long long>::Qual == 4);
static_assert(Unscoped<long long>::Class == sizeof(void *) && Unscoped<long long>::Through == 2);
static_assert(Unscoped<long long>::Pre == 8);
static_assert(same<decltype(Unscoped<int>::X), Unscoped<int>::M>);

// The enumerators are usable from the rest of the class.
template <class T> struct Uses {
  enum M : int { X = 1, Y = sizeof(M *) };
  using N = M;
  N n = Y;
  template <M m = Y> static constexpr int f() { return m; }
  friend constexpr int g(Uses, M m = Y) { return m; }
};
static_assert(Uses<int>::f<>() == sizeof(void *) && g(Uses<int>()) == sizeof(void *));
static_assert(Uses<int>().n == sizeof(void *));
