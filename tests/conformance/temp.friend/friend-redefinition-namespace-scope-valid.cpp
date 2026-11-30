// [temp.inst]/4, [basic.def.odr]/1: valid controls for friend definitions in
// class templates: an uninstantiated class template (or pointer-only mention),
// distinct dependent friend signatures, an uninstantiated partial
// specialization, a friend declaration without a body, and an out-of-class
// explicit specialization of a non-friend member function after class
// instantiation are all valid.
//@ expect: compile-ok

namespace n {
template <class T> struct Never { friend void g(int) {} T x{}; };
void g(int) {}
Never<int>* never_ptr = nullptr;

template <class T> struct Dep { friend void h(T) {} T x{}; };
void h(double) {}
}
n::Dep<int> d1;
n::Dep<long> d2;

namespace n {
template <class T> struct P { T x{}; };
template <class T> struct P<T*> { friend void ps(int) {} T* x{}; };
void ps(int) {}
}
n::P<int> p_primary;

namespace n {
template <class T> struct DeclOnly { friend void decl_only(int); T x{}; };
void decl_only(int) {}
}
n::DeclOnly<int> decl_only_inst;

namespace n {
template <class T> struct FriendTmplDeclOnly {
  template <class U> friend void ft_decl_only(U);
  T x{};
};
}
n::FriendTmplDeclOnly<int> ft_decl_only_inst;
namespace n { template <class U> void ft_decl_only(U) {} }

template <class T> struct NonFriendMember { void m() {} };
NonFriendMember<int> nfm;
template <> void NonFriendMember<int>::m() {}
