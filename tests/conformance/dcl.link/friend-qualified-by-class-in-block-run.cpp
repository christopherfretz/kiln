// [dcl.link]/5, [basic.lookup.unqual]/6: a friend whose name is qualified by
// a class. Its parameter types and array bounds are looked up in that class
// and then in the befriending one, before the namespace around the
// block that holds the qualifying class: `R` and `three` are those of
// `V` and `W` here. So the friend is the first overload, which reads `priv`;
// the second one has the types that the namespace's `R` and `three` give
// (WP-5997).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 do not look in the befriending class: each of these friends makes the program an error, also without a block
extern "C++" { struct CxxOverloads { static int f(long); static int f(struct R); }; }
extern "C++" { struct CxxBounds { static int f(int (&)[3]); static int f(int (&)[4]); }; }
extern "C++" { struct CxxOnly { static int f(long, int (&)[3]); }; }
extern "C++" { struct CxxTemplate { static int f(long, int (&)[3]); static int f(struct R, int (&)[4]); }; }
extern "C" { struct COverloads { static int f(long); static int f(struct R); }; }
extern "C" { struct CBounds { static int f(int (&)[3]); static int f(int (&)[4]); }; }
extern "C" { struct COnly { static int f(long, int (&)[3]); }; }
extern "C" { struct CTemplate { static int f(long, int (&)[3]); static int f(struct R, int (&)[4]); }; }
struct R {};
constexpr int three = 4;

template <class T> class W {
public:
  using R = T;
  static constexpr int three = 3;

private:
  friend int CxxTemplate::f(R, int (&)[three]);
  friend int CTemplate::f(R, int (&)[three]);
  static constexpr int priv = 2;
};

class V {
public:
  using R = long;
  static constexpr int three = 3;

private:
  friend int CxxOverloads::f(R);
  friend int CxxBounds::f(int (&)[three]);
  friend int CxxOnly::f(R, int (&)[three]);
  friend int COverloads::f(R);
  friend int CBounds::f(int (&)[three]);
  friend int COnly::f(R, int (&)[three]);
  static constexpr int priv = 2;
};

int CxxOverloads::f(long) { return V::priv; }
int CxxOverloads::f(R) { return 1; }
int CxxBounds::f(int (&)[3]) { return V::priv; }
int CxxBounds::f(int (&)[4]) { return 1; }
int CxxOnly::f(long, int (&)[3]) { return V::priv; }
int CxxTemplate::f(long, int (&)[3]) { return W<long>::priv; }
int CxxTemplate::f(R, int (&)[4]) { return 1; }

int COverloads::f(long) { return V::priv; }
int COverloads::f(R) { return 1; }
int CBounds::f(int (&)[3]) { return V::priv; }
int CBounds::f(int (&)[4]) { return 1; }
int COnly::f(long, int (&)[3]) { return V::priv; }
int CTemplate::f(long, int (&)[3]) { return W<long>::priv; }
int CTemplate::f(R, int (&)[4]) { return 1; }

int main() {
  int a[3] = {}, b[4] = {};
  int two[] = {CxxOverloads::f(1L), CxxBounds::f(a), CxxOnly::f(1L, a), CxxTemplate::f(1L, a),
               COverloads::f(1L), CBounds::f(a), COnly::f(1L, a), CTemplate::f(1L, a)};
  int one[] = {CxxOverloads::f(R()), CxxBounds::f(b), CxxTemplate::f(R(), b),
               COverloads::f(R()), CBounds::f(b), CTemplate::f(R(), b)};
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
