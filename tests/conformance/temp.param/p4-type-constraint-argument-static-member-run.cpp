// [temp.dep.constexpr]/2, [temp.param]/4: a static data member of a class
// template that is not initialized in its class is value-dependent there,
// so a type-constraint whose argument reads it is checked when the class is
// instantiated, and not where it is written: in every place and spelling,
// with the member defined for the template before or after its use, or by
// an explicit specialization. The static member of `Never` is defined
// nowhere. gcc 14 rejects these (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 0 | 1 0 | 1 0 | 1 0 | 1 0 | 1 0 | 1 0 | 1 0 | 1 0 | 1 1 0 | 1 | 1 | 1 0 | 1 0
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, bool B> concept If = B;
template <class T, int &R> concept Names = sizeof(R) == sizeof(T);
template <class M, class T> concept Head = requires(M m, T t) { m.head(t); };
template <class M, class T> concept Abbreviated = requires(M m, T t) { m.abbreviated(t); };
template <class M, class T> concept Nested = requires(typename M::Nested m, T t) { m.head(t); };
template <class M, class T> concept Friend = requires(M m, T t) { befriended(t, m); };
template <class M, class T> concept Lambda = requires(M m, T t) { m.lambda()(t); };
template <class M, class T> concept Plus = requires(M m, T t) { m.plus(t); };

struct Constant {
  int v;
  constexpr Constant(int i) : v(i) {}
  constexpr operator int() const { return v; }
};

template <class Z> struct M {
  static const int k;
  template <S<k> T> int head(T) { return 1; }
  int abbreviated(S<k> auto) { return 1; }
  struct Nested {
    template <S<k> T> int head(T) { return 1; }
  };
  template <class T> struct Partial { static constexpr int value = 0; };
  template <S<k> T> struct Partial<T *> { static constexpr int value = 1; };
  friend int befriended(S<k> auto, M) { return 1; }
  auto lambda() { return []<S<k> T>(T) { return 1; }; }
  template <class T> static constexpr bool compound = requires(T t) { { t } -> S<k>; };
  template <S<k + 1> T> int plus(T) { return 1; }
  template <If<(k > 2)> T> int positive(T) { return 1; }
};
template <class Z> const int M<Z>::k = sizeof(Z);

template <class Z> struct M<Z *> {
  static const int k;
  template <S<k> T> int head(T) { return 1; }
};
template <class Z> const int M<Z *>::k = 4;

// An explicit specialization of the member gives the value. (clang 22 reads
// the value of the first specialization of M for every one that is asked
// with the same T, so no two are here.)
template <> const int M<long>::k = 9;

int object;
template <class Z> struct Reference {
  static int &r;
  template <Names<r> T> int head(T) { return 1; }
};
template <class Z> int &Reference<Z>::r = object;

// A constant of class type with a conversion, and a member that is never
// defined: neither is used.
template <class Z> struct Never {
  static const Constant c;
  static const int k;
  template <S<c> T> int converted(T);
  template <S<k> T> int head(T);
  int value() { return 1; }
};

// The definition of the member before its use.
template <class Z> struct Before {
  static const int k;
  auto lambda();
};
template <class Z> const int Before<Z>::k = 4;
template <class Z> auto Before<Z>::lambda() { return [](S<k> auto) { return 1; }; }

// A class that is no template, in a class template.
template <class Z> struct Outer {
  struct Nested {
    static const int k;
    template <S<k> T> int head(T) { return 1; }
  };
};
template <class Z> const int Outer<Z>::Nested::k = 4;

extern "C" int printf(const char *, ...);
int main() {
  typedef M<int> I;
  I i;
  printf("%d %d | %d %d | %d %d | ", i.head(0), Head<I, char>, i.abbreviated(0),
         Abbreviated<I, char>, I::Nested().head(0), Nested<I, char>);
  printf("%d %d | %d %d | %d %d | ", M<int *>().head(0), Head<M<int *>, char>,
         I::Partial<int *>::value, I::Partial<char *>::value, befriended(0, i), Friend<I, char>);
  printf("%d %d | %d %d | %d %d | ", i.lambda()(0), Lambda<I, char>, I::compound<int>,
         I::compound<char>, i.plus(0L), Plus<I, int>);
  printf("%d %d %d | ", i.positive(0), M<short>().head(short(0)), Head<M<long>, long>);
  printf("%d | %d | ", Reference<int>().head(0), Never<int>().value());
  printf("%d %d | %d %d\n", Before<int>().lambda()(0), Lambda<Before<int>, char>,
         Outer<int>::Nested().head(0), Nested<Outer<int>, char>);
}
