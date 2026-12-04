// A qualified class template named by a friend declaration is found through
// the same namespace tables as other qualified names.
//@ written-refs: qualified-route-friend.refs
namespace d {
template<class T> struct MB {
  template<class A> static constexpr int get(A a) { return a.value; }
};
inline namespace v1 {
template<class T> struct IB {
  template<class A> static constexpr int get(A a) { return a.value; }
};
}
}
class Host {
  int value = 7;
  template<class T> friend struct d::MB;
  template<class T> friend struct d::IB;
};
static_assert(d::MB<int>::get(Host{}) == 7);
static_assert(d::IB<long>::get(Host{}) == 7);
