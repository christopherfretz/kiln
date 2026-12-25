// Where a use of a variable template specialization is made decides the order
// of the definitions and of the start-up list ([temp.inst]/12, WP-5674):
// a use written in a template counts where the template is instantiated, one in
// a default argument or default member initializer where that is used.
struct C {
  int id;
  C(int);
};
template<int I> C v = C(I);
template<C *P> struct A {
  static int f() { return P->id; }
};
// Written in the order 1 to 9, used from the last to the first.
template<class U> int in_template() { return v<1>.id; }
template<class U> int argument() { return A<&v<2>>::f(); }
int default_argument(int n = v<3>.id) { return n; }
struct Member {
  int n = v<4>.id;
};
template<class U> struct Class {
  int f() { return v<5>.id; }
};
template<class U> int chosen() {
  if constexpr (sizeof(U) == 1)
    return v<101>.id;
  else
    return v<6>.id;
}
template<class U> int generic() {
  return [](auto) { return v<7>.id; }(0);
}
template<class U> int nested() { return in_template<U>() + v<8>.id; }
int direct() { return v<9>.id; }
// Never used: nothing they name is defined.
template<class U> int unused() { return v<102>.id + A<&v<103>>::f(); }
int unused_default(int n = v<104>.id) { return n; }
struct Unused {
  int n = v<105>.id;
  Unused() : n(0) {}
};
int use() {
  return nested<int>() + generic<int>() + chosen<int>() + Class<int>().f() + Member().n + default_argument() + argument<int>() + unused_default(1) + Unused().n;
}
