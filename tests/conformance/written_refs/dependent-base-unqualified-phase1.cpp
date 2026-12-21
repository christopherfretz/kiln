// WP-5497: unqualified non-dependent names inside class templates with
// dependent bases (template parameter, dependent template-id specialization,
// pack expansion, and nested base in a dependent enclosing class template)
// bind at phase 1 to the enclosing namespace's declarations even when the
// instantiated base declares members of the same name; their written-ref rows
// record `routes=ord(legacy->...)`.
//@ expect: compile-ok
//@ std: c++20
//@ written-refs: dependent-base-unqualified-phase1.refs

namespace legacy {
struct Ref { int v; };
int gvar = 100;

struct HasRef {
  struct Ref { double w; };
  int gvar = 999;
};

template<class T> struct DepBase { int d = 0; };
template<> struct DepBase<int> {
  struct Ref { double w; };
  int gvar = 888;
};

template<class T> struct DepParam : T {
  Ref get() const { return Ref{1}; }
  int read_var() const { return gvar; }
};

template<class T> struct DepSpec : DepBase<T> {
  Ref get() const { return Ref{2}; }
  int read_var() const { return gvar; }
};

template<class... Bs> struct DepPack : Bs... {
  Ref get() const { return Ref{3}; }
  int read_var() const { return gvar; }
};

template<class T> struct DepOuter {
  struct InnerBase {
    struct Ref { double w; };
    int gvar = 777;
  };
  struct DepCtxDerived : InnerBase {
    Ref get() const { return Ref{4}; }
    int read_var() const { return gvar; }
  };
};

static_assert(__is_same(decltype(DepParam<HasRef>{}.get()), legacy::Ref));
static_assert(__is_same(decltype(DepSpec<int>{}.get()), legacy::Ref));
static_assert(__is_same(decltype(DepPack<HasRef>{}.get()), legacy::Ref));
static_assert(__is_same(decltype(DepOuter<int>::DepCtxDerived{}.get()), legacy::Ref));
}

int main() {
  using namespace legacy;
  DepParam<HasRef> a;
  DepSpec<int> b;
  DepPack<HasRef> c;
  DepOuter<int>::DepCtxDerived d;
  if (a.get().v != 1 || a.read_var() != 100) return 1;
  if (b.get().v != 2 || b.read_var() != 100) return 2;
  if (c.get().v != 3 || c.read_var() != 100) return 3;
  if (d.get().v != 4 || d.read_var() != 100) return 4;
  return 0;
}
