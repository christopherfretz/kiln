// [temp.inst]/8, [basic.def.odr]/8 (WP-6464): a variable template specialization
// that a non-dependent default argument names only as a template argument,
// `A<&v<4>>`, is started where the default argument is written, whether a call
// uses it, gives the argument or is never made: also when the function is a
// member template of an ordinary class or a generic lambda in an ordinary
// function, which no other instantiation surrounds. clang 22 and 19 and GCC 14 do the same.
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC 14 and 16 do not define v<12> and initialized<43>, which Read reads: the link fails
extern "C" int printf(const char *, ...);
int started[64];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <class T> struct Static { static int s; };
template <class T> int Static<T>::s = start(sizeof(T));
template <int N> struct Bytes { char bytes[N]; };
template <int *P> struct A { int x = 1; };
template <int &R> struct Reference { int x = 1; };
template <const int *P> struct Read {
  static constexpr int get() { return *P; }
};

// A member template of an ordinary class: with a head, abbreviated, static, in
// a nested class, and a constructor.
struct Member {
  template <class T> int head(int i = A<&v<1>>{}.x) { return i; }
  int abbreviated(auto, int i = A<&v<2>>{}.x) { return i; }
  template <class T> static int fixed(int i = A<&v<3>>{}.x) { return i; }
  struct Nested {
    template <class T> int nested(int i = A<&v<4>>{}.x) { return i; }
  };
  int k;
  template <class T> Member(T, int i = A<&v<5>>{}.x) : k(i) {}
  // Used twice, called only with the argument given, and never called.
  int twice(auto, int i = A<&v<6>>{}.x) { return i; }
  int given(auto, int i = A<&v<7>>{}.x) { return i; }
  int never(auto, int i = A<&v<8>>{}.x) { return i; }
  // A reference parameter, a static data member of a class template, a default
  // argument in another one, and an argument that is read.
  int reference(auto, int i = Reference<v<9>>{}.x) { return i; }
  int data(auto, int i = A<&Static<Bytes<10>>::s>{}.x) { return i; }
  int outer(auto, int i = Nested().nested<int>() + [](auto, int j = A<&v<11>>{}.x) {
              return j;
            }(0)) { return i; }
  int read(auto, int i = Read<&v<12>>::get()) { return i; }
  template <class T> friend int befriended(T, int i = A<&v<13>>{}.x) { return i; }
};

int members() {
  Member m(0);
  return m.head<int>() + m.abbreviated(0) + Member::fixed<int>() + Member::Nested().nested<int>() +
         m.k + m.twice(0) + m.twice('a') + m.twice(0) + m.given(0, 1) + m.reference(0) + m.data(0) +
         m.outer(0) + befriended(m);
}

// A generic lambda in an ordinary function, also in a lambda and in a member
// function: called with the default and with the argument given, and not called.
int lambdas() {
  auto called = [](auto, int i = A<&v<21>>{}.x) { return i; };
  auto given = [](auto, int i = A<&v<22>>{}.x) { return i; };
  auto never = [](auto, int i = A<&v<23>>{}.x) { return i; };
  (void)never;
  struct Local {
    int f() {
      return [](auto, int i = Reference<v<24>>{}.x) { return i; }(0);
    }
  };
  return called(0) + called('a') + given(0, 1) + Local().f() +
         [] { return []<class T>(T, int i = A<&v<25>>{}.x) { return i; }(0); }();
}

// Outside a class, and a lambda at namespace scope.
template <class T> int free_function(T, int i = A<&v<31>>{}.x) { return i; }
auto lambda = [](auto, int i = A<&v<32>>{}.x) { return i; };
int controls() { return free_function(0) + lambda(0); }

// No initializer to run: a constant is only named, a constinit variable is
// there with its value.
template <int N> constexpr int constant = N;
template <int N> constinit int initialized = N;
struct Constants {
  int c(auto, int i = Read<&constant<41>>::get()) { return i; }
  int d(auto, int i = A<&initialized<42>>{}.x) { return i; }
  int e(auto, int i = Read<&initialized<43>>::get()) { return i; }
};

int main() {
  int sum = members() + lambdas() + controls();
  Constants c;
  int bad = sum != 13 + 1 + 5 + 2 || c.c(0) != 41 || c.d(0) != 1 || c.e(0) != 43 ||
            Member(0).read(0) != 12;
  if (bad)
    printf("sum %d\n", sum);
  for (int i = 1; i < 64; ++i) {
    int want = i <= 13 || (i >= 21 && i <= 25) || (i >= 31 && i <= 32);
    if (started[i] != want) {
      printf("%d started %d times\n", i, started[i]);
      bad = 1;
    }
  }
  return bad;
}
