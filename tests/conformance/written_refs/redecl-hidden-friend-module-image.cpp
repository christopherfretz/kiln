// redecl-hidden-friend.cpp with the declarations in a module interface that this
// implementation unit reads from its declaration image (WP-6391).
//
//
//
//
//
//
//
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ module: redecl_hidden_friend=Inputs/redecl_hidden_friend.cppm
//@ two-step
//@ written-refs: redecl-hidden-friend.refs
//@ std: c++20
module redecl_hidden_friend;
void legacy::helper(Engine &e) { e.v = 7; }
void legacy::either(Engine &e, Later &l) { e.v = l.w; }
bool legacy::operator==(const Engine &a, const Engine &b) { return a.v == b.v; }
int legacy::operator""_ticks(unsigned long long n) { return int(n); }
template <class T> void legacy::each(Engine &e, T) { e.v = 1; }
void legacy::mixed(Engine &e) { e.v = 2; }
void legacy::inner(Inner &i) { i.v = 3; }
void legacy::v1::nested(Inner &i) { i.v = 4; }
void legacy::once(Plain &) {}
void legacy::own(Instantiated<int> &) {}
void legacy::joined(Plain &) {}
void legacy::pattern(Plain &) {}
void legacy::before(Plain &) {}
void legacy::after(Plain &) {}
class Friends {
  friend void legacy::helper(legacy::Engine &, int);
  friend void legacy::used(legacy::Engine &);
  friend void legacy::part(legacy::Engine &);
  friend void legacy::mixed(legacy::Engine &);
  friend void legacy::pattern(legacy::Plain &);
};
int use(legacy::Engine &e) {
  helper(e);
  return e.get();
}
