// WP-6391: a friend declaration that names a specialization of a function
// template which only a friend declaration declares ([class.friend]/11,
// [temp.friend]/1) has the route to that template. The other hidden friend
// template of the name has none.
//@ args: -fkiln-written-ref-keys
//@ written-refs: redecl-hidden-friend-spec.refs
//@ std: c++20
namespace legacy {
class Engine {
  template <class T> friend void every(Engine &, T);
  template <class T> friend void every(Engine &, T *, T *);
};
inline namespace v1 {
class Part {
  template <class T> friend void some(Part &, T);
};
}  // namespace v1
}  // namespace legacy
struct Friends {
  friend void legacy::every(legacy::Engine &, int);
  friend void legacy::v1::some(legacy::Part &, int);
};
