// [temp.inst]/5: the two ordinary calls request one body. The error
// names the first request even if the tag is never defined.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 11:38 error "invalid application of 'sizeof' to an incomplete type 'Tag'"
//@ diag: 13:41 note "in instantiation of member function 'Strong<int, Tag>::get' requested here"
//@ diag: 9:8 note "forward declaration of 'Tag'"
struct Tag;
template<class T, class G> struct Strong {
  constexpr int get() const { return sizeof(G); }
};
int read(Strong<int, Tag> n) { return n.get(); }
int again(Strong<int, Tag> n) { return n.get(); }
