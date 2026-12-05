export module xilc;

export template <class T> auto rec() {
  struct L {
    int g() { return 4; }
    static int s() { return 5; }
    virtual int v() { return 6; }
    struct M {
      int h() { return 7; }
    };
    M make_m() { return M{}; }
    struct Dyn {
      virtual int dv() { return 11; }
    };
    static Dyn make_dyn() { return Dyn{}; }
  };
  return L{};
}
template auto rec<int>();

export template <class T> auto rec_used_first() {
  struct L {
    int g() { return 12; }
  };
  return L{};
}
export int use_in_mod() { return rec_used_first<int>().g(); }
template auto rec_used_first<int>();

export template <class T> auto rec_ptr() {
  struct P {
    virtual int pv() { return 13; }
  };
  return static_cast<P *>(nullptr);
}
template auto rec_ptr<int>();

export template <class T> struct S {
  auto f() {
    struct L2 {
      int g2() { return 8; }
    };
    return L2{};
  }
};
template struct S<int>;

export template <class T> auto rec_lam() {
  return []() { return 9; };
}
template auto rec_lam<int>();
