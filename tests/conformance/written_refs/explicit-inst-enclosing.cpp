// Written-reference enclosing holders for explicit instantiations of functions
// and variables (spec/ast.md §18.3, §18.3.2, WP-5011): every name written in a
// matched explicit instantiation definition (`template ...;`) or declaration
// (`extern template ...;`) — return type / decl-specifier, qualifier, qualifier
// template arguments, declarator-id, explicit template arguments, trailing
// return type, and exception-specification — is held by the directive's written
// declaration, while direct parameter types are held by their `ParmVar`s
// (adopted onto that declaration).
//@ std: c++20
//@ written-refs: explicit-inst-enclosing.refs

namespace legacy {
struct Ret {};
struct Arg {};
struct Tag {};
struct Alt {};
struct Alt2 {};
struct Alt3 {};
struct Alt4 {};
struct Val {};
using GR = int;

constexpr int probe(int) noexcept { return 1; }

template <class T> struct R {
  struct Local {};
  static int h;
  Ret mem(Arg a);
  R(Arg a);
  ~R();
  operator Local();
  template <class U> auto mfn(Arg a, U) -> Ret { return {}; }
};
template <class T> int R<T>::h = 0;
template <class T> Ret R<T>::mem(Arg) { return {}; }
template <class T> R<T>::R(Arg) {}
template <class T> R<T>::~R() {}
template <class T> R<T>::operator Local() { return {}; }

template <class T> Ret fn(Arg, T) noexcept(noexcept(probe(1))) { return {}; }
template <class T> auto trail(Arg, T) -> Ret { return {}; }
template <class T> Val vt{};
} // namespace legacy

namespace legacy {
// Static data member (reopened namespace, def + extern decl):
template int R<GR>::h;
extern template int R<Tag>::h;

// Variable template (unqualified in reopened namespace, def + extern decl):
template Val vt<GR>;
extern template Val vt<Tag>;

// Function template with explicit template arguments (def + extern decl):
template Ret fn<GR>(Arg a, GR) noexcept(noexcept(probe(1)));
extern template Ret fn<Tag>(Arg a, Tag) noexcept(noexcept(probe(1)));

// Function template deduced without template-argument-list (def + extern decl):
template Ret fn(Arg a, Alt) noexcept(noexcept(probe(1)));
extern template Ret fn(Arg a, Alt2) noexcept(noexcept(probe(1)));

// Trailing return type (def + extern decl):
template auto trail<GR>(Arg a, GR) -> Ret;
extern template auto trail<Tag>(Arg a, Tag) -> Ret;

// Member function, ctor, dtor, conversion function, and member template:
template Ret R<GR>::mem(Arg a);
extern template Ret R<Tag>::mem(Arg a);
template R<GR>::R(Arg a);
template R<GR>::~R();
template R<GR>::operator Local();
template auto R<GR>::mfn<Tag>(Arg a, Tag) -> Ret;
extern template auto R<Tag>::mfn<GR>(Arg a, GR) -> Ret;
} // namespace legacy

// TU-scope qualified explicit instantiations (def + extern decl):
template int legacy::R<legacy::Alt>::h;
extern template int legacy::R<legacy::Alt2>::h;
template legacy::Val legacy::vt<legacy::Alt>;
extern template legacy::Val legacy::vt<legacy::Alt2>;
template legacy::Ret legacy::fn<legacy::Alt3>(legacy::Arg a, legacy::Alt3)
    noexcept(noexcept(legacy::probe(1)));
extern template legacy::Ret legacy::fn<legacy::Alt4>(legacy::Arg a, legacy::Alt4)
    noexcept(noexcept(legacy::probe(1)));

extern "C++" {
template legacy::Ret legacy::R<legacy::Alt>::mem(legacy::Arg a);
extern template legacy::Ret legacy::R<legacy::Alt2>::mem(legacy::Arg a);
}
extern "C++" template auto legacy::trail<legacy::Alt>(legacy::Arg a, legacy::Alt)
    -> legacy::Ret;
