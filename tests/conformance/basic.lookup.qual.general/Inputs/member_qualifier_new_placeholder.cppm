export module member_qualifier_new_placeholder;
export {
struct B1 { int m() { return 4; } };
namespace N { using B = B1; }
template <class T> struct C : T, B1 {
  struct H { int z; };
  C *a[1];
  int f(H h) { return a[*new auto(h.z)]->N::B::m(); }
  int g(H h) { return a[*new decltype(auto)(h.z)]->N::B::m(); }
  int k(H h) { return a[*new int(h.z)]->N::B::m(); }
};
}
