// [temp.dep.type], [class.member.lookup] (WP-4801): qualified names naming a
// member inherited from a non-dependent base of a current instantiation with a
// dependent base must be looked up again at instantiation. Under virtual-base
// dominance (`Small : virtual Base, T` with `Dom : virtual Base` declaring the
// same names), every `Small::...` reference selects `Dom`'s dominating member
// (matching clang 19 and clang 22; g++ 16 keeps `Base`'s member for
// `&Small::field`, `Small::arg`, `&Small::mf`, `Small::smf()`, etc.).
// Positive controls:
// - `Base::...` still selects `Base`'s member
// - direct members of `Small` still select `Small`'s member
// - direct non-dependent `using Base::x;` in a class with a dependent base
//   still selects `Base`'s member (hiding any member in `T`)
// - unqualified names in `Small` still resolve in `Base` at definition time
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

  int check_dom() {
    if (Small::arg != 20) return 1;
    if (Small<T>::arg != 20) return 2;
    if (Small::smf() != 20) return 3;
    if ((this->*(&Small::field)) != 20) return 4;
    if ((this->*(&Small::mf))() != 20) return 5;
    if (Small::field != 20) return 6;
    if (Small::mf() != 20) return 7;
    if (Small::ev != 20) return 8;
    if (Small::ov(1) != 20) return 9;
    if (Small::ov(1.5) != 21) return 10;
    if (Small::template vt<int> != 20) return 11;
    if (Small::template ft<int>() != 20) return 12;
    if (Small::template mft<int>() != 20) return 13;
    if (Small::Sub::sub_arg != 20) return 14;
    if (this->field != 20) return 15;
    if (this->mf() != 20) return 16;
    if (this->Small::field != 20) return 17;
    if (this->Small::mf() != 20) return 18;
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

int main() {
  Small<Dom> s;
  int r = s.check_dom();
  if (r != 0) return r;
  r = s.check_controls();
  if (r != 0) return r;

  WithUsing<Dom> wu;
  r = wu.check();
  if (r != 0) return r;

  WithUsingNonVirt<Conflict> wunv;
  r = wunv.check();
  if (r != 0) return r;

  printf("ok\n");
  return 0;
}
