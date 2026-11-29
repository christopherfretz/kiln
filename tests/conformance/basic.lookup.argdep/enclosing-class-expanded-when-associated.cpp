// [basic.lookup.argdep]/3.2 (WP-3730): a class first added only as an
// enclosing class (without its bases or template arguments) is still
// expanded when it is later reached as an associated class in its own
// right, or as a base of another associated class; likewise a class first
// reached as a base (without its own template arguments) still expands its
// template arguments when reached as an argument. Argument order does not
// matter.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

// 1. Enclosing class with a base: both argument orders, operator and call.
namespace base_ns {
struct B {};
} // namespace base_ns
namespace outer_ns {
struct Outer : base_ns::B {
  struct Inner {};
};
} // namespace outer_ns
namespace base_ns {
int operator+(outer_ns::Outer::Inner, outer_ns::Outer) { return 1; }
int operator-(outer_ns::Outer, outer_ns::Outer::Inner) { return 2; }
int g(outer_ns::Outer::Inner, outer_ns::Outer) { return 3; }
int g_rev(outer_ns::Outer, outer_ns::Outer::Inner) { return 4; }
int only_inner(outer_ns::Outer::Inner) { return 5; }
} // namespace base_ns

template <class T>
concept CanOnlyInner = requires(T x) { only_inner(x); };
static_assert(!CanOnlyInner<outer_ns::Outer::Inner>);

int check_basic() {
  outer_ns::Outer::Inner iv;
  outer_ns::Outer ov;
  return (iv + ov) + (ov - iv) + g(iv, ov) + g_rev(ov, iv);
}

// 2. Enclosing class is a class template specialization: both template
// arguments and bases are expanded when the specialization is also an arg.
namespace tag_ns {
struct Tag {};
} // namespace tag_ns
namespace tbase_ns {
struct TB {};
} // namespace tbase_ns
namespace touter_ns {
template <class T> struct TOuter : tbase_ns::TB {
  struct TInner {};
};
} // namespace touter_ns
namespace tag_ns {
int h_tag(touter_ns::TOuter<Tag>::TInner, touter_ns::TOuter<Tag>) { return 1; }
int h_tag_rev(touter_ns::TOuter<Tag>, touter_ns::TOuter<Tag>::TInner) { return 2; }
int only_tinner(touter_ns::TOuter<Tag>::TInner) { return 3; }
} // namespace tag_ns
namespace tbase_ns {
int h_base(touter_ns::TOuter<tag_ns::Tag>::TInner, touter_ns::TOuter<tag_ns::Tag>) {
  return 4;
}
int h_base_rev(touter_ns::TOuter<tag_ns::Tag>, touter_ns::TOuter<tag_ns::Tag>::TInner) {
  return 5;
}
} // namespace tbase_ns

template <class T>
concept CanOnlyTInner = requires(T x) { only_tinner(x); };
static_assert(!CanOnlyTInner<touter_ns::TOuter<tag_ns::Tag>::TInner>);

int check_template_enclosing() {
  touter_ns::TOuter<tag_ns::Tag>::TInner iv;
  touter_ns::TOuter<tag_ns::Tag> ov;
  return h_tag(iv, ov) + h_tag_rev(ov, iv) + h_base(iv, ov) + h_base_rev(ov, iv);
}

// 3. Nested enclosing class two levels deep: A::B::C.
namespace gbase_ns {
struct GB {};
} // namespace gbase_ns
namespace mbase_ns {
struct MB {};
} // namespace mbase_ns
namespace deep_ns {
struct A : gbase_ns::GB {
  friend int hidden_a(auto...) { return 10; }
  struct B : mbase_ns::MB {
    friend int hidden_b(auto...) { return 20; }
    struct C {};
  };
};
} // namespace deep_ns
namespace mbase_ns {
int deep_b(deep_ns::A::B::C, deep_ns::A::B) { return 1; }
int deep_b_rev(deep_ns::A::B, deep_ns::A::B::C) { return 2; }
} // namespace mbase_ns
namespace gbase_ns {
int deep_a(deep_ns::A::B::C, deep_ns::A::B, deep_ns::A) { return 3; }
int deep_a_rev(deep_ns::A, deep_ns::A::B, deep_ns::A::B::C) { return 4; }
} // namespace gbase_ns

template <class T>
concept CanHiddenA = requires(T x) { hidden_a(x); };
template <class T>
concept CanHiddenB = requires(T x) { hidden_b(x); };
static_assert(CanHiddenB<deep_ns::A::B::C>);
static_assert(!CanHiddenA<deep_ns::A::B::C>);

int check_two_levels() {
  deep_ns::A::B::C c;
  deep_ns::A::B b;
  deep_ns::A a;
  return deep_b(c, b) + deep_b_rev(b, c) + deep_a(c, b, a) + deep_a_rev(a, b, c) +
         hidden_a(c, b);
}

// 4. Other callers of assoc_class_only: nested enum, base of another arg,
// template template argument, function type, pointer-to-member.
namespace c4_base {
struct CB {};
} // namespace c4_base
namespace c4_ns {
struct Host : c4_base::CB {
  enum E { e0 };
  template <class T> struct MT {};
};
struct DerivedFromHost : Host {};
} // namespace c4_ns
template <template <class> class TT> struct UseTT {};
namespace c4_base {
int from_enum(c4_ns::Host::E, c4_ns::Host) { return 1; }
int from_derived(c4_ns::Host::E, c4_ns::DerivedFromHost) { return 2; }
int from_tt(UseTT<c4_ns::Host::MT>, c4_ns::Host) { return 3; }
int from_fn_ty(void (*)(c4_ns::Host::E), void (*)(c4_ns::Host)) { return 4; }
int from_fn_ret(c4_ns::Host::E (*)(), c4_ns::Host (*)()) { return 5; }
int from_mptr(c4_ns::Host::E c4_ns::Host::*, c4_ns::Host) { return 6; }
int from_mptr_class(c4_ns::Host::E, int c4_ns::Host::*) { return 7; }
} // namespace c4_base

int check_other_callers(void (*fe)(c4_ns::Host::E), void (*fh)(c4_ns::Host),
                        c4_ns::Host::E (*re)(), c4_ns::Host (*rh)(),
                        c4_ns::Host::E c4_ns::Host::*mp, int c4_ns::Host::*mpi) {
  c4_ns::Host h;
  c4_ns::DerivedFromHost d;
  UseTT<c4_ns::Host::MT> ut;
  return from_enum(c4_ns::Host::e0, h) + from_derived(c4_ns::Host::e0, d) +
         from_tt(ut, h) + from_fn_ty(fe, fh) + from_fn_ret(re, rh) + from_mptr(mp, h) +
         from_mptr_class(c4_ns::Host::e0, mpi);
}

// 5. Class template specialization reached first as a base (template args
// excluded), then as an argument (template args included).
namespace c5_tag {
struct Tag {};
} // namespace c5_tag
namespace c5_ns {
template <class T> struct BaseT {};
struct Sub : BaseT<c5_tag::Tag> {};
} // namespace c5_ns
namespace c5_tag {
int from_base_then_arg(c5_ns::Sub, c5_ns::BaseT<Tag>) { return 1; }
int from_arg_then_base(c5_ns::BaseT<Tag>, c5_ns::Sub) { return 2; }
} // namespace c5_tag

int check_base_then_arg() {
  c5_ns::Sub s;
  c5_ns::BaseT<c5_tag::Tag> b;
  return from_base_then_arg(s, b) + from_arg_then_base(b, s);
}
