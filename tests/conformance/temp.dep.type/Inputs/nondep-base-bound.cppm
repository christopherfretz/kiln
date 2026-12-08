export module nondep_base_bound_mod;

export struct MBase {
  int field = 1;
  int ov(int) { return 2; }
  int ov(double) { return 3; }
  template <class U> int tmpl(U) { return 4; }
};

export struct MVBase {
  int field = 10;
  int ov(int) { return 20; }
  int ov(double) { return 30; }
  virtual int vf() { return 40; }
};

export struct MVMid : virtual MVBase {};

export template <class T> struct MSmall : MBase, T {
  int u() { return field + ov(1) + tmpl(0) + tmpl<int>(0); }
  int gen_lam() {
    return [this](auto x) {
      return [this, x](auto y) { return field + ov(y) + tmpl(y) + ov(x); }(x);
    }(1);
  }
};

export template <class T> struct MVSmall : MVMid, T {
  int u() { return field + ov(1) + vf(); }
  int gen_lam() {
    return [this](auto x) { return field + ov(x) + vf(); }(1);
  }
};
