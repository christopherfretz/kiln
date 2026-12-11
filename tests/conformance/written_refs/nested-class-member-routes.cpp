// The written-reference table (spec/ast.md §18.16.1, WP-5028): unqualified
// lookup of an implicit member stops at the first enclosing class whose
// lookup (own members or non-dependent bases) finds the name
// ([class.member.lookup]/2, [basic.lookup.unqual]). When a nested or local
// class supplies the name through its own non-dependent base(s), an outer
// class's dependent base cannot affect lookup, so the entry carries
// `Complete` empty routes (`routes=none`) as at namespace scope. Conversely,
// the stop rule stays fail-closed (`routes=incomplete`) whenever the inner
// class does not itself supply the name, also has a dependent base of its
// own, or inherits through a dependent nested/local base.
//@ written-refs: nested-class-member-routes.refs
//@ std: c++20

struct Base1 {
  template <typename U> static void bm(U) {}
  template <typename U, typename V> static void bm(U, V) {}
  static void sm(int) {}
  void nm(int) {}
};
struct Mid : Base1 {};
using Base1Alias = Base1;

// Reference at namespace scope: Complete (`routes=none`).
struct NsScope : Base1 {
  void g() {
    void (*p)(int, double) = bm<int>;
    (void)p;
    sm(1);
    nm(1);
  }
};

// Nested class whose own non-dependent base supplies the name -> Complete.
template <typename B> struct O : B {
  struct I : Base1 {
    void g() {
      void (*p)(int, double) = bm<int>;
      (void)p;
      sm(1);
      nm(1);
    }
  };
};

// Local class whose own non-dependent base supplies the name -> Complete.
template <typename B> struct L : Base1, B {
  void g() {
    struct Loc : Base1 {
      void h() {
        void (*p)(int, double) = bm<int>;
        (void)p;
        sm(1);
      }
      static void sh() {
        void (*p)(int, double) = bm<int>;
        (void)p;
      }
      void (*mp)(int, double) = bm<int>;
    };
    Loc loc;
    loc.h();
    Loc::sh();
  }
};

// Transitive non-dependent base, alias base, and local class inside inner
// non-dependent-base class -> Complete.
template <typename B> struct Trans : Base1, B {
  struct I1 : Mid {
    void g() {
      void (*p)(int, double) = bm<int>;
      (void)p;
    }
  };
  struct I2 : Base1Alias {
    void g() {
      void (*p)(int, double) = bm<int>;
      (void)p;
    }
  };
  struct I3 : Base1 {
    void g() {
      struct Loc {
        void h() {
          void (*p)(int, double) = bm<int>;
          (void)p;
        }
      };
      Loc().h();
    }
  };
};

// Fail-closed control: inner/local class does NOT supply the name -> reaches
// outer dependent base -> Incomplete.
template <typename B> struct CtrlOuterOnly : Base1, B {
  struct I {
    void g() {
      void (*p)(int, double) = bm<int>;
      (void)p;
    }
  };
  void f() {
    struct Loc {
      void h() {
        void (*p)(int, double) = bm<int>;
        (void)p;
      }
    };
    Loc().h();
  }
};

// Fail-closed control: inner/local class ALSO has its own dependent base ->
// Incomplete.
template <typename B> struct CtrlInnerDepBase : B {
  struct I : Base1, B {
    void g() {
      void (*p)(int, double) = bm<int>;
      (void)p;
    }
  };
  void f() {
    struct Loc : Base1, B {
      void h() {
        void (*p)(int, double) = bm<int>;
        (void)p;
      }
    };
    Loc().h();
  }
};

// Fail-closed control: inner/local class inherits through a dependent
// nested/local base -> Incomplete.
template <typename B> struct CtrlDepInnerBase : Base1, B {
  struct DepMid : Base1 {};
  struct I : DepMid {
    void g() {
      void (*p)(int, double) = bm<int>;
      (void)p;
    }
  };
  void f() {
    struct LocalMid : Base1 {};
    struct Loc : LocalMid {
      void h() {
        void (*p)(int, double) = bm<int>;
        (void)p;
      }
    };
    Loc().h();
  }
};

struct Empty {};
void instantiate() {
  NsScope().g();
  O<Empty>::I().g();
  L<Empty>().g();
  Trans<Empty>::I1().g();
  Trans<Empty>::I2().g();
  Trans<Empty>::I3().g();
  CtrlOuterOnly<Empty>::I().g();
  CtrlOuterOnly<Empty>().f();
  CtrlInnerDepBase<Empty>::I().g();
  CtrlInnerDepBase<Empty>().f();
  CtrlDepInnerBase<Empty>::I().g();
  CtrlDepInnerBase<Empty>().f();
}
