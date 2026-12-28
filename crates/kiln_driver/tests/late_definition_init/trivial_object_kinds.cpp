// Objects that a trivial default constructor makes, in every kind of static
// and thread variable: nothing is evaluated at the declaration, and the
// static data and the words are those of an evaluation.
struct P {
  int a, b;
};
struct Empty {};
union U {
  int i;
  float f;
};
struct Base : P, Empty {
  P more[2];
  U u;
};
struct Mutable {
  mutable int m;
  int k;
};
template <class T> struct C {
  T t[2];
};

P plain;
static P internal;
inline P inl;
thread_local P tls;
Empty empty;
U un;
Base base;
Mutable mut;
C<P> spec;
P array[1000];
P nested[3][4];
extern P late[];
P *second = &late[1];
P late[7];

struct S {
  static P member;
  static inline Base inline_member;
};
P S::member;
template <class T> struct X {
  static T member;
};
template <class T> T X<T>::member;
template <class T> T var;

P &local() {
  static P l;
  static thread_local Base t;
  l.b = t.a;
  return l;
}
template <class T> T &local_of_template() {
  static T l;
  return l;
}

int main() {
  Base &b = local_of_template<Base>();
  return plain.a + internal.b + inl.a + tls.b + un.i + base.more[1].b + mut.m +
         spec.t[1].a + array[999].b + nested[2][3].a + second->a +
         S::member.a + S::inline_member.u.i + X<P>::member.b + var<Base>.b +
         local().b + b.a + (&empty == nullptr) + 3;
}
