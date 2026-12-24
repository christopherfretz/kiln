// [stmt.if]/2, [basic.def.odr]/10 (WP-5852): the member functions of a local
// class in a discarded statement are discarded with it: what they name is not
// started, called there or not. A lambda in one is a context of its own, as in
// the statement itself. A local class in a branch that is taken, or is in the
// specialization, starts what it names. In clang 19 the initializer of a
// variable is not discarded, there as in the statement itself.
//@ expect: run
//@ std: c++17
//@ strict-diags
extern "C" int printf(const char *, ...);
int started;
int start(int i) {
  started |= 1 << i;
  return i;
}
int use(int i) { return i; }
template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);
template <int N> struct Inline {
  static inline int m = start(N);
};
template <int N> int v = start(N);
template <int N> int g() { return X<N>::m; }
struct Base {
  virtual int f() { return 0; }
};

inline int discarded() {
  if constexpr (false) {
    struct Never {
      int f() { return X<16>::m + Inline<17>::m + v<18> + g<19>(); }
    };
    struct Q : Base {
      int i;
      Q() : i(X<20>::m) {}
      int f() override { return v<21>; }
      static int s() { return Inline<22>::m; }
      operator bool() { return g<23>() != 0; }
      struct R {
        int h() { return X<24>::m; }
      };
      int variable() {
        int i = v<25>;
        return i;
      }
      int lambda() {
        return [] { return v<1>; }() + [](auto) { return Inline<2>::m; }(0);
      }
    };
    Q q;
    use(q.f() + Q::s() + q + Q::R().h() + q.variable() + q.lambda());
  }
  return 0;
}
inline int taken() {
  if constexpr (true) {
    struct Q {
      int f() { return X<3>::m + Inline<4>::m; }
    };
    return Q().f();
  }
  return 0;
}
template <class T> int depends() {
  if constexpr (sizeof(T) == 1) {
    struct Q {
      int f() { return X<5>::m + Inline<6>::m + g<7>(); }
    };
    return Q().f();
  } else {
    struct Q {
      int f() { return v<sizeof(T) + 25>; }
    };
    return Q().f();
  }
}

int main() {
  int want = 0xfe;
#if __clang_major__ < 22
  want |= 1 << 25;
#endif
  int sum = discarded() + taken() + depends<char>();
  if (started != want) printf("started %x, want %x\n", started, want);
  return started != want || sum != 25;
}
