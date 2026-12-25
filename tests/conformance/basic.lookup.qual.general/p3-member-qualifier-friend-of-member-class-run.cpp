// [temp.dep.type]/1, /5.2, [basic.lookup.qual.general]/2-3: a friend defined
// in a member class `K` of a template is not in `K`'s scope, and `K` is no
// template: an object of type `K` is of a dependent type that is not the
// current instantiation, so the first name of the access's qualifier is looked
// up in the class of the instantiation, as clang 19 and 22 do (WP-5792). In a
// member of `K` the definition's answer stands. g++ 13, 14 and 16.1 give 1 for
// every form and reject `template_id` and `name_only_there`, and so did kiln
// (`template_id`: 1).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: pointer=2 value=2 beside_base=2 friend_template=2 nested=2 outer=2 partial=2 lambda=2 template_id=2 name_only_there=2 member=1
extern "C" int printf(const char *, ...);
struct Base {
  int m() { return 1; }
  template <class U> int t() { return 1; }
};
struct OB {
  int m() { return 2; }
  template <class U> int t() { return 2; }
};
using AL = Base;
namespace NS { using B = Base; }
struct Val : Base, OB {
  using AL = OB;
  struct NS { using Q = OB; };
};

template <class T> struct O {
  struct K : T {
    friend int pointer(K *k) { return k->AL::m(); }
    friend int value(K k) { return k.AL::m(); }
    template <class U> friend int friend_template(K *k, U) { return k->AL::m(); }
    friend int lambda(K *k) { return [&](auto) { return k->AL::m(); }(0); }
    friend int template_id(K *k) { return k->AL::template t<T>(); }
    friend int name_only_there(K *k) { return k->NS::Q::m(); }
    int member(K *k) { return k->AL::m(); }
    struct J {
      friend int nested(J *, K *k) { return k->AL::m(); }
    };
  };
  friend int outer(O *, K *k) { return k->AL::m(); }
};

struct OnlyThere : OB { using AL = OB; };
template <class T> struct Beside {
  struct K : T, Base {
    friend int beside_base(K *k) { return k->AL::m(); }
  };
};

template <class T> struct P;
template <class T> struct P<T *> {
  struct K : T {
    friend int partial(K *k) { return k->AL::m(); }
  };
};

int main() {
  O<Val> o;
  O<Val>::K k;
  O<Val>::K::J j;
  Beside<OnlyThere>::K b;
  P<Val *>::K p;
  printf("pointer=%d value=%d beside_base=%d friend_template=%d nested=%d outer=%d partial=%d lambda=%d "
         "template_id=%d name_only_there=%d member=%d\n",
         pointer(&k), value(k), beside_base(&b), friend_template(&k, 0), nested(&j, &k), outer(&o, &k),
         partial(&p), lambda(&k), template_id(&k), name_only_there(&k), k.member(&k));
}
