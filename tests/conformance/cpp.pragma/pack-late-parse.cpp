// [cpp.pragma], [class.mem.general]/7: pragmas that act as annotation tokens
// (`#pragma pack`, `#pragma options align`, `#pragma ms_struct`) inside
// complete-class contexts (inline member bodies, ctor-initializers, friend
// definitions, default arguments, NSDMIs, noexcept-specifiers, nested classes,
// local classes in member bodies, and class templates) are deferred with the
// buffered tokens and applied in clang's three late-parse phases at the
// outermost class's closing brace (WP-4062).
//@ expect: compile-ok
//@ std: c++20

// 1. Basic reproducer: pack inside member body does not affect sibling member
//    type, and remains active after the class ends.
struct BasicO {
  void f() {
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
};
struct BasicQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(BasicO::I) == 8);
static_assert(sizeof(BasicQ) == 6);

// 2. Pragma right after a member body's `}` is NOT deferred.
struct AfterBodyO {
  void f() {
  }
#pragma pack(push, 2)
  struct I { char c; int i; };
};
struct AfterBodyQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(AfterBodyO::I) == 6);
static_assert(sizeof(AfterBodyQ) == 6);

// 3. Pragma right before a member body's `}` (after statements) IS deferred.
struct BeforeCloseO {
  void f() {
    int x = 1;
    (void)x;
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
};
struct BeforeCloseQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(BeforeCloseO::I) == 8);
static_assert(sizeof(BeforeCloseQ) == 6);

// 4. Push inside class before f(), push inside f(), pop inside class:
//    class's pop matches class's push; f()'s push runs after class ends.
struct PushPopInterleave {
#pragma pack(push, 1)
  void f() {
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
#pragma pack(pop)
};
struct PushPopInterleaveQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(PushPopInterleave::I) == 5);
static_assert(sizeof(PushPopInterleaveQ) == 6);

// 5. Pragma between outermost class `}` and `;` runs AFTER late-parsed bodies.
struct PostRBraceO {
  void f() {
    struct InF { char c; int i; };
    static_assert(sizeof(InF) == 8);
#pragma pack(push, 2)
  }
}
#pragma pack(pop)
;
struct PostRBraceQ { char c; int i; };
static_assert(sizeof(PostRBraceQ) == 8);

// 6. Pragma after trailing GNU attribute and before `;` runs AFTER late-parsed
//    bodies.
struct PostAttrO {
  void f() {
    struct InF { char c; int i; };
    static_assert(sizeof(InF) == 8);
#pragma pack(push, 2)
  }
} __attribute__((aligned(8)))
#pragma pack(pop)
;
struct PostAttrQ { char c; int i; };
static_assert(sizeof(PostAttrQ) == 8);

// 7. Nested class replay order: all nested/outer bodies replay in declaration
//    order at the outermost class's closing brace.
struct NestedO {
  void f() {
#pragma pack(push, 2)
    struct LocalInF { char c; int i; };
    static_assert(sizeof(LocalInF) == 6);
  }
  struct I {
    void g() {
      struct LocalInG { char c; int i; };
      static_assert(sizeof(LocalInG) == 6);
#pragma pack(pop)
    }
    struct K { char c; int i; };
  };
  void h() {
    struct LocalInH { char c; int i; };
    static_assert(sizeof(LocalInH) == 8);
  }
  struct J { char c; int i; };
};
struct NestedQ { char c; int i; };
static_assert(sizeof(NestedO::I::K) == 8);
static_assert(sizeof(NestedO::J) == 8);
static_assert(sizeof(NestedQ) == 8);

// 8. Pragma right after a nested class's `}` before `;` fires BEFORE the outer
//    class ends (so nested method bodies see it on replay).
struct NestedPostRBraceO {
  struct I {
    void g() {
      struct InG { char c; int i; };
      static_assert(sizeof(InG) == 5);
#pragma pack(push, 2)
    }
  }
#pragma pack(push, 1)
  ;
  struct J { char c; int i; };
};
struct NestedPostRBraceQ { char c; int i; };
#pragma pack(pop)
#pragma pack(pop)
static_assert(sizeof(NestedPostRBraceO::J) == 5);
static_assert(sizeof(NestedPostRBraceQ) == 6);

// 9. Three-phase ordering: Phase 1 (default args) -> Phase 2 (NSDMIs) ->
//    Phase 3 (method bodies).
struct PhasesO {
  void body_first() {
    struct InBody { char c; int i; };
    static_assert(sizeof(InBody) == 5);
#pragma pack(pop)
#pragma pack(pop)
  }
  int field = []() {
#pragma pack(push, 1)
    struct InNsdmi { char c; int i; };
    static_assert(sizeof(InNsdmi) == 5);
    return 0;
  }();
  void def_arg(int x = []() {
#pragma pack(push, 2)
    struct InDefArg { char c; int i; };
    static_assert(sizeof(InDefArg) == 6);
    return 0;
  }()) {
    (void)x;
  }
  struct I { char c; int i; };
};
struct PhasesQ { char c; int i; };
static_assert(sizeof(PhasesO::I) == 8);
static_assert(sizeof(PhasesQ) == 8);

// 10. Braced NSDMI, noexcept-specifier, ctor-initializer, destructor,
//     conversion operator, friend body, and function-try-block.
struct AllContextsO {
  int a;
  int b{ []() {
#pragma pack(push, 2)
    return 1;
  }() };
  AllContextsO() : a([]() {
#pragma pack(pop)
    return 2;
  }()) {}
  ~AllContextsO() {
#pragma pack(push, 2)
    struct InDtor { char c; int i; };
    static_assert(sizeof(InDtor) == 6);
  }
  operator int() {
    struct InConv { char c; int i; };
    static_assert(sizeof(InConv) == 6);
#pragma pack(pop)
    return a + b;
  }
  void noex() noexcept(requires {
    []() {
#pragma pack(push, 2)
    };
  }) {}
  void ftry() try {
    struct InTry { char c; int i; };
    static_assert(sizeof(InTry) == 6);
  } catch (...) {
#pragma pack(pop)
  }
  friend void friend_def() {
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
};
struct AllContextsQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(AllContextsO::I) == 8);
static_assert(sizeof(AllContextsQ) == 6);

// 11. `_Pragma` and macro-expanded `_Pragma` inside member body.
#define DO_PACK_PUSH_2 _Pragma("pack(push, 2)")
struct OpPragmaO {
  void f() {
    _Pragma("pack(push, 1)")
    struct L1 { char c; int i; };
    static_assert(sizeof(L1) == 5);
    DO_PACK_PUSH_2
  }
  struct I { char c; int i; };
};
struct OpPragmaQ { char c; int i; };
#pragma pack(pop)
#pragma pack(pop)
static_assert(sizeof(OpPragmaO::I) == 8);
static_assert(sizeof(OpPragmaQ) == 6);

// 12. Local class inside a member function body (nested capture inside replay).
struct LocalInMethodO {
  void f() {
    struct Local {
      void g() {
#pragma pack(push, 2)
      }
      struct Inner { char c; int i; };
    };
    static_assert(sizeof(Local::Inner) == 8);
    struct AfterLocal { char c; int i; };
    static_assert(sizeof(AfterLocal) == 6);
  }
  struct I { char c; int i; };
};
struct LocalInMethodQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(LocalInMethodO::I) == 8);
static_assert(sizeof(LocalInMethodQ) == 6);

// 13. Local class inside a normal function.
void local_in_fn() {
  struct O {
    void f() {
#pragma pack(push, 2)
    }
    struct I { char c; int i; };
  };
  struct Q { char c; int i; };
  static_assert(sizeof(O::I) == 8);
  static_assert(sizeof(Q) == 6);
}
struct AfterLocalFn { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(AfterLocalFn) == 6);

// 14. Class template and member class template.
template <class T>
struct TmplO {
  void f() {
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
};
struct TmplQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(TmplO<int>::I) == 8);
static_assert(sizeof(TmplQ) == 6);

struct OuterWithMemberTmpl {
  template <class T>
  struct Inner {
    void f() {
#pragma pack(push, 2)
    }
    struct K { char c; int i; };
  };
  struct J { char c; int i; };
};
struct MemberTmplQ { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(OuterWithMemberTmpl::Inner<int>::K) == 8);
static_assert(sizeof(OuterWithMemberTmpl::J) == 8);
static_assert(sizeof(MemberTmplQ) == 6);

// 15. `#pragma options align` deferred inside member body.
struct OptionsAlignO {
  void f() {
#pragma options align=packed
  }
  struct I { char c; int i; };
};
struct OptionsAlignQ { char c; int i; };
#pragma options align=reset
static_assert(sizeof(OptionsAlignO::I) == 8);
static_assert(sizeof(OptionsAlignQ) == 5);

// 16. `#pragma ms_struct` deferred inside member body.
struct MsStructO {
  void f() {
#pragma ms_struct on
  }
  struct I { int a : 8; char b : 8; };
};
struct MsStructQ { int a : 8; char b : 8; };
#pragma ms_struct off
static_assert(sizeof(MsStructO::I) == 4);
static_assert(sizeof(MsStructQ) == 8);

// 17. Local class inside a lambda in a `static constexpr` member initializer:
//     not nested in the enclosing class, so its method bodies and pragmas
//     replay at its own `}` (affecting subsequent types in the lambda and
//     subsequent members of the enclosing class).
struct LocalInStaticInitO {
  static constexpr int v = [] {
    struct L {
      void g() {
#pragma pack(push, 2)
      }
    };
    struct After { char c; int i; };
    return (int)sizeof(After);
  }();
  struct I { char c; int i; };
};
static_assert(LocalInStaticInitO::v == 6);
static_assert(sizeof(LocalInStaticInitO::I) == 6);
#pragma pack(pop)
struct LocalInStaticInitQ { char c; int i; };
static_assert(sizeof(LocalInStaticInitQ) == 8);

// 18. Calling a `constexpr` member function of a local class defined inside
//     a lambda in a `static constexpr` member initializer requires its body
//     to be parsed at its own `}`, not deferred to the enclosing class.
struct LocalInStaticInitEvalO {
  static constexpr int v = [] {
    struct L {
      constexpr int g() const { return 7; }
    };
    return L{}.g();
  }();
  static_assert(v == 7);
};

// 19. Local class inside a lambda in a `decltype(...)` alias member: its
//     method bodies and pragmas replay at its own `}`.
struct LocalInDecltypeO {
  using T = decltype([] {
    struct L {
      void g() {
#pragma pack(push, 2)
      }
    };
    struct After { char c; int i; };
    return sizeof(After);
  }());
  struct I { char c; int i; };
};
static_assert(sizeof(LocalInDecltypeO::I) == 6);
#pragma pack(pop)
struct LocalInDecltypeQ { char c; int i; };
static_assert(sizeof(LocalInDecltypeQ) == 8);

// 20. Nested class inside a local class in a `static constexpr` lambda
//     defers to the local class's `}` (not the enclosing class's `}`), and
//     a local class inside a base-clause lambda also replays at its own `}`.
struct LocalNestedInStaticInitO {
  static constexpr int v = [] {
    struct L {
      struct Inner {
        void g() {
#pragma pack(push, 2)
        }
      };
      struct M { char c; int i; };
    };
    struct After { char c; int i; };
    return (int)sizeof(L::M) * 100 + (int)sizeof(After);
  }();
  struct I { char c; int i; };
};
static_assert(LocalNestedInStaticInitO::v == 806);
static_assert(sizeof(LocalNestedInStaticInitO::I) == 6);
#pragma pack(pop)
struct LocalNestedInStaticInitQ { char c; int i; };
static_assert(sizeof(LocalNestedInStaticInitQ) == 8);

struct BaseClauseBase {};
struct LocalInBaseClauseO
    : decltype([] {
        struct L {
          void g() {
#pragma pack(push, 2)
          }
        };
        struct After { char c; int i; };
        static_assert(sizeof(After) == 6);
        return BaseClauseBase{};
      }()) {
  struct I { char c; int i; };
};
static_assert(sizeof(LocalInBaseClauseO::I) == 6);
#pragma pack(pop)
struct LocalInBaseClauseQ { char c; int i; };
static_assert(sizeof(LocalInBaseClauseQ) == 8);
