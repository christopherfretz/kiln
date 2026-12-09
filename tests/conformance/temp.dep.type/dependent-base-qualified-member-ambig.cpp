// [temp.dep.type], [class.member.lookup] (WP-4801): qualified names naming a
// member inherited from a non-dependent base of a current instantiation with a
// dependent base (`Small::arg`, `Small::smf()`, `&Small::field`, `&Small::mf`,
// `Small::ev`, `Small::ov(...)`, `Small::template vt<int>`,
// `Small::template ft<int>()`, `Small::Sub::sub_arg`, etc.) must be looked up
// again at instantiation. When the dependent base non-virtually declares the
// same names, all of them are rejected as ambiguous (matching clang 19 and
// clang 22; g++ 16 binds `Base`'s members at definition time and accepts).
// Qualifying directly with the non-dependent base (`Base::...`) stays valid.
//@ expect: compile-fail
//@ diag: 50:34 error "member 'field' found in multiple base classes of different types"
//@ diag: 51:33 error "member 'arg' found in multiple base classes of different types"
//@ diag: 52:31 error "member 'mf' found in multiple base classes of different types"
//@ diag: 53:34 error "member 'smf' found in multiple base classes of different types"
//@ diag: 54:35 error "member 'field' found in multiple base classes of different types"
//@ diag: 55:33 error "member 'mf' found in multiple base classes of different types"
//@ diag: 56:32 error "member 'ev' found in multiple base classes of different types"
//@ diag: 57:33 error "member 'ov' found in multiple base classes of different types"
//@ diag: 58:41 error "member 'vt' found in multiple base classes of different types"
//@ diag: 59:42 error "member 'ft' found in multiple base classes of different types"
//@ diag: 60:33 error "member 'Sub' found in multiple base classes of different types"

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
  struct Sub { static constexpr int sub_arg = 10; };
};

struct Conflict {
  int field = 20;
  static constexpr int arg = 20;
  int mf() const { return 20; }
  static int smf() { return 20; }
  enum E { ev = 20 };
  static int ov(int) { return 20; }
  static int ov(double) { return 21; }
  template <class U> static constexpr int vt = 20;
  template <class U> static int ft() { return 20; }
  struct Sub { static constexpr int sub_arg = 20; };
};

template <class T> struct Small : Base, T {
  auto pfield() { return &Small::field; }
  int get_arg() { return Small::arg; }
  auto pmf() { return &Small::mf; }
  int call_smf() { return Small::smf(); }
  int get_field() { return Small::field; }
  int call_mf() { return Small::mf(); }
  int get_ev() { return Small::ev; }
  int call_ov() { return Small::ov(1); }
  int get_vt() { return Small::template vt<int>; }
  int call_ft() { return Small::template ft<int>(); }
  int get_sub() { return Small::Sub::sub_arg; }

  // Positive control: qualifying with the non-dependent base is unambiguous.
  int base_ok() {
    auto pf = &Base::field;
    auto pm = &Base::mf;
    return (this->*pf) + (this->*pm)() + Base::arg + Base::smf() + Base::ev +
           Base::ov(1) + Base::template vt<int> + Base::template ft<int>() +
           Base::Sub::sub_arg;
  }
};

void test() {
  Small<Conflict> s;
  (void)s.base_ok();
  (void)s.pfield();
  (void)s.get_arg();
  (void)s.pmf();
  (void)s.call_smf();
  (void)s.get_field();
  (void)s.call_mf();
  (void)s.get_ev();
  (void)s.call_ov();
  (void)s.get_vt();
  (void)s.call_ft();
  (void)s.get_sub();
}
