// WP-6391, the control of redecl-hidden-friend.cpp ([namespace.memdef]/3): a
// friend stays invisible to qualified and to ordinary lookup until a
// declaration in its namespace, here the qualified definition, makes it
// visible; a qualified definition or friend declaration that matches no friend
// records a miss.
//@ expect: compile-fail
//@ written-refs: redecl-hidden-friend-lookup.refs
//@ std: c++20
//@ diag: 21:17 error "use of undeclared identifier 'other'"
//@ diag: 23:43 error "no type named 'helper' in namespace 'legacy'"
//@ diag: 24:14 error "out-of-line definition of 'helper' does not match any declaration in namespace 'legacy'"
//@ diag: 26:23 error "friend declaration of 'helper' does not match any declaration in namespace 'legacy'"
namespace legacy {
class Engine {
  friend void helper(Engine &);
  friend void other(int);
};
void inside(Engine &e) {
  helper(e);
}
void misses() { other(1); }
} // namespace legacy
void outside(legacy::Engine &e) { legacy::helper(e); }
void legacy::helper(int) {}
class Friends {
  friend void legacy::helper(long);
};
void legacy::helper(Engine &) {}
void after(legacy::Engine &e) { legacy::helper(e); }
