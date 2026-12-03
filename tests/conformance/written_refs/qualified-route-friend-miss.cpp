// A qualified friend searches its namespace and inline namespaces.
// A proven name miss records a complete empty set.
//@ expect: compile-fail
//@ written-refs: qualified-route-friend-miss.refs
//@ diag: 21:23 error "friend declaration of 'nope' does not match any declaration in namespace 'legacy'"
//@ diag: 22:41 error "friend declaration of 'unknown' does not match any declaration in namespace 'legacy'"
//@ diag: 23:23 error "friend declaration of 'nominated' does not match any declaration in namespace 'legacy'"
namespace source { void nominated(); }
namespace second { void nominated(); }
namespace legacy {
  using namespace source;
  using namespace second;
  void target(int);
  void target(double);
  inline namespace version { void inlined(); }
}
struct Host {
  friend void legacy::target(int);
  friend void legacy::inlined();

  friend void legacy::nope();
  template<class T> friend void legacy::unknown(T);
  friend void legacy::nominated();
};
template<class T> struct Deferred {
  friend void legacy::target(T);
};
Deferred<int> instance;
