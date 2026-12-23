// Mangling differential (WP-4237): alias-declarations naming unnamed classes,
// unions, and enumerations (`using L = struct { ... };`, `using E = enum { ... };`,
// `[dcl.typedef]/9`) across namespace, class, class-template, non-template
// local, and template local contexts, plus non-qualifying cv/pointer/reference/
// array/named-tag/second-alias forms, matching clang 19 and 22.

struct NT {
  NT() {}
  NT(const NT &) {}
  NT &operator=(const NT &) { return *this; }
  ~NT() {}
};

template <class U> int consume_g(U u) { return u.g(); }
template <class U> int consume_x(U u) { return u.x; }
template <class U> int take_val(U) { return 1; }

// 1. Namespace-scope alias-named tags and second alias.
using NsAlias = struct {
  int x;
  int g();
  static int s();
};
int NsAlias::g() { return x + 1; }
int NsAlias::s() { return 2; }
using NsAlias2 = NsAlias;
void take_ns_alias2(NsAlias2) {}

using NsEnum = enum { ne_a };
void take_ns_enum(NsEnum) {}

using NsFixedEnum = enum : int { nfe_a = 3 };
void take_ns_fixed_enum(NsFixedEnum) {}

using NsUnion = union {
  int i;
  float f;
};
void take_ns_union(NsUnion) {}

// 2. Non-qualifying namespace-scope alias forms ([dcl.typedef]/9): cv-qualified,
// pointer, reference, array, and named tag do not grant the alias name.
using NsConstAnon = const struct {
  int x;
};
void take_ns_const_anon(NsConstAnon) {}

using NsPtrAnon = struct {
  int x;
} *;
void take_ns_ptr_anon(NsPtrAnon) {}

using NsRefAnon = struct {
  int x;
} &;
void take_ns_ref_anon(NsRefAnon) {}

using NsArrAnon = struct {
  int x;
}[2];
void take_ns_arr_anon(NsArrAnon *) {}

using NsConstEnum = const enum { nce_a };
void take_ns_const_enum(NsConstEnum) {}

using NsNamed = struct NsRealTag {
  int x;
};
void take_ns_named(NsNamed) {}

// 3. Class-scope alias-named tags (including out-of-line member).
struct Outer {
  using M = struct {
    int y;
    int g();
  };
  using ME = enum { me_a };
  using MU = union {
    int i;
    float f;
  };
};
int Outer::M::g() { return y + 2; }
void take_outer_m(Outer::M) {}
void take_outer_me(Outer::ME) {}
void take_outer_mu(Outer::MU) {}

// 4. Class-template and nested class-template member alias-named tags.
template <class T> struct OuterAlias {
  using L = struct {
    T g() { return T(); }
  };
  using E = enum { oe };
  using U = union {
    T v;
    int i;
  };
  template <int N> struct In {
    using IL = struct {
      T x;
    };
    using IE = enum { ie = N };
  };
};

// 5. Non-template inline function local alias-named structs (single + multi
// mixing alias, unnamed, and typedef to verify shared Ut0_ and _1/_2 numbers).
inline int nt_alias_single() {
  using L = struct {
    int g() { return 1; }
  };
  return L{}.g() + consume_g(L{});
}

inline int nt_alias_multi() {
  using L1 = struct {
    int g() { return 1; }
  };
  struct {
    int g() { return 2; }
  } u2;
  using L3 = struct {
    int g() { return 3; }
  };
  typedef struct {
    int g() { return 4; }
  } L4;
  return L1{}.g() + consume_g(L1{}) + u2.g() + L3{}.g() + consume_g(L3{}) +
         L4{}.g() + consume_g(L4{});
}

// 6. Function-template local alias-named structs/enums that keep 1L:
// passing L{} to a template, multi-tag discriminators, implicit special
// members, nested alias inside named local class, and local alias enum.
template <class T> int ta_pass_alias() {
  using L = struct {
    T x;
  };
  return consume_x(L{1});
}

template <class T> int ta_multi_alias() {
  using L1 = struct {
    T x;
  };
  struct {
    T x;
  } u2{2};
  using L3 = struct {
    T x;
  };
  return consume_x(L1{1}) + consume_x(u2) + consume_x(L3{3});
}

template <class T> int ta_special_alias() {
  using L = struct {
    NT nt;
    T x;
  };
  L a;
  L b(a);
  a = b;
  return static_cast<int>(sizeof(a));
}

template <class T> int ta_nested_in_named_alias() {
  struct Wrap {
    using L = struct {
      T g() { return T(); }
    };
  };
  return typename Wrap::L{}.g();
}

template <class T> int ta_local_enum_alias() {
  using E = enum { ea };
  return take_val(E::ea);
}

// 7. Generic lambda, class-template member function, and member function
// template with local alias-named struct and enum (verifying no ICE + mangling).
inline int in_gl_alias() {
  auto gl = [](auto x) {
    using L = struct {
      decltype(x) x;
    };
    using E = enum { ge };
    return consume_x(L{x}) + take_val(E::ge);
  };
  return gl(1);
}

template <class T> struct CTAlias {
  int mf() {
    using L = struct {
      T x;
    };
    using E = enum { ea };
    return consume_x(L{1}) + take_val(E::ea);
  }
  template <class U> int mft() {
    using L = struct {
      U x;
    };
    return consume_x(L{2});
  }
};

int use() {
  typename OuterAlias<int>::L oal;
  typename OuterAlias<int>::U oau{1};
  typename OuterAlias<int>::template In<3>::IL oil{4};
  CTAlias<int> cta;
  NsAlias ns{1};
  Outer::M om{2};
  Outer::MU omu{3};
  take_ns_alias2(ns);
  take_ns_enum(NsEnum::ne_a);
  take_ns_fixed_enum(NsFixedEnum::nfe_a);
  take_ns_union(NsUnion{1});
  take_ns_const_anon(NsConstAnon{1});
  take_ns_ptr_anon(nullptr);
  auto *ref_fn = &take_ns_ref_anon;
  (void)ref_fn;
  NsArrAnon arr{{1}, {2}};
  take_ns_arr_anon(&arr);
  take_ns_const_enum(NsConstEnum::nce_a);
  take_ns_named(NsRealTag{1});
  take_outer_m(om);
  take_outer_me(Outer::ME::me_a);
  take_outer_mu(omu);
  return ns.g() + NsAlias::s() + om.g() + oal.g() +
         take_val(OuterAlias<int>::oe) + take_val(oau) + consume_x(oil) +
         take_val(OuterAlias<int>::template In<3>::ie) + nt_alias_single() +
         nt_alias_multi() + ta_pass_alias<int>() + ta_multi_alias<int>() +
         ta_special_alias<int>() + ta_nested_in_named_alias<int>() +
         ta_local_enum_alias<int>() + in_gl_alias() + cta.mf() +
         cta.mft<int>();
}
