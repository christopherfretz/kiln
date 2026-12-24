// [basic.lookup.qual.general]/2-3, [temp.dep.type]: the first name of a
// member access's qualifier keeps what the definition found when the object
// is of the current instantiation and a member or friend of its class holds
// the access. It is not looked up again in the class of the instantiation,
// whose base `Val` names something else `AL` (WP-5595). kiln did so in a
// partial specialization, a member class template and a friend, and called
// `OB`'s functions (2). clang 19 and 22 give 1 for all; so do g++ 14 and 16.1
// for `m` and `o`, and they reject `p->AL::template f<T>()` ("'f<T>' is not a
// member of 'P<T>'").
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: primary 1 1 1
//@ stdout: partial 1 1 1
//@ stdout: partial, written type 1 1 1
//@ stdout: partial, static member 1 1 1
//@ stdout: partial, generic lambda 1 1 1
//@ stdout: partial, out of class 1 1 1
//@ stdout: pack partial 1 1 1
//@ stdout: member template 1 1 1
//@ stdout: member template, partial 1 1 1
//@ stdout: member template, enclosing object 1 1 1
//@ stdout: friend 1 1 1
//@ stdout: friend, written type 1 1 1
//@ stdout: friend template 1 1 1
//@ stdout: friend of partial 1 1 1
//@ stdout: friend of partial, written type 1 1 1
//@ stdout: friend of partial, reference 1 1 1
//@ stdout: friend of member template 1 1 1
//@ stdout: written base 1 1 1
//@ stdout: namespace first 1
extern "C" int printf(const char *, ...);
struct Base {
  int m() { return 1; }
  int o(int *) { return 1; }
  template <class U> int o(U) { return 1; }
  template <class U> int f() { return 1; }
};
struct OB {
  int m() { return 2; }
  int o(int *) { return 2; }
  template <class U> int o(U) { return 2; }
  template <class U> int f() { return 2; }
};
using AL = Base;
namespace NS { using B = Base; }
struct Val : Base, OB {
  using AL = OB;
  struct NS { using B = OB; };
};
struct OnlyNames : OB { using AL = OB; };

#define CALLS(what, p) \
  printf("%s %d %d %d\n", what, p->AL::m(), p->AL::o(T()), p->AL::template f<T>())

template <class T> struct P : T {
  void run() { CALLS("primary", this); }
};

template <class T> struct C;
template <class T> struct C<T *> : T {
  void run() { CALLS("partial", this); }
  void written(C<T *> *p) { CALLS("partial, written type", p); }
  static void stat(C *p) { CALLS("partial, static member", p); }
  void lambda() { [&](auto) { CALLS("partial, generic lambda", this); }(0); }
  void out();
  int name() { return this->NS::B::m(); }
};
template <class T> void C<T *>::out() { CALLS("partial, out of class", this); }

template <class...> struct Pack;
template <class T, class... Ts> struct Pack<T, Ts...> : T {
  void run() { CALLS("pack partial", this); }
};

template <class T> struct O : T {
  template <class U> struct N : T {
    void run() { CALLS("member template", this); }
    void outer(O *o) { CALLS("member template, enclosing object", o); }
    friend void in_friend(N *c) { CALLS("friend of member template", c); }
  };
  template <class U> struct N<U *> : T {
    void run() { CALLS("member template, partial", this); }
  };
};

template <class T> struct F : T {
  friend void in_friend(F *c) { CALLS("friend", c); }
  friend void in_friend(F *, F<T> *c) { CALLS("friend, written type", c); }
  template <class U> friend void in_friend_template(F *c, U) { CALLS("friend template", c); }
};
template <class T> struct F<T *> : T {
  friend void in_friend(F *c) { CALLS("friend of partial", c); }
  friend void in_friend(F *, F<T *> *c) { CALLS("friend of partial, written type", c); }
  friend void in_friend_ref(F &c) {
    printf("friend of partial, reference %d %d %d\n", c.AL::m(), c.AL::o(T()), c.AL::template f<T>());
  }
};

template <class T> struct W;
template <class T> struct W<T *> : T, Base {
  void run() { CALLS("written base", this); }
};

int main() {
  P<Val>().run();
  C<Val *> c;
  c.run();
  c.written(&c);
  C<Val *>::stat(&c);
  c.lambda();
  c.out();
  Pack<Val, int>().run();
  O<Val> o;
  O<Val>::N<int> n;
  n.run();
  O<Val>::N<int *>().run();
  n.outer(&o);
  F<Val> f;
  in_friend(&f);
  in_friend(&f, &f);
  in_friend_template(&f, 0);
  F<Val *> fp;
  in_friend(&fp);
  in_friend(&fp, &fp);
  in_friend_ref(fp);
  in_friend(&n);
  W<OnlyNames *>().run();
  printf("namespace first %d\n", c.name());
}
