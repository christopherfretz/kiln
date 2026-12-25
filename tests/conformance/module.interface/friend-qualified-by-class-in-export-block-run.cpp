// [module.interface]/1, [basic.lookup.unqual]/6: a friend whose name is qualified by
// a class. Its parameter types and array bounds are looked up in that class
// and then in the befriending one, before the namespace around the
// `export` block that holds the qualifying class: `R` and `three` are those of
// `V` and `W` here. So the friend is the first overload, which reads `priv`;
// the second one has the types that the namespace's `R` and `three` give
// (WP-5997).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 do not look in the befriending class: each of these friends makes the program an error, also without a block
//@ args: -x c++-module
export module m;
export { struct ExpOverloads { static int f(long); static int f(struct R); }; }
export { struct ExpBounds { static int f(int (&)[3]); static int f(int (&)[4]); }; }
export { struct ExpOnly { static int f(long, int (&)[3]); }; }
export { struct ExpTemplate { static int f(long, int (&)[3]); static int f(struct R, int (&)[4]); }; }
struct R {};
constexpr int three = 4;

template <class T> class W {
public:
  using R = T;
  static constexpr int three = 3;

private:
  friend int ExpTemplate::f(R, int (&)[three]);
  static constexpr int priv = 2;
};

class V {
public:
  using R = long;
  static constexpr int three = 3;

private:
  friend int ExpOverloads::f(R);
  friend int ExpBounds::f(int (&)[three]);
  friend int ExpOnly::f(R, int (&)[three]);
  static constexpr int priv = 2;
};

int ExpOverloads::f(long) { return V::priv; }
int ExpOverloads::f(R) { return 1; }
int ExpBounds::f(int (&)[3]) { return V::priv; }
int ExpBounds::f(int (&)[4]) { return 1; }
int ExpOnly::f(long, int (&)[3]) { return V::priv; }
int ExpTemplate::f(long, int (&)[3]) { return W<long>::priv; }
int ExpTemplate::f(R, int (&)[4]) { return 1; }

int main() {
  int a[3] = {}, b[4] = {};
  int two[] = {ExpOverloads::f(1L), ExpBounds::f(a), ExpOnly::f(1L, a), ExpTemplate::f(1L, a)};
  int one[] = {ExpOverloads::f(R()), ExpBounds::f(b), ExpTemplate::f(R(), b)};
  int n = 0;
  for (int x : two) {
    ++n;
    if (x != 2) return n;
  }
  for (int x : one) {
    ++n;
    if (x != 1) return n;
  }
  return 0;
}
