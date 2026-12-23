// [expr.prim.req.general]/5: a requires-expression substituted with some of
// its template arguments only, its first requirement on the others not the
// last one, gives the same answer once they are known: the enclosing
// arguments and the later ones each stay at their own level. Each place
// gets (Z, Y), where every requirement holds, and (Y, Z), where the size
// one does not.
//@ std: c++20
//@ expect: run
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <bool B> struct If {};
template <> struct If<true> { using type = int; };

// A member template of a class template: default template arguments, the
// return type, a parameter's type.
template <class T> struct S {
  template <class U, class = typename If<requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }>::type>
  static int type(U, int) { return 1; }
  template <class U> static int type(U, long) { return 2; }
  template <class U, bool B = requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }>
  static int value(U) { return B ? 1 : 2; }
  template <class V, class U>
  static int param(U, typename If<requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; typename V::x; }>::type) { return 1; }
  template <class V, class U> static int param(U, long) { return 2; }

  // A member alias template, named from outside and from the class.
  template <class U> using X = typename If<requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }>::type;
  template <class U, class = X<U>> static int own(U, int) { return 1; }
  template <class U> static int own(U, long) { return 2; }
};
template <class T, class U, class = typename S<T>::template X<U>> int alias(T, U, int) { return 1; }
template <class T, class U> int alias(T, U, long) { return 2; }

// Nested generic lambdas, two and three deep.
template <class T> auto body() {
  return []<class U>(U) { return requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; } ? 1 : 2; };
}
template <class T> auto deep() {
  return []<class U>(U) {
    return []<class W>(W) {
      return requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; typename W::x; } ? 1 : 2;
    };
  };
}

int main() {
  if (S<Z>::type(Y(), 1) * 10 + S<Y>::type(Z(), 1) != 12) return 1;
  if (S<Z>::value(Y()) * 10 + S<Y>::value(Z()) != 12) return 2;
  if (S<Z>::param<Z>(Y(), 1) * 10 + S<Y>::param<Y>(Z(), 1) != 12) return 3;
  if (S<Z>::own(Y(), 1) * 10 + S<Y>::own(Z(), 1) != 12) return 4;
  if (alias(Z(), Y(), 1) * 10 + alias(Y(), Z(), 1) != 12) return 5;
  if (body<Z>()(Y()) * 10 + body<Y>()(Z()) != 12) return 6;
  if (deep<Z>()(Y())(Z()) * 10 + deep<Y>()(Z())(Y()) != 12) return 7;
}
