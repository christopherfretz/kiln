// The parameters of a constexpr function that is defined on demand are checked
// in the function, not in the constructor whose definition needed it
// (spec/ast.md §18.14.11, WP-5834). A build with debug assertions stops here
// when the class that the check reads goes to the constructor's record.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ written-refs: definition-on-demand-parameter.refs
namespace std {
template <class T> constexpr T *addressof(T &r) noexcept { return __builtin_addressof(r); }
}
template <class C> struct Sink { C c; };
template <class C> struct It {
  Sink<C> *p;
  constexpr explicit It(Sink<C> &s) : p(std::addressof(s)) {}
};
void f(Sink<char> &s) { It<char> i(s); }
