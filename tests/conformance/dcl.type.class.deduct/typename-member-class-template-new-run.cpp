// [dcl.type.class.deduct]/2, [expr.new]/2: the type of a new-expression may
// be `typename M<O>::G`, a placeholder for a deduced class type, with
// parentheses or a braced list, for a class template or an alias template.
// g++ 16.1 rejects it ("invalid use of template-name").
//@ std: c++20
//@ expect: run
struct Y { int v = 1; };
struct Z { int v = 2; };
template <class O> struct M {
  template <class T> struct G {
    T t;
    O o;
    G(T a, O b) : t(a), o(b) {}
  };
  template <class T> using A = G<T>;
};
struct None {};
template <> struct M<None> {};
template <class X> constexpr int seven = 0;
template <> constexpr int seven<M<Y>::G<Z> *> = 7;
template <class P> int check(P p) {
  int r = p->t.v == 2 ? seven<P> : 0;
  delete p;
  return r;
}

template <class O, class T> int paren() { return check(new typename M<O>::G(T{}, O{})); }
template <class O, class T> int brace() { return check(new typename M<O>::G{T{}, O{}}); }
template <class O, class T> int type_id() { return check(new (typename M<O>::G)(T{}, O{})); }
template <class O, class T> int alias_paren() { return check(new typename M<O>::A(T{}, O{})); }
template <class O, class T> int alias_brace() { return check(new typename M<O>::A{T{}, O{}}); }
template <class O, class T> concept Creates = requires { new typename M<O>::G(T{}, O{}); };

int main() {
  if (paren<Y, Z>() != 7) return 1;
  if (brace<Y, Z>() != 7) return 2;
  if (type_id<Y, Z>() != 7) return 3;
  if (alias_paren<Y, Z>() != 7) return 4;
  if (alias_brace<Y, Z>() != 7) return 5;
  if (!Creates<Y, Z> || Creates<None, Z>) return 6;
}
