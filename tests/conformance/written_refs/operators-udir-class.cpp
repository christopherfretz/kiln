// Operator `udir=` inside a class that declares a member operator of the same
// name (spec/ast.md §18.7.3, §18.9.1, WP-3722): non-member operator lookup
// skips class scopes ([over.match.oper]/3.2), so provenance lookup for
// `RefRole::Operator` skips them too — for direct uses (`how=both` and
// `unqualified`), nested classes, member function templates, dependent
// operators in class templates (`SpecRef` and keyed `SubstRef` rows via
// `pattern_udir`), member operators (no `udir=`), and a control class with no
// member operator.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: operators-udir-class.refs
namespace a {
struct U {};
} // namespace a

namespace n {
struct S {};
bool operator==(S, int);
bool operator==(a::U, int);
} // namespace n

using namespace n;

template <class...> using void_t = void;
template <class T> T val();

struct C {
  bool operator==(const C &) const;
  bool g(n::S s) { return s == 1; }
  bool g_unqual(a::U u) { return u == 1; }
  bool g_mem(const C &other) const { return *this == other; }

  struct Nested {
    bool h(n::S s) { return s == 1; }
  };

  template <class T> bool m(T x) { return x == 1; }
  template <class T> bool m_nondep(n::S s, T) { return s == 1; }

  template <class U, class = void> struct has_eq {
    static constexpr int v = 0;
  };
  template <class U>
  struct has_eq<U, void_t<decltype(val<U>() == 1)>> {
    static constexpr int v = 1;
  };
};

template <class T> struct CT {
  bool operator==(const CT &) const;
  bool dep(T x) { return x == 1; }
  bool nondep(n::S s) { return s == 1; }
};

struct Control {
  bool g(n::S s) { return s == 1; }
  template <class T> bool dep(T x) { return x == 1; }
};

void drive(C c, C::Nested cn, CT<n::S> cts, CT<a::U> ctu, CT<int> cti, Control ctrl, n::S s,
           a::U u) {
  (void)c.g(s);
  (void)c.g_unqual(u);
  (void)c.g_mem(c);
  (void)cn.h(s);
  (void)c.m(s);
  (void)c.m(u);
  (void)c.m(0);
  (void)c.m_nondep(s, 0);
  (void)C::has_eq<n::S>::v;
  (void)cts.dep(s);
  (void)ctu.dep(u);
  (void)cts.nondep(s);
  (void)cti.dep(0);
  (void)ctrl.g(s);
  (void)ctrl.dep(s);
}
