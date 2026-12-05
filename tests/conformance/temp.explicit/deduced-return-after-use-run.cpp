// [temp.explicit]/7, [temp.deduct.decl], [dcl.spec.auto.general]/13 (WP-4440):
// an explicit instantiation naming a function template with a deduced return
// type (`auto`, `decltype(auto)`, `const auto&`, constrained `auto`, including
// a local class deduced as the return type) still matches the declared
// placeholder type after the specialization was already implicitly instantiated
// and its return type deduced.
//@ expect: run
//@ std: c++23
template <class T> concept C = true;
template <class T, class U> concept C2 = true;

template <class T> auto rec() {
  struct L {
    int g() { return 4; }
  };
  return L{};
}
int u0() { return rec<int>().g(); }
template auto rec<int>();

template <class T> decltype(auto) rec_da() {
  struct L {
    int g() { return 5; }
  };
  return L{};
}
int u1() { return rec_da<int>().g(); }
template decltype(auto) rec_da<int>();

template <class T> const auto &rec_ref() {
  struct L {
    int g() const { return 6; }
  };
  static constexpr L x{};
  return x;
}
int u2() { return rec_ref<int>().g(); }
template const auto &rec_ref<int>();

template <class T> auto plain(T x) { return x + 1; }
int u3() { return plain(1); }
template auto plain<int>(int);

template <class T> C auto cf(T x) { return x; }
int u4() { return cf(1); }
template C auto cf<int>(int);

template <class T> C2<T> auto cf2(T x) { return x; }
int u5() { return cf2(1); }
template C2<int> auto cf2<int>(int);

struct S {
  template <class T> auto mf() {
    struct L {
      int g() { return 8; }
    };
    return L{};
  }
};
int u6(S &s) { return s.mf<int>().g(); }
template auto S::mf<int>();

int main() {
  S s;
  return (u0() == 4 && u1() == 5 && u2() == 6 && u3() == 2 && u4() == 1 &&
          u5() == 1 && u6(s) == 8)
             ? 0
             : 1;
}
