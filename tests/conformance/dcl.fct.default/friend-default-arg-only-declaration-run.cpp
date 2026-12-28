// The friend with a default argument is the only declaration of its
// function in each of these ([dcl.fct.default]/4): another specialization
// declares another function, and a constraint makes another one too
// (a constrained friend). Their default arguments are used.
//@ std: c++20
//@ expect: run
template <class T> struct K { friend int probe(K, int n = sizeof(T)) { return n; } };
template <class T> struct P {
  template <class U> friend int once(P, U, int n = 7) { return n; }
};
int apart(int, int);
template <class T> struct C {
  friend int apart(int, int n) requires(sizeof(T) > 100) { return n; }
  friend int constrained(C, int n = 5) requires(sizeof(T) > 0) { return n; }
};
template <class... W> struct V { friend int pack(V, W..., int n = 9) { return n; } };
// Declared like the friend of a class that is never completed: nothing
// there adds a default argument.
template <class U> int unused(U, int);
template <class T> struct N { template <class U> friend int unused(U, int = 1) { return 1; } };
int other(int, int);
template <class T> struct M { friend int other(T, int = 1) { return 1; } };
int main() {
  K<char> k1;
  K<char[4]> k4;
  if (probe(k1) != 1 || probe(k4) != 4 || probe(k4, 2) != 2) return 1;
  P<int> p;
  if (once(p, 1) != 7 || once(p, 'a', 3) != 3) return 2;
  C<int> c1;
  C<long> c2;
  if (constrained(c1) != 5 || constrained(c2, 6) != 6) return 3;
  V<> v0;
  V<char, char> v2;
  return pack(v0) == 9 && pack(v2, 'a', 'b') == 9 ? 0 : 4;
}
