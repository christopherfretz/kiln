// [temp.dep.type]/6, [class.member.lookup]/6 (WP-4801): when a qualified-id or
// explicit class member access refers to a member inherited from a
// non-dependent base of a current instantiation with a dependent base
// (`Small : virtual Base, T`), and at instantiation time lookup in the concrete
// instantiated class (`Small<Dom>` where `Dom : virtual Base` hides/dominates
// `Base`'s member) yields a different declaration set from template definition
// time, `[temp.dep.type]/6` makes name lookup ambiguous.
// Note: clang 19 and 22 select `Dom`'s dominating member via virtual-base
// dominance, while GCC 16 keeps `Base`'s member for `Small::...` and
// `this->mf()`; kiln follows `[temp.dep.type]/6` and diagnoses ambiguity.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ skip(clang): clang 19 and 22 select the dominating virtual-base member instead of diagnosing [temp.dep.type]/6 ambiguity (GCC 16 keeps the non-dependent base member)
//@ diag: 79:18 error "member 'arg' found in multiple base classes of different types"
//@ diag: 80:21 error "member 'arg' found in multiple base classes of different types"
//@ diag: 81:18 error "member 'smf' found in multiple base classes of different types"
//@ diag: 82:28 error "member 'field' found in multiple base classes of different types"
//@ diag: 83:28 error "member 'mf' found in multiple base classes of different types"
//@ diag: 84:18 error "member 'field' found in multiple base classes of different types"
//@ diag: 85:18 error "member 'mf' found in multiple base classes of different types"
//@ diag: 86:18 error "member 'ev' found in multiple base classes of different types"
//@ diag: 87:18 error "member 'ov' found in multiple base classes of different types"
//@ diag: 88:18 error "member 'ov' found in multiple base classes of different types"
//@ diag: 89:27 error "member 'vt' found in multiple base classes of different types"
//@ diag: 90:27 error "member 'ft' found in multiple base classes of different types"
//@ diag: 91:27 error "member 'mft' found in multiple base classes of different types"
//@ diag: 92:18 error "member 'Sub' found in multiple base classes of different types"
//@ diag: 93:21 error "member 'Sub' found in multiple base classes of different types"
//@ diag: 94:17 error "member 'field' found in multiple base classes of different types"
//@ diag: 95:17 error "member 'mf' found in multiple base classes of different types"
//@ diag: 96:24 error "member 'field' found in multiple base classes of different types"
//@ diag: 97:24 error "member 'mf' found in multiple base classes of different types"
//@ diag: 102:28 error "member 'V' found in multiple base classes of different types"
//@ diag: 126:44 error "member 'field' found in multiple base classes of different types"
//@ diag: 129:21 error "member 'field' found in multiple base classes of different types"
//@ diag: 130:21 error "member 'ov' found in multiple base classes of different types"
//@ diag: 131:21 error "member 'tmpl' found in multiple base classes of different types"
//@ diag: 143:19 error "member 'field' found in multiple base classes of different types"
//@ diag: 144:16 error "member 'field' found in multiple base classes of different types"
//@ diag: 145:16 error "member 'arg' found in multiple base classes of different types"
//@ diag: 146:16 error "member 'Sub' found in multiple base classes of different types"
//@ diag: 154:19 error "member 'field' found in multiple base classes of different types"
//@ diag: 155:16 error "member 'field' found in multiple base classes of different types"
//@ diag: 156:16 error "member 'arg' found in multiple base classes of different types"
//@ diag: 157:16 error "member 'Sub' found in multiple base classes of different types"

struct Base {
  int field = 10;
  static constexpr int arg = 10;
  int mf() const { return 10; }
  static int smf() { return 10; }
  enum E { ev = 10 };
  static int ov(int) { return 10; }
  static int ov(double) { return 11; }
  template <class U> static constexpr int vt = 10;
  template <class U> static int ft() { return 10; }
  template <class U> int mft() const { return 10; }
  struct Sub { static constexpr int sub_arg = 10; };
  static constexpr int V = 1;
};

struct Dom : virtual Base {
  int field = 20;
  static constexpr int arg = 20;
  int mf() const { return 20; }
  static int smf() { return 20; }
  enum E { ev = 20 };
  static int ov(int) { return 20; }
  static int ov(double) { return 21; }
  template <class U> static constexpr int vt = 20;
  template <class U> static int ft() { return 20; }
  template <class U> int mft() const { return 20; }
  struct Sub { static constexpr int sub_arg = 20; };
  static constexpr int V = 2;
};

template <class T> struct Small : virtual Base, T {
  void check_dom() {
    (void)Small::arg;
    (void)Small<T>::arg;
    (void)Small::smf();
    (void)(this->*(&Small::field));
    (void)(this->*(&Small::mf))();
    (void)Small::field;
    (void)Small::mf();
    (void)Small::ev;
    (void)Small::ov(1);
    (void)Small::ov(1.5);
    (void)Small::template vt<int>;
    (void)Small::template ft<int>();
    (void)Small::template mft<int>();
    (void)Small::Sub::sub_arg;
    (void)Small<T>::Sub::sub_arg;
    (void)this->field;
    (void)this->mf();
    (void)this->Small::field;
    (void)this->Small::mf();
  }
};

template <class T> struct VD : virtual Base, T {
  int get_v() { return VD::V; }
};

// Explicit `this->` on inherited non-static members, overloaded member
// functions, and member function templates (including inside a generic lambda
// capturing `this`) must diagnose `[temp.dep.type]/6` ambiguity when `T`
// dominates `Base`.
struct VBase {
  int field = 1;
  int ov(int) const { return 1; }
  int ov(double) const { return 2; }
  template <class U> int tmpl(U) const { return 1; }
};

struct VMid : virtual VBase {};

struct VDom : virtual VBase {
  int field = 5;
  int ov(int) const { return 5; }
  int ov(double) const { return 6; }
  template <class U> int tmpl(U) const { return 5; }
};

template <class T> struct VSmall : VMid, T {
  int explicit_this() const { return this->field; }
  int gen_lambda_explicit_this() const {
    return [this](auto x) {
      int a = this->field;
      int b = this->ov(x);
      int c = this->tmpl(x);
      return a + b + c;
    }(1);
  }
};

// Inside a nested class `N` or local class `L` of a template, `N`/`L` IS the
// current instantiation (`[temp.dep.type]/1`), so lookup differences still
// diagnose `[temp.dep.type]/6` ambiguity.
template <class T> struct OuterNested {
  struct N : virtual Base, T {
    void k() {
      (void)this->field;
      (void)N::field;
      (void)N::arg;
      (void)N::Sub::sub_arg;
    }
  };
};

template <class T> void check_local_inside() {
  struct L : virtual Base, T {
    void k() {
      (void)this->field;
      (void)L::field;
      (void)L::arg;
      (void)L::Sub::sub_arg;
    }
  };
  L l;
  l.k();
}

void test() {
  Small<Dom> s;
  s.check_dom();
  VD<Dom> vd;
  (void)vd.get_v();
  VSmall<VDom> vs;
  (void)vs.explicit_this();
  (void)vs.gen_lambda_explicit_this();
  OuterNested<Dom>::N nested;
  nested.k();
  check_local_inside<Dom>();
}
