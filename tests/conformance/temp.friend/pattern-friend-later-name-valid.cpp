// [namespace.memdef]/3, [temp.friend]/1, [basic.scope.scope]/4: a friend
// function or function template declared in an uninstantiated class template
// pattern does not yet declare an entity in its enclosing namespace, so a
// later declaration of the same name (variable, typedef, namespace,
// enumerator, anonymous union member, structured binding, using-declaration,
// template, concept, or function with a different return type) does not
// conflict with it. A matching namespace-scope function declaration still
// links and makes the function visible, and ADL still finds hidden friends of
// non-template classes and instantiated specializations.
// Verified against clang 19 and clang 22.
//@ expect: compile-ok
//@ strict-diags

template <class T> class GlobalFn { friend void fresh(int); };
int fresh = 1;
int read_global_fresh() { return fresh; }

namespace n_var {
template <class T> class C { friend void fresh(int); };
int fresh = 2;
extern int fresh;
int use() { return fresh; }
}

namespace n_multi_pattern {
template <class T> class C { friend void fresh(int); };
template <class T> class D { friend void fresh(int); };
int fresh = 3;
}

namespace n_nested_and_partial {
template <class T> struct Outer {
  struct Inner { friend void inner_fresh(int); };
};
int inner_fresh = 4;

template <class T> struct Partial {};
template <class T> struct Partial<T*> { friend void partial_fresh(int); };
int partial_fresh = 5;
}

namespace n_other_kinds {
namespace target { int used_fresh = 6; }
struct Pair { int a, b; };
Pair pair{1, 2};

template <class T> class C1 { friend void td_fresh(int); };
typedef int td_fresh;

template <class T> class C2 { friend void alias_fresh(int); };
using alias_fresh = int;

template <class T> class C3 { friend void ns_fresh(int); };
namespace ns_fresh {}

template <class T> class C4 { friend void nsa_fresh(int); };
namespace nsa_fresh = target;

template <class T> class C5 { friend void enum_fresh(int); };
enum E { enum_fresh };

template <class T> class C6 { friend void union_fresh(int); };
static union { int union_fresh; };

template <class T> class C7 { friend void sb_fresh(int); };
auto [sb_fresh, sb_other] = pair;

template <class T> class C8 { friend void used_fresh(int); };
using target::used_fresh;

template <class T> class C9 { friend void ct_fresh(int); };
template <class U> struct ct_fresh {};

template <class T> class C10 { friend void vt_fresh(int); };
template <class U> int vt_fresh = 0;

template <class T> class C11 { friend void con_fresh(int); };
template <class U> concept con_fresh = true;

template <class T> class C12 { friend void blk_fresh(int); };
void blk_use() { extern int blk_fresh; (void)blk_fresh; }
}

namespace n_fn_template_friend {
template <class T> class C1 { template <class U> friend void ft_var(U); };
int ft_var = 7;

template <class T> class C2 { template <class U> friend void ft_td(U); };
typedef int ft_td;

template <class T> class C3 { template <class U> friend void ft_ns(U); };
namespace ft_ns {}

template <class T> class C4 { template <class U> friend void ft_enum(U); };
enum E { ft_enum };

template <class T> class C5 { template <class U> friend void ft_ct(U); };
template <class U> struct ft_ct {};

template <class T> class C6 { template <class U> friend void ft_vt(U); };
template <class U> int ft_vt = 0;

template <class T> class C7 { template <class U> friend void ft_con(U); };
template <class U> concept ft_con = true;
}

namespace n_fn_interaction {
// Different signature overloads even when the class template is instantiated.
template <class T> class C1 { friend void ov(int); };
void ov(double) {}
C1<int> c1;

// Different return type does not conflict while the template is uninstantiated.
template <class T> class C2 { friend void ret_diff(int); };
int ret_diff(int) { return 0; }

// Matching namespace-scope declaration makes the function visible to ordinary lookup.
template <class T> class C3 { friend constexpr int linked(int x); };
constexpr int linked(int x) { return x + 1; }
C3<int> c3;
static_assert(linked(41) == 42);
}

namespace n_adl {
struct NonTpl {
  friend constexpr int adl_hit(NonTpl) { return 10; }
};
static_assert(adl_hit(NonTpl{}) == 10);

template <class T> struct Tpl {
  friend constexpr int adl_tpl_hit(Tpl) { return 20; }
};
static_assert(adl_tpl_hit(Tpl<int>{}) == 20);
}

namespace n_tag_coexist {
struct S1 { friend class HiddenTag; };
int HiddenTag = 1;

struct S2 { friend void tag_fn(int); };
struct tag_fn {};
}
