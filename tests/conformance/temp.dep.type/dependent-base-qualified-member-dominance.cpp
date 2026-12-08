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
//@ diag: 67:18 error "member 'arg' found in multiple base classes of different types"
//@ diag: 68:21 error "member 'arg' found in multiple base classes of different types"
//@ diag: 69:18 error "member 'smf' found in multiple base classes of different types"
//@ diag: 70:28 error "member 'field' found in multiple base classes of different types"
//@ diag: 71:28 error "member 'mf' found in multiple base classes of different types"
//@ diag: 72:18 error "member 'field' found in multiple base classes of different types"
//@ diag: 73:18 error "member 'mf' found in multiple base classes of different types"
//@ diag: 74:18 error "member 'ev' found in multiple base classes of different types"
//@ diag: 75:18 error "member 'ov' found in multiple base classes of different types"
//@ diag: 76:18 error "member 'ov' found in multiple base classes of different types"
//@ diag: 77:27 error "member 'vt' found in multiple base classes of different types"
//@ diag: 78:27 error "member 'ft' found in multiple base classes of different types"
//@ diag: 79:27 error "member 'mft' found in multiple base classes of different types"
//@ diag: 80:18 error "member 'Sub' found in multiple base classes of different types"
//@ diag: 81:21 error "member 'Sub' found in multiple base classes of different types"
//@ diag: 82:17 error "member 'field' found in multiple base classes of different types"
//@ diag: 83:17 error "member 'mf' found in multiple base classes of different types"
//@ diag: 84:24 error "member 'field' found in multiple base classes of different types"
//@ diag: 85:24 error "member 'mf' found in multiple base classes of different types"
//@ diag: 90:28 error "member 'V' found in multiple base classes of different types"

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

void test() {
  Small<Dom> s;
  s.check_dom();
  VD<Dom> vd;
  (void)vd.get_v();
}
