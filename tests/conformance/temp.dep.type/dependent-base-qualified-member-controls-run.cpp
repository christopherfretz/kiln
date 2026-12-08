// [temp.dep.type]/6, [class.member.lookup]/6 (WP-4801): positive controls for
// qualified inherited members through a class with a dependent base and static
// member templates inherited through multiple base subobjects of the same type:
// - non-hiding virtual diamond (`Small : virtual Base, T` with `VPass : virtual
//   Base`) finds the same `Base` declaration set at definition and
//   instantiation time and succeeds for every qualified and `this->` form
// - `Base::...` selects `Base`'s member even when `Dom` dominates in `Small`
// - direct members and direct non-dependent `using Base::x;` hide `T`'s members
// - unqualified static names resolve in `Base` at definition time
// - static member variable templates and static member function templates
//   inherited through two base subobjects of the same type (`L, R : Base` and
//   `Mid : Base` + dependent `D : Base`) refer to the same static declaration
//   and are unambiguous (`[class.member.lookup]/6`, matching clang 19 & 22)
// - local classes of function templates and nested classes named from an
//   enclosing class outside their own definition are not current instantiations
//   (`[temp.dep.type]/1`), so virtual-base dominance selects `Dom`'s members
//   without triggering `[temp.dep.type]/6` ambiguity (matching clang 19 & 22)
//@ expect: run
//@ stdout: ok

extern "C" int printf(const char*, ...);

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
};

struct VPass : virtual Base {};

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
};

struct Conflict {
  int field = 30;
  static constexpr int arg = 30;
  int mf() const { return 30; }
  static int smf() { return 30; }
};

template <class T> struct Small : virtual Base, T {
  static constexpr int own_arg = 99;
  static int own_smf() { return 98; }

  int check_same_virtual_diamond() {
    if (Small::arg != 10) return 1;
    if (Small<T>::arg != 10) return 2;
    if (Small::smf() != 10) return 3;
    if ((this->*(&Small::field)) != 10) return 4;
    if ((this->*(&Small::mf))() != 10) return 5;
    if (Small::field != 10) return 6;
    if (Small::mf() != 10) return 7;
    if (Small::ev != 10) return 8;
    if (Small::ov(1) != 10) return 9;
    if (Small::ov(1.5) != 11) return 10;
    if (Small::template vt<int> != 10) return 11;
    if (Small::template ft<int>() != 10) return 12;
    if (Small::template mft<int>() != 10) return 13;
    if (Small::Sub::sub_arg != 10) return 14;
    if (Small<T>::Sub::sub_arg != 10) return 15;
    if (this->field != 10) return 16;
    if (this->mf() != 10) return 17;
    if (this->Small::field != 10) return 18;
    if (this->Small::mf() != 10) return 19;
    return 0;
  }

  int check_controls() {
    // Non-dependent base qualifier `Base::` must NOT re-lookup in `T`.
    if (Base::arg != 10) return 21;
    if (Base::smf() != 10) return 22;
    if ((this->*(&Base::field)) != 10) return 23;
    if ((this->*(&Base::mf))() != 10) return 24;
    if (Base::field != 10) return 25;
    if (Base::mf() != 10) return 26;
    if (this->Base::field != 10) return 27;
    if (this->Base::mf() != 10) return 28;
    if (Base::ev != 10) return 29;
    if (Base::ov(1) != 10) return 30;
    if (Base::template vt<int> != 10) return 31;
    if (Base::template ft<int>() != 10) return 32;
    if (Base::Sub::sub_arg != 10) return 33;

    // Direct members of `Small` must bind to `Small`.
    if (Small::own_arg != 99) return 34;
    if (Small::own_smf() != 98) return 35;

    // Unqualified static names resolve in `Base` at definition time ([temp.dep.general]/4).
    if (arg != 10) return 36;
    if (smf() != 10) return 37;
    return 0;
  }
};

// Direct non-dependent using-declarations hide members of a dependent base,
// both under virtual dominance and against non-virtual conflicts.
template <class T> struct WithUsing : virtual Base, T {
  using Base::arg;
  using Base::field;
  using Base::mf;
  using Base::smf;

  int check() {
    if (WithUsing::arg != 10) return 41;
    if (WithUsing::smf() != 10) return 42;
    if ((this->*(&WithUsing::field)) != 10) return 43;
    if ((this->*(&WithUsing::mf))() != 10) return 44;
    return 0;
  }
};

template <class T> struct WithUsingNonVirt : Base, T {
  using Base::arg;
  using Base::field;
  using Base::mf;
  using Base::smf;

  int check() {
    if (WithUsingNonVirt::arg != 10) return 51;
    if (WithUsingNonVirt::smf() != 10) return 52;
    if ((this->*(&WithUsingNonVirt::field)) != 10) return 53;
    if ((this->*(&WithUsingNonVirt::mf))() != 10) return 54;
    return 0;
  }
};

// [class.member.lookup]/6: static member variable templates and static member
// function templates inherited through two base subobjects of the same type
// are unambiguous (both non-dependent `LR` and dependent-base `SmallTmpl<D>`).
struct StaticTmplBase {
  template <class U> static constexpr int vt = 1;
  template <class U> static int ft() { return 2; }
};
struct L : StaticTmplBase {};
struct R : StaticTmplBase {};
struct LR : L, R {};
template <class T> int call_static_tmpls() {
  return T::template ft<int>() + T::template vt<int>;
}

struct StaticTmplBaseOne {
  template <class U> static constexpr int vt = 1;
  template <class U> static int ft() { return 1; }
};
struct Mid : StaticTmplBaseOne {};
struct D : StaticTmplBaseOne {};
template <class T> struct SmallTmpl : Mid, T {
  int i() { return SmallTmpl::template vt<int>; }
  int j() { return SmallTmpl::template ft<int>(); }
};

// [temp.dep.type]/1: a local class of a function template is NOT the current
// instantiation in the enclosing function body, so accessing its inherited
// members via object/pointer/qualified-id selects `Dom`'s dominating members.
template <class T> int check_local_class() {
  struct L : virtual Base, T {};
  L l;
  L* p = &l;
  if (l.field != 20) return 71;
  if (l.arg != 20) return 72;
  if (l.L::field != 20) return 73;
  if (p->field != 20) return 74;
  if (L::arg != 20) return 75;
  if (L::Sub::sub_arg != 20) return 76;
  return 0;
}

// [temp.dep.type]/1: a nested class `N` named from its enclosing class `Outer`
// outside `N`'s definition is NOT the current instantiation of `Outer::h`.
template <class T> struct OuterNested {
  struct N : virtual Base, T {};
  int h(N& n) {
    if (n.field != 20) return 81;
    if (n.N::field != 20) return 82;
    if (N::arg != 20) return 83;
    if (N::Sub::sub_arg != 20) return 84;
    return 0;
  }
};

int main() {
  Small<VPass> sp;
  int r = sp.check_same_virtual_diamond();
  if (r != 0) return r;

  Small<Dom> sd;
  r = sd.check_controls();
  if (r != 0) return r;

  WithUsing<Dom> wu;
  r = wu.check();
  if (r != 0) return r;

  WithUsingNonVirt<Conflict> wunv;
  r = wunv.check();
  if (r != 0) return r;

  if (call_static_tmpls<LR>() != 3) return 61;

  SmallTmpl<D> st;
  if (st.i() != 1) return 62;
  if (st.j() != 1) return 63;

  r = check_local_class<Dom>();
  if (r != 0) return r;

  OuterNested<Dom> on;
  OuterNested<Dom>::N nested;
  r = on.h(nested);
  if (r != 0) return r;

  printf("ok\n");
  return 0;
}
